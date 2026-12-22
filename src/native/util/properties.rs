use super::*;
pub(super) fn properties_unescape(chars: &[char]) -> Result<String, String> {
    let mut out = String::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        if c != '\\' {
            out.push(c);
            continue;
        }
        if i >= chars.len() {
            break;
        }
        let e = chars[i];
        i += 1;
        match e {
            't' => out.push('\t'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            'f' => out.push('\u{c}'),
            'u' => {
                while i < chars.len() && chars[i] == 'u' {
                    i += 1;
                }

                if i + 4 > chars.len() {
                    return Err("java.lang.IllegalArgumentException: Malformed \\uxxxx encoding.".to_string());
                }

                let hex: String = chars[i..i + 4].iter().collect();
                let code = u32::from_str_radix(&hex, 16).map_err(|_| "java.lang.IllegalArgumentException: Malformed \\uxxxx encoding.".to_string())?;
                i += 4;
                out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
            }

            _ => out.push(e),
        }
    }

    Ok(out)
}

pub(super) fn parse_properties_line(line: &str) -> Result<(String, String), String> {
    let chars: Vec<char> = line.chars().collect();
    let limit = chars.len();
    let mut key_len = limit;
    let mut value_start = limit;
    let mut has_sep = false;
    let mut preceding_backslash = false;
    let mut i = 0;

    while i < limit {
        let c = chars[i];
        if (c == '=' || c == ':') && !preceding_backslash {
            key_len = i;
            value_start = i + 1;
            has_sep = true;
            break;
        }

        if (c == ' ' || c == '\t' || c == '\u{c}') && !preceding_backslash {
            key_len = i;
            value_start = i + 1;
            break;
        }

        if c == '\\' {
            preceding_backslash = !preceding_backslash;
        } else {
            preceding_backslash = false;
        }

        i += 1;
        if i == limit {
            key_len = limit;
            value_start = limit;
        }
    }

    while value_start < limit {
        let c = chars[value_start];
        if c != ' ' && c != '\t' && c != '\u{c}' {
            if !has_sep && (c == '=' || c == ':') {
                value_start += 1;
                has_sep = true;
                continue;
            }

            break;
        }

        value_start += 1;
    }

    let mut start = 0;
    while start < key_len && (chars[start] == ' ' || chars[start] == '\t' || chars[start] == '\u{c}') {
        start += 1;
    }

    let key = properties_unescape(&chars[start..key_len])?;
    let value = properties_unescape(&chars[value_start..limit])?;
    Ok((key, value))
}

// Cold path with two call sites in the giant util invoke match.
// Inlining it back into that match bloats the hot function and
// measurably slows unrelated util calls, so keep it out of line.
#[inline(never)]
pub(super) fn parse_bundle_properties(vm: &mut Vm, text: &str, prop_fields: &mut crate::hash::InternalMap<String, u32>) {
    let mut full_line = String::new();
    for raw_line in text.lines() {
        let trimmed = raw_line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
            continue;
        }
        let clean_trimmed = if let Some(stripped) = trimmed.strip_prefix('\\') { stripped.trim_start() } else { trimmed };
        if let Some(rest) = clean_trimmed.strip_suffix('\\') {
            full_line.push_str(rest.trim_end());
            full_line.push('\n');
            continue;
        }
        full_line.push_str(clean_trimmed);
        if let Some((k, v)) = full_line.split_once('=') {
            let v_unescaped = v.trim().replace("\\n", "\n").replace("\\t", "\t");
            let v_id = vm.heap.alloc_string(&v_unescaped);
            prop_fields.insert(k.trim().to_string(), v_id);
        }
        full_line.clear();
    }
}
