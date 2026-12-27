#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub text: String,
    pub line: u32,
    pub col: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexError {
    pub line: u32,
    pub col: u32,
    pub message: String,
}

pub fn lex(source: &str) -> Result<Vec<Vec<Token>>, LexError> {
    let mut lines = Vec::new();

    for (index, raw) in source.lines().enumerate() {
        let line_no = index as u32 + 1;
        let mut tokens = Vec::new();
        let mut chars = raw.char_indices().peekable();

        while let Some((col, ch)) = chars.next() {
            if ch.is_whitespace() || ch == ',' {
                continue;
            }

            if ch == '#' {
                break;
            }

            if ch == '"' {
                let mut text = String::from("\"");
                let mut closed = false;

                while let Some((_, inner)) = chars.next() {
                    text.push(inner);
                    if inner == '\\' {
                        if let Some((_, escaped)) = chars.next() {
                            text.push(escaped);
                        }
                    } else if inner == '"' {
                        closed = true;
                        break;
                    }
                }

                if !closed {
                    return Err(LexError {
                        line: line_no,
                        col: col as u32 + 1,
                        message: "unterminated string".into(),
                    });
                }

                tokens.push(Token {
                    text,
                    line: line_no,
                    col: col as u32 + 1,
                });
                continue;
            }

            let mut text = String::from(ch);
            while let Some(&(_, next)) = chars.peek() {
                if next.is_whitespace() || next == ',' || next == '#' {
                    break;
                }
                text.push(next);
                chars.next();
            }

            tokens.push(Token {
                text,
                line: line_no,
                col: col as u32 + 1,
            });
        }

        if !tokens.is_empty() {
            lines.push(tokens);
        }
    }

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
        assert_eq!(lines[1][0].line, 2);
    }

    #[test]
    fn unterminated_string_is_error() {
        assert_eq!(lex("const-string v0, \"x").unwrap_err().line, 1);
    }
}
