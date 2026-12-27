//! Smali lexer: one token authority. Every token carries its
//! classification and source span; literal grammar (numbers,
//! string escapes, char literals) lives here, the parser owns
//! grammar, lowering owns IR. Strict by name: malformed numbers,
//! unterminated or badly escaped string/char literals, and raw
//! control characters fail at the exact span, never mislex.

/// Source span: 1-based line and character columns, end column
/// exclusive, plus byte offsets into the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub line: u32,
    pub col: u32,
    pub end_col: u32,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Directive,
    Label,
    Register,
    String,
    Char,
    Integer,
    Float,
    Descriptor,
    Reference,
    Word,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub text: String,
    pub span: Span,
}

impl Token {
    /// Token rebuilt by the parser from split parts; classification
    /// still comes from the one central table.
    pub fn synthetic(text: String, line: u32) -> Token {
        let kind = classify(&text);
        Token { kind, text, span: Span { line, col: 0, end_col: 0, start: 0, end: 0 } }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexError {
    pub span: Span,
    pub message: String,
}

/// Number grammar, the only definition: optional sign, hex or
/// decimal integer with optional t/s/c/L/l suffix, decimal float
/// with optional f/F suffix, Infinity and NaN. Returns the kind
/// for a well-formed number, None for a non-number, and Err for a
/// numeric-looking token that breaks the grammar.
pub(super) fn number_kind(text: &str) -> Result<Option<TokenKind>, ()> {
    let core = text.strip_prefix(['-', '+']).unwrap_or(text);
    if matches!(core, "Infinity" | "NaN" | "Infinityf" | "InfinityF" | "NaNf" | "NaNF") { return Ok(Some(TokenKind::Float)); }
    let digit_start = core.as_bytes().first().is_some_and(u8::is_ascii_digit)
        || (core.starts_with('.') && core.as_bytes().get(1).is_some_and(u8::is_ascii_digit));
    if !digit_start { return Ok(None); }
    let (body, suffix) = match core.chars().last() {
        Some(last @ ('t' | 's' | 'c' | 'L' | 'l' | 'f' | 'F')) if !core.starts_with("0x") || !matches!(last, 'f' | 'F') => (&core[..core.len() - 1], Some(last)),
        _ => (core, None),
    };
    if let Some(hex) = body.strip_prefix("0x") {
        let ok = !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit());
        return if ok && !matches!(suffix, Some('f' | 'F')) { Ok(Some(TokenKind::Integer)) } else { Err(()) };
    }
    let (mantissa, exponent) = match body.find(['e', 'E']) {
        Some(at) => (&body[..at], Some(&body[at + 1..])),
        None => (body, None),
    };
    let exponent_ok = exponent.is_none_or(|exp| {
        let digits = exp.strip_prefix(['-', '+']).unwrap_or(exp);
        !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
    });
    let (whole, fraction) = match mantissa.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (mantissa, None),
    };
    let digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    let mantissa_ok = digits(whole) && fraction.is_none_or(digits)
        && !(whole.is_empty() && fraction.is_none_or(str::is_empty));
    if !mantissa_ok || !exponent_ok { return Err(()); }
    let float_shape = fraction.is_some() || exponent.is_some();
    match suffix {
        Some('f' | 'F') => Ok(Some(TokenKind::Float)),
        Some(_) if float_shape => Err(()),
        _ if float_shape => Ok(Some(TokenKind::Float)),
        _ => Ok(Some(TokenKind::Integer)),
    }
}

/// One classification table for every token shape the parser and
/// lowering consume. Shape only: the parser still validates
/// descriptors, references, and registers strictly by context.
pub fn classify(text: &str) -> TokenKind {
    if text.len() >= 2 && text.starts_with('"') && text.ends_with('"') { return TokenKind::String; }
    if text.len() >= 2 && text.starts_with('\'') && text.ends_with('\'') { return TokenKind::Char; }
    if let Ok(Some(kind)) = number_kind(text) { return kind; }
    if text.starts_with('.') && text.as_bytes().get(1).is_some_and(u8::is_ascii_alphabetic) { return TokenKind::Directive; }
    if text.len() > 1 && text.starts_with(':') && !text.contains([';', '/', '(', ')']) { return TokenKind::Label; }
    if text.len() > 1 && matches!(text.as_bytes()[0], b'v' | b'p') && text[1..].bytes().all(|b| b.is_ascii_digit()) { return TokenKind::Register; }
    if text.contains(";->") { return TokenKind::Reference; }
    if (text.starts_with('L') && text.ends_with(';')) || text.starts_with('[') { return TokenKind::Descriptor; }
    TokenKind::Word
}

struct Scanner<'a> {
    chars: std::iter::Peekable<std::str::CharIndices<'a>>,
    source: &'a str,
    line: u32,
    col: u32,
}

