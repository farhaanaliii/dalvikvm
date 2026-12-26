use super::lexer::{Token, lex};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Insn {
    pub mnemonic: String,
    pub operands: Vec<String>,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handler {
    pub catch: Option<String>,
    pub target: usize,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Try {
    pub start: usize,
    pub end: usize,
    pub handlers: Vec<Handler>,
    pub line: u32,
}

struct PendingHandler {
    catch: Option<String>,
    start: String,
    end: String,
    target: String,
    line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Method {
    pub access: Vec<String>,
    pub signature: String,
    pub registers: Option<u16>,
    pub locals: Option<u16>,
    pub labels: Vec<(String, usize)>,
    pub insns: Vec<Insn>,
    pub tries: Vec<Try>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Class {
    pub access: Vec<String>,
    pub name: String,
    pub superclass: Option<String>,
    pub source_file: Option<String>,
    pub interfaces: Vec<String>,
    pub fields: Vec<Vec<String>>,
    pub methods: Vec<Method>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub line: u32,
    pub message: String,
}

fn err(line: u32, message: &str) -> ParseError {
    ParseError {
        line,
        message: message.into(),
    }
}

fn texts(tokens: &[Token]) -> Vec<String> {
    tokens.iter().map(|token| token.text.clone()).collect()
}

fn label_name(text: &str, line: u32, what: &str) -> Result<String, ParseError> {
    text.strip_prefix(':').filter(|name| !name.is_empty()).map(str::to_string).ok_or_else(|| err(line, &format!("{what} needs a :label, got '{text}'")))
}

fn parse_catch(head: &str, tokens: &[Token], line: u32) -> Result<PendingHandler, ParseError> {
    let parts = texts(&tokens[1..]);
    let (catch, rest) = if head == ".catch" {
        let (ty, rest) = parts.split_first().ok_or_else(|| err(line, ".catch needs a type, {:start .. :end} and :handler"))?;
        if !(ty.starts_with('L') && ty.ends_with(';')) { return Err(err(line, &format!(".catch type must be a class descriptor, got '{ty}'"))); }
        (Some(ty.clone()), rest)
    } else { (None, parts.as_slice()) };
    let joined = rest.join(" ");
    let malformed = || err(line, &format!("malformed {head}, expected {head} {} {{:start .. :end}} :handler, got '{joined}'", if head == ".catch" { "Ltype;" } else { "" }.trim()));
    let (range, target) = joined.rsplit_once('}').ok_or_else(malformed)?;
    let range = range.trim().strip_prefix('{').ok_or_else(malformed)?.trim();
    let (start, end) = range.split_once("..").ok_or_else(malformed)?;
    Ok(PendingHandler { catch, start: label_name(start.trim(), line, head)?, end: label_name(end.trim(), line, head)?, target: label_name(target.trim(), line, head)?, line })
}

fn resolve_tries(method: &mut Method, pending: Vec<PendingHandler>) -> Result<(), ParseError> {
    let at = |name: &str, line: u32| method.labels.iter().rev().find(|(label, _)| label == name).map(|(_, index)| *index).ok_or_else(|| err(line, &format!("catch label ':{name}' is not defined in this method")));
    for item in pending {
        let (start, end, target) = (at(&item.start, item.line)?, at(&item.end, item.line)?, at(&item.target, item.line)?);
        if start >= end { return Err(err(item.line, &format!("malformed try range :{} .. :{} resolves to {start}..{end}, start must be before end", item.start, item.end))); }
        if target >= method.insns.len() { return Err(err(item.line, &format!("catch handler :{} resolves past the last instruction", item.target))); }
        let handler = Handler { catch: item.catch, target, line: item.line };
        match method.tries.iter_mut().find(|t| t.start == start && t.end == end) {
            Some(existing) => existing.handlers.push(handler),
            None => method.tries.push(Try { start, end, handlers: vec![handler], line: item.line }),
        }
    }
    Ok(())
}

pub fn parse(source: &str) -> Result<Class, ParseError> {
    let lines = lex(source).map_err(|e| err(e.line, &e.message))?;
    let mut class = Class::default();
    let mut method: Option<Method> = None;
    let mut pending: Vec<PendingHandler> = Vec::new();

    for tokens in &lines {
        let head = tokens[0].text.as_str();
        let line = tokens[0].line;

        if let Some(current) = &mut method {
            match head {
                ".end" if tokens.get(1).is_some_and(|t| t.text == "method") => {
                    resolve_tries(current, std::mem::take(&mut pending))?;
                    class.methods.push(method.take().unwrap());
                }
                ".try_start" | ".try_end" => {
                    let name = label_name(tokens.get(1).map_or("", |t| t.text.as_str()), line, head)?;
                    current.labels.push((name, current.insns.len()));
                }
                ".catch" | ".catchall" => pending.push(parse_catch(head, tokens, line)?),
                ".registers" | ".locals" => {
                    let value = tokens
                        .get(1)
                        .and_then(|t| t.text.parse::<u16>().ok())
                        .ok_or_else(|| err(line, "bad register count"))?;
                    if head == ".registers" {
                        current.registers = Some(value);
                    } else {
                        current.locals = Some(value);
                    }
                }
                _ if head.starts_with(':') => {
                    current.labels.push((head[1..].into(), current.insns.len()))
                }
                _ if head.starts_with('.') => {
                    return Err(err(line, "unsupported directive in method"));
                }
                _ => current.insns.push(Insn {
                    mnemonic: head.into(),
                    operands: texts(&tokens[1..]),
                    line,
                }),
            }
            continue;
        }

        match head {
            ".class" => {
                let parts = texts(&tokens[1..]);
                let (name, access) = parts
                    .split_last()
                    .ok_or_else(|| err(line, ".class needs a type"))?;
                class.name = name.clone();
                class.access = access.to_vec();
            }
            ".super" => {
                class.superclass = Some(
                    tokens
                        .get(1)
                        .ok_or_else(|| err(line, ".super needs a type"))?
                        .text
                        .clone(),
                )
            }
            ".source" => {
                class.source_file = Some(
                    tokens
                        .get(1)
                        .ok_or_else(|| err(line, ".source needs a name"))?
                        .text
                        .clone(),
                )
            }
            ".implements" => class.interfaces.push(
                tokens
                    .get(1)
                    .ok_or_else(|| err(line, ".implements needs a type"))?
                    .text
                    .clone(),
            ),
            ".field" => class.fields.push(texts(&tokens[1..])),
            ".method" => {
                let parts = texts(&tokens[1..]);
                let (signature, access) = parts
                    .split_last()
                    .ok_or_else(|| err(line, ".method needs a signature"))?;
                method = Some(Method {
                    access: access.to_vec(),
                    signature: signature.clone(),
                    registers: None,
                    locals: None,
                    labels: Vec::new(),
                    insns: Vec::new(),
                    tries: Vec::new(),
                });
            }
            _ => return Err(err(line, "unsupported directive outside method")),
        }
    }

    if method.is_some() {
        return Err(err(
            lines.last().map_or(1, |t| t[0].line),
            "unterminated .method",
        ));
    }
    if class.name.is_empty() {
        return Err(err(1, "missing .class"));
    }

    Ok(class)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: &str = ".class public LHello;\n.super Ljava/lang/Object;\n.method public static main([Ljava/lang/String;)V\n    .registers 2\n    const-string v0, \"hi\"\n    :done\n    return-void\n.end method\n";

    #[test]
    fn hello_slice() {
        let class = parse(HELLO).unwrap();
        assert_eq!(class.name, "LHello;");
        assert_eq!(class.methods[0].registers, Some(2));
        assert_eq!(class.methods[0].labels, vec![("done".into(), 1)]);
        assert_eq!(class.methods[0].insns[0].operands[1], "\"hi\"");
    }

    #[test]
    fn try_catch_and_catchall_group_by_range() {
        let class = parse(".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 1\n.try_start :try\nnop\n.try_end :end\nreturn-void\n:handler\nmove-exception v0\nreturn-void\n:all\nmove-exception v0\nreturn-void\n.catch Ljava/lang/Exception; {:try .. :end} :handler\n.catchall {:try .. :end} :all\n.end method\n").unwrap();
        let tries = &class.methods[0].tries;
        assert_eq!(tries.len(), 1);
        assert_eq!((tries[0].start, tries[0].end), (0, 1));
        assert_eq!(tries[0].handlers[0].catch.as_deref(), Some("Ljava/lang/Exception;"));
        assert_eq!(tries[0].handlers[0].target, 2);
        assert_eq!(tries[0].handlers[1].catch, None);
        assert_eq!(tries[0].handlers[1].target, 4);
    }

    #[test]
    fn nested_try_ranges_keep_written_order() {
        let class = parse(".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 1\n:outer\n:inner\nnop\n:inner_end\nnop\n:outer_end\nreturn-void\n:handler\nmove-exception v0\nreturn-void\n.catchall {:outer .. :outer_end} :handler\n.catch Ljava/lang/Error; {:inner .. :inner_end} :handler\n.end method\n").unwrap();
        let tries = &class.methods[0].tries;
        assert_eq!(tries.iter().map(|t| (t.start, t.end)).collect::<Vec<_>>(), [(0, 2), (0, 1)]);
    }

    #[test]
    fn try_errors_name_the_problem() {
        let missing = parse(".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 1\n:try_start\nnop\n:try_end\n.catch Ljava/lang/Exception; {:try_start .. :try_end} :nowhere\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!((missing.line, missing.message.as_str()), (8, "catch label ':nowhere' is not defined in this method"));
        let reversed = parse(".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 1\n:end\nnop\n:start\nreturn-void\n:handler\nmove-exception v0\nreturn-void\n.catchall {:start .. :end} :handler\n.end method\n").unwrap_err();
        assert!(reversed.message.contains("malformed try range :start .. :end resolves to 1..0"), "{}", reversed.message);
        let malformed = parse(".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 1\nnop\n.catchall :handler\n.end method\n").unwrap_err();
        assert!(malformed.message.contains("malformed .catchall"), "{}", malformed.message);
    }

    #[test]
    fn unknown_directive_fails_visibly() {
        assert!(parse(".class LHello;\n.annotation runtime Lx;\n").is_err());
    }
}
