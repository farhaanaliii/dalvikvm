use crate::native::common::{char_array_arg, format_arg, string_arg, to_i8_vec};
use crate::native::context::NativeContext;
use crate::vm::{ArrayData, DalvikObject};

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    let clean = ctx.class.trim_matches(['L', ';']);
    match (clean, ctx.method) {
        ("java/lang/StringBuilder", "<init>") => {
            let this_id = ctx.arg(0);
            let init_str = if ctx.args.len() > 1 {
                let str_id = ctx.args[1];
                ctx.vm.heap.get_string(str_id).unwrap_or("").to_string()
            } else {
                String::new()
            };
            let str_id = ctx.vm.heap.alloc_string(&init_str);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), str_id);
            }
            Some(ctx.ok_void())
        }
        ("java/lang/StringBuilder", "append") => {
            let this_id = ctx.arg(0);
            let rest_args = if ctx.args.len() > 1 { &ctx.args[1..] } else { &[] };
            let append_str = format_arg(ctx.vm, ctx.shorty, rest_args);

            let mut current = String::new();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&str_id) = fields.get("value") {
                    if let Some(s) = ctx.vm.heap.get_string(str_id) {
                        current = s.to_string();
                    }
                }
            }
            current.push_str(&append_str);
            let new_str_id = ctx.vm.heap.alloc_string(&current);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), new_str_id);
            }
            Some(ctx.ok_val(this_id as u64))
        }
        ("java/lang/StringBuilder", "toString") => {
            let this_id = ctx.arg(0);
            let mut result_id = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&str_id) = fields.get("value") {
                    result_id = str_id;
                }
            }
            if result_id == 0 {
                result_id = ctx.vm.heap.alloc_string("");
            }
            Some(ctx.ok_val(result_id as u64))
        }

        ("java/lang/String", "<init>") => {
            let this_id = ctx.arg(0);
            let init_str = match ctx.args.len() {
                1 => String::new(),
                2 => string_arg(ctx.vm, ctx.args[1]),
                4 => {
                    let chars = char_array_arg(ctx.vm, ctx.args[1]);
                    let offset = ctx.args[2] as usize;
                    let count = ctx.args[3] as usize;
                    chars
                        .into_iter()
                        .skip(offset)
                        .take(count)
                        .map(|c| char::from_u32(c as u32).unwrap_or('\u{FFFD}'))
                        .collect()
                }
                _ => String::new(),
            };
            let str_id = ctx.vm.heap.alloc_string(&init_str);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), str_id);
            }
            Some(ctx.ok_void())
        }
        ("java/lang/String", "valueOf") => {
            let text = format_arg(ctx.vm, ctx.shorty, ctx.args);
            let id = ctx.vm.heap.alloc_string(&text);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/String", "length") => {
            let this_id = ctx.arg(0);
            let len = ctx.vm.heap.get_string(this_id).map(|s| s.len()).unwrap_or(0);
            Some(ctx.ok_val(len as u64))
        }
        ("java/lang/String", "charAt") => {
            let this_id = ctx.arg(0);
            let idx = ctx.arg(1) as usize;
            let ch = ctx
                .vm
                .heap
                .get_string(this_id)
                .and_then(|s| s.chars().nth(idx))
                .unwrap_or('\0') as u32;
            Some(ctx.ok_val(ch as u64))
        }
        ("java/lang/String", "codePointAt") => {
            let this_id = ctx.arg(0);
            let idx = ctx.arg(1) as usize;
            let cp = ctx
                .vm
                .heap
                .get_string(this_id)
                .and_then(|s| s.chars().nth(idx))
                .map(|c| c as u32)
                .unwrap_or(0);
            Some(ctx.ok_val(cp as u64))
        }
        ("java/lang/String", "equals") => {
            let a_id = ctx.arg(0);
            let b_id = ctx.arg(1);
            let eq = match (ctx.vm.heap.get_string(a_id), ctx.vm.heap.get_string(b_id)) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            };
            Some(ctx.ok_bool(eq))
        }
        ("java/lang/String", "hashCode") => {
            let this_id = ctx.arg(0);
            let h = match ctx.vm.heap.get_string(this_id) {
                Some(s) => {
                    let mut hash: i32 = 0;
                    for ch in s.encode_utf16() {
                        hash = hash.wrapping_mul(31).wrapping_add(ch as i32);
                    }
                    hash as u32
                }
                None => 0,
            };
            Some(ctx.ok_val(h as u64))
        }
        ("java/lang/String", "isEmpty") => {
            let this_id = ctx.arg(0);
            let empty = ctx
                .vm
                .heap
                .get_string(this_id)
                .map(|s| s.is_empty())
                .unwrap_or(true);
            Some(ctx.ok_bool(empty))
        }
        ("java/lang/String", "startsWith") => {
            let this_id = ctx.arg(0);
            let prefix_id = ctx.arg(1);
            let matches = match (
                ctx.vm.heap.get_string(this_id),
                ctx.vm.heap.get_string(prefix_id),
            ) {
                (Some(s), Some(pre)) => s.starts_with(pre),
                _ => false,
            };
            Some(ctx.ok_bool(matches))
        }
        ("java/lang/String", "endsWith") => {
            let this_id = ctx.arg(0);
            let suffix_id = ctx.arg(1);
            let matches = match (
                ctx.vm.heap.get_string(this_id),
                ctx.vm.heap.get_string(suffix_id),
            ) {
                (Some(s), Some(suf)) => s.ends_with(suf),
                _ => false,
            };
            Some(ctx.ok_bool(matches))
        }
        ("java/lang/String", "substring") => {
            let this_id = ctx.arg(0);
            let start = ctx.arg(1) as usize;
            let end = if ctx.args.len() > 2 {
                ctx.args[2] as usize
            } else {
                usize::MAX
            };
            let sub = match ctx.vm.heap.get_string(this_id) {
                Some(s) => {
                    let chars: Vec<char> = s.chars().collect();
                    let end_clamped = end.min(chars.len());
                    if start <= end_clamped {
                        chars[start..end_clamped].iter().collect()
                    } else {
                        String::new()
                    }
                }
                None => String::new(),
            };
            let id = ctx.vm.heap.alloc_string(&sub);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/String", "getBytes") => {
            let this_id = ctx.arg(0);
            let bytes = to_i8_vec(ctx.vm.heap.get_string(this_id).unwrap_or("").as_bytes());
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "B".to_string(),
                data: ArrayData::Byte(bytes),
            });
            Some(ctx.ok_val(arr_id as u64))
        }
        ("java/lang/String", "trim") => {
            let this_id = ctx.arg(0);
            let trimmed = ctx
                .vm
                .heap
                .get_string(this_id)
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            let id = ctx.vm.heap.alloc_string(&trimmed);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/String", "toLowerCase") => {
            let this_id = ctx.arg(0);
            let lower = ctx
                .vm
                .heap
                .get_string(this_id)
                .map(|s| s.to_lowercase())
                .unwrap_or_default();
            let id = ctx.vm.heap.alloc_string(&lower);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/String", "toUpperCase") => {
            let this_id = ctx.arg(0);
            let upper = ctx
                .vm
                .heap
                .get_string(this_id)
                .map(|s| s.to_uppercase())
                .unwrap_or_default();
            let id = ctx.vm.heap.alloc_string(&upper);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/String", "replace") => {
            let this_id = ctx.arg(0);
            let from_id = ctx.arg(1);
            let to_id = ctx.arg(2);
            let res = if let Some(s) = ctx.vm.heap.get_string(this_id) {
                let is_char_overload = ctx.shorty.chars().nth(2) == Some('C');
                let from_str = if is_char_overload {
                    char::from_u32(from_id).map(|c| c.to_string()).unwrap_or_default()
                } else {
                    ctx.vm.heap.get_string(from_id).unwrap_or("").to_string()
                };
                let to_str = if is_char_overload {
                    char::from_u32(to_id).map(|c| c.to_string()).unwrap_or_default()
                } else {
                    ctx.vm.heap.get_string(to_id).unwrap_or("").to_string()
                };
                s.replace(from_str.as_str(), to_str.as_str())
            } else {
                String::new()
            };
            let id = ctx.vm.heap.alloc_string(&res);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/String", "replaceAll") => {
            let this_id = ctx.arg(0);
            let pattern_id = ctx.arg(1);
            let replacement_id = ctx.arg(2);
            let res = match (
                ctx.vm.heap.get_string(this_id),
                ctx.vm.heap.get_string(pattern_id),
            ) {
                (Some(s), Some(pattern)) => {
                    let replacement = ctx.vm.heap.get_string(replacement_id).unwrap_or("");
                    match regex::Regex::new(pattern) {
                        Ok(re) => re.replace_all(s, replacement).into_owned(),
                        Err(_) => s.to_string(),
                    }
                }
                _ => String::new(),
            };
            let id = ctx.vm.heap.alloc_string(&res);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/String", "indexOf") => {
            let this_id = ctx.arg(0);
            let target_id = ctx.arg(1);
            let start_pos = ctx.arg(2) as usize;
            let s = ctx.vm.heap.get_string(this_id).unwrap_or("");
            let is_string_arg = ctx.shorty.as_bytes().get(1).copied() == Some(b'L');
            let sub: std::borrow::Cow<str> = if is_string_arg {
                ctx.vm
                    .heap
                    .get_string(target_id)
                    .map(std::borrow::Cow::Borrowed)
                    .unwrap_or(std::borrow::Cow::Borrowed(""))
            } else {
                std::borrow::Cow::Owned(
                    char::from_u32(target_id).map(|c| c.to_string()).unwrap_or_default(),
                )
            };
            let idx = if start_pos <= s.len() {
                s[start_pos..].find(sub.as_ref()).map(|i| (i + start_pos) as i32).unwrap_or(-1)
            } else {
                -1
            };
            Some(ctx.ok_val(idx as u32 as u64))
        }
        ("java/lang/String", "lastIndexOf") => {
            let this_id = ctx.arg(0);
            let target_id = ctx.arg(1);
            let s = ctx.vm.heap.get_string(this_id).unwrap_or("");
            let is_string_arg = ctx.shorty.as_bytes().get(1).copied() == Some(b'L');
            let sub: std::borrow::Cow<str> = if is_string_arg {
                ctx.vm
                    .heap
                    .get_string(target_id)
                    .map(std::borrow::Cow::Borrowed)
                    .unwrap_or(std::borrow::Cow::Borrowed(""))
            } else {
                std::borrow::Cow::Owned(
                    char::from_u32(target_id).map(|c| c.to_string()).unwrap_or_default(),
                )
            };
            let idx = s.rfind(sub.as_ref()).map(|i| i as i32).unwrap_or(-1);
            Some(ctx.ok_val(idx as u32 as u64))
        }
        ("java/lang/String", "contains") => {
            let this_id = ctx.arg(0);
            let target_id = ctx.arg(1);
            let s = ctx.vm.heap.get_string(this_id).unwrap_or("");
            let target = ctx.vm.heap.get_string(target_id).unwrap_or("");
            Some(ctx.ok_bool(s.contains(target)))
        }
        ("java/lang/String", "equalsIgnoreCase") => {
            let a_id = ctx.arg(0);
            let b_id = ctx.arg(1);
            let eq = match (ctx.vm.heap.get_string(a_id), ctx.vm.heap.get_string(b_id)) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                _ => false,
            };
            Some(ctx.ok_bool(eq))
        }
        ("java/lang/String", "compareTo") => {
            let a_id = ctx.arg(0);
            let b_id = ctx.arg(1);
            let cmp = match (ctx.vm.heap.get_string(a_id), ctx.vm.heap.get_string(b_id)) {
                (Some(a), Some(b)) => a.cmp(b) as i32,
                _ => 0,
            };
            Some(ctx.ok_val(cmp as u32 as u64))
        }
        ("java/lang/String", "split") => {
            let this_id = ctx.arg(0);
            let delim_id = ctx.arg(1);
            let s = ctx.vm.heap.get_string(this_id).unwrap_or("").to_string();
            let delim = ctx.vm.heap.get_string(delim_id).unwrap_or("");
            let parts: Vec<&str> = if delim.is_empty() {
                vec![&s[..]]
            } else {
                s.split(delim).collect()
            };
            let mut obj_ids = Vec::with_capacity(parts.len());
            for p in parts {
                obj_ids.push(ctx.vm.heap.alloc_string(p));
            }
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "Ljava/lang/String;".to_string(),
                data: ArrayData::Object(obj_ids),
            });
            Some(ctx.ok_val(arr_id as u64))
        }
        ("java/lang/String", "toCharArray") => {
            let this_id = ctx.arg(0);
            let s = ctx.vm.heap.get_string(this_id).unwrap_or("");
            let chars: Vec<u16> = s.encode_utf16().collect();
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "C".to_string(),
                data: ArrayData::Char(chars),
            });
            Some(ctx.ok_val(arr_id as u64))
        }
        _ => None,
    }
}