impl Scanner<'_> {
    fn bump(&mut self) -> Option<(usize, char)> {
        let (at, ch) = self.chars.next()?;
        if ch == '\n' || ch == '\r' { self.line += 1; self.col = 1; } else { self.col += 1; }
        Some((at, ch))
    }

    fn span(&self, line: u32, col: u32, start: usize, end: usize) -> Span {
        Span { line, col, end_col: self.col, start, end }
    }

    fn error(&self, line: u32, col: u32, start: usize, end: usize, message: String) -> LexError {
        LexError { span: self.span(line, col, start, end), message }
    }
}

pub fn lex(source: &str) -> Result<Vec<Vec<Token>>, LexError> {
    let mut scanner = Scanner { chars: source.char_indices().peekable(), source, line: 1, col: 1 };
    if source.starts_with('\u{feff}') { scanner.bump(); }
    let mut lines = Vec::new();
    let mut tokens = Vec::new();
    while let Some(&(at, ch)) = scanner.chars.peek() {
        let (line, col) = (scanner.line, scanner.col);
        match ch {
            '\n' | '\r' => {
                scanner.bump();
                if ch == '\r' && scanner.chars.peek().is_some_and(|&(_, next)| next == '\n') { scanner.chars.next(); }
                if !tokens.is_empty() { lines.push(std::mem::take(&mut tokens)); }
            }
            ' ' | '\t' | '\x0c' | ',' => { scanner.bump(); }
            '#' => {
                while let Some(&(_, next)) = scanner.chars.peek() {
                    if next == '\n' || next == '\r' { break; }
                    if next.is_control() && next != '\t' {
                        return Err(scanner.error(line, col, at, at + next.len_utf8(), format!("control character U+{:04X} in smali source", next as u32)));
                    }
                    scanner.bump();
                }
            }
            '"' | '\'' => {
                let quote = ch;
                scanner.bump();
                let mut closed = false;
                while let Some(&(_, inner)) = scanner.chars.peek() {
                    if inner == '\n' || inner == '\r' { break; }
                    scanner.bump();
                    if inner == '\\' {
                        match scanner.chars.peek() {
                            Some(&(_, escaped)) if escaped != '\n' && escaped != '\r' => { scanner.bump(); }
                            _ => break,
                        }
                    } else if inner == quote {
                        closed = true;
                        break;
                    } else if inner.is_control() && inner != '\t' {
                        return Err(scanner.error(line, col, at, at + inner.len_utf8(), format!("control character U+{:04X} in smali source", inner as u32)));
                    }
                }
                let end = scanner.chars.peek().map_or(source.len(), |&(next, _)| next);
                let text = &source[at..end];
                if !closed {
                    let what = if quote == '"' { "string" } else { "char literal" };
                    return Err(scanner.error(line, col, at, end, format!("unterminated {what}")));
                }
                let valid = if quote == '"' { unescape(text).map(|_| ()).map_err(|e| format!("malformed string escape in {text}: {e}")) } else { char_literal(text).map(|_| ()) };
                if let Err(message) = valid {
                    return Err(scanner.error(line, col, at, end, message));
                }
                tokens.push(Token { kind: classify(text), text: text.to_string(), span: scanner.span(line, col, at, end) });
            }
            _ if ch.is_control() => {
                return Err(scanner.error(line, col, at, at + ch.len_utf8(), format!("control character U+{:04X} in smali source", ch as u32)));
            }
            _ => {
                while let Some(&(_, next)) = scanner.chars.peek() {
                    if matches!(next, ' ' | '\t' | '\x0c' | ',' | '#' | '\n' | '\r') { break; }
                    if next.is_control() {
                        return Err(scanner.error(line, col, at, at + next.len_utf8(), format!("control character U+{:04X} in smali source", next as u32)));
                    }
                    scanner.bump();
                }
                let end = scanner.chars.peek().map_or(source.len(), |&(next, _)| next);
                let text = &source[at..end];
                if number_kind(text).is_err() {
                    return Err(scanner.error(line, col, at, end, format!("malformed number '{text}'")));
                }
                tokens.push(Token { kind: classify(text), text: text.to_string(), span: scanner.span(line, col, at, end) });
            }
        }
    }
    if !tokens.is_empty() { lines.push(tokens); }
    Ok(lines)
}

// Literal grammar authority: numbers, string escapes, and char
// literals live here with tokenisation; the parser owns grammar
// and lowering owns IR. One escape path, one number path.

pub(super) fn parse_float(core: &str) -> Option<f32> {
    match core { "Infinity" | "+Infinity" => Some(f32::INFINITY), "-Infinity" => Some(f32::NEG_INFINITY), "NaN" => Some(f32::NAN), _ => core.parse().ok() }
}

