use super::*;
pub(super) fn build_java_regex(pattern: &str, flags: u32) -> Result<::regex::Regex, String> {
    let translated = crate::native::common::java_regex_translate(pattern);
    let mut builder = ::regex::RegexBuilder::new(&translated);
    builder.case_insensitive((flags & 0x02) != 0);
    builder.multi_line((flags & 0x08) != 0);
    builder.dot_matches_new_line((flags & 0x20) != 0);
    builder.build().map_err(|e| format!("java.util.regex.PatternSyntaxException: {}", e))
}
pub(super) fn append_to_buffer(vm: &mut Vm, sb_id: u32, addition: &str) {
    let cur = match vm.heap.get(sb_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let vid = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0);
            vm.heap.get_string(vid).map(|s| s.to_string()).unwrap_or_default()
        }
        _ => String::new(),
    };
    let new_id = vm.heap.alloc_string_owned(format!("{}{}", cur, addition));
    set_field(vm, sb_id, crate::vm::FIELD_VALUE, new_id);
}
pub(super) fn get_matcher_regex_and_text(
    vm: &Vm,
    matcher_id: u32,
) -> Result<(::regex::Regex, String), String> {
    let (pattern_id, text_id) = match vm.heap.get(matcher_id) {
        Some(DalvikObject::Instance { fields, .. }) => (
            fields.get(crate::vm::FIELD_PATTERN).copied().unwrap_or(0),
            fields.get("text").copied().unwrap_or(0),
        ),
        _ => return Err("java.lang.NullPointerException".to_string()),
    };
    let (pattern_str, flags) = match vm.heap.get(pattern_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let p_id = fields.get(crate::vm::FIELD_PATTERN).copied().unwrap_or(0);
            let s = vm.heap.get_string(p_id).unwrap_or("").to_string();
            let f = fields.get("flags").copied().unwrap_or(0);
            (s, f)
        }
        _ => ("".to_string(), 0),
    };
    let text = crate::native::common::string_arg(vm, text_id);
    let re = build_java_regex(&pattern_str, flags)?;

    Ok((re, text))
}

pub(super) fn store_match(
    vm: &mut Vm,
    this_id: u32,
    caps: &::regex::Captures,
    offset: usize,
    cursor: Option<u32>,
    hit_end: Option<u32>,
) {
    let full = caps.get(0).unwrap();
    let groups: Vec<(u32, u32, u32)> = (0..caps.len())
        .map(|i| match caps.get(i) {
            Some(m) => (
                vm.heap.alloc_string(m.as_str()),
                (offset + m.start()) as u32,
                (offset + m.end()) as u32,
            ),
            None => (0, u32::MAX, u32::MAX),
        })
        .collect();

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        fields.insert("matched".to_string(), 1);
        fields.insert("start".to_string(), (offset + full.start()) as u32);
        fields.insert("end".to_string(), (offset + full.end()) as u32);
        if let Some(next) = cursor {
            match fields.get_mut(crate::vm::FIELD_CURSOR) { Some(v) => *v = next, None => { fields.insert(crate::vm::FIELD_CURSOR.to_string(), next); } }
        }
        if let Some(hit) = hit_end {
            fields.insert("hit_end".to_string(), hit);
        }
        fields.insert("group_count".to_string(), caps.len().saturating_sub(1) as u32);
        for (i, &(gid, st, en)) in groups.iter().enumerate() {
            fields.insert(format!("group_{}", i), gid);
            fields.insert(format!("start_{}", i), st);
            fields.insert(format!("end_{}", i), en);
        }
    }
}

pub(super) fn matcher_group_field(
    vm: &Vm,
    this_id: u32,
    group_idx: u32,
    prefix: &str,
    default: u32,
) -> Result<u32, String> {
    let (matched, count, value) = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => (
            fields.get("matched").copied().unwrap_or(0) != 0,
            fields.get("group_count").copied().unwrap_or(0),
            fields.get(&format!("{}{}", prefix, group_idx)).copied().unwrap_or(default),
        ),
        _ => (false, 0, default),
    };

    if !matched {
        return Err("java.lang.IllegalStateException: No match found".to_string());
    }

    if group_idx > count {
        return Err(format!("java.lang.IndexOutOfBoundsException: No group {}", group_idx));
    }

    Ok(value)
}


pub(super) fn matcher_region(vm: &Vm, this_id: u32, text_len: usize) -> (usize, usize) {
    let start = field_u32(vm, this_id, "region_start") as usize;
    let end = field_u32(vm, this_id, "region_end");
    let end = if end == u32::MAX { text_len } else { (end as usize).min(text_len) };
    (start.min(end), end)
}

