use super::lexer::{Token, lex};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Insn {
    pub mnemonic: String,
    pub operands: Vec<String>,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Method {
    pub access: Vec<String>,
    pub signature: String,
    pub registers: Option<u16>,
    pub locals: Option<u16>,
    pub labels: Vec<(String, usize)>,
    pub insns: Vec<Insn>,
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

pub fn parse(source: &str) -> Result<Class, ParseError> {
    let lines = lex(source).map_err(|e| err(e.line, &e.message))?;
    let mut class = Class::default();
    let mut method: Option<Method> = None;

    for tokens in &lines {
        let head = tokens[0].text.as_str();
        let line = tokens[0].line;

        if let Some(current) = &mut method {
            match head {
                ".end" if tokens.get(1).is_some_and(|t| t.text == "method") => {
                    class.methods.push(method.take().unwrap());
                }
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
    fn unknown_directive_fails_visibly() {
        assert!(parse(".class LHello;\n.annotation runtime Lx;\n").is_err());
    }
}