pub(super) fn parse_double(core: &str) -> Option<f64> {
    match core { "Infinity" | "+Infinity" => Some(f64::INFINITY), "-Infinity" => Some(f64::NEG_INFINITY), "NaN" => Some(f64::NAN), _ => core.parse().ok() }
}

pub(super) fn annotation_int(text: &str) -> Option<i128> {
    let (sign, digits) = match text.strip_prefix('-') { Some(rest) => (-1i128, rest), None => (1, text.strip_prefix('+').unwrap_or(text)) };
    let value = match digits.strip_prefix("0x") { Some(hex) => i128::from_str_radix(hex, 16).ok()?, None => digits.parse::<i128>().ok()? };
    Some(sign * value)
}

/// One escape path for string and char literals, shared with lowering.
/// Returns one UTF-16 code unit; string decoding joins surrogate pairs.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_commas_and_strings() {
        let lines = lex("const-string v0, \"a # b\" # note\nreturn-void\n").unwrap();
        assert_eq!(lines[0][2].text, "\"a # b\"");
        assert_eq!(lines[0][2].kind, TokenKind::String);
        assert_eq!(lines[1][0].span.line, 2);
    }

    #[test]
    fn classification_is_central() {
        for (text, kind) in [
            (".class", TokenKind::Directive), (":cond_0", TokenKind::Label), ("v12", TokenKind::Register),
            ("p0", TokenKind::Register), ("\"hi\"", TokenKind::String), ("'a'", TokenKind::Char),
            ("0x7f", TokenKind::Integer), ("-42L", TokenKind::Integer), ("97c", TokenKind::Integer),
            ("1.5f", TokenKind::Float), ("1e3", TokenKind::Float), (".5", TokenKind::Float),
            ("-Infinity", TokenKind::Float), ("NaN", TokenKind::Float),
            ("Ljava/lang/String;", TokenKind::Descriptor), ("[I", TokenKind::Descriptor),
            ("Lx;->m()V", TokenKind::Reference), ("const/4", TokenKind::Word), ("{v0", TokenKind::Word),
            ("..", TokenKind::Word), ("->", TokenKind::Word), (":Ljava/lang/String;", TokenKind::Word),
        ] {
            assert_eq!(classify(text), kind, "{text}");
        }
    }

    #[test]
    fn spans_are_exact() {
        let source = "\u{feff}.class public Lx;\r\n    const-string v0, \"é\"\rreturn-void";
        let lines = lex(source).unwrap();
        assert_eq!(lines[0][0].span, Span { line: 1, col: 2, end_col: 8, start: 3, end: 9 });
        let string = &lines[1][2];
        assert_eq!((string.span.line, string.span.col, string.span.end_col), (2, 22, 25));
        assert_eq!(&source[string.span.start..string.span.end], "\"é\"");
        assert_eq!(lines[2][0].span.line, 3);
    }

    #[test]
    fn char_literals_lex_whole() {
        let lines = lex("const/4 v0, ' ' # note\nconst/4 v1, ','\nconst/4 v2, '#'\nconst/4 v3, '\\''\n").unwrap();
        let chars: Vec<&str> = lines.iter().map(|line| line[2].text.as_str()).collect();
        assert_eq!(chars, ["' '", "','", "'#'", "'\\''"]);
        assert!(lines.iter().all(|line| line[2].kind == TokenKind::Char));
    }

    #[test]
    fn malformed_literals_fail_at_span() {
        for (source, needle) in [
            ("const-string v0, \"x", "unterminated string"),
            ("const/4 v0, 'x", "unterminated char literal"),
            ("const/4 v0, 'ab'", "bad char literal"),
            ("const-string v0, \"\\q\"", "bad escape"),
            ("const/4 v0, 0x", "malformed number '0x'"),
            ("const/4 v0, 1.2.3", "malformed number '1.2.3'"),
            ("const/4 v0, 12abc", "malformed number '12abc'"),
            ("const/4 v0, 1e", "malformed number '1e'"),
            ("const/4 v0, 0b10", "malformed number '0b10'"),
            ("const/4 v0, 1_000", "malformed number '1_000'"),
            (".class public Lx;\u{0}", "control character U+0000"),
        ] {
            let error = lex(source).unwrap_err();
            assert!(error.message.contains(needle), "{source}: {}", error.message);
            assert_eq!(error.span.line, 1, "{source}");
            assert!(error.span.col > 1, "{source}");
        }
    }

    #[test]
    fn adjacency_keeps_both_tokens() {
        let lines = lex(".local v0, \"name\":Ljava/lang/String;\n").unwrap();
        let texts: Vec<&str> = lines[0].iter().map(|token| token.text.as_str()).collect();
        assert_eq!(texts, [".local", "v0", "\"name\"", ":Ljava/lang/String;"]);
        assert_eq!(lines[0][2].span.end, lines[0][3].span.start);
    }
}
