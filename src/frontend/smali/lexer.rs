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

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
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