#[cold]
#[inline(never)]
pub(super) fn regex_invoke(clean: &str, ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match (clean, ctx.method) {
        ("java/util/regex/Pattern", "compile") => {
            let regex_id = ctx.arg(0);
            if regex_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let regex_str = ctx.string_arg(0);
            let flags = ctx.args.get(1).copied().unwrap_or(0);
            if let Err(e) = build_java_regex(&regex_str, flags) {
                return Some(Err(e));
            }

            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_PATTERN.to_string(), regex_id);
            fields.insert("flags".to_string(), flags);

            let pid = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/regex/Pattern;"),
                fields: fields.into(),
            });

            Some(ctx.ok_val(pid as u64))
        }

        ("java/util/regex/Pattern", "matcher") => {
            let this_id = ctx.this();
            let input_id = ctx.arg(1);
            if input_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let mut m_fields = crate::hash::InternalMap::default();
            m_fields.insert(crate::vm::FIELD_PATTERN.to_string(), this_id);
            m_fields.insert("text".to_string(), input_id);
            match m_fields.get_mut(crate::vm::FIELD_CURSOR) { Some(v) => *v = 0, None => { m_fields.insert(crate::vm::FIELD_CURSOR.to_string(), 0); } }
            m_fields.insert("matched".to_string(), 0);
            m_fields.insert("group_count".to_string(), 0);
            m_fields.insert("append_pos".to_string(), 0);
            m_fields.insert("hit_end".to_string(), 0);
            m_fields.insert("region_start".to_string(), 0);
            m_fields.insert("region_end".to_string(), u32::MAX);

            let mid = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/regex/Matcher;"),
                fields: m_fields.into(),
            });

            Some(ctx.ok_val(mid as u64))
        }

        ("java/util/regex/Pattern", "pattern") | ("java/util/regex/Matcher", "pattern") => {
            let this_id = ctx.this();
            let pid = field_u32(ctx.vm, this_id, crate::vm::FIELD_PATTERN);

            Some(ctx.ok_val(pid as u64))
        }

        ("java/util/regex/Pattern", "flags") => {
            let this_id = ctx.this();
            let f = field_u32(ctx.vm, this_id, "flags");

            Some(ctx.ok_val(f as u64))
        }

        ("java/util/regex/Pattern", "matches") => {
            let regex_str = ctx.string_arg(0);
            let text = ctx.string_arg(1);
            let anchored = format!("^(?:{})$", crate::native::common::java_regex_translate(&regex_str));

            match ::regex::Regex::new(&anchored) {
                Ok(re) => Some(ctx.ok_bool(re.is_match(&text))),
                Err(e) => Some(Err(format!("java.util.regex.PatternSyntaxException: {}", e))),
            }
        }

        ("java/util/regex/Pattern", "quote") => {
            let s = ctx.string_arg(0);
            let quoted = crate::native::common::java_pattern_quote(&s);
            let id = ctx.vm.heap.alloc_string(&quoted);
            Some(ctx.ok_val(id as u64))
        }

        ("java/util/regex/Matcher", "quoteReplacement") => {
            let s = ctx.string_arg(0);
            let quoted = crate::native::common::java_quote_replacement(&s);
            let id = ctx.vm.heap.alloc_string(&quoted);
            Some(ctx.ok_val(id as u64))
        }

        ("java/util/regex/Pattern", "split") => {
            let this_id = ctx.this();
            let input_str = ctx.string_arg(1);
            let limit = ctx.args.get(2).copied().unwrap_or(0) as i32;
            let (pattern_str, flags) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let p_id = fields.get(crate::vm::FIELD_PATTERN).copied().unwrap_or(0);
                    let s = ctx.vm.heap.get_string(p_id).unwrap_or("").to_string();
                    let f = fields.get("flags").copied().unwrap_or(0);
                    (s, f)
                }
                _ => ("".to_string(), 0),
            };

            let translated = crate::native::common::java_regex_translate(&pattern_str);
            let mut builder = ::regex::RegexBuilder::new(&translated);
            builder.case_insensitive((flags & 0x02) != 0);
            let re = match builder.build() {
                Ok(r) => r,
                Err(e) => return Some(Err(format!("java.util.regex.PatternSyntaxException: {}", e))),
            };

            let mut parts: Vec<String> = if limit > 0 {
                re.splitn(&input_str, limit as usize)
                    .map(|s| s.to_string())
                    .collect()
            } else {
                re.split(&input_str).map(|s| s.to_string()).collect()
            };

            if limit == 0 {
                while parts.last().is_some_and(|s| s.is_empty()) {
                    parts.pop();
                }
            }

            let ids: Vec<u32> = parts
                .iter()
                .map(|p| ctx.vm.heap.alloc_string(p))
                .collect();
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/String;"),
                data: ArrayData::Object(ids),
            });

            Some(ctx.ok_val(arr_id as u64))
        }

        ("java/util/regex/Matcher", "find") => {
            let this_id = ctx.this();
            if this_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let cursor = if ctx.args.len() > 1 {
                let start = ctx.arg_i32(1);
                if start < 0 {
                    return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                }

                start as usize
            } else {
                match ctx.vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        fields.get(crate::vm::FIELD_CURSOR).copied().unwrap_or(0) as usize
                    }
                    _ => 0,
                }
            };

            let (re, text) = match get_matcher_regex_and_text(ctx.vm, this_id) {
                Ok(pair) => pair,
                Err(e) => return Some(Err(e)),
            };

            let (region_start, region_end) = matcher_region(ctx.vm, this_id, text.len());
            let cursor = cursor.max(region_start);
            if cursor > region_end {
                set_field(ctx.vm, this_id, "matched", 0);

                return Some(ctx.ok_bool(false));
            }

            let search_slice = &text[cursor..region_end];
            if let Some(caps) = re.captures(search_slice) {
                let full = caps.get(0).unwrap();
                let match_start = cursor + full.start();
                let match_end = cursor + full.end();
                let next_cursor = if match_end == match_start {
                    match_end + 1
                } else {
                    match_end
                };

                let hit_end = if match_end == region_end { 1 } else { 0 };
                store_match(ctx.vm, this_id, &caps, cursor, Some(next_cursor as u32), Some(hit_end));

                Some(ctx.ok_bool(true))
            } else {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("matched".to_string(), 0);
                    fields.insert("hit_end".to_string(), 1);
                    match fields.get_mut(crate::vm::FIELD_CURSOR) { Some(v) => *v = text.len() as u32 + 1, None => { fields.insert(crate::vm::FIELD_CURSOR.to_string(), text.len() as u32 + 1); } }
                }

                Some(ctx.ok_bool(false))
            }
        }

        ("java/util/regex/Matcher", "matches") => {
            let this_id = ctx.this();
            if this_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let (re, text) = match get_matcher_regex_and_text(ctx.vm, this_id) {
                Ok(pair) => pair,
                Err(e) => return Some(Err(e)),
            };

            let (region_start, region_end) = matcher_region(ctx.vm, this_id, text.len());
            if let Some(caps) = re.captures(&text[region_start..region_end]) {
                let full = caps.get(0).unwrap();
                if full.start() == 0 && full.end() == region_end - region_start {
                    store_match(ctx.vm, this_id, &caps, region_start, None, None);

                    return Some(ctx.ok_bool(true));
                }
            }

            set_field(ctx.vm, this_id, "matched", 0);

            Some(ctx.ok_bool(false))
        }

        ("java/util/regex/Matcher", "lookingAt") => {
            let this_id = ctx.this();
            if this_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let (re, text) = match get_matcher_regex_and_text(ctx.vm, this_id) {
                Ok(pair) => pair,
                Err(e) => return Some(Err(e)),
            };

            let (region_start, region_end) = matcher_region(ctx.vm, this_id, text.len());
            if let Some(caps) = re.captures(&text[region_start..region_end]) {
                let full = caps.get(0).unwrap();
                if full.start() == 0 {
                    store_match(ctx.vm, this_id, &caps, region_start, None, None);

                    return Some(ctx.ok_bool(true));
                }
            }

            set_field(ctx.vm, this_id, "matched", 0);

            Some(ctx.ok_bool(false))
        }

        ("java/util/regex/Matcher", "group") => {
            let this_id = ctx.this();
            if ctx.sig_is(&["(Ljava/lang/String;)Ljava/lang/String;"]) {
                let name_id = ctx.arg(1);
                let is_matched = field_u32(ctx.vm, this_id, "matched") != 0;

                if !is_matched {
                    return Some(Err("java.lang.IllegalStateException: No match found".to_string()));
                }

                let name = ctx.vm.heap.get_string(name_id).map(|s| s.to_string()).unwrap_or_default();
                let (re, _) = match get_matcher_regex_and_text(ctx.vm, this_id) {
                    Ok(pair) => pair,
                    Err(e) => return Some(Err(e)),
                };

                let idx = match crate::native::common::capture_index_of(&re, &name) {
                    Some(i) => i,
                    None => return Some(Err(format!("java.lang.IllegalArgumentException: No group with name <{}>", name))),
                };

                let gid = field_u32(ctx.vm, this_id, &format!("group_{}", idx));

                return Some(ctx.ok_val(gid as u64));
            }

            let group_idx = ctx.args.get(1).copied().unwrap_or(0);
            match matcher_group_field(ctx.vm, this_id, group_idx, "group_", 0) {
                Ok(gid) => Some(ctx.ok_val(gid as u64)),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/regex/Matcher", "groupCount") => {
            let this_id = ctx.this();
            let count = field_u32(ctx.vm, this_id, "group_count");

            Some(ctx.ok_val(count as u64))
        }

        ("java/util/regex/Matcher", "start") => {
            let this_id = ctx.this();
            let group_idx = ctx.args.get(1).copied().unwrap_or(0);
            match matcher_group_field(ctx.vm, this_id, group_idx, "start_", u32::MAX) {
                Ok(st) => Some(ctx.ok_val(st as u64)),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/regex/Matcher", "end") => {
            let this_id = ctx.this();
            let group_idx = ctx.args.get(1).copied().unwrap_or(0);
            match matcher_group_field(ctx.vm, this_id, group_idx, "end_", u32::MAX) {
                Ok(en) => Some(ctx.ok_val(en as u64)),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/regex/Matcher", "replaceAll")
        | ("java/util/regex/Matcher", "replaceFirst") => {
            let this_id = ctx.this();
            let repl = ctx.string_arg(1);
            let (re, text) = match get_matcher_regex_and_text(ctx.vm, this_id) {
                Ok(pair) => pair,
                Err(e) => return Some(Err(e)),
            };

            match crate::native::common::regex_replace_java(&re, &text, &repl, ctx.method == "replaceFirst") {
                Ok(res) => {
                    let id = ctx.vm.heap.alloc_string(&res);
                    Some(ctx.ok_val(id as u64))
                }
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/regex/Matcher", "appendReplacement") => {
            let this_id = ctx.this();
            let sb_id = ctx.arg(1);
            let repl_id = ctx.arg(2);
            let (matched, append_pos, start0, end0, group_count) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("matched").copied().unwrap_or(0) != 0,
                    fields.get("append_pos").copied().unwrap_or(0) as usize,
                    fields.get("start_0").copied().unwrap_or(0) as usize,
                    fields.get("end_0").copied().unwrap_or(0) as usize,
                    fields.get("group_count").copied().unwrap_or(0) as usize,
                ),
                _ => (false, 0, 0, 0, 0),
            };

            if !matched {
                return Some(Err("java.lang.IllegalStateException: No match found".to_string()));
            }

            let (re, text) = match get_matcher_regex_and_text(ctx.vm, this_id) {
                Ok(pair) => pair,
                Err(e) => return Some(Err(e)),
            };

            let repl = ctx.vm.heap.get_string(repl_id).map(|s| s.to_string()).unwrap_or_default();
            let group_strings: Vec<Option<String>> = (0..=group_count)
                .map(|i| match ctx.vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        let gid = fields.get(&format!("group_{}", i)).copied().unwrap_or(0);
                        if gid != 0 { ctx.vm.heap.get_string(gid).map(|s| s.to_string()) } else { None }
                    }
                    _ => None,
                })
                .collect();
            let expanded = match crate::native::common::expand_java_replacement(&repl, group_count, |idx| group_strings.get(idx).cloned().unwrap_or(None), |name| crate::native::common::capture_index_of(&re, name)) {
                Ok(s) => s,
                Err(e) => return Some(Err(e)),
            };

            let mut addition = String::new();
            if append_pos <= start0 && start0 <= text.len() {
                addition.push_str(&text[append_pos..start0]);
            }

            addition.push_str(&expanded);
            append_to_buffer(ctx.vm, sb_id, &addition);

            set_field(ctx.vm, this_id, "append_pos", end0 as u32);

            Some(ctx.ok_val(sb_id as u64))
        }

        ("java/util/regex/Matcher", "appendTail") => {
            let this_id = ctx.this();
            let sb_id = ctx.arg(1);
            let append_pos = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("append_pos").copied().unwrap_or(0) as usize,
                _ => 0,
            };

            let text = match get_matcher_regex_and_text(ctx.vm, this_id) {
                Ok(pair) => pair.1,
                Err(e) => return Some(Err(e)),
            };

            let tail = if append_pos <= text.len() { text[append_pos..].to_string() } else { String::new() };
            append_to_buffer(ctx.vm, sb_id, &tail);

            set_field(ctx.vm, this_id, "append_pos", text.len() as u32);

            Some(ctx.ok_val(sb_id as u64))
        }

        ("java/util/regex/Matcher", "hitEnd") => {
            let this_id = ctx.this();
            let hit = field_u32(ctx.vm, this_id, "hit_end");

            Some(ctx.ok_bool(hit != 0))
        }

        ("java/util/regex/Matcher", "reset") => {
            let this_id = ctx.this();
            let new_input = ctx.args.get(1).copied();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                if let Some(input_id) = new_input {
                    fields.insert("text".to_string(), input_id);
                }
                match fields.get_mut(crate::vm::FIELD_CURSOR) { Some(v) => *v = 0, None => { fields.insert(crate::vm::FIELD_CURSOR.to_string(), 0); } }
                fields.insert("matched".to_string(), 0);
                fields.insert("append_pos".to_string(), 0);
                fields.insert("hit_end".to_string(), 0);
                fields.insert("region_start".to_string(), 0);
                fields.insert("region_end".to_string(), u32::MAX);
            }

            Some(ctx.ok_val(this_id as u64))
        }

        ("java/util/regex/Matcher", "region") => {
            let this_id = ctx.this();
            let start = ctx.arg_i32(1);
            let end = ctx.arg_i32(2);
            let (_, text) = match get_matcher_regex_and_text(ctx.vm, this_id) {
                Ok(pair) => pair,
                Err(e) => return Some(Err(e)),
            };
            if start < 0 || end < start || end as usize > text.len() {
                return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
            }
            set_field(ctx.vm, this_id, "region_start", start as u32);
            set_field(ctx.vm, this_id, "region_end", end as u32);
            set_field(ctx.vm, this_id, "matched", 0);
            set_field(ctx.vm, this_id, "append_pos", start as u32);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                match fields.get_mut(crate::vm::FIELD_CURSOR) { Some(v) => *v = start as u32, None => { fields.insert(crate::vm::FIELD_CURSOR.to_string(), start as u32); } }
            }
            Some(ctx.ok_val(this_id as u64))
        }

        ("java/util/regex/Matcher", "regionStart") => {
            Some(ctx.ok_val(field_u32(ctx.vm, ctx.this(), "region_start") as u64))
        }

        ("java/util/regex/Matcher", "regionEnd") => {
            let this_id = ctx.this();
            let end = field_u32(ctx.vm, this_id, "region_end");
            if end != u32::MAX {
                return Some(ctx.ok_val(end as u64));
            }
            let (_, text) = match get_matcher_regex_and_text(ctx.vm, this_id) {
                Ok(pair) => pair,
                Err(e) => return Some(Err(e)),
            };
            Some(ctx.ok_val(text.len() as u64))
        }

        ("java/util/regex/Matcher", "usePattern") => {
            let this_id = ctx.this();
            if ctx.arg(1) == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            set_field(ctx.vm, this_id, crate::vm::FIELD_PATTERN, ctx.arg(1));
            set_field(ctx.vm, this_id, "matched", 0);
            Some(ctx.ok_val(this_id as u64))
        }

        ("java/util/regex/Matcher", "requireEnd") => {
            Some(ctx.ok_bool(field_u32(ctx.vm, ctx.this(), "hit_end") != 0))
        }

        ("java/util/regex/Matcher", "hasAnchoringBounds")
        | ("java/util/regex/Matcher", "hasTransparentBounds") => {
            let name = if ctx.method == "hasAnchoringBounds" { "anchoring_bounds" } else { "transparent_bounds" };
            Some(ctx.ok_bool(field_u32(ctx.vm, ctx.this(), name) != 0))
        }

        ("java/util/regex/Matcher", "useAnchoringBounds")
        | ("java/util/regex/Matcher", "useTransparentBounds") => {
            let name = if ctx.method == "useAnchoringBounds" { "anchoring_bounds" } else { "transparent_bounds" };
            set_field(ctx.vm, ctx.this(), name, ctx.arg(1));
            Some(ctx.ok_val(ctx.this() as u64))
        }

        _ => None,
    }
}
