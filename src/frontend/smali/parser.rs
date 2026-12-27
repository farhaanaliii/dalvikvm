use std::collections::HashSet;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PayloadKind {
    PackedSwitch { first_key: i32, targets: Vec<usize> },
    SparseSwitch { keys: Vec<i32>, targets: Vec<usize> },
    FillArray { element_width: u8, data: Vec<u8> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payload {
    pub label: String,
    pub kind: PayloadKind,
    pub line: u32,
}

enum PendingKind {
    Packed { first_key: i32, targets: Vec<(String, u32)> },
    Sparse { entries: Vec<(i32, String, u32)> },
    Array { element_width: u8, data: Vec<u8> },
}

struct PendingPayload {
    label: String,
    kind: PendingKind,
    line: u32,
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
    MethodHandle(String),
    MethodType(String),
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

enum AnnotationTarget { Class, Field, Method, Param }
enum PendingDest { Element(String), Array }

struct AnnotationBuilder {
    annotation: Annotation,
    target: Option<AnnotationTarget>,
    array: Option<(String, Vec<AnnotationValue>)>,
    pending: Option<PendingDest>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub register: String,
    pub name: Option<String>,
    pub annotations: Vec<Annotation>,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Local {
    pub name: Option<String>,
    pub ty: Option<String>,
    pub signature: Option<String>,
    pub start: usize,
    pub end: usize,
    pub register: String,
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
    pub tries: Vec<Try>,
    pub payloads: Vec<Payload>,
    pub params: Vec<Param>,
    pub debug_lines: Vec<(usize, u32)>,
    pub debug_locals: Vec<Local>,
    pub debug_prologue: Option<usize>,
    pub debug_epilogue: Option<usize>,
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
    pub field_initial_values: Vec<Option<AnnotationValue>>,
    pub methods: Vec<Method>,
    pub annotations: Vec<Annotation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub line: u32,
    pub message: String,
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn err(line: u32, message: &str) -> ParseError {
    ParseError {
        line,
        message: message.into(),
    }
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn texts(tokens: &[Token]) -> Vec<String> {
    tokens.iter().map(|token| token.text.clone()).collect()
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn stray_end_error(tokens: &[Token], line: u32) -> ParseError {
    let Some(kind) = tokens.get(1).map(|token| token.text.as_str()) else { return err(line, "malformed .end, expected .end <kind>"); };
    if tokens.len() != 2 { return err(line, &format!("malformed .end {kind}, expected .end {kind} with no arguments, got '{}'", texts(&tokens[2..]).join(" "))); }
    err(line, &format!(".end {kind} without a preceding .{kind}"))
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn label_name(text: &str, line: u32, what: &str) -> Result<String, ParseError> {
    text.strip_prefix(':').filter(|name| !name.is_empty()).map(str::to_string).ok_or_else(|| err(line, &format!("{what} needs a :label, got '{text}'")))
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn add_label(method: &mut Method, name: String, line: u32) -> Result<(), ParseError> {
    if method.labels.iter().any(|(label, _)| label == &name) { return Err(err(line, &format!("duplicate label ':{name}' in this method"))); }
    method.labels.push((name, method.insns.len()));
    Ok(())
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn parse_catch(head: &str, tokens: &[Token], line: u32) -> Result<PendingHandler, ParseError> {
    let parts = texts(&tokens[1..]);
    let (catch, rest) = if head == ".catch" {
        let (ty, rest) = parts.split_first().ok_or_else(|| err(line, ".catch needs a type, {:start .. :end} and :handler"))?;
        check_descriptor(".catch", ty, line, true)?;
        (Some(ty.clone()), rest)
    } else { (None, parts.as_slice()) };
    let joined = rest.join(" ");
    let malformed = || err(line, &format!("malformed {head}, expected {head} {} {{:start .. :end}} :handler, got '{joined}'", if head == ".catch" { "Ltype;" } else { "" }.trim()));
    let (range, target) = joined.rsplit_once('}').ok_or_else(malformed)?;
    let range = range.trim().strip_prefix('{').ok_or_else(malformed)?.trim();
    let (start, end) = range.split_once("..").ok_or_else(malformed)?;
    Ok(PendingHandler { catch, start: label_name(start.trim(), line, head)?, end: label_name(end.trim(), line, head)?, target: label_name(target.trim(), line, head)?, line })
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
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

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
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

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
pub(super) fn parse_float(core: &str) -> Option<f32> {
    match core { "Infinity" | "+Infinity" => Some(f32::INFINITY), "-Infinity" => Some(f32::NEG_INFINITY), "NaN" => Some(f32::NAN), _ => core.parse().ok() }
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
pub(super) fn parse_double(core: &str) -> Option<f64> {
    match core { "Infinity" | "+Infinity" => Some(f64::INFINITY), "-Infinity" => Some(f64::NEG_INFINITY), "NaN" => Some(f64::NAN), _ => core.parse().ok() }
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
pub(super) fn annotation_int(text: &str) -> Option<i128> {
    let (sign, digits) = match text.strip_prefix('-') { Some(rest) => (-1i128, rest), None => (1, text.strip_prefix('+').unwrap_or(text)) };
    let value = match digits.strip_prefix("0x") { Some(hex) => i128::from_str_radix(hex, 16).ok()?, None => digits.parse::<i128>().ok()? };
    Some(sign * value)
}

/// One escape path for string and char literals, shared with lowering.
/// Returns one UTF-16 code unit; string decoding joins surrogate pairs.
#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn escape_unit(chars: &mut std::str::Chars<'_>, whole: &str) -> Result<u32, String> {
    let bad = || format!("bad escape in literal {whole}");
    Ok(match chars.next().ok_or_else(bad)? {
        'b' => 0x08,
        'f' => 0x0c,
        'n' => '\n' as u32,
        't' => '\t' as u32,
        'r' => '\r' as u32,
        '"' => '"' as u32,
        '\\' => '\\' as u32,
        '\'' => '\'' as u32,
        'u' => {
            let hex: String = chars.by_ref().take(4).collect();
            if hex.len() != 4 || !hex.chars().all(|c| c.is_ascii_hexdigit()) { return Err(bad()); }
            u32::from_str_radix(&hex, 16).map_err(|_| bad())?
        }
        first @ '0'..='7' => {
            let mut value = first as u32 - '0' as u32;
            let extra = if first <= '3' { 2 } else { 1 };
            for _ in 0..extra {
                match chars.clone().next() {
                    Some(digit @ '0'..='7') => { chars.next(); value = value * 8 + (digit as u32 - '0' as u32); }
                    _ => break,
                }
            }
            value
        }
        _ => return Err(bad()),
    })
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
pub(super) fn unescape(text: &str) -> Result<String, String> {
    let inner = text.strip_prefix('"').and_then(|t| t.strip_suffix('"')).ok_or_else(|| format!("bad string literal {text}"))?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' { out.push(ch); continue; }
        let unit = escape_unit(&mut chars, text)?;
        if (0xd800..0xdc00).contains(&unit) {
            if chars.next() != Some('\\') || chars.next() != Some('u') { return Err(format!("lone high surrogate in string {text}")); }
            let hex: String = chars.by_ref().take(4).collect();
            let low = u32::from_str_radix(&hex, 16).map_err(|_| format!("bad unicode escape in {text}"))?;
            if !(0xdc00..0xe000).contains(&low) { return Err(format!("lone high surrogate in string {text}")); }
            out.push(char::from_u32(0x10000 + ((unit - 0xd800) << 10) + (low - 0xdc00)).unwrap());
        } else if (0xdc00..0xe000).contains(&unit) {
            return Err(format!("lone low surrogate in string {text}"));
        } else {
            out.push(char::from_u32(unit).unwrap());
        }
    }
    Ok(out)
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
pub(super) fn char_literal(text: &str) -> Result<u16, String> {
    let bad = || format!("bad char literal '{text}'");
    let inner = text.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')).filter(|t| !t.is_empty()).ok_or_else(bad)?;
    let mut chars = inner.chars();
    let value = match chars.next().unwrap() {
        '\\' => escape_unit(&mut chars, text)?,
        ch => ch as u32,
    };
    if chars.next().is_some() || (0xd800..0xe000).contains(&value) { return Err(bad()); }
    u16::try_from(value).map_err(|_| bad())
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn check_string_token(text: &str, line: u32) -> Result<(), ParseError> {
    if !(text.starts_with('"') && text.ends_with('"') && text.len() >= 2) { return Err(err(line, &format!("malformed string {text}, expected a quoted string"))); }
    unescape(text).map(|_| ()).map_err(|e| err(line, &format!("malformed string escape in {text}: {e}")))
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
pub(super) fn annotation_value(parts: &[String], index: &mut usize, line: u32) -> Result<AnnotationValue, ParseError> {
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
            check_reference(".enum annotation value", &reference, line, true)?;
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
        ".subannotation" => return Err(err(line, "malformed .subannotation in inline annotation array, expected it as a multiline array element")),
        _ => {}
    }
    if text.starts_with('"') { check_string_token(&text, line)?; return Ok(AnnotationValue::String(text)); }
    if text.starts_with('\'') { return char_literal(&text).map(AnnotationValue::Char).map_err(|message| err(line, &message)); }
    if text.contains('@') {
        if !text.contains("->") { return Err(err(line, &format!("unknown annotation value '{text}'"))); }
        return Ok(AnnotationValue::MethodHandle(text));
    }
    if text.starts_with('(') {
        if !text.contains(')') { return Err(err(line, &format!("unknown annotation value '{text}'"))); }
        return Ok(AnnotationValue::MethodType(text));
    }
    if text.contains("->") { check_reference("annotation field value", &text, line, false)?; return Ok(AnnotationValue::Field(text)); }
    if text.starts_with('L') || text.starts_with('[') { check_descriptor("annotation type value", &text, line, false)?; return Ok(AnnotationValue::Type(text)); }
    if let Some(core) = text.strip_suffix('t') { return i8::try_from(ranged(annotation_int(core))?).map(AnnotationValue::Byte).map_err(|_| unknown()); }
    if let Some(core) = text.strip_suffix('s') { return i16::try_from(ranged(annotation_int(core))?).map(AnnotationValue::Short).map_err(|_| unknown()); }
    if let Some(core) = text.strip_suffix('c') { return u16::try_from(ranged(annotation_int(core))?).map(AnnotationValue::Char).map_err(|_| unknown()); }
    if let Some(core) = text.strip_suffix(['L', 'l']) { return i64::try_from(ranged(annotation_int(core))?).map(AnnotationValue::Long).map_err(|_| unknown()); }
    if let Some(core) = text.strip_suffix('f') {
        let value = parse_float(core).ok_or_else(unknown)?;
        if value.is_infinite() && !core.contains("Infinity") { return Err(err(line, &format!("annotation float value '{text}' is out of range"))); }
        return Ok(AnnotationValue::Float(value.to_bits()));
    }
    if text.contains(['.', 'e', 'E']) || matches!(text.as_str(), "Infinity" | "+Infinity" | "-Infinity" | "NaN") {
        let value = parse_double(&text).ok_or_else(unknown)?;
        if value.is_infinite() && !text.contains("Infinity") { return Err(err(line, &format!("annotation double value '{text}' is out of range"))); }
        return Ok(AnnotationValue::Double(value.to_bits()));
    }
    i32::try_from(ranged(annotation_int(&text))?).map(AnnotationValue::Int).map_err(|_| unknown())
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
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
    check_descriptor(head, &ty, line, true)?;
    Ok(AnnotationBuilder { annotation: Annotation { visibility, ty, elements: Vec::new(), line }, target, array: None, pending: None })
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn subannotation_child(parts: &[String], line: u32, pending: PendingDest) -> Result<AnnotationBuilder, ParseError> {
    if parts.iter().any(|part| part == "}") { return Err(err(line, "malformed .subannotation in annotation array, expected .end subannotation before }")); }
    let tokens: Vec<Token> = parts.iter().map(|text| Token { text: text.clone(), line, col: 0 }).collect();
    let mut child = annotation_start(".subannotation", &tokens, line, None)?;
    child.pending = Some(pending);
    Ok(child)
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn annotation_element(builder: &mut AnnotationBuilder, tokens: &[Token], line: u32) -> Result<Option<AnnotationBuilder>, ParseError> {
    let parts = annotation_tokens(tokens);
    if builder.array.is_some() && parts.first().is_some_and(|part| part == ".subannotation") {
        let tokens: Vec<Token> = parts.iter().map(|text| Token { text: text.clone(), line, col: 0 }).collect();
        let mut child = annotation_start(".subannotation", &tokens, line, None)?;
        child.pending = Some(PendingDest::Array);
        return Ok(Some(child));
    }
    if let Some((name, mut values)) = builder.array.take() {
        let mut index = 0;
        while index < parts.len() {
            if parts[index] == "}" {
                index += 1;
                if index != parts.len() { return Err(err(line, "unexpected tokens after annotation array value")); }
                builder.annotation.elements.push((name, AnnotationValue::Array(values)));
                return Ok(None);
            }
            if parts[index] == ".subannotation" {
                let child = subannotation_child(&parts[index..], line, PendingDest::Array)?;
                builder.array = Some((name, values));
                return Ok(Some(child));
            }
            values.push(annotation_value(&parts, &mut index, line)?);
        }
        builder.array = Some((name, values));
        return Ok(None);
    }
    if parts == ["}"] {
        if builder.annotation.visibility.is_none() { return Err(err(line, &format!("unterminated annotation {} started at line {}, expected .end subannotation before }}", builder.annotation.ty, builder.annotation.line))); }
        return Err(err(line, "stray annotation array closer '}' without an open array value"));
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

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn annotation_assign(builder: &mut AnnotationBuilder, name: String, parts: Vec<String>, line: u32) -> Result<Option<AnnotationBuilder>, ParseError> {
    if parts.first().is_some_and(|part| part == ".subannotation") { return Ok(Some(subannotation_child(&parts, line, PendingDest::Element(name))?)); }
    let mut index = 0;
    if parts.first().is_some_and(|part| part == "{") && (!parts.iter().any(|part| part == "}") || parts.iter().any(|part| part == ".subannotation")) {
        index = 1;
        let mut values = Vec::new();
        while index < parts.len() {
            if parts[index] == ".subannotation" {
                let child = subannotation_child(&parts[index..], line, PendingDest::Array)?;
                builder.array = Some((name, values));
                return Ok(Some(child));
            }
            values.push(annotation_value(&parts, &mut index, line)?);
        }
        builder.array = Some((name, values));
        return Ok(None);
    }
    let value = annotation_value(&parts, &mut index, line)?;
    if index != parts.len() { return Err(err(line, &format!("unexpected tokens after annotation value '{}'", parts[index]))); }
    builder.annotation.elements.push((name, value));
    Ok(None)
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn payload_start(head: &str, tokens: &[Token], line: u32, method: &Method) -> Result<PendingPayload, ParseError> {
    let label = method.labels.last().filter(|(_, index)| *index == method.insns.len()).map(|(name, _)| name.clone()).ok_or_else(|| err(line, &format!("payload {head} needs a preceding :label at the payload")))?;
    let parts = texts(&tokens[1..]);
    let kind = match head {
        ".packed-switch" => {
            let [first] = parts.as_slice() else { return Err(err(line, &format!("malformed .packed-switch header, expected .packed-switch <first-key>, got '{}'", parts.join(" ")))); };
            let first_key = annotation_int(first).and_then(|value| i32::try_from(value).ok()).ok_or_else(|| err(line, &format!("malformed .packed-switch first key '{first}'")))?;
            PendingKind::Packed { first_key, targets: Vec::new() }
        }
        ".sparse-switch" => {
            if !parts.is_empty() { return Err(err(line, &format!("malformed .sparse-switch header, expected no arguments, got '{}'", parts.join(" ")))); }
            PendingKind::Sparse { entries: Vec::new() }
        }
        _ => {
            let [width] = parts.as_slice() else { return Err(err(line, &format!("malformed .array-data header, expected .array-data <element-width>, got '{}'", parts.join(" ")))); };
            let element_width = match width.as_str() { "1" => 1, "2" => 2, "4" => 4, "8" => 8, _ => return Err(err(line, &format!("malformed .array-data element width '{width}', expected 1, 2, 4, or 8"))) };
            PendingKind::Array { element_width, data: Vec::new() }
        }
    };
    Ok(PendingPayload { label, kind, line })
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn payload_entry(payload: &mut PendingPayload, tokens: &[Token], line: u32) -> Result<(), ParseError> {
    let parts = texts(tokens);
    match &mut payload.kind {
        PendingKind::Packed { targets, .. } => {
            let [target] = parts.as_slice() else { return Err(err(line, &format!("malformed .packed-switch entry, expected one :label, got '{}'", parts.join(" ")))); };
            targets.push((label_name(target, line, ".packed-switch entry")?, line));
        }
        PendingKind::Sparse { entries } => {
            let [key, arrow, target] = parts.as_slice() else { return Err(err(line, &format!("malformed .sparse-switch entry, expected <key> -> :label, got '{}'", parts.join(" ")))); };
            if arrow != "->" { return Err(err(line, &format!("malformed .sparse-switch entry, expected <key> -> :label, got '{}'", parts.join(" ")))); }
            let key = annotation_int(key).and_then(|value| i32::try_from(value).ok()).ok_or_else(|| err(line, &format!("malformed .sparse-switch key '{key}'")))?;
            if let Some((last, _, _)) = entries.last() {
                if key == *last { return Err(err(line, &format!("duplicate .sparse-switch key {key}"))); }
                if key < *last { return Err(err(line, &format!(".sparse-switch keys must increase, got {key} after {last}"))); }
            }
            entries.push((key, label_name(target, line, ".sparse-switch entry")?, line));
        }
        PendingKind::Array { element_width, data } => {
            let width = *element_width;
            for part in &parts {
                let (core, suffix_width) = match part.chars().last() {
                    Some('t') => (&part[..part.len() - 1], Some(1)),
                    Some('s') => (&part[..part.len() - 1], Some(2)),
                    Some('L' | 'l') => (&part[..part.len() - 1], Some(8)),
                    _ => (part.as_str(), None),
                };
                if suffix_width.is_some_and(|suffix| suffix != width) { return Err(err(line, &format!(".array-data element '{part}' width does not match element width {width}"))); }
                let value = annotation_int(core).ok_or_else(|| err(line, &format!("malformed .array-data element '{part}'")))?;
                let bits = u32::from(width) * 8;
                if value < -(1i128 << (bits - 1)) || value >= (1i128 << bits) { return Err(err(line, &format!(".array-data element '{part}' does not fit element width {width}"))); }
                data.extend_from_slice(&(value as u64).to_le_bytes()[..usize::from(width)]);
            }
        }
    }
    Ok(())
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn payload_finish(payload: PendingPayload, method: &mut Method) -> Result<(), ParseError> {
    let at = |name: &str, line: u32| method.labels.iter().rev().find(|(label, _)| label == name).map(|(_, index)| *index).filter(|index| *index < method.insns.len()).ok_or_else(|| err(line, &format!("switch target label ':{name}' is not defined in this method")));
    let kind = match payload.kind {
        PendingKind::Packed { first_key, targets } => {
            if targets.is_empty() { return Err(err(payload.line, ".packed-switch needs at least one target")); }
            if i64::from(first_key) + targets.len() as i64 - 1 > i64::from(i32::MAX) { return Err(err(payload.line, ".packed-switch keys overflow i32")); }
            PayloadKind::PackedSwitch { first_key, targets: targets.iter().map(|(name, line)| at(name, *line)).collect::<Result<_, _>>()? }
        }
        PendingKind::Sparse { entries } => {
            if entries.is_empty() { return Err(err(payload.line, ".sparse-switch needs at least one entry")); }
            PayloadKind::SparseSwitch { keys: entries.iter().map(|(key, _, _)| *key).collect(), targets: entries.iter().map(|(_, name, line)| at(name, *line)).collect::<Result<_, _>>()? }
        }
        PendingKind::Array { element_width, data } => {
            if data.is_empty() { return Err(err(payload.line, ".array-data needs at least one element")); }
            PayloadKind::FillArray { element_width, data }
        }
    };
    method.payloads.push(Payload { label: payload.label, kind, line: payload.line });
    Ok(())
}


#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
pub(super) fn descriptor_end(text: &str, allow_void: bool) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut at = 0;
    while bytes.get(at) == Some(&b'[') { at += 1; }
    if at > 255 { return None; }
    match bytes.get(at) {
        Some(b'Z' | b'B' | b'C' | b'S' | b'I' | b'J' | b'F' | b'D') => Some(at + 1),
        Some(b'V') if allow_void && at == 0 => Some(1),
        Some(b'L') => {
            let end = text[at..].find(';')? + at;
            let name = &text[at + 1..end];
            let valid = !name.is_empty() && name.split('/').all(|part| !part.is_empty() && !part.chars().any(|ch| matches!(ch, '.' | ';' | '[' | '(' | ')' | ':') || ch.is_control()));
            valid.then_some(end + 1)
        }
        _ => None,
    }
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn check_descriptor(head: &str, text: &str, line: u32, class_only: bool) -> Result<(), ParseError> {
    let valid = descriptor_end(text, false) == Some(text.len()) && (!class_only || text.starts_with('L'));
    if valid { Ok(()) } else { Err(err(line, &format!("malformed {head} descriptor '{text}', expected {}", if class_only { "a class descriptor like Lpackage/Name;" } else { "a type descriptor" }))) }
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn check_method_signature(head: &str, signature: &str, line: u32) -> Result<(), ParseError> {
    let malformed = || err(line, &format!("malformed {head} descriptor '{signature}', expected name(<parameter types>)<return type>"));
    let open = signature.find('(').ok_or_else(malformed)?;
    let name = &signature[..open];
    if name.is_empty() || name.chars().any(|ch| matches!(ch, '.' | ';' | '[' | '(' | ')' | ':') || ch.is_control()) { return Err(malformed()); }
    let mut at = open + 1;
    while !signature[at..].starts_with(')') {
        let end = descriptor_end(&signature[at..], false).ok_or_else(malformed)?;
        at += end;
        if at >= signature.len() { return Err(malformed()); }
    }
    if descriptor_end(&signature[at + 1..], true) != Some(signature.len() - at - 1) { return Err(malformed()); }
    Ok(())
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn check_reference(head: &str, text: &str, line: u32, enum_only: bool) -> Result<(), ParseError> {
    let malformed = || err(line, &format!("malformed {head} reference '{text}', expected Lowner;->name:type or Lowner;->name(<parameter types>)<return type>"));
    let (owner, member) = text.split_once("->").ok_or_else(malformed)?;
    if descriptor_end(owner, false) != Some(owner.len()) || !owner.starts_with('L') { return Err(malformed()); }
    if member.contains('(') {
        if enum_only { return Err(malformed()); }
        return check_method_signature(head, member, line);
    }
    let (name, ty) = member.split_once(':').ok_or_else(malformed)?;
    if name.is_empty() || name.chars().any(|ch| matches!(ch, '.' | ';' | '[' | '(' | ')' | ':') || ch.is_control()) { return Err(malformed()); }
    if descriptor_end(ty, false) != Some(ty.len()) || (enum_only && !ty.starts_with('L')) { return Err(malformed()); }
    Ok(())
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn check_operand_descriptors(mnemonic: &str, operands: &[String], line: u32) -> Result<(), ParseError> {
    for operand in operands {
        if operand.starts_with('"') { check_string_token(operand, line)?; continue; }
        if operand.contains("->") { check_reference(mnemonic, operand.split_once('@').map_or(operand, |(_, reference)| reference), line, false)?; }
        else if operand.starts_with('L') || operand.starts_with('[') { check_descriptor(mnemonic, operand, line, false)?; }
    }
    Ok(())
}

/// One access-flag table: name, flag bits, contexts
/// (1 class, 2 field, 4 method), hidden-api restriction.
/// Hidden values live above access bits, shifted 19.
pub(super) const ACCESS_FLAGS: &[(&str, u32, u8, bool)] = &[
    ("public", 0x1, 7, false), ("private", 0x2, 7, false), ("protected", 0x4, 7, false), ("static", 0x8, 7, false),
    ("final", 0x10, 7, false), ("synchronized", 0x20, 4, false), ("volatile", 0x40, 2, false), ("bridge", 0x40, 4, false),
    ("transient", 0x80, 2, false), ("varargs", 0x80, 4, false), ("native", 0x100, 4, false), ("interface", 0x200, 1, false),
    ("abstract", 0x400, 5, false), ("strictfp", 0x800, 4, false), ("synthetic", 0x1000, 7, false), ("annotation", 0x2000, 1, false),
    ("enum", 0x4000, 3, false), ("constructor", 0x10000, 4, false), ("declared-synchronized", 0x20000, 4, false),
    ("whitelist", 0, 6, true), ("greylist", 1 << 19, 6, true), ("blacklist", 2 << 19, 6, true),
    ("greylist-max-o", 3 << 19, 6, true), ("greylist-max-p", 4 << 19, 6, true), ("greylist-max-q", 5 << 19, 6, true),
    ("greylist-max-r", 6 << 19, 6, true), ("core-platform-api", 8 << 19, 6, false), ("test-api", 16 << 19, 6, false),
];

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn check_access(head: &str, access: &[String], line: u32) -> Result<(), ParseError> {
    let context = match head { ".class" => 1, ".field" => 2, _ => 4 };
    for (at, word) in access.iter().enumerate() {
        let Some((_, _, contexts, _)) = ACCESS_FLAGS.iter().find(|(name, _, _, _)| name == word) else {
            return Err(err(line, &format!("unknown access flag '{word}' on {head}")));
        };
        if contexts & context == 0 { return Err(err(line, &format!("access flag '{word}' is not valid on {head}"))); }
        if access[..at].contains(word) { return Err(err(line, &format!("duplicate access flag '{word}' on {head}"))); }
    }
    let has = |word: &str| access.iter().any(|item| item == word);
    let visibility: Vec<&str> = ["public", "private", "protected"].into_iter().filter(|word| has(word)).collect();
    if visibility.len() > 1 { return Err(err(line, &format!("conflicting access flags '{}' and '{}' on {head}", visibility[0], visibility[1]))); }
    let conflicts: &[(&str, &str)] = match head {
        ".class" => &[("final", "abstract"), ("final", "interface")],
        ".field" => &[("final", "volatile")],
        _ => &[("abstract", "private"), ("abstract", "static"), ("abstract", "final"), ("abstract", "native"), ("abstract", "synchronized"), ("abstract", "strictfp"), ("abstract", "declared-synchronized"), ("native", "strictfp")],
    };
    for (left, right) in conflicts {
        if has(left) && has(right) { return Err(err(line, &format!("conflicting access flags '{left}' and '{right}' on {head}"))); }
    }
    if head == ".class" && has("annotation") && !has("interface") { return Err(err(line, "access flag 'annotation' on .class requires 'interface'")); }
    if head == ".field" && has("enum") && !(has("static") && has("final")) { return Err(err(line, "access flag 'enum' on .field requires 'static' and 'final'")); }
    Ok(())
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn field_signature(parts: &[String]) -> Option<&str> {
    let end = parts.iter().position(|part| part == "=").unwrap_or(parts.len());
    parts[..end].last().map(String::as_str).filter(|signature| signature.contains(':'))
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn parse_field_initial(tokens: &[Token], line: u32) -> Result<Option<AnnotationValue>, ParseError> {
    let parts = annotation_tokens(&tokens[1..]);
    let Some(at) = parts.iter().position(|part| part == "=") else { return Ok(None) };
    if at == 0 || !parts[at - 1].contains(':') { return Err(err(line, &format!("malformed .field initial value, expected .field <access> <name>:<type> = <value>, got '{}'", parts.join(" ")))); }
    if !parts[..at].iter().any(|part| part == "static") { return Err(err(line, "malformed .field initial value, only a static field can have an initial value")); }
    let mut index = at + 1;
    if index >= parts.len() { return Err(err(line, "malformed .field initial value, expected a value after '='")); }
    let value = annotation_value(&parts, &mut index, line).map_err(|_| err(line, &format!("unknown .field initial value '{}'", parts[at + 1])))?;
    if index != parts.len() { return Err(err(line, &format!("unexpected tokens after .field initial value '{}'", parts[index]))); }
    Ok(Some(value))
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn parse_param(tokens: &[Token], line: u32, method: &Method) -> Result<Param, ParseError> {
    if !method.insns.is_empty() { return Err(err(line, ".param must come before the first instruction")); }
    let parts = texts(&tokens[1..]);
    let (register, name) = match parts.as_slice() {
        [register] => (register, None),
        [register, name] if name.starts_with('"') && name.ends_with('"') && name.len() >= 2 => (register, Some(name.clone())),
        _ => return Err(err(line, &format!("malformed .param, expected .param p<N> or .param p<N>, \"name\", got '{}'", parts.join(" ")))),
    };
    let number = register.strip_prefix('p').and_then(|rest| rest.parse::<u16>().ok());
    if number.is_none() { return Err(err(line, &format!("malformed .param register '{register}', expected p<N>"))); }
    if let Some(name) = &name { check_string_token(name, line)?; }
    if method.params.iter().any(|param| param.register == *register) { return Err(err(line, &format!("duplicate .param register '{register}'"))); }
    Ok(Param { register: register.clone(), name, annotations: Vec::new(), line })
}


#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn debug_register(text: &str, line: u32, head: &str) -> Result<String, ParseError> {
    let valid = text.len() > 1 && matches!(text.as_bytes()[0], b'v' | b'p') && text[1..].parse::<u16>().is_ok();
    if valid { Ok(text.to_string()) } else { Err(err(line, &format!("malformed {head} register '{text}', expected v<N> or p<N>"))) }
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
fn parse_local(tokens: &[Token], line: u32, method: &Method) -> Result<Local, ParseError> {
    let parts = texts(&tokens[1..]);
    let (register, name, ty, signature) = match parts.as_slice() {
        [register] => (register, None, None, None),
        [register, named] => {
            let (name, ty) = named.rsplit_once(':').ok_or_else(|| err(line, &format!("malformed .local, expected .local v<N>, \"name\":<type>, got '{}'", parts.join(" "))))?;
            (register, Some(name.to_string()), Some(ty.to_string()), None)
        }
        [register, name, ty] if ty.starts_with(':') => (register, Some(name.clone()), Some(ty[1..].to_string()), None),
        [register, named, signature] => {
            let (name, ty) = named.rsplit_once(':').ok_or_else(|| err(line, &format!("malformed .local, expected .local v<N>, \"name\":<type>, \"signature\", got '{}'", parts.join(" "))))?;
            (register, Some(name.to_string()), Some(ty.to_string()), Some(signature.clone()))
        }
        [register, name, ty, signature] if ty.starts_with(':') => (register, Some(name.clone()), Some(ty[1..].to_string()), Some(signature.clone())),
        _ => return Err(err(line, &format!("malformed .local, expected .local v<N>, \"name\":<type>, got '{}'", parts.join(" ")))),
    };
    if name.as_ref().is_some_and(|name| !(name.starts_with('"') && name.ends_with('"') && name.len() >= 2)) { return Err(err(line, &format!("malformed .local name '{}', expected a quoted string", name.unwrap()))); }
    if let Some(name) = &name { check_string_token(name, line)?; }
    if let Some(ty) = &ty { check_descriptor(".local", ty, line, false)?; }
    if signature.as_ref().is_some_and(|signature| !(signature.starts_with('"') && signature.ends_with('"') && signature.len() >= 2)) { return Err(err(line, &format!("malformed .local signature '{}', expected a quoted string", signature.unwrap()))); }
    if let Some(signature) = &signature { check_string_token(signature, line)?; }
    Ok(Local { name, ty, signature, start: method.insns.len(), end: method.insns.len(), register: debug_register(register, line, ".local")?, line })
}

// Measured materialized cost of one tiny class is about
// 0.87 KiB of RSS; charge that estimate per .class against the
// same amplification shape the dex frontend uses, 32x loaded
// bytes plus 16 MiB, so a tiny-class file cannot expand without
// a named bound. This is a policy estimate, not a count cap.
pub const CLASS_MATERIALIZED_BYTES: u64 = 896;

pub fn amplification_budget(loaded_bytes: u64) -> u64 { loaded_bytes.saturating_mul(32).saturating_add(16 * 1024 * 1024) }

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
pub fn parse_all(source: &str) -> Result<Vec<Class>, ParseError> {
    let mut charged = 0;
    parse_all_charged(source, &mut charged, amplification_budget(source.len() as u64))
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
pub fn parse_all_charged(source: &str, charged: &mut u64, budget: u64) -> Result<Vec<Class>, ParseError> {
    let lines = lex(source).map_err(|e| err(e.line, &e.message))?;
    let mut classes: Vec<Class> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut class = Class::default();
    let mut method: Option<Method> = None;
    let mut pending: Vec<PendingHandler> = Vec::new();
    let mut annotations: Vec<AnnotationBuilder> = Vec::new();
    let mut payload: Option<PendingPayload> = None;
    let mut param_open: Option<(u32, bool)> = None;
    let mut active_locals: Vec<usize> = Vec::new();
    let mut field_open = false;
    let mut member_seen = false;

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
                let trailing: Vec<Token> = tokens[2..].to_vec();
                let mut child = None;
                match annotations.last_mut() {
                    Some(parent) => match done.pending.unwrap() {
                        PendingDest::Element(name) => {
                            if !trailing.is_empty() { return Err(err(line, &format!("unexpected tokens after .end subannotation '{}'", trailing[0].text))); }
                            parent.annotation.elements.push((name, AnnotationValue::Annotation(Box::new(done.annotation))));
                        }
                        PendingDest::Array => {
                            parent.array.as_mut().unwrap().1.push(AnnotationValue::Annotation(Box::new(done.annotation)));
                            if !trailing.is_empty() { child = annotation_element(parent, &trailing, line)?; }
                        }
                    },
                    None => {
                        if !trailing.is_empty() { return Err(err(line, &format!("unexpected tokens after .end {kind} '{}'", trailing[0].text))); }
                        match done.target.unwrap() {
                            AnnotationTarget::Class => class.annotations.push(done.annotation),
                            AnnotationTarget::Field => class.field_annotations.last_mut().unwrap().push(done.annotation),
                            AnnotationTarget::Method => method.as_mut().unwrap().annotations.push(done.annotation),
                            AnnotationTarget::Param => method.as_mut().unwrap().params.last_mut().unwrap().annotations.push(done.annotation),
                        }
                    }
                }
                if let Some(child) = child { annotations.push(child); }
            } else if head == ".class" {
                let top = annotations.last().unwrap();
                return Err(err(line, &format!(".class inside annotation, unterminated annotation {} started at line {}", top.annotation.ty, top.annotation.line)));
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

        if payload.is_some() {
            let expected = match payload.as_ref().unwrap().kind { PendingKind::Packed { .. } => "packed-switch", PendingKind::Sparse { .. } => "sparse-switch", PendingKind::Array { .. } => "array-data" };
            if head == ".end" && tokens.get(1).is_some_and(|t| t.text == expected) {
                let done = payload.take().unwrap();
                payload_finish(done, method.as_mut().unwrap())?;
            } else if head == ".end" || head == ".class" {
                let open = payload.as_ref().unwrap();
                return Err(err(line, &format!("unterminated payload .{expected} :{} started at line {}", open.label, open.line)));
            } else {
                payload_entry(payload.as_mut().unwrap(), tokens, line)?;
            }
            continue;
        }

        if let Some(current) = &mut method {
            if let Some((param_line, had_annotation)) = param_open {
                let closes = head == ".end" && tokens.get(1).is_some_and(|t| t.text == "param");
                if closes {
                    param_open = None;
                    continue;
                }
                if head == ".annotation" {
                    param_open = Some((param_line, true));
                } else if had_annotation {
                    return Err(err(line, &format!("unterminated .param started at line {param_line}, expected .end param")));
                } else {
                    param_open = None;
                }
            } else if head == ".end" && tokens.get(1).is_some_and(|t| t.text == "param") {
                return Err(err(line, ".end param without a preceding .param"));
            }
            match head {
                ".end" if tokens.get(1).is_some_and(|t| t.text == "method") => {
                    for index in active_locals.drain(..) {
                        current.debug_locals[index].end = current.insns.len();
                        if current.debug_locals[index].start >= current.debug_locals[index].end { return Err(err(current.debug_locals[index].line, &format!(".local {} has an empty range", current.debug_locals[index].register))); }
                    }
                    resolve_tries(current, std::mem::take(&mut pending))?;
                    param_open = None;
                    class.methods.push(method.take().unwrap());
                }
                ".class" => return Err(err(line, ".class inside .method, unterminated .method")),
                ".try_start" | ".try_end" => {
                    if tokens.len() != 2 { return Err(err(line, &format!("malformed {head}, expected {head} :label, got '{}'", texts(&tokens[1..]).join(" ")))); }
                    let name = label_name(tokens[1].text.as_str(), line, head)?;
                    add_label(current, name, line)?;
                }
                ".catch" | ".catchall" => pending.push(parse_catch(head, tokens, line)?),
                ".packed-switch" | ".sparse-switch" | ".array-data" => payload = Some(payload_start(head, tokens, line, current)?),
                ".line" => {
                    let value = tokens.get(1).filter(|_| tokens.len() == 2).and_then(|t| t.text.parse::<u32>().ok()).filter(|value| *value > 0).ok_or_else(|| err(line, &format!("malformed .line, expected .line <positive number>, got '{}'", texts(&tokens[1..]).join(" "))))?;
                    if current.debug_lines.last().is_some_and(|(index, _)| *index == current.insns.len()) { return Err(err(line, &format!("duplicate .line for instruction {}", current.insns.len()))); }
                    current.debug_lines.push((current.insns.len(), value));
                }
                ".local" => {
                    let local = parse_local(tokens, line, current)?;
                    if active_locals.iter().any(|index| current.debug_locals[*index].register == local.register) { return Err(err(line, &format!("duplicate active .local register '{}'", local.register))); }
                    active_locals.push(current.debug_locals.len());
                    current.debug_locals.push(local);
                }
                ".restart" if tokens.get(1).is_some_and(|t| t.text == "local") => {
                    let register = debug_register(tokens.get(2).map_or("", |t| t.text.as_str()), line, ".restart local")?;
                    if tokens.len() != 3 { return Err(err(line, "malformed .restart local, expected .restart local v<N>")); }
                    if active_locals.iter().any(|index| current.debug_locals[*index].register == register) { return Err(err(line, &format!("duplicate active .local register '{register}'"))); }
                    let previous = current.debug_locals.iter().rev().find(|local| local.register == register).cloned().ok_or_else(|| err(line, &format!(".restart local {register} has no previous .local")))?;
                    active_locals.push(current.debug_locals.len());
                    current.debug_locals.push(Local { start: current.insns.len(), end: current.insns.len(), line, ..previous });
                }
                ".end" if tokens.get(1).is_some_and(|t| t.text == "local") => {
                    let register = debug_register(tokens.get(2).map_or("", |t| t.text.as_str()), line, ".end local")?;
                    if tokens.len() != 3 { return Err(err(line, "malformed .end local, expected .end local v<N>")); }
                    let at = active_locals.iter().position(|index| current.debug_locals[*index].register == register).ok_or_else(|| err(line, &format!(".end local {register} has no active .local")))?;
                    let index = active_locals.remove(at);
                    current.debug_locals[index].end = current.insns.len();
                    if current.debug_locals[index].start >= current.debug_locals[index].end { return Err(err(line, &format!(".local {register} has an empty range"))); }
                }
                ".prologue" | ".epilogue" => {
                    if tokens.len() != 1 { return Err(err(line, &format!("malformed {head}, expected {head} with no arguments, got '{}'", texts(&tokens[1..]).join(" ")))); }
                    let slot = if head == ".prologue" { &mut current.debug_prologue } else { &mut current.debug_epilogue };
                    if slot.is_some() { return Err(err(line, &format!("duplicate {head} in this method"))); }
                    *slot = Some(current.insns.len());
                }
                ".param" => {
                    let param = parse_param(tokens, line, current)?;
                    param_open = Some((line, false));
                    current.params.push(param);
                }
                ".annotation" => annotations.push(annotation_start(head, tokens, line, Some(if param_open.is_some() { AnnotationTarget::Param } else { AnnotationTarget::Method }))?),
                ".end" => return Err(stray_end_error(tokens, line)),
                ".registers" | ".locals" => {
                    if !current.insns.is_empty() { return Err(err(line, &format!("{head} must come before the first instruction"))); }
                    let value = tokens.get(1).filter(|_| tokens.len() == 2).and_then(|t| t.text.parse::<u16>().ok()).ok_or_else(|| err(line, &format!("malformed {head}, expected {head} <count>, got '{}'", texts(&tokens[1..]).join(" "))))?;
                    if current.registers.is_some() || current.locals.is_some() {
                        let previous = if current.registers.is_some() { ".registers" } else { ".locals" };
                        let message = if previous == head { format!("duplicate {head} in this method") } else { format!("{head} conflicts with {previous} in this method, use only one register count directive") };
                        return Err(err(line, &message));
                    }
                    if head == ".registers" { current.registers = Some(value); } else { current.locals = Some(value); }
                }
                _ if head.starts_with(':') => {
                    if tokens.len() != 1 || head.len() == 1 { return Err(err(line, &format!("malformed label, expected :label with no arguments, got '{}'", texts(tokens).join(" ")))); }
                    add_label(current, head[1..].into(), line)?;
                }
                _ if head.starts_with('.') => {
                    return Err(err(line, &format!("unsupported directive {head} in method")));
                }
                _ => {
                    let operands = texts(&tokens[1..]);
                    check_operand_descriptors(head, &operands, line)?;
                    current.insns.push(Insn { mnemonic: head.into(), operands, line });
                }
            }
            continue;
        }

        if !matches!(head, ".annotation" | ".end") { field_open = false; }
        if class.name.is_empty() && head != ".class" { return Err(err(line, &format!(".class must come before {head}"))); }
        if member_seen && matches!(head, ".super" | ".source" | ".implements") { return Err(err(line, &format!("{head} must come before .field and .method"))); }
        if member_seen && head == ".annotation" && !field_open { return Err(err(line, ".annotation for the class must come before .field and .method")); }
        match head {
            ".class" => {
                let parts = texts(&tokens[1..]);
                let (name, access) = parts.split_last().ok_or_else(|| err(line, ".class needs a type"))?;
                check_descriptor(".class", name, line, true)?;
                check_access(".class", access, line)?;
                *charged = charged.saturating_add(CLASS_MATERIALIZED_BYTES);
                if *charged > budget { return Err(err(line, &format!("smali classes materialized size exceeds amplification budget {budget}"))); }
                if !seen.insert(tokens.last().unwrap().text.as_str()) { return Err(err(line, &format!("duplicate .class {name} in this file"))); }
                if !class.name.is_empty() {
                    if let Some((param_line, _)) = param_open { return Err(err(line, &format!("unterminated .param started at line {param_line}"))); }
                    if !pending.is_empty() { return Err(err(line, "unterminated try/catch in previous class")); }
                    if !active_locals.is_empty() { return Err(err(line, "unterminated .local in previous class")); }
                    classes.push(std::mem::take(&mut class));
                    member_seen = false;
                    field_open = false;
                }
                class.name = name.clone();
                class.access = access.to_vec();
            }
            ".super" | ".source" => {
                let slot = if head == ".super" { &mut class.superclass } else { &mut class.source_file };
                if slot.is_some() { return Err(err(line, &format!("duplicate {head} in this file"))); }
                if tokens.len() != 2 { return Err(err(line, &format!("malformed {head}, expected {head} <{}>, got '{}'", if head == ".super" { "type" } else { "name" }, texts(&tokens[1..]).join(" ")))); }
                if head == ".super" { check_descriptor(head, &tokens[1].text, line, true)?; }
                if head == ".source" && tokens[1].text.starts_with('"') { check_string_token(&tokens[1].text, line)?; }
                *slot = Some(tokens[1].text.clone());
            }
            ".implements" => {
                if tokens.len() != 2 { return Err(err(line, &format!("malformed .implements, expected .implements <type>, got '{}'", texts(&tokens[1..]).join(" ")))); }
                check_descriptor(head, &tokens[1].text, line, true)?;
                if class.interfaces.contains(&tokens[1].text) { return Err(err(line, &format!("duplicate .implements {} in this file", tokens[1].text))); }
                class.interfaces.push(tokens[1].text.clone());
            }
            ".annotation" => annotations.push(annotation_start(head, tokens, line, Some(if field_open { AnnotationTarget::Field } else { AnnotationTarget::Class }))?),
            ".end" if field_open && tokens.get(1).is_some_and(|t| t.text == "field") => field_open = false,
            ".end" => return Err(stray_end_error(tokens, line)),
            ".field" => {
                member_seen = true;
                let parts = texts(&tokens[1..]);
                let signature = field_signature(&parts).ok_or_else(|| err(line, &format!("malformed .field descriptor, expected .field <access> <name>:<type>, got '{}'", parts.join(" "))))?;
                let (name, ty) = signature.split_once(':').unwrap();
                if name.is_empty() || name.chars().any(|ch| matches!(ch, '.' | ';' | '[' | '(' | ')' | ':') || ch.is_control()) { return Err(err(line, &format!("malformed .field descriptor '{signature}', expected <name>:<type>"))); }
                check_descriptor(".field", ty, line, false)?;
                let at = parts.iter().position(|part| part == signature).unwrap();
                check_access(".field", &parts[..at], line)?;
                if !parts.iter().any(|part| part == "=") && parts.last().map(String::as_str) != Some(signature) { return Err(err(line, &format!("malformed .field, unexpected tokens after '{signature}'"))); }
                if class.fields.iter().any(|field| field_signature(field) == Some(signature)) { return Err(err(line, &format!("duplicate .field {signature} in this class"))); }
                class.field_initial_values.push(parse_field_initial(tokens, line)?);
                class.fields.push(parts);
                class.field_annotations.push(Vec::new());
                field_open = true;
            }
            ".method" => {
                member_seen = true;
                field_open = false;
                let parts = texts(&tokens[1..]);
                let (signature, access) = parts.split_last().ok_or_else(|| err(line, ".method needs a signature"))?;
                check_method_signature(".method", signature, line)?;
                check_access(".method", access, line)?;
                if access.iter().any(|word| word == "constructor") && !matches!(signature.split('(').next(), Some("<init>" | "<clinit>")) { return Err(err(line, &format!("access flag 'constructor' is not valid on .method {signature}"))); }
                if class.methods.iter().any(|method| &method.signature == signature) { return Err(err(line, &format!("duplicate .method {signature} in this class"))); }
                method = Some(Method {
                    access: access.to_vec(),
                    signature: signature.clone(),
                    registers: None,
                    locals: None,
                    labels: Vec::new(),
                    insns: Vec::new(),
                    tries: Vec::new(),
                    payloads: Vec::new(),
                    params: Vec::new(),
                    debug_lines: Vec::new(),
                    debug_locals: Vec::new(),
                    debug_prologue: None,
                    debug_epilogue: None,
                    annotations: Vec::new(),
                });
            }
            _ => return Err(err(line, &format!("unsupported directive {head} outside method"))),
        }
    }

    if let Some(open) = &payload {
        let expected = match open.kind { PendingKind::Packed { .. } => "packed-switch", PendingKind::Sparse { .. } => "sparse-switch", PendingKind::Array { .. } => "array-data" };
        return Err(err(open.line, &format!("unterminated payload .{expected} :{} started at line {}", open.label, open.line)));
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
    if let Some((param_line, _)) = param_open {
        return Err(err(param_line, &format!("unterminated .param started at line {param_line}")));
    }
    if class.name.is_empty() {
        return Err(err(1, "missing .class"));
    }
    classes.push(class);
    Ok(classes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_one(source: &str) -> Result<Class, ParseError> { let mut classes = parse_all(source)?; assert_eq!(classes.len(), 1); Ok(classes.pop().unwrap()) }

    const HELLO: &str = ".class public LHello;\n.super Ljava/lang/Object;\n.method public static main([Ljava/lang/String;)V\n    .registers 2\n    const-string v0, \"hi\"\n    :done\n    return-void\n.end method\n";

    #[test]
    fn hello_slice() {
        let class = parse_one(HELLO).unwrap();
        assert_eq!(class.name, "LHello;");
        assert_eq!(class.methods[0].registers, Some(2));
        assert_eq!(class.methods[0].labels, vec![("done".into(), 1)]);
        assert_eq!(class.methods[0].insns[0].operands[1], "\"hi\"");
    }

    #[test]
    fn try_catch_and_catchall_group_by_range() {
        let class = parse_one(".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 1\n.try_start :try\nnop\n.try_end :end\nreturn-void\n:handler\nmove-exception v0\nreturn-void\n:all\nmove-exception v0\nreturn-void\n.catch Ljava/lang/Exception; {:try .. :end} :handler\n.catchall {:try .. :end} :all\n.end method\n").unwrap();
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
        let class = parse_one(".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 1\n:outer\n:inner\nnop\n:inner_end\nnop\n:outer_end\nreturn-void\n:handler\nmove-exception v0\nreturn-void\n.catchall {:outer .. :outer_end} :handler\n.catch Ljava/lang/Error; {:inner .. :inner_end} :handler\n.end method\n").unwrap();
        let tries = &class.methods[0].tries;
        assert_eq!(tries.iter().map(|t| (t.start, t.end)).collect::<Vec<_>>(), [(0, 2), (0, 1)]);
    }

    #[test]
    fn try_errors_name_the_problem() {
        let missing = parse_one(".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 1\n:try_start\nnop\n:try_end\n.catch Ljava/lang/Exception; {:try_start .. :try_end} :nowhere\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!((missing.line, missing.message.as_str()), (8, "catch label ':nowhere' is not defined in this method"));
        let reversed = parse_one(".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 1\n:end\nnop\n:start\nreturn-void\n:handler\nmove-exception v0\nreturn-void\n.catchall {:start .. :end} :handler\n.end method\n").unwrap_err();
        assert!(reversed.message.contains("malformed try range :start .. :end resolves to 1..0"), "{}", reversed.message);
        let malformed = parse_one(".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 1\nnop\n.catchall :handler\n.end method\n").unwrap_err();
        assert!(malformed.message.contains("malformed .catchall"), "{}", malformed.message);
    }

    #[test]
    fn annotation_values_cover_every_ir_kind() {
        let class = parse_one(".class Lx;\n.super Ljava/lang/Object;\n.annotation runtime LMeta;\n    b = 0x1t\n    s = -2s\n    c = 'a'\n    i = 0x10\n    l = 3L\n    f = 1.5f\n    d = 2.5\n    text = \"hi\"\n    ty = Ljava/lang/String;\n    field = Lx;->count:I\n    kind = .enum LKind;->FAST:LKind;\n    list = {\n        1\n        \"two\"\n    }\n    nested = .subannotation LInner;\n        flag = true\n        empty = null\n    .end subannotation\n.end annotation\n").unwrap();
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
    fn string_and_char_escapes_are_validated_by_name() {
        let class = parse_one(".class Lx;\n.annotation runtime LMeta;\n    text = \"x\\n\\u0041\"\n    bell = '\\b'\n    form = '\\f'\n.end annotation\n").unwrap();
        assert_eq!(class.annotations[0].elements[0].1, AnnotationValue::String("\"x\\n\\u0041\"".into()));
        assert_eq!(class.annotations[0].elements[1].1, AnnotationValue::Char(8));
        assert_eq!(class.annotations[0].elements[2].1, AnnotationValue::Char(12));
        for (element, message) in [("text = \"x\\q\"", "malformed string escape"), ("text = \"x\\u00zz\"", "malformed string escape"), ("c = '\\q'", "bad escape in literal '\\q'"), ("c = 'ab'", "bad char literal ''ab''"), ("c = ''", "bad char literal ''''")] {
            let error = parse_one(&format!(".class Lx;\n.annotation runtime LMeta;\n    {element}\n.end annotation\n")).unwrap_err();
            assert_eq!(error.line, 3);
            assert!(error.message.contains(message), "{}", error.message);
        }
    }

    #[test]
    fn string_operand_escapes_use_central_validation() {
        let class = parse_one(".class Lx;\n.source \"x\\n.java\"\n.method public f(I)V\n.registers 2\n.param p0, \"a\\u0041\"\nconst-string v0, \"hi\\t\\u0042\"\nconst-string/jumbo v1, \"bye\\n\"\n.local v0, \"count\\n\":I, \"sig\\t\"\nreturn-void\n.end local v0\n.end method\n").unwrap();
        assert_eq!(class.source_file.as_deref(), Some("\"x\\n.java\""));
        assert_eq!(class.methods[0].params[0].name.as_deref(), Some("\"a\\u0041\""));
        assert_eq!(class.methods[0].insns[0].operands[1], "\"hi\\t\\u0042\"");
        assert_eq!(class.methods[0].insns[1].operands[1], "\"bye\\n\"");
        assert_eq!(class.methods[0].debug_locals[0].name.as_deref(), Some("\"count\\n\""));
        for (source, line) in [(".class Lx;\n.source \"x\\q.java\"\n", 2), (".class Lx;\n.method public f()V\n.registers 1\nconst-string v0, \"x\\u00zz\"\nreturn-void\n.end method\n", 4), (".class Lx;\n.method public f(I)V\n.registers 2\n.param p0, \"a\\q\"\nreturn-void\n.end method\n", 4), (".class Lx;\n.method public f()V\n.registers 1\nconst-string v0, \"x\"\n.local v0, \"n\\q\":I\nreturn-void\n.end local v0\n.end method\n", 5)] {
            let error = parse_one(source).unwrap_err();
            assert_eq!(error.line, line);
            assert!(error.message.contains("malformed string escape"), "{}", error.message);
        }
    }

    #[test]
    fn float_and_double_forms_keep_exact_bits_and_name_overflow() {
        let class = parse_one(".class Lx;\n.annotation runtime LMeta;\n    a = -0.0f\n    b = NaNf\n    c = Infinityf\n    d = -0.0\n    e = NaN\n    f = Infinity\n    g = 1e3f\n    h = 1e3\n.end annotation\n").unwrap();
        let values: Vec<&AnnotationValue> = class.annotations[0].elements.iter().map(|(_, value)| value).collect();
        assert_eq!(values, [&AnnotationValue::Float((-0.0f32).to_bits()), &AnnotationValue::Float(f32::NAN.to_bits()), &AnnotationValue::Float(f32::INFINITY.to_bits()), &AnnotationValue::Double((-0.0f64).to_bits()), &AnnotationValue::Double(f64::NAN.to_bits()), &AnnotationValue::Double(f64::INFINITY.to_bits()), &AnnotationValue::Float(1000.0f32.to_bits()), &AnnotationValue::Double(1000.0f64.to_bits())]);
        for (element, message) in [("a = 1e100f", "annotation float value '1e100f' is out of range"), ("a = -1e100f", "annotation float value '-1e100f' is out of range"), ("a = 1e1000", "annotation double value '1e1000' is out of range")] {
            let error = parse_one(&format!(".class Lx;\n.annotation runtime LMeta;\n    {element}\n.end annotation\n")).unwrap_err();
            assert_eq!((error.line, error.message.as_str()), (3, message));
        }
    }

    #[test]
    fn subannotations_nest_inside_annotation_arrays() {
        let class = parse_one(".class Lx;\n.annotation runtime LMeta;\n    empty = { }\n    list = { 1 .subannotation LInner;\n        flag = true\n        inner = { .subannotation LDeep;\n            x = 2\n        .end subannotation }\n    .end subannotation 3 }\n    direct = .subannotation LInner;\n        items = { }\n    .end subannotation\n.end annotation\n").unwrap();
        let elements = &class.annotations[0].elements;
        assert_eq!(elements[0].1, AnnotationValue::Array(Vec::new()));
        let AnnotationValue::Array(list) = &elements[1].1 else { panic!("list missing") };
        assert_eq!(list[0], AnnotationValue::Int(1));
        assert_eq!(list[2], AnnotationValue::Int(3));
        let AnnotationValue::Annotation(inner) = &list[1] else { panic!("inner missing") };
        assert_eq!(inner.ty, "LInner;");
        assert_eq!(inner.elements[0], ("flag".into(), AnnotationValue::Boolean(true)));
        let AnnotationValue::Array(inner_list) = &inner.elements[1].1 else { panic!("inner list missing") };
        let AnnotationValue::Annotation(deep) = &inner_list[0] else { panic!("deep missing") };
        assert_eq!(deep.elements, [("x".into(), AnnotationValue::Int(2))]);
        let AnnotationValue::Annotation(direct) = &elements[2].1 else { panic!("direct missing") };
        assert_eq!(direct.elements, [("items".into(), AnnotationValue::Array(Vec::new()))]);
        for (source, message) in [(".class Lx;\n.annotation runtime LMeta;\n    list = { .subannotation LInner; }\n.end annotation\n", "expected .end subannotation before }"), (".class Lx;\n.annotation runtime LMeta;\n    list = {\n        .subannotation LInner;\n    }\n.end annotation\n", "unterminated annotation LInner;"), (".class Lx;\n.annotation runtime LMeta;\n    }\n.end annotation\n", "stray annotation array closer"), (".class Lx;\n.annotation runtime LMeta;\n    list = {\n        1\n.end annotation\n", "unterminated annotation array value"), (".class Lx;\n.annotation runtime LMeta;\n    list = { { .subannotation LInner; } }\n.end annotation\n", "malformed .subannotation in inline annotation array")] {
            let error = parse_one(source).unwrap_err();
            assert!(error.message.contains(message), "{}", error.message);
        }
    }

    #[test]
    fn annotations_attach_to_field_and_method() {
        let class = parse_one(".class Lx;\n.super Ljava/lang/Object;\n.field public count:I\n.annotation build LMeta;\n.end annotation\n.end field\n.method public static f()V\n.registers 1\n.annotation system LMeta;\n.end annotation\nreturn-void\n.end method\n").unwrap();
        assert_eq!(class.field_annotations[0][0].visibility.as_deref(), Some("build"));
        assert_eq!(class.methods[0].annotations[0].visibility.as_deref(), Some("system"));
        assert!(class.annotations.is_empty());
    }

    #[test]
    fn annotation_errors_name_the_problem() {
        let unknown = parse_one(".class Lx;\n.annotation runtime LMeta;\n    value = mystery\n.end annotation\n").unwrap_err();
        assert_eq!((unknown.line, unknown.message.as_str()), (3, "unknown annotation value 'mystery'"));
        let unterminated = parse_one(".class Lx;\n.annotation runtime LMeta;\n    value = 1\n").unwrap_err();
        assert_eq!((unterminated.line, unterminated.message.as_str()), (2, "unterminated annotation LMeta; started at line 2"));
        let visibility = parse_one(".class Lx;\n.annotation whenever LMeta;\n.end annotation\n").unwrap_err();
        assert!(visibility.message.contains("unknown annotation visibility 'whenever'"), "{}", visibility.message);
    }

    #[test]
    fn payloads_parse_packed_sparse_and_array_data() {
        let class = parse_one(".class Lx;\n.super Ljava/lang/Object;\n.method public static f(I)I\n.registers 2\npacked-switch p0, :pswitch\nconst/4 v0, 0x0\nreturn v0\n:one\nconst/4 v0, 0x1\nreturn v0\n:two\nconst/4 v0, 0x2\nreturn v0\n:pswitch\n.packed-switch 0x1\n:one\n:two\n.end packed-switch\n.end method\n.method public static g(I)I\n.registers 2\nsparse-switch p0, :sswitch\nconst/4 v0, 0x0\nreturn v0\n:big\nconst/4 v0, 0x1\nreturn v0\n:sswitch\n.sparse-switch\n-0x5 -> :big\n0x64 -> :big\n.end sparse-switch\n.end method\n.method public static h()[I\n.registers 2\nfill-array-data v0, :data\nreturn-object v0\n:data\n.array-data 4\n0x7\n0x8\n.end array-data\n.end method\n").unwrap();
        assert_eq!(class.methods[0].payloads[0].label, "pswitch");
        assert_eq!(class.methods[0].payloads[0].kind, PayloadKind::PackedSwitch { first_key: 1, targets: vec![3, 5] });
        assert_eq!(class.methods[1].payloads[0].kind, PayloadKind::SparseSwitch { keys: vec![-5, 100], targets: vec![3, 3] });
        assert_eq!(class.methods[2].payloads[0].kind, PayloadKind::FillArray { element_width: 4, data: vec![7, 0, 0, 0, 8, 0, 0, 0] });
    }

    #[test]
    fn array_data_widths_encode_little_endian() {
        for (width, value, data) in [(1, "-0x1t", vec![0xff]), (2, "0x1234s", vec![0x34, 0x12]), (4, "-0x1", vec![0xff, 0xff, 0xff, 0xff]), (8, "0x1L", vec![1, 0, 0, 0, 0, 0, 0, 0])] {
            let class = parse_one(&format!(".class Lx;\n.method public static f()V\n.registers 1\nreturn-void\n:data\n.array-data {width}\n{value}\n.end array-data\n.end method\n")).unwrap();
            assert_eq!(class.methods[0].payloads[0].kind, PayloadKind::FillArray { element_width: width, data });
        }
    }

    #[test]
    fn payload_errors_name_the_problem() {
        let header = parse_one(".class Lx;\n.method public static f()V\n.registers 1\nreturn-void\n:data\n.packed-switch one two\n.end packed-switch\n.end method\n").unwrap_err();
        assert_eq!((header.line, header.message.as_str()), (6, "malformed .packed-switch header, expected .packed-switch <first-key>, got 'one two'"));
        let duplicate = parse_one(".class Lx;\n.method public static f()V\n.registers 1\n:case\nreturn-void\n:data\n.sparse-switch\n0x1 -> :case\n0x1 -> :case\n.end sparse-switch\n.end method\n").unwrap_err();
        assert_eq!(duplicate.message, "duplicate .sparse-switch key 1");
        let missing = parse_one(".class Lx;\n.method public static f()V\n.registers 1\nreturn-void\n:data\n.packed-switch 0x0\n:nowhere\n.end packed-switch\n.end method\n").unwrap_err();
        assert_eq!(missing.message, "switch target label ':nowhere' is not defined in this method");
        let width = parse_one(".class Lx;\n.method public static f()V\n.registers 1\nreturn-void\n:data\n.array-data 1\n0x1234s\n.end array-data\n.end method\n").unwrap_err();
        assert_eq!(width.message, ".array-data element '0x1234s' width does not match element width 1");
        let range = parse_one(".class Lx;\n.method public static f()V\n.registers 1\nreturn-void\n:data\n.array-data 1\n0x1234\n.end array-data\n.end method\n").unwrap_err();
        assert_eq!(range.message, ".array-data element '0x1234' does not fit element width 1");
        let unterminated = parse_one(".class Lx;\n.method public static f()V\n.registers 1\nreturn-void\n:data\n.array-data 4\n0x1\n.end method\n").unwrap_err();
        assert!(unterminated.message.contains("unterminated payload .array-data :data"), "{}", unterminated.message);
        let empty = parse_one(".class Lx;\n.method public static f()V\n.registers 1\nreturn-void\n:data\n.sparse-switch\n.end sparse-switch\n.end method\n").unwrap_err();
        assert_eq!(empty.message, ".sparse-switch needs at least one entry");
    }

    #[test]
    fn param_annotations_use_the_annotation_shape() {
        let class = parse_one(".class Lx;\n.super Ljava/lang/Object;\n.method public static f(ILjava/lang/String;)V\n.registers 3\n.param p0, \"count\"\n.annotation runtime LMeta;\nvalue = 1\n.end annotation\n.annotation build LOther;\n.end annotation\n.end param\n.param p1\nreturn-void\n.end method\n").unwrap();
        let params = &class.methods[0].params;
        assert_eq!(params.len(), 2);
        assert_eq!((params[0].register.as_str(), params[0].name.as_deref()), ("p0", Some("\"count\"")));
        assert_eq!(params[0].annotations.len(), 2);
        assert_eq!(params[0].annotations[0].elements, [("value".into(), AnnotationValue::Int(1))]);
        assert_eq!((params[1].register.as_str(), params[1].name.as_deref(), params[1].annotations.len()), ("p1", None, 0));
        assert!(class.methods[0].annotations.is_empty());
    }

    #[test]
    fn param_errors_name_the_problem() {
        let malformed = parse_one(".class Lx;\n.method public static f(I)V\n.registers 2\n.param v0\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!((malformed.line, malformed.message.as_str()), (4, "malformed .param register 'v0', expected p<N>"));
        let duplicate = parse_one(".class Lx;\n.method public static f(I)V\n.registers 2\n.param p0\n.param p0\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!(duplicate.message, "duplicate .param register 'p0'");
        let unterminated = parse_one(".class Lx;\n.method public static f(I)V\n.registers 2\n.param p0\n.annotation runtime LMeta;\n.end annotation\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!(unterminated.message, "unterminated .param started at line 4, expected .end param");
        let stray_end = parse_one(".class Lx;\n.method public static f(I)V\n.registers 2\n.end param\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!(stray_end.message, ".end param without a preceding .param");
        let late = parse_one(".class Lx;\n.method public static f(I)V\n.registers 2\nnop\n.param p0\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!(late.message, ".param must come before the first instruction");
    }

    #[test]
    fn debug_lines_and_locals_mirror_ir_debug_info() {
        let class = parse_one(".class Lx;\n.method public static f()V\n.registers 2\n.line 10\n.local v0, \"count\":I\nconst/4 v0, 0x1\n.line 11\n.end local v0\nnop\n.restart local v0\nreturn-void\n.end method\n").unwrap();
        let method = &class.methods[0];
        assert_eq!(method.debug_lines, [(0, 10), (1, 11)]);
        assert_eq!(method.debug_locals.len(), 2);
        assert_eq!((method.debug_locals[0].name.as_deref(), method.debug_locals[0].ty.as_deref(), method.debug_locals[0].start, method.debug_locals[0].end, method.debug_locals[0].register.as_str()), (Some("\"count\""), Some("I"), 0, 1, "v0"));
        assert_eq!((method.debug_locals[1].start, method.debug_locals[1].end), (2, 3));
    }

    #[test]
    fn debug_errors_name_the_problem() {
        let line = parse_one(".class Lx;\n.method public static f()V\n.registers 1\n.line zero\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!((line.line, line.message.as_str()), (4, "malformed .line, expected .line <positive number>, got 'zero'"));
        let duplicate = parse_one(".class Lx;\n.method public static f()V\n.registers 1\n.local v0\n.local v0\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!(duplicate.message, "duplicate active .local register 'v0'");
        let stray = parse_one(".class Lx;\n.method public static f()V\n.registers 1\nnop\n.end local v0\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!(stray.message, ".end local v0 has no active .local");
        let malformed = parse_one(".class Lx;\n.method public static f()V\n.registers 1\n.local x0\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!(malformed.message, "malformed .local register 'x0', expected v<N> or p<N>");
    }

    #[test]
    fn field_initial_values_and_debug_markers_parse() {
        let class = parse_one(".class Lx;\n.field public static final X:I = 0x2a\n.field public static final NAME:Ljava/lang/String; = \"hi\"\n.field public count:I\n.method public static f()V\n.registers 1\n.prologue\nnop\n.epilogue\nreturn-void\n.end method\n").unwrap();
        assert_eq!(class.field_initial_values, [Some(AnnotationValue::Int(42)), Some(AnnotationValue::String("\"hi\"".into())), None]);
        assert_eq!(class.fields[0].last().map(String::as_str), Some("0x2a"));
        assert_eq!((class.methods[0].debug_prologue, class.methods[0].debug_epilogue), (Some(0), Some(1)));
    }

    #[test]
    fn field_initial_and_marker_errors_name_the_problem() {
        let instance = parse_one(".class Lx;\n.field public X:I = 0x1\n").unwrap_err();
        assert_eq!((instance.line, instance.message.as_str()), (2, "malformed .field initial value, only a static field can have an initial value"));
        let unknown = parse_one(".class Lx;\n.field public static X:I = mystery\n").unwrap_err();
        assert_eq!(unknown.message, "unknown .field initial value 'mystery'");
        let duplicate = parse_one(".class Lx;\n.method public static f()V\n.registers 1\n.prologue\n.prologue\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!(duplicate.message, "duplicate .prologue in this method");
        let malformed = parse_one(".class Lx;\n.method public static f()V\n.registers 1\n.epilogue now\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!(malformed.message, "malformed .epilogue, expected .epilogue with no arguments, got 'now'");
        let unsupported = parse_one(".class Lx;\n.method public static f()V\n.registers 1\n.bogus\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!(unsupported.message, "unsupported directive .bogus in method");
    }

    #[test]
    fn annotation_integer_suffix_edges_are_pinned() {
        let value = |text: &str| annotation_value(&[text.to_string()], &mut 0, 7);
        let ok = [
            ("127t", AnnotationValue::Byte(127)),
            ("-128t", AnnotationValue::Byte(-128)),
            ("32767s", AnnotationValue::Short(32767)),
            ("-32768s", AnnotationValue::Short(-32768)),
            ("65535c", AnnotationValue::Char(65535)),
            ("0c", AnnotationValue::Char(0)),
            ("9223372036854775807L", AnnotationValue::Long(i64::MAX)),
            ("-9223372036854775808L", AnnotationValue::Long(i64::MIN)),
            ("2147483647", AnnotationValue::Int(i32::MAX)),
            ("-2147483648", AnnotationValue::Int(i32::MIN)),
        ];

        for (text, want) in ok {
            assert_eq!(value(text).unwrap(), want, "{text}");
        }

        for text in ["128t", "-129t", "32768s", "-32769s", "65536c", "-1c", "9223372036854775808L", "-9223372036854775809L", "2147483648", "-2147483649", "0x1e", "0x1f"] {
            let err = value(text).unwrap_err();
            assert_eq!((err.line, err.message.as_str()), (7, format!("unknown annotation value '{text}'").as_str()), "{text}");
        }
    }

    #[test]
    fn payload_integer_edges_are_pinned() {
        let packed = |key: &str| parse_all(&format!(".class Lx;\n.method public static f(I)V\n.registers 1\npacked-switch p0, :data\nreturn-void\n:case\nreturn-void\n:data\n.packed-switch {key}\n:case\n.end packed-switch\n.end method\n"));
        assert_eq!(packed("2147483647").unwrap()[0].methods[0].payloads[0].kind, PayloadKind::PackedSwitch { first_key: i32::MAX, targets: vec![2] });
        assert_eq!(packed("-2147483648").unwrap()[0].methods[0].payloads[0].kind, PayloadKind::PackedSwitch { first_key: i32::MIN, targets: vec![2] });
        assert_eq!(packed("2147483648").unwrap_err().message, "malformed .packed-switch first key '2147483648'");
        assert_eq!(packed("-2147483649").unwrap_err().message, "malformed .packed-switch first key '-2147483649'");

        let sparse = |key: &str| parse_all(&format!(".class Lx;\n.method public static f(I)V\n.registers 1\nsparse-switch p0, :data\nreturn-void\n:case\nreturn-void\n:data\n.sparse-switch\n{key} -> :case\n.end sparse-switch\n.end method\n"));
        assert_eq!(sparse("2147483647").unwrap()[0].methods[0].payloads[0].kind, PayloadKind::SparseSwitch { keys: vec![i32::MAX], targets: vec![2] });
        assert_eq!(sparse("-2147483648").unwrap()[0].methods[0].payloads[0].kind, PayloadKind::SparseSwitch { keys: vec![i32::MIN], targets: vec![2] });
        assert_eq!(sparse("2147483648").unwrap_err().message, "malformed .sparse-switch key '2147483648'");

        let array = |width: u8, value: &str| parse_all(&format!(".class Lx;\n.method public static f()V\n.registers 1\nreturn-void\n:data\n.array-data {width}\n{value}\n.end array-data\n.end method\n"));
        assert_eq!(array(8, "18446744073709551615L").unwrap()[0].methods[0].payloads[0].kind, PayloadKind::FillArray { element_width: 8, data: vec![0xff; 8] });
        assert_eq!(array(8, "18446744073709551616L").unwrap_err().message, ".array-data element '18446744073709551616L' does not fit element width 8");
        assert_eq!(array(1, "255").unwrap()[0].methods[0].payloads[0].kind, PayloadKind::FillArray { element_width: 1, data: vec![0xff] });
        assert_eq!(array(1, "-128").unwrap()[0].methods[0].payloads[0].kind, PayloadKind::FillArray { element_width: 1, data: vec![0x80] });
        assert_eq!(array(1, "256").unwrap_err().message, ".array-data element '256' does not fit element width 1");
        assert_eq!(array(1, "-129").unwrap_err().message, ".array-data element '-129' does not fit element width 1");
    }

    #[test]
    fn duplicate_fields_name_the_signature() {
        let valid = parse_one(".class Lx;\n.field public count:I\n.field private count:J\n.field public name:Ljava/lang/String;\n").unwrap();
        assert_eq!(valid.fields.len(), 3);
        let duplicate = parse_one(".class Lx;\n.field public count:I\n.field private static count:I\n").unwrap_err();
        assert_eq!((duplicate.line, duplicate.message.as_str()), (3, "duplicate .field count:I in this class"));
        let initial = parse_one(".class Lx;\n.field public static count:I = 0x1\n.field public count:I\n").unwrap_err();
        assert_eq!(initial.message, "duplicate .field count:I in this class");
    }

    #[test]
    fn descriptors_are_validated_by_context() {
        let valid = parse_one(".class public Lpkg/Outer$Inner;\n.super Ljava/lang/Object;\n.implements Lpkg/Run;\n.field public values:[[I\n.field public name:Ljava/lang/String;\n.method public static f(ZBCSIJFD[ILjava/lang/String;)[Ljava/lang/String;\n.registers 12\naconst-null v0\nreturn-object v0\n.end method\n.method public constructor <init>()V\n.registers 1\nreturn-void\n.end method\n").unwrap();
        assert_eq!((valid.fields.len(), valid.methods.len()), (2, 2));
        for (source, message) in [
            (".class Lx\n", "malformed .class descriptor 'Lx', expected a class descriptor like Lpackage/Name;"),
            (".class [Lx;\n", "malformed .class descriptor '[Lx;', expected a class descriptor like Lpackage/Name;"),
            (".class Lx;\n.super Object\n", "malformed .super descriptor 'Object', expected a class descriptor like Lpackage/Name;"),
            (".class Lx;\n.implements I\n", "malformed .implements descriptor 'I', expected a class descriptor like Lpackage/Name;"),
            (".class Lx;\n.field public count:V\n", "malformed .field descriptor 'V', expected a type descriptor"),
            (".class Lx;\n.field public count:Q\n", "malformed .field descriptor 'Q', expected a type descriptor"),
            (".class Lx;\n.field public count\n", "malformed .field descriptor, expected .field <access> <name>:<type>, got 'public count'"),
            (".class Lx;\n.method public f(V)V\n.registers 1\nreturn-void\n.end method\n", "malformed .method descriptor 'f(V)V', expected name(<parameter types>)<return type>"),
            (".class Lx;\n.method public f(I)Q\n.registers 2\nreturn-void\n.end method\n", "malformed .method descriptor 'f(I)Q', expected name(<parameter types>)<return type>"),
            (".class Lx;\n.method public f(I\n.registers 2\nreturn-void\n.end method\n", "malformed .method descriptor 'f(I', expected name(<parameter types>)<return type>"),
        ] {
            assert_eq!(parse_one(source).unwrap_err().message, message, "{source}");
        }
    }

    #[test]
    fn access_flags_are_validated_by_context() {
        let valid = parse_one(".class public interface abstract annotation LMeta;\n.super Ljava/lang/Object;\n.field public static final enum FAST:LKind;\n.field private volatile count:I\n.method public abstract f()V\n.end method\n.method public varargs bridge g([I)V\n.registers 2\nreturn-void\n.end method\n.method public constructor <init>()V\n.registers 1\nreturn-void\n.end method\n.method public synchronized declared-synchronized h()V\n.registers 1\nreturn-void\n.end method\n").unwrap();
        assert_eq!((valid.fields.len(), valid.methods.len()), (2, 4));
        for (source, message) in [
            (".class public bogus Lx;\n", "unknown access flag 'bogus' on .class"),
            (".class public public Lx;\n", "duplicate access flag 'public' on .class"),
            (".class volatile Lx;\n", "access flag 'volatile' is not valid on .class"),
            (".class public private Lx;\n", "conflicting access flags 'public' and 'private' on .class"),
            (".class public final abstract Lx;\n", "conflicting access flags 'final' and 'abstract' on .class"),
            (".class public annotation Lx;\n", "access flag 'annotation' on .class requires 'interface'"),
            (".class Lx;\n.field public final volatile count:I\n", "conflicting access flags 'final' and 'volatile' on .field"),
            (".class Lx;\n.field public enum FAST:LKind;\n", "access flag 'enum' on .field requires 'static' and 'final'"),
            (".class Lx;\n.method public abstract static f()V\n.end method\n", "conflicting access flags 'abstract' and 'static' on .method"),
            (".class Lx;\n.method public native strictfp f()V\n.end method\n", "conflicting access flags 'native' and 'strictfp' on .method"),
            (".class Lx;\n.method public constructor f()V\n.registers 1\nreturn-void\n.end method\n", "access flag 'constructor' is not valid on .method f()V"),
            (".class Lx;\n.method public transient f()V\n.registers 1\nreturn-void\n.end method\n", "access flag 'transient' is not valid on .method"),
        ] {
            assert_eq!(parse_one(source).unwrap_err().message, message, "{source}");
        }
    }

    #[test]
    fn stray_end_directives_name_the_missing_open() {
        let field = parse_one(".class Lx;\n.end field\n").unwrap_err();
        assert_eq!((field.line, field.message.as_str()), (2, ".end field without a preceding .field"));
        let closed_field = parse_one(".class Lx;\n.field public count:I\n.method public f()V\n.registers 1\n.end field\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!(closed_field.message, ".end field without a preceding .field");
        let annotation = parse_one(".class Lx;\n.method public static f()V\n.registers 1\n.end annotation\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!(annotation.message, ".end annotation without a preceding .annotation");
        let payload = parse_one(".class Lx;\n.end packed-switch\n").unwrap_err();
        assert_eq!(payload.message, ".end packed-switch without a preceding .packed-switch");
        let malformed = parse_one(".class Lx;\n.end\n").unwrap_err();
        assert_eq!(malformed.message, "malformed .end, expected .end <kind>");
        assert!(parse_one(".class Lx;\n.field public count:I\n.end field\n").is_ok());
    }

    #[test]
    fn register_count_directives_do_not_overwrite_each_other() {
        let registers = parse_one(".class Lx;\n.method public static f(I)V\n.registers 2\nreturn-void\n.end method\n").unwrap();
        assert_eq!((registers.methods[0].registers, registers.methods[0].locals), (Some(2), None));
        let locals = parse_one(".class Lx;\n.method public static f(I)V\n.locals 1\nreturn-void\n.end method\n").unwrap();
        assert_eq!((locals.methods[0].registers, locals.methods[0].locals), (None, Some(1)));
        let duplicate = parse_one(".class Lx;\n.method public static f()V\n.registers 1\n.registers 2\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!((duplicate.line, duplicate.message.as_str()), (4, "duplicate .registers in this method"));
        let both = parse_one(".class Lx;\n.method public static f(I)V\n.registers 2\n.locals 1\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!(both.message, ".locals conflicts with .registers in this method, use only one register count directive");
        let reverse = parse_one(".class Lx;\n.method public static f(I)V\n.locals 1\n.registers 2\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!(reverse.message, ".registers conflicts with .locals in this method, use only one register count directive");
        let malformed = parse_one(".class Lx;\n.method public static f()V\n.locals one two\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!(malformed.message, "malformed .locals, expected .locals <count>, got 'one two'");
    }

    #[test]
    fn duplicate_labels_fail_at_the_second_definition() {
        let duplicate = parse_one(".class Lx;\n.method public static f()V\n.registers 1\n:done\nnop\n:done\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!((duplicate.line, duplicate.message.as_str()), (6, "duplicate label ':done' in this method"));
        let alias = parse_one(".class Lx;\n.method public static f()V\n.registers 1\n:try\nnop\n.try_end :try\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!(alias.message, "duplicate label ':try' in this method");
        let payload = parse_one(".class Lx;\n.method public static f()V\n.registers 1\nreturn-void\n:data\nnop\n:data\n.array-data 1\n0x1\n.end array-data\n.end method\n").unwrap_err();
        assert_eq!(payload.message, "duplicate label ':data' in this method");
        let malformed = parse_one(".class Lx;\n.method public static f()V\n.registers 1\n:done extra\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!(malformed.message, "malformed label, expected :label with no arguments, got ':done extra'");
        let valid = parse_one(".class Lx;\n.method public static f(I)V\n.registers 2\n.try_start :try\npacked-switch p0, :data\n.try_end :end\nreturn-void\n:handler\nmove-exception v0\nreturn-void\n:case\nreturn-void\n:data\n.packed-switch 0x0\n:case\n.end packed-switch\n.catchall {:try .. :end} :handler\n.end method\n").unwrap();
        assert_eq!(valid.methods[0].labels, [("try".into(), 0), ("end".into(), 1), ("handler".into(), 2), ("case".into(), 4), ("data".into(), 5)]);
        assert_eq!(valid.methods[0].tries[0].handlers[0].target, 2);
        assert_eq!(valid.methods[0].payloads[0].kind, PayloadKind::PackedSwitch { first_key: 0, targets: vec![4] });
    }

    #[test]
    fn class_directives_do_not_overwrite_each_other() {
        let valid = parse_one(".class public final Lx;\n.super Ljava/lang/Object;\n.source \"x.java\"\n.implements La;\n.implements Lb;\n.method public f()V\n.registers 1\nreturn-void\n.end method\n.method public f(I)V\n.registers 2\nreturn-void\n.end method\n").unwrap();
        assert_eq!(valid.interfaces, ["La;", "Lb;"]);
        assert_eq!(valid.methods.len(), 2);
        assert_eq!(parse_all(".class Lx;\n.class Ly;\n").unwrap().len(), 2);
        let superclass = parse_one(".class Lx;\n.super La;\n.super Lb;\n").unwrap_err();
        assert_eq!(superclass.message, "duplicate .super in this file");
        let source = parse_one(".class Lx;\n.source \"a\"\n.source \"b\"\n").unwrap_err();
        assert_eq!(source.message, "duplicate .source in this file");
        let extra = parse_one(".class Lx;\n.super La; Lb;\n").unwrap_err();
        assert_eq!(extra.message, "malformed .super, expected .super <type>, got 'La; Lb;'");
        let implements = parse_one(".class Lx;\n.implements La;\n.implements La;\n").unwrap_err();
        assert_eq!(implements.message, "duplicate .implements La; in this file");
        let method = parse_one(".class Lx;\n.method public f()V\n.registers 1\nreturn-void\n.end method\n.method private f()V\n.registers 1\nreturn-void\n.end method\n").unwrap_err();
        assert_eq!(method.message, "duplicate .method f()V in this class");
    }

    #[test]
    fn operand_descriptors_are_validated_centrally() {
        let valid = parse_one(".class Lx;\n.super Ljava/lang/Object;\n.annotation runtime LMeta;\nty = [Ljava/lang/String;\nfield = Lx;->count:I\nkind = .enum LKind;->FAST:LKind;\n.end annotation\n.method public static f()V\n.registers 2\n.local v0, \"items\":[Ljava/lang/String;\nconst-class v0, [I\ncheck-cast v0, Ljava/lang/String;\nsget v0, Lx;->count:I\ninvoke-static {v0}, Lx;->make([I)Ljava/lang/String;\n.end local v0\nnop\nreturn-void\n:handler\nmove-exception v0\nreturn-void\n.catch Ljava/lang/Exception; {:try .. :end} :handler\n:try\nnop\n:end\nnop\n.end method\n").unwrap();
        assert_eq!(valid.methods[0].insns.len(), 10);
        for (source, message) in [
            (".class Lx;\n.method public static f()V\n.registers 1\nnop\n:handler\nmove-exception v0\nreturn-void\n.catch Lbad {:try .. :end} :handler\n:try\nnop\n:end\nnop\n.end method\n", "malformed .catch descriptor 'Lbad', expected a class descriptor like Lpackage/Name;"),
            (".class Lx;\n.annotation runtime Lbad\n.end annotation\n", "malformed .annotation descriptor 'Lbad', expected a class descriptor like Lpackage/Name;"),
            (".class Lx;\n.annotation runtime LMeta;\nty = [Q\n.end annotation\n", "malformed annotation type value descriptor '[Q', expected a type descriptor"),
            (".class Lx;\n.annotation runtime LMeta;\nfield = Lx;->count:Q\n.end annotation\n", "malformed annotation field value reference 'Lx;->count:Q', expected Lowner;->name:type or Lowner;->name(<parameter types>)<return type>"),
            (".class Lx;\n.annotation runtime LMeta;\nkind = .enum LKind;->FAST:I\n.end annotation\n", "malformed .enum annotation value reference 'LKind;->FAST:I', expected Lowner;->name:type or Lowner;->name(<parameter types>)<return type>"),
            (".class Lx;\n.method public static f()V\n.registers 1\n.local v0, \"count\":Q\nnop\nreturn-void\n.end method\n", "malformed .local descriptor 'Q', expected a type descriptor"),
            (".class Lx;\n.method public static f()V\n.registers 1\ncheck-cast v0, Lbad\nreturn-void\n.end method\n", "malformed check-cast descriptor 'Lbad', expected a type descriptor"),
            (".class Lx;\n.method public static f()V\n.registers 1\nsget v0, Lx;->count:Q\nreturn-void\n.end method\n", "malformed sget reference 'Lx;->count:Q', expected Lowner;->name:type or Lowner;->name(<parameter types>)<return type>"),
            (".class Lx;\n.method public static f()V\n.registers 1\ninvoke-static {}, Lx;->make(Q)V\nreturn-void\n.end method\n", "malformed invoke-static descriptor 'make(Q)V', expected name(<parameter types>)<return type>"),
        ] {
            assert_eq!(parse_one(source).unwrap_err().message, message, "{source}");
        }
    }

    #[test]
    fn directive_ordering_is_exact() {
        let valid = parse_one(".class Lx;\n.source \"x.java\"\n.super Ljava/lang/Object;\n.implements La;\n.annotation runtime LMeta;\n.end annotation\n.field public count:I\n.annotation build LMeta;\n.end annotation\n.end field\n.method public f(I)V\n.param p0\n.registers 2\nreturn-void\n.end method\n").unwrap();
        assert_eq!((valid.fields.len(), valid.methods.len(), valid.annotations.len()), (1, 1, 1));
        for (source, message) in [
            (".super Ljava/lang/Object;\n.class Lx;\n", ".class must come before .super"),
            (".field public count:I\n.class Lx;\n", ".class must come before .field"),
            (".class Lx;\n.field public count:I\n.super Ljava/lang/Object;\n", ".super must come before .field and .method"),
            (".class Lx;\n.method public f()V\n.registers 1\nreturn-void\n.end method\n.source \"x.java\"\n", ".source must come before .field and .method"),
            (".class Lx;\n.field public count:I\n.end field\n.annotation runtime LMeta;\n.end annotation\n", ".annotation for the class must come before .field and .method"),
            (".class Lx;\n.method public f()V\nnop\n.registers 1\nreturn-void\n.end method\n", ".registers must come before the first instruction"),
            (".class Lx;\n.method public f(I)V\nnop\n.locals 1\nreturn-void\n.end method\n", ".locals must come before the first instruction"),
        ] {
            assert_eq!(parse_one(source).unwrap_err().message, message, "{source}");
        }
    }

    #[test]
    fn multiple_classes_parse_in_source_order_with_reset_state() {
        let classes = parse_all(".class public La;\n.super Ljava/lang/Object;\n.source \"a.java\"\n.implements Li;\n.annotation runtime LMeta;\n.end annotation\n.field public count:I\n.annotation build LMeta;\n.end annotation\n.method public static f()V\n.registers 1\nreturn-void\n.end method\n.class public Lb;\n.super La;\n.source \"b.java\"\n.annotation runtime LMeta;\n.end annotation\n.field public count:I\n.method public static f()V\n.registers 1\nreturn-void\n.end method\n").unwrap();
        assert_eq!(classes.iter().map(|class| class.name.as_str()).collect::<Vec<_>>(), ["La;", "Lb;"]);
        assert_eq!((classes[0].superclass.as_deref(), classes[0].source_file.as_deref(), classes[0].interfaces.len(), classes[0].annotations.len(), classes[0].field_annotations[0].len()), (Some("Ljava/lang/Object;"), Some("\"a.java\""), 1, 1, 1));
        assert_eq!((classes[1].superclass.as_deref(), classes[1].source_file.as_deref(), classes[1].interfaces.len(), classes[1].annotations.len(), classes[1].field_annotations[0].len()), (Some("La;"), Some("\"b.java\""), 0, 1, 0));
        assert_eq!((classes[0].fields.len(), classes[1].fields.len(), classes[0].methods.len(), classes[1].methods.len()), (1, 1, 1, 1));
        let field_open = parse_all(".class La;\n.field public count:I\n.class Lb;\n.annotation runtime LMeta;\n.end annotation\n").unwrap();
        assert_eq!((field_open[0].annotations.len(), field_open[1].annotations.len(), field_open[1].fields.len()), (0, 1, 0));
    }

    #[test]
    fn multiple_class_errors_name_the_boundary_problem() {
        for (source, line, message) in [
            ("", 1, "missing .class"),
            (".super Ljava/lang/Object;\n", 1, ".class must come before .super"),
            (".class La;\n.class La;\n", 2, "duplicate .class La; in this file"),
            (".class La;\n.class Lb;\n.class La;\n", 3, "duplicate .class La; in this file"),
            (".class La;\n.class\n", 2, ".class needs a type"),
            (".class La;\n.class Lbad\n", 2, "malformed .class descriptor 'Lbad', expected a class descriptor like Lpackage/Name;"),
            (".class La;\n.method public f()V\n.class Lb;\n.end method\n", 3, ".class inside .method, unterminated .method"),
            (".class La;\n.annotation runtime LMeta;\n.class Lb;\n.end annotation\n", 3, ".class inside annotation, unterminated annotation LMeta; started at line 2"),
            (".class La;\n.method public f()V\n.registers 1\n:data\n.array-data 1\n.class Lb;\n.end array-data\n.end method\n", 6, "unterminated payload .array-data :data started at line 5"),
            (".class La;\n.method public f(I)V\n.param p0\n.annotation runtime LMeta;\n.end annotation\n.class Lb;\n.end param\n.end method\n", 6, "unterminated .param started at line 3, expected .end param"),
        ] {
            let error = parse_all(source).unwrap_err();
            assert_eq!((error.line, error.message.as_str()), (line, message), "{source}");
        }
        let param = parse_all(".class La;\n.method public f(I)V\n.param p0, \"value\"\n.registers 2\nreturn-void\n.end method\n.class Lb;\n.method public g(I)V\n.param p0\n.annotation runtime LMeta;\n.end annotation\n.end param\n.registers 2\nreturn-void\n.end method\n").unwrap();
        assert_eq!((param[0].methods[0].params.len(), param[0].methods[0].params[0].annotations.len()), (1, 0));
        assert_eq!((param[1].methods[0].params.len(), param[1].methods[0].params[0].annotations.len()), (1, 1));
    }

    #[test]
    fn class_amplification_budget_boundary_and_split_cumulative() {
        // Exact math: the measured 100k tiny-class source was
        // 1,588,890 bytes, so its budget admits 75,470 classes
        // at the 896 byte charge and refuses the next one.
        assert_eq!(amplification_budget(1_588_890), 67_621_696);
        assert_eq!(67_621_696 / CLASS_MATERIALIZED_BYTES, 75_470);
        // Boundary cheaply: exactly two charges pass, third fails by name.
        let mut charged = 0;
        let budget = 2 * CLASS_MATERIALIZED_BYTES;
        assert_eq!(parse_all_charged(".class La;\n.class Lb;\n", &mut charged, budget).unwrap().len(), 2);
        assert_eq!(charged, budget);
        // Split across units cannot dodge: the same charge
        // carries into the next parse and fails there.
        let error = parse_all_charged(".class Lc;\n", &mut charged, budget).unwrap_err();
        assert_eq!((error.line, error.message.as_str()), (1, "smali classes materialized size exceeds amplification budget 1792"));
        // Legit classes sit far under the default budget.
        assert_eq!(parse_all(".class public La;\n.super Ljava/lang/Object;\n.field public count:I\n.method public static f()V\n.registers 1\nreturn-void\n.end method\n").unwrap().len(), 1);
    }

    #[test]
    fn unknown_directive_fails_visibly() {
        assert!(parse_one(".class LHello;\n.param p0\n").is_err());
    }


    #[test]
    fn access_flag_bit_sharing_traps_are_pinned() {
        // Named trap for cut 4: bridge and volatile share 0x40,
        // varargs and transient share 0x80. A bit-mask validity
        // check would accept every row below; context must win.
        for (source, message) in [
            (".class Lx;\n.field public bridge count:I\n", "access flag 'bridge' is not valid on .field"),
            (".class Lx;\n.method public volatile f()V\n.registers 1\nreturn-void\n.end method\n", "access flag 'volatile' is not valid on .method"),
            (".class Lx;\n.field public varargs count:I\n", "access flag 'varargs' is not valid on .field"),
            (".class Lx;\n.method public transient f()V\n.registers 1\nreturn-void\n.end method\n", "access flag 'transient' is not valid on .method"),
            (".class bridge Lx;\n", "access flag 'bridge' is not valid on .class"),
            (".class volatile Lx;\n", "access flag 'volatile' is not valid on .class"),
        ] {
            assert_eq!(parse_one(source).unwrap_err().message, message, "{source}");
        }
    }

    #[test]
    fn access_flag_error_precedence_is_pinned() {
        for (source, message) in [
            (".class bogus public public Lx;\n", "unknown access flag 'bogus' on .class"),
            (".class Lx;\n.field bridge bridge count:I\n", "access flag 'bridge' is not valid on .field"),
            (".class public public bogus Lx;\n", "duplicate access flag 'public' on .class"),
            (".class protected private public Lx;\n", "conflicting access flags 'public' and 'private' on .class"),
            (".class abstract final Lx;\n", "conflicting access flags 'final' and 'abstract' on .class"),
            (".class Lx;\n.method public strictfp native f()V\n.registers 1\nreturn-void\n.end method\n", "conflicting access flags 'native' and 'strictfp' on .method"),
            (".class Lx;\n.field volatile final count:I\n", "conflicting access flags 'final' and 'volatile' on .field"),
        ] {
            assert_eq!(parse_one(source).unwrap_err().message, message, "{source}");
        }
    }

    #[test]
    fn descriptor_scanner_edges_are_pinned() {
        for ty in ["Z", "B", "C", "S", "I", "J", "F", "D", "Ljava/lang/String;", "[[I", "[Ljava/lang/String;"] {
            assert_eq!(descriptor_end(ty, false), Some(ty.len()), "{ty}");
        }
        assert_eq!(descriptor_end("V", true), Some(1));
        assert_eq!(descriptor_end("V", false), None);
        assert_eq!(descriptor_end("[V", true), None);
        let deep = format!("{}I", "[".repeat(255));
        assert_eq!(descriptor_end(&deep, false), Some(256));
        assert_eq!(descriptor_end(&format!("{}I", "[".repeat(256)), false), None);
        for ty in ["X", "L;", "Ljava.lang.String;", "Lx", "", "["] {
            assert_eq!(descriptor_end(ty, false), None, "{ty}");
        }
        // Named gap: generic text scans as a class descriptor
        // today, angle brackets are not rejected in the name.
        assert_eq!(descriptor_end("Ljava/util/List<Ljava/lang/String;>;", false), Some(34));
        // Generic signatures are not descriptors and must not
        // route through this scanner: .local keeps one verbatim.
        let class = parse_one(".class Lx;\n.method public static f()V\n.registers 1\n.local v0, \"items\":Ljava/util/List;, \"Ljava/util/List<Ljava/lang/String;>;\"\nnop\n.end local v0\nreturn-void\n.end method\n").unwrap();
        assert_eq!(class.methods[0].debug_locals[0].signature.as_deref(), Some("\"Ljava/util/List<Ljava/lang/String;>;\""));
        for (source, message) in [
            (".class Lx;\n.method public f(X)V\n.registers 1\nreturn-void\n.end method\n", "malformed .method descriptor 'f(X)V', expected name(<parameter types>)<return type>"),
            (".class Lx;\n.method public f(V)V\n.registers 1\nreturn-void\n.end method\n", "malformed .method descriptor 'f(V)V', expected name(<parameter types>)<return type>"),
            (".class Lx;\n.field public x:L;\n", "malformed .field descriptor 'L;', expected a type descriptor"),
            (".class Lx;\n.field public x:Ljava.lang.String;\n", "malformed .field descriptor 'Ljava.lang.String;', expected a type descriptor"),
        ] {
            assert_eq!(parse_one(source).unwrap_err().message, message, "{source}");
        }
        let deep_field = format!(".class Lx;\n.field public x:{}I\n", "[".repeat(256));
        assert!(parse_one(&deep_field).unwrap_err().message.starts_with("malformed .field descriptor '"));
        let ok_field = format!(".class Lx;\n.field public x:{}I\n", "[".repeat(255));
        assert!(parse_one(&ok_field).is_ok());
    }

    #[test]
    fn escape_validation_edges_are_pinned() {
        assert!(check_string_token(r#""\b\f\t\n\r\"\'\\A""#, 3).is_ok());
        assert!(check_string_token(r#""\ud800""#, 3).is_err());
        assert!(check_string_token(r#""\101""#, 3).is_ok());
        assert!(check_string_token(r#""\ud83d\ude00""#, 3).is_ok());
        for (text, message) in [
            (r#""\q""#, r#"malformed string escape in "\q": bad escape in literal "\q""#),
            (r#""\x41""#, r#"malformed string escape in "\x41": bad escape in literal "\x41""#),
            ("abc", "malformed string abc, expected a quoted string"),
        ] {
            let err = check_string_token(text, 3).unwrap_err();
            assert_eq!((err.line, err.message.as_str()), (3, message), "{text}");
        }
        let err = check_string_token("\"abc\\\"", 3).unwrap_err();
        assert!(err.message.contains("malformed string escape"), "{}", err.message);
        assert_eq!(char_literal(r"'\b'").unwrap(), 8);
        assert_eq!(char_literal(r"'\f'").unwrap(), 12);
        assert_eq!(char_literal(r"'A'").unwrap(), 65);
        assert!(char_literal(r"'\u41'").is_err());
        assert!(char_literal(r"'\ud800'").is_err());
        assert!(char_literal(r"'\q'").is_err());
        let long = format!("\"{}\"", r"\n".repeat(10_000));
        assert!(check_string_token(&long, 1).is_ok());
    }

    #[test]
    fn escapes_and_duplicate_class_directives() {
        assert_eq!(unescape(r#""\b\f\101\0\ud83d\ude00""#).unwrap(), "\u{8}\u{c}A\0\u{1f600}");
        assert_eq!(char_literal(r"'\b'").unwrap(), 8);
        assert_eq!(char_literal(r"'\f'").unwrap(), 12);
        assert_eq!(char_literal(r"'\101'").unwrap(), 65);
        assert!(unescape(r#""\ud83d x""#).unwrap_err().contains("lone high surrogate"));
        assert!(unescape(r#""\ude00""#).unwrap_err().contains("lone low surrogate"));
        assert!(unescape(r#""\q""#).is_err());
        assert_eq!(parse_all(".class Lx;\n.class Ly;\n").unwrap().len(), 2);
        let class = parse_all(".class Lx;\n.class Lx;\n").unwrap_err();
        assert!(class.message.contains("duplicate .class"), "{}", class.message);
        let inline = parse_all(".class Lx;\n.annotation runtime LMeta;\n    items = { .subannotation LInner;\n    .end subannotation\n    }\n.end annotation\n").unwrap();
        assert!(matches!(&inline[0].annotations[0].elements[0].1, AnnotationValue::Array(items) if items.len() == 1));
        let sup = parse_all(".class Lx;\n.super La;\n.super Lb;\n").unwrap_err();
        assert!(sup.message.contains("duplicate .super"), "{}", sup.message);
    }
}
