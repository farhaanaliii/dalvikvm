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
pub enum AnnotationValue {
    Byte(i8),
    Short(i16),
    Char(u16),
    Int(i32),
    Long(i64),
    Float(u32),
    Double(u64),
    String(String),
    Type(String),
    Field(String),
    Enum(String),
    Array(Vec<AnnotationValue>),
    Annotation(Box<Annotation>),
    Null,
    Boolean(bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Annotation {
    pub visibility: Option<String>,
    pub ty: String,
    pub elements: Vec<(String, AnnotationValue)>,
    pub line: u32,
}

enum AnnotationTarget { Class, Field, Method }

struct AnnotationBuilder {
    annotation: Annotation,
    target: Option<AnnotationTarget>,
    array: Option<(String, Vec<AnnotationValue>)>,
    pending: Option<String>,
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
    pub annotations: Vec<Annotation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Class {
    pub access: Vec<String>,
    pub name: String,
    pub superclass: Option<String>,
    pub source_file: Option<String>,
    pub interfaces: Vec<String>,
    pub fields: Vec<Vec<String>>,
    pub field_annotations: Vec<Vec<Annotation>>,
    pub methods: Vec<Method>,
    pub annotations: Vec<Annotation>,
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

fn annotation_tokens(tokens: &[Token]) -> Vec<String> {
    let mut out = Vec::new();
    for token in tokens {
        if token.text.starts_with('"') { out.push(token.text.clone()); continue; }
        let mut current = String::new();
        for ch in token.text.chars() {
            if ch == '{' || ch == '}' {
                if !current.is_empty() { out.push(std::mem::take(&mut current)); }
                out.push(ch.to_string());
            } else { current.push(ch); }
        }
        if !current.is_empty() { out.push(current); }
    }
    out
}

fn annotation_int(text: &str) -> Option<i128> {
    let (sign, digits) = match text.strip_prefix('-') { Some(rest) => (-1i128, rest), None => (1, text.strip_prefix('+').unwrap_or(text)) };
    let value = match digits.strip_prefix("0x") { Some(hex) => i128::from_str_radix(hex, 16).ok()?, None => digits.parse::<i128>().ok()? };
    Some(sign * value)
}

fn annotation_char(text: &str) -> Option<u16> {
    let inner = text.strip_prefix('\'')?.strip_suffix('\'')?;
    let mut chars = inner.chars();
    let value = match chars.next()? {
        '\\' => match chars.next()? {
            'n' => '\n', 't' => '\t', 'r' => '\r', '\\' => '\\', '\'' => '\'', '"' => '"',
            'u' => char::from_u32(u32::from_str_radix(&chars.by_ref().take(4).collect::<String>(), 16).ok()?)?,
            _ => return None,
        },
        ch => ch,
    };
    if chars.next().is_some() { return None; }
    u16::try_from(value as u32).ok()
}

fn annotation_value(parts: &[String], index: &mut usize, line: u32) -> Result<AnnotationValue, ParseError> {
    let text = parts.get(*index).ok_or_else(|| err(line, "annotation element needs a value"))?.clone();
    *index += 1;
    let unknown = || err(line, &format!("unknown annotation value '{text}'"));
    let ranged = |value: Option<i128>| value.ok_or_else(unknown);
    match text.as_str() {
        "null" => return Ok(AnnotationValue::Null),
        "true" | "false" => return Ok(AnnotationValue::Boolean(text == "true")),
        ".enum" => {
            let reference = parts.get(*index).ok_or_else(|| err(line, ".enum annotation value needs a field reference"))?.clone();
            *index += 1;
            if !reference.contains("->") { return Err(err(line, &format!("unknown annotation value '.enum {reference}'"))); }
            return Ok(AnnotationValue::Enum(reference));
        }
        "{" => {
            let mut values = Vec::new();
            loop {
                match parts.get(*index).map(String::as_str) {
                    Some("}") => { *index += 1; return Ok(AnnotationValue::Array(values)); }
                    Some(_) => values.push(annotation_value(parts, index, line)?),
                    None => return Err(err(line, "unterminated annotation array value")),
                }
            }
        }
        _ => {}
    }
    if text.starts_with('"') && text.ends_with('"') && text.len() >= 2 { return Ok(AnnotationValue::String(text)); }
    if text.starts_with('\'') { return annotation_char(&text).map(AnnotationValue::Char).ok_or_else(unknown); }
    if (text.starts_with('L') && text.ends_with(';')) || text.starts_with('[') { return Ok(AnnotationValue::Type(text)); }
    if text.contains("->") && text.rsplit(':').next().is_some_and(|ty| !ty.is_empty()) { return Ok(AnnotationValue::Field(text)); }
    if let Some(core) = text.strip_suffix('t') { return i8::try_from(ranged(annotation_int(core))?).map(AnnotationValue::Byte).map_err(|_| unknown()); }
    if let Some(core) = text.strip_suffix('s') { return i16::try_from(ranged(annotation_int(core))?).map(AnnotationValue::Short).map_err(|_| unknown()); }
    if let Some(core) = text.strip_suffix('c') { return u16::try_from(ranged(annotation_int(core))?).map(AnnotationValue::Char).map_err(|_| unknown()); }
    if let Some(core) = text.strip_suffix(['L', 'l']) { return i64::try_from(ranged(annotation_int(core))?).map(AnnotationValue::Long).map_err(|_| unknown()); }
    if let Some(core) = text.strip_suffix('f') {
        let value = match core { "Infinity" | "+Infinity" => f32::INFINITY, "-Infinity" => f32::NEG_INFINITY, "NaN" => f32::NAN, _ => core.parse::<f32>().map_err(|_| unknown())? };
        return Ok(AnnotationValue::Float(value.to_bits()));
    }
    if text.contains(['.', 'e', 'E']) || matches!(text.as_str(), "Infinity" | "+Infinity" | "-Infinity" | "NaN") {
        let value = match text.as_str() { "Infinity" | "+Infinity" => f64::INFINITY, "-Infinity" => f64::NEG_INFINITY, "NaN" => f64::NAN, _ => text.parse::<f64>().map_err(|_| unknown())? };
        return Ok(AnnotationValue::Double(value.to_bits()));
    }
    i32::try_from(ranged(annotation_int(&text))?).map(AnnotationValue::Int).map_err(|_| unknown())
}

fn annotation_start(head: &str, tokens: &[Token], line: u32, target: Option<AnnotationTarget>) -> Result<AnnotationBuilder, ParseError> {
    let parts = texts(&tokens[1..]);
    let (visibility, ty) = if head == ".annotation" {
        let [visibility, ty] = parts.as_slice() else { return Err(err(line, ".annotation needs a visibility and a type, as in .annotation runtime Lx;")); };
        if !matches!(visibility.as_str(), "build" | "runtime" | "system") { return Err(err(line, &format!("unknown annotation visibility '{visibility}', expected build, runtime, or system"))); }
        (Some(visibility.clone()), ty.clone())
    } else {
        let [ty] = parts.as_slice() else { return Err(err(line, ".subannotation needs a type, as in .subannotation Lx;")); };
        (None, ty.clone())
    };
    if !(ty.starts_with('L') && ty.ends_with(';')) { return Err(err(line, &format!("annotation type must be a class descriptor, got '{ty}'"))); }
    Ok(AnnotationBuilder { annotation: Annotation { visibility, ty, elements: Vec::new(), line }, target, array: None, pending: None })
}

fn annotation_element(builder: &mut AnnotationBuilder, tokens: &[Token], line: u32) -> Result<Option<AnnotationBuilder>, ParseError> {
    let parts = annotation_tokens(tokens);
    if let Some((name, mut values)) = builder.array.take() {
        let mut index = 0;
        while index < parts.len() {
            if parts[index] == "}" {
                index += 1;
                if index != parts.len() { return Err(err(line, "unexpected tokens after annotation array value")); }
                builder.annotation.elements.push((name, AnnotationValue::Array(values)));
                return Ok(None);
            }
            values.push(annotation_value(&parts, &mut index, line)?);
        }
        builder.array = Some((name, values));
        return Ok(None);
    }
    let joined = parts.join(" ");
    let (name, _) = joined.split_once('=').ok_or_else(|| err(line, &format!("malformed annotation element '{joined}', expected name = value")))?;
    let name = name.trim().to_string();
    if name.is_empty() || name.contains(char::is_whitespace) { return Err(err(line, &format!("malformed annotation element name '{name}'"))); }
    if builder.annotation.elements.iter().any(|(existing, _)| existing == &name) { return Err(err(line, &format!("duplicate annotation element '{name}'"))); }
    let index = parts.iter().position(|part| part == "=").map_or(0, |at| at + 1);
    if index == 0 {
        let at = parts.iter().position(|part| part.contains('=')).unwrap();
        let tail = parts[at].split_once('=').unwrap().1.to_string();
        let mut rest = Vec::new();
        if !tail.is_empty() { rest.push(tail); }
        rest.extend_from_slice(&parts[at + 1..]);
        return annotation_assign(builder, name, rest, line);
    }
    annotation_assign(builder, name, parts[index..].to_vec(), line)
}

fn annotation_assign(builder: &mut AnnotationBuilder, name: String, parts: Vec<String>, line: u32) -> Result<Option<AnnotationBuilder>, ParseError> {
    if parts.first().is_some_and(|part| part == ".subannotation") {
        let tokens: Vec<Token> = parts.iter().map(|text| Token { text: text.clone(), line, col: 0 }).collect();
        let mut child = annotation_start(".subannotation", &tokens, line, None)?;
        child.pending = Some(name);
        return Ok(Some(child));
    }
    let mut index = 0;
    if parts.first().is_some_and(|part| part == "{") && !parts.iter().any(|part| part == "}") {
        index = 1;
        let mut values = Vec::new();
        while index < parts.len() { values.push(annotation_value(&parts, &mut index, line)?); }
        builder.array = Some((name, values));
        return Ok(None);
    }
    let value = annotation_value(&parts, &mut index, line)?;
    if index != parts.len() { return Err(err(line, &format!("unexpected tokens after annotation value '{}'", parts[index]))); }
    builder.annotation.elements.push((name, value));
    Ok(None)
}

pub fn parse(source: &str) -> Result<Class, ParseError> {
    let lines = lex(source).map_err(|e| err(e.line, &e.message))?;
    let mut class = Class::default();
    let mut method: Option<Method> = None;
    let mut pending: Vec<PendingHandler> = Vec::new();
    let mut annotations: Vec<AnnotationBuilder> = Vec::new();
    let mut field_open = false;

    for tokens in &lines {
        let head = tokens[0].text.as_str();
        let line = tokens[0].line;

        if !annotations.is_empty() {
            if head == ".end" && tokens.get(1).is_some_and(|t| matches!(t.text.as_str(), "annotation" | "subannotation")) {
                let kind = tokens[1].text.as_str();
                let top = annotations.last().unwrap();
                if top.array.is_some() { return Err(err(line, &format!("unterminated annotation array value in annotation started at line {}", top.annotation.line))); }
                if (kind == "annotation") != top.annotation.visibility.is_some() { return Err(err(line, &format!(".end {kind} does not close annotation {} started at line {}", top.annotation.ty, top.annotation.line))); }
                let done = annotations.pop().unwrap();
                match annotations.last_mut() {
                    Some(parent) => parent.annotation.elements.push((done.pending.unwrap(), AnnotationValue::Annotation(Box::new(done.annotation)))),
                    None => match done.target.unwrap() {
                        AnnotationTarget::Class => class.annotations.push(done.annotation),
                        AnnotationTarget::Field => class.field_annotations.last_mut().unwrap().push(done.annotation),
                        AnnotationTarget::Method => method.as_mut().unwrap().annotations.push(done.annotation),
                    },
                }
            } else if head == ".annotation" {
                return Err(err(line, "nested annotation must use .subannotation as an element value"));
            } else if head == ".end" {
                let top = annotations.last().unwrap();
                return Err(err(line, &format!("unterminated annotation {} started at line {}", top.annotation.ty, top.annotation.line)));
            } else if let Some(child) = annotation_element(annotations.last_mut().unwrap(), tokens, line)? {
                annotations.push(child);
            }
            continue;
        }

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
                ".annotation" => annotations.push(annotation_start(head, tokens, line, Some(AnnotationTarget::Method))?),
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
            ".annotation" => annotations.push(annotation_start(head, tokens, line, Some(if field_open { AnnotationTarget::Field } else { AnnotationTarget::Class }))?),
            ".end" if tokens.get(1).is_some_and(|t| t.text == "field") => field_open = false,
            ".field" => {
                class.fields.push(texts(&tokens[1..]));
                class.field_annotations.push(Vec::new());
                field_open = true;
            }
            ".method" => {
                field_open = false;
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
                    annotations: Vec::new(),
                });
            }
            _ => return Err(err(line, "unsupported directive outside method")),
        }
    }

    if let Some(top) = annotations.last() {
        return Err(err(top.annotation.line, &format!("unterminated annotation {} started at line {}", top.annotation.ty, top.annotation.line)));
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
    fn annotation_values_cover_every_ir_kind() {
        let class = parse(".class Lx;\n.super Ljava/lang/Object;\n.annotation runtime LMeta;\n    b = 0x1t\n    s = -2s\n    c = 'a'\n    i = 0x10\n    l = 3L\n    f = 1.5f\n    d = 2.5\n    text = \"hi\"\n    ty = Ljava/lang/String;\n    field = Lx;->count:I\n    kind = .enum LKind;->FAST:LKind;\n    list = {\n        1\n        \"two\"\n    }\n    nested = .subannotation LInner;\n        flag = true\n        empty = null\n    .end subannotation\n.end annotation\n").unwrap();
        let annotation = &class.annotations[0];
        assert_eq!(annotation.visibility.as_deref(), Some("runtime"));
        assert_eq!(annotation.elements[0], ("b".into(), AnnotationValue::Byte(1)));
        assert_eq!(annotation.elements[1].1, AnnotationValue::Short(-2));
        assert_eq!(annotation.elements[2].1, AnnotationValue::Char(97));
        assert_eq!(annotation.elements[3].1, AnnotationValue::Int(16));
        assert_eq!(annotation.elements[4].1, AnnotationValue::Long(3));
        assert_eq!(annotation.elements[5].1, AnnotationValue::Float(1.5f32.to_bits()));
        assert_eq!(annotation.elements[6].1, AnnotationValue::Double(2.5f64.to_bits()));
        assert_eq!(annotation.elements[7].1, AnnotationValue::String("\"hi\"".into()));
        assert_eq!(annotation.elements[8].1, AnnotationValue::Type("Ljava/lang/String;".into()));
        assert_eq!(annotation.elements[9].1, AnnotationValue::Field("Lx;->count:I".into()));
        assert_eq!(annotation.elements[10].1, AnnotationValue::Enum("LKind;->FAST:LKind;".into()));
        assert_eq!(annotation.elements[11].1, AnnotationValue::Array(vec![AnnotationValue::Int(1), AnnotationValue::String("\"two\"".into())]));
        let AnnotationValue::Annotation(nested) = &annotation.elements[12].1 else { panic!("nested annotation missing") };
        assert_eq!(nested.elements, [("flag".into(), AnnotationValue::Boolean(true)), ("empty".into(), AnnotationValue::Null)]);
    }

    #[test]
    fn annotations_attach_to_field_and_method() {
        let class = parse(".class Lx;\n.super Ljava/lang/Object;\n.field public count:I\n.annotation build LMeta;\n.end annotation\n.end field\n.method public static f()V\n.registers 1\n.annotation system LMeta;\n.end annotation\nreturn-void\n.end method\n").unwrap();
        assert_eq!(class.field_annotations[0][0].visibility.as_deref(), Some("build"));
        assert_eq!(class.methods[0].annotations[0].visibility.as_deref(), Some("system"));
        assert!(class.annotations.is_empty());
    }

    #[test]
    fn annotation_errors_name_the_problem() {
        let unknown = parse(".class Lx;\n.annotation runtime LMeta;\n    value = mystery\n.end annotation\n").unwrap_err();
        assert_eq!((unknown.line, unknown.message.as_str()), (3, "unknown annotation value 'mystery'"));
        let unterminated = parse(".class Lx;\n.annotation runtime LMeta;\n    value = 1\n").unwrap_err();
        assert_eq!((unterminated.line, unterminated.message.as_str()), (2, "unterminated annotation LMeta; started at line 2"));
        let visibility = parse(".class Lx;\n.annotation whenever LMeta;\n.end annotation\n").unwrap_err();
        assert!(visibility.message.contains("unknown annotation visibility 'whenever'"), "{}", visibility.message);
    }

    #[test]
    fn unknown_directive_fails_visibly() {
        assert!(parse(".class LHello;\n.param p0\n").is_err());
    }
}
