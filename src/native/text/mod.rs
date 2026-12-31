use super::common::{field_u32, format_java_double, set_field};
use crate::vm::java_string_hash;
use super::call::NativeCall;
use super::util::{cal_ms_from_parts, civil_from_days, days_from_civil, iana_offsets_at, CalParts};
use crate::interp::invoke_instance_method;
use crate::vm::{ArrayData, DalvikObject, Vm};

const MONTHS_SHORT: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTHS_FULL: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS_SHORT: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const DAYS_FULL: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

struct DateParts {
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    min: u32,
    sec: u32,
    millis: u32,
    doy: u32,
    dow: usize,
}

fn date_parts(ms: i64, offset: i64) -> DateParts {
    let local = ms + offset;
    let days = local.div_euclid(86400000);
    let rem = local.rem_euclid(86400000);
    let (year, month, day) = civil_from_days(days);
    let jan1 = days_from_civil(year, 0, 1);
    DateParts {
        year,
        month,
        day,
        hour: (rem / 3600000) as u32,
        min: ((rem % 3600000) / 60000) as u32,
        sec: ((rem % 60000) / 1000) as u32,
        millis: (rem % 1000) as u32,
        doy: (days - jan1 + 1) as u32,
        dow: (days + 4).rem_euclid(7) as usize,
    }
}

enum Tok {
    Lit(String),
    Field(char, usize),
}

fn tokenize_sdf(pattern: &str) -> Vec<Tok> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];

        if c == '\'' {
            if i + 1 < chars.len() && chars[i + 1] == '\'' {
                toks.push(Tok::Lit("'".to_string()));
                i += 2;
                continue;
            }

            let mut lit = String::new();
            i += 1;
            while i < chars.len() {
                if chars[i] == '\'' {
                    if i + 1 < chars.len() && chars[i + 1] == '\'' {
                        lit.push('\'');
                        i += 2;
                    } else {
                        i += 1;

                        break;
                    }
                } else {
                    lit.push(chars[i]);
                    i += 1;
                }
            }

            toks.push(Tok::Lit(lit));
        } else if c.is_ascii_alphabetic() {
            let mut count = 0;
            while i < chars.len() && chars[i] == c {
                count += 1;
                i += 1;
            }

            toks.push(Tok::Field(c, count));
        } else {
            toks.push(Tok::Lit(c.to_string()));
            i += 1;
        }
    }

    toks
}

fn pad_num(v: u32, count: usize) -> String {
    let s = v.to_string();
    if s.len() >= count {
        s
    } else {
        format!("{}{}", "0".repeat(count - s.len()), s)
    }
}

fn sdf_format(pattern: &str, ms: i64, offset: i64) -> String {
    let p = date_parts(ms, offset);
    let mut out = String::new();
    for tok in tokenize_sdf(pattern) {
        match tok {
            Tok::Lit(s) => out.push_str(&s),
            Tok::Field(c, count) => match c {
                'y' => {
                    if count == 2 {
                        out.push_str(&pad_num((p.year.rem_euclid(100)) as u32, 2));
                    } else if p.year < 0 {
                        out.push_str(&p.year.to_string());
                    } else {
                        out.push_str(&pad_num(p.year as u32, count));
                    }
                }

                'M' => {
                    if count >= 4 {
                        out.push_str(MONTHS_FULL[p.month as usize]);
                    } else if count == 3 {
                        out.push_str(MONTHS_SHORT[p.month as usize]);
                    } else {
                        out.push_str(&pad_num(p.month + 1, count));
                    }
                }

                'd' => out.push_str(&pad_num(p.day, count)),
                'D' => out.push_str(&pad_num(p.doy, count)),
                'E' => {
                    if count >= 4 {
                        out.push_str(DAYS_FULL[p.dow]);
                    } else {
                        out.push_str(DAYS_SHORT[p.dow]);
                    }
                }

                'a' => out.push_str(if p.hour < 12 { "AM" } else { "PM" }),
                'H' => out.push_str(&pad_num(p.hour, count)),
                'h' => out.push_str(&pad_num(if p.hour.is_multiple_of(12) { 12 } else { p.hour % 12 }, count)),
                'k' => out.push_str(&pad_num(if p.hour == 0 { 24 } else { p.hour }, count)),
                'K' => out.push_str(&pad_num(p.hour % 12, count)),
                'm' => out.push_str(&pad_num(p.min, count)),
                's' => out.push_str(&pad_num(p.sec, count)),
                'S' => {
                    let full = format!("{:03}", p.millis);

                    if count <= 3 {
                        out.push_str(&full[..count]);
                    } else {
                        out.push_str(&full);
                        out.push_str(&"0".repeat(count - 3));
                    }
                }

                'G' => out.push_str(if p.year > 0 { "AD" } else { "BC" }),
                'w' => out.push_str(&pad_num(crate::native::util::cal_week_of_year(p.year, p.doy), count)),
                'W' => out.push_str(&pad_num(crate::native::util::cal_week_of_month(p.year, p.month, p.day), count)),
                'F' => out.push_str(&pad_num((p.day - 1) / 7 + 1, count)),
                'u' => out.push_str(&pad_num(if p.dow == 0 { 7 } else { p.dow as u32 }, count)),
                'z' => {
                    if offset == 0 {
                        out.push_str("UTC");
                    } else {
                        let sign = if offset < 0 { "-" } else { "+" };
                        let a = offset.abs();
                        out.push_str(&format!("GMT{}{:02}:{:02}", sign, a / 3600000, (a % 3600000) / 60000));
                    }
                }

                'Z' => {
                    let sign = if offset < 0 { "-" } else { "+" };
                    let a = offset.abs();
                    out.push_str(&format!("{}{:02}{:02}", sign, a / 3600000, (a % 3600000) / 60000));
                }
                _ => out.push(c),
            },
        }
    }

    out
}

fn sdf_parse(pattern: &str, text: &str, offset: i64) -> Result<i64, String> {
    let toks = tokenize_sdf(pattern);
    let input: Vec<char> = text.chars().collect();
    let mut pos = 0usize;
    let mut year: i32 = 1970;
    let mut month: u32 = 0;
    let mut day: u32 = 1;
    let mut doy: Option<u32> = None;
    let mut hour: u32 = 0;
    let mut hour12 = false;
    let mut pm = false;
    let mut min: u32 = 0;
    let mut sec: u32 = 0;
    let mut millis: u32 = 0;
    let fail = |pos: usize| -> String { format!("java.text.ParseException: Unparseable date at index {}", pos) };

    for (ti, tok) in toks.iter().enumerate() {
        match tok {
            Tok::Lit(lit) => {
                for lc in lit.chars() {
                    if pos >= input.len() || input[pos] != lc {
                        return Err(fail(pos));
                    }

                    pos += 1;
                }
            }
            Tok::Field(c, count) => {
                let next_is_field = matches!(toks.get(ti + 1), Some(Tok::Field(..)));
                match c {
                    'M' if *count >= 3 => {
                        let rest: String = input[pos..].iter().collect();
                        let mut matched: Option<(u32, usize)> = None;

                        for (idx, name) in MONTHS_FULL.iter().enumerate() {
                            if rest.len() >= name.len() && rest[..name.len()].eq_ignore_ascii_case(name) {
                                matched = Some((idx as u32, name.len()));
                                break;
                            }
                        }

                        if matched.is_none() {
                            for (idx, name) in MONTHS_SHORT.iter().enumerate() {
                                if rest.len() >= name.len() && rest[..name.len()].eq_ignore_ascii_case(name) {
                                    matched = Some((idx as u32, name.len()));
                                    break;
                                }
                            }
                        }

                        match matched {
                            Some((m, len)) => {
                                month = m;
                                pos += len;
                            }
                            None => return Err(fail(pos)),
                        }
                    }

                    'E' => {
                        let rest: String = input[pos..].iter().collect();
                        let mut consumed = None;
                        for name in DAYS_FULL.iter().chain(DAYS_SHORT.iter()) {
                            if rest.len() >= name.len() && rest[..name.len()].eq_ignore_ascii_case(name) {
                                consumed = Some(name.len());

                                break;
                            }
                        }
                        match consumed {
                            Some(len) => pos += len,
                            None => return Err(fail(pos)),
                        }
                    }

                    'a' => {
                        let rest: String = input[pos..].iter().collect();
                        if rest.len() >= 2 && rest[..2].eq_ignore_ascii_case("PM") {
                            pm = true;
                            pos += 2;
                        } else if rest.len() >= 2 && rest[..2].eq_ignore_ascii_case("AM") {
                            pm = false;
                            pos += 2;
                        } else {
                            return Err(fail(pos));
                        }
                    }

                    'G' => {
                        let rest: String = input[pos..].iter().collect();
                        if rest.starts_with("AD") || rest.starts_with("BC") {
                            pos += 2;
                        } else {
                            return Err(fail(pos));
                        }
                    }
                    _ => {
                        let max_digits = if next_is_field { *count } else { usize::MAX };
                        let mut val: i64 = 0;
                        let mut ndig = 0;

                        while pos < input.len() && input[pos].is_ascii_digit() && ndig < max_digits {
                            val = val * 10 + (input[pos] as i64 - '0' as i64);
                            pos += 1;
                            ndig += 1;
                        }
                        if ndig == 0 {
                            return Err(fail(pos));
                        }

                        match c {
                            'y' => year = if *count == 2 { 2000 + val as i32 } else { val as i32 },
                            'M' => month = (val - 1).max(0) as u32,
                            'd' => day = val as u32,
                            'D' => doy = Some(val as u32),
                            'H' | 'k' => hour = val as u32,
                            'h' => {
                                hour = val as u32;
                                hour12 = true;
                            }
                            'K' => hour = val as u32,
                            'm' => min = val as u32,
                            's' => sec = val as u32,
                            'S' => {
                                let mut v = val;
                                let mut n = ndig;

                                while n < 3 {
                                    v *= 10;
                                    n += 1;
                                }
                                while n > 3 {
                                    v /= 10;
                                    n -= 1;
                                }

                                millis = v as u32;
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    if hour12 {
        hour = (hour % 12) + if pm { 12 } else { 0 };
    }
    if let Some(doy_val) = doy {
        let days = days_from_civil(year, 0, 1) + (doy_val as i64 - 1);
        let (_, m2, d2) = civil_from_days(days);
        month = m2;
        day = d2;
    }

    Ok(cal_ms_from_parts(&CalParts::from_ymd_hms(year, month, day, hour, min, sec, millis), offset))
}

struct DfPattern {
    prefix: String,
    suffix: String,
    neg_prefix: Option<String>,
    neg_suffix: Option<String>,
    min_int: usize,
    min_frac: usize,
    max_frac: usize,
    grouping: bool,
    group_size: usize,
    multiplier: i64,
}

fn unquote_pattern_text(s: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];

        if c == '\'' {
            if i + 1 < chars.len() && chars[i + 1] == '\'' {
                out.push('\'');
                i += 2;
            } else {
                i += 1;

                while i < chars.len() && chars[i] != '\'' {
                    out.push(chars[i]);
                    i += 1;
                }
                i += 1;
            }
        } else if c == '¤' {
            out.push('$');
            i += 1;
        } else {
            out.push(c);
            i += 1;
        }
    }

    out
}

fn parse_df_subpattern(sub: &str) -> (String, String, usize, usize, usize, bool, usize) {
    let chars: Vec<char> = sub.chars().collect();
    let mut start = 0;
    let mut in_quote = false;
    while start < chars.len() {
        let c = chars[start];

        if c == '\'' {
            in_quote = !in_quote;
        } else if !in_quote && (c == '0' || c == '#' || c == '.' || c == ',') {
            break;
        }
        start += 1;
    }

    let mut in_quote2 = false;
    let mut last_num = start;
    let mut j = start;
    while j < chars.len() {
        let c = chars[j];
        if c == '\'' {
            in_quote2 = !in_quote2;
        } else if !in_quote2 && (c == '0' || c == '#' || c == '.' || c == ',') {
            last_num = j;
        }

        j += 1;
    }
    let end = last_num + 1;
    if start >= end {
        return (unquote_pattern_text(sub), String::new(), 0, 0, 0, false, 3);
    }

    let prefix: String = chars[..start].iter().collect();
    let suffix: String = chars[end..].iter().collect();
    let num: String = chars[start..end].iter().collect();
    let (int_part, frac_part) = match num.split_once('.') {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (num, String::new()),
    };

    let min_int = int_part.matches('0').count();
    let min_frac = frac_part.matches('0').count();
    let max_frac = frac_part.matches('0').count() + frac_part.matches('#').count();
    let grouping = int_part.contains(',');
    let group_size = if grouping {
        let after_last_comma = int_part.rsplit(',').next().unwrap_or("");
        after_last_comma.chars().filter(|c| *c == '0' || *c == '#').count().max(1)
    } else {
        3
    };

    (unquote_pattern_text(&prefix), unquote_pattern_text(&suffix), min_int, min_frac, max_frac, grouping, group_size)
}

fn parse_df_pattern(pat: &str) -> DfPattern {
    let chars: Vec<char> = pat.chars().collect();
    let mut split_at = None;
    let mut in_quote = false;
    for (i, c) in chars.iter().enumerate() {
        if *c == '\'' {
            in_quote = !in_quote;
        } else if *c == ';' && !in_quote {
            split_at = Some(i);

            break;
        }
    }
    let (pos_sub, neg_sub) = match split_at {
        Some(i) => (chars[..i].iter().collect::<String>(), Some(chars[i + 1..].iter().collect::<String>())),
        None => (pat.to_string(), None),
    };

    let (prefix, suffix, min_int, min_frac, max_frac, grouping, group_size) = parse_df_subpattern(&pos_sub);
    let (neg_prefix, neg_suffix) = match &neg_sub {
        Some(ns) => {
            let (np, nsuf, _, _, _, _, _) = parse_df_subpattern(ns);
            (Some(np), Some(nsuf))
        }
        None => (None, None),
    };

    let multiplier = if prefix.contains('%') || suffix.contains('%') || neg_prefix.as_deref().is_some_and(|p| p.contains('%')) {
        100
    } else if prefix.contains('‰') || suffix.contains('‰') {
        1000
    } else {
        1
    };

    DfPattern { prefix, suffix, neg_prefix, neg_suffix, min_int, min_frac, max_frac, grouping, group_size, multiplier }
}

fn group_digits(int_digits: &str, size: usize) -> String {
    if size == 0 || int_digits.len() <= size {
        return int_digits.to_string();
    }
    let mut chunks: Vec<&str> = Vec::new();
    let mut rest = int_digits;

    while rest.len() > size {
        let cut = rest.len() - size;
        chunks.push(&rest[cut..]);
        rest = &rest[..cut];
    }
    chunks.push(rest);
    chunks.reverse();
    chunks.join(",")
}

fn df_render(pat: &DfPattern, neg: bool, int_digits: &str, frac_digits: &str) -> String {
    let mut int_disp = int_digits.to_string();
    while int_disp.len() < pat.min_int {
        int_disp = format!("0{}", int_disp);
    }
    if pat.grouping {
        int_disp = group_digits(&int_disp, pat.group_size);
    }

    let mut out = String::new();
    if neg {
        match &pat.neg_prefix {
            Some(np) => out.push_str(np),
            None => {
                out.push('-');
                out.push_str(&pat.prefix);
            }
        }
    } else {
        out.push_str(&pat.prefix);
    }

    out.push_str(&int_disp);
    if !frac_digits.is_empty() {
        out.push('.');
        out.push_str(frac_digits);
    }
    if neg {
        match &pat.neg_suffix {
            Some(ns) => out.push_str(ns),
            None => out.push_str(&pat.suffix),
        }
    } else {
        out.push_str(&pat.suffix);
    }

    out
}

fn df_format_double(pat: &DfPattern, value: f64) -> String {
    if value.is_nan() {
        return format!("{}NaN{}", pat.prefix, pat.suffix);
    }
    if value.is_infinite() {
        let sign = if value < 0.0 { "-" } else { "" };

        return format!("{}{}∞{}", sign, pat.prefix, pat.suffix);
    }
    let neg = value.is_sign_negative();
    let scaled = value.abs() * pat.multiplier as f64;
    let raw = format!("{:.*}", pat.max_frac, scaled);
    let (int_part, frac_raw) = match raw.split_once('.') {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (raw, String::new()),
    };

    let mut frac = frac_raw;
    while frac.len() > pat.min_frac && frac.ends_with('0') {
        frac.pop();
    }
    let int_disp = if int_part == "0" && pat.min_int == 0 && scaled != 0.0 {
        String::new()
    } else {
        int_part
    };

    df_render(pat, neg, &int_disp, &frac)
}

fn df_format_long(pat: &DfPattern, value: i64) -> String {
    let neg = value < 0;
    let scaled = (value as i128).abs() * pat.multiplier as i128;
    let int_part = scaled.to_string();
    let mut frac = String::new();
    for _ in 0..pat.min_frac {
        frac.push('0');
    }

    df_render(pat, neg, &int_part, &frac)
}

#[derive(Clone, Copy)]
enum NumVal {
    Long(i64),
    Double(f64),
}

fn df_parse(text: &str) -> Result<NumVal, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() && chars[i] == ' ' {
        i += 1;
    }

    let mut neg = false;
    if i < chars.len() && (chars[i] == '-' || chars[i] == '+') {
        neg = chars[i] == '-';
        i += 1;
    }
    let mut num = String::new();
    let mut any_digit = false;
    let mut is_double = false;

    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_digit() {
            num.push(c);
            any_digit = true;
            i += 1;
        } else if c == ',' {
            i += 1;
        } else if c == '.' {
            if is_double {
                break;
            }

            is_double = true;
            num.push(c);
            i += 1;
        } else {
            break;
        }
    }

    if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
        let mut j = i + 1;
        let mut exp = String::from("e");
        if j < chars.len() && (chars[j] == '-' || chars[j] == '+') {
            exp.push(chars[j]);
            j += 1;
        }

        let mut exp_digits = false;
        while j < chars.len() && chars[j].is_ascii_digit() {
            exp.push(chars[j]);
            exp_digits = true;
            j += 1;
        }

        if exp_digits {
            is_double = true;
            num.push_str(&exp);
        }
    }
    if !any_digit {
        return Err(format!("java.text.ParseException: Unparseable number: \"{}\"", text));
    }

    if neg {
        num = format!("-{}", num);
    }
    if is_double {
        match num.parse::<f64>() {
            Ok(v) => Ok(NumVal::Double(v)),
            Err(_) => Err(format!("java.text.ParseException: Unparseable number: \"{}\"", text)),
        }
    } else {
        match num.parse::<i64>() {
            Ok(v) => Ok(NumVal::Long(v)),
            Err(_) => match num.parse::<f64>() {
                Ok(v) => Ok(NumVal::Double(v)),
                Err(_) => Err(format!("java.text.ParseException: Unparseable number: \"{}\"", text)),
            },
        }
    }
}



fn pattern_of(vm: &Vm, id: u32, default: &str) -> String {
    let pid = field_u32(vm, id, crate::vm::FIELD_PATTERN);
    if pid != 0 && let Some(s) = vm.heap.get_string(pid) {
        return s.to_string();
    }

    default.to_string()
}

fn tz_offset_of(vm: &Vm, id: u32) -> i64 {
    field_u32(vm, id, "tz_offset") as i32 as i64
}

fn tz_offset_at(vm: &Vm, id: u32, ms: i64) -> i64 {
    let zid = field_u32(vm, id, crate::vm::FIELD_TZ_ID);
    if zid != 0
        && let Some(zs) = vm.heap.get_string(zid)
        && let Some((raw, dst)) = iana_offsets_at(zs, ms) {
        return (raw + dst) as i64;
    }

    tz_offset_of(vm, id)
}

fn date_millis(vm: &Vm, id: u32) -> Option<i64> {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            if fields.contains_key(crate::vm::FIELD_TIME_LOW) || fields.contains_key(crate::vm::FIELD_TIME_HIGH) {
                let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
                Some((low | (high << 32)) as i64)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn number_value(vm: &Vm, id: u32) -> Option<NumVal> {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { class_name, fields }) => {
            let low = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0);
            let high = fields.get(crate::vm::FIELD_VALUE_HIGH).copied().unwrap_or(0);
            if class_name.contains("Double") {
                Some(NumVal::Double(f64::from_bits((low as u64) | ((high as u64) << 32))))
            } else if class_name.contains("Float") {
                Some(NumVal::Double(f32::from_bits(low) as f64))
            } else if class_name.contains("Long") {
                Some(NumVal::Long(((low as u64) | ((high as u64) << 32)) as i64))
            } else if class_name.contains("Integer") || class_name.contains("Short") || class_name.contains("Byte") {
                Some(NumVal::Long(low as i32 as i64))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn make_number(vm: &mut Vm, v: NumVal) -> u32 {
    let (class_name, low, high) = match v {
        NumVal::Long(x) => ("Ljava/lang/Long;", x as u32, (x >> 32) as u32),
        NumVal::Double(x) => ("Ljava/lang/Double;", x.to_bits() as u32, (x.to_bits() >> 32) as u32),
    };
    let mut fields = crate::hash::InternalMap::default();
    fields.insert(crate::vm::FIELD_VALUE.to_string(), low);
    fields.insert(crate::vm::FIELD_VALUE_HIGH.to_string(), high);
    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name(class_name), fields: fields.into() })
}

fn make_date(vm: &mut Vm, ms: i64) -> u32 {
    let mut fields = crate::hash::InternalMap::default();
    fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
    fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);
    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/util/Date;"), fields: fields.into() })
}

fn append_to_buffer(ctx: &mut NativeCall, sb_id: u32, text: &str) {
    let cur = match ctx.vm.heap.get(sb_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let vid = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0);
            ctx.vm.heap.get_string(vid).map(|s| s.to_string()).unwrap_or_default()
        }
        _ => String::new(),
    };

    let new_id = ctx.vm.heap.alloc_string_owned(format!("{}{}", cur, text));
    set_field(ctx.vm, sb_id, crate::vm::FIELD_VALUE, new_id);
}

fn alloc_with_pattern(ctx: &mut NativeCall, class_name: &str, pattern: &str) -> u32 {
    let pid = ctx.vm.heap.alloc_string(pattern);
    let mut fields = crate::hash::InternalMap::default();
    fields.insert(crate::vm::FIELD_PATTERN.to_string(), pid);
    ctx.vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name(class_name), fields: fields.into() })
}

fn iae(msg: &str) -> String {
    format!("java.lang.IllegalArgumentException: {}", msg)
}

fn next_up_f64(d: f64) -> f64 {
    if d.is_nan() || d == f64::INFINITY {
        return d;
    }
    if d == 0.0 {
        return f64::from_bits(1);
    }

    let b = d.to_bits();
    f64::from_bits(if d > 0.0 { b + 1 } else { b - 1 })
}

fn next_down_f64(d: f64) -> f64 {
    if d.is_nan() || d == f64::NEG_INFINITY {
        return d;
    }
    if d == 0.0 {
        return f64::from_bits(0x8000000000000001);
    }

    let b = d.to_bits();
    f64::from_bits(if d > 0.0 { b - 1 } else { b + 1 })
}

#[derive(Clone, Copy, PartialEq)]
enum MfKind {
    None,
    Number,
    Date,
    Time,
    Choice,
}

#[derive(Clone)]
struct MfArg {
    index: usize,
    kind: MfKind,
    style: Option<String>,
}

enum MfSeg {
    Lit(String),
    Arg(MfArg),
}

fn mf_parse(pattern: &str) -> Result<Vec<MfSeg>, String> {
    let chars: Vec<char> = pattern.chars().collect();
    let len = chars.len();
    let mut segs: Vec<MfSeg> = Vec::new();
    let mut lit = String::new();
    let mut i = 0usize;
    let mut in_quote = false;

    while i < len {
        let c = chars[i];
        if c == '\'' {
            if i + 1 < len && chars[i + 1] == '\'' {
                lit.push('\'');
                i += 2;
            } else {
                in_quote = !in_quote;
                i += 1;
            }

            continue;
        }
        if c == '{' && !in_quote {
            let mut j = i + 1;
            while j < len && chars[j] == ' ' {
                j += 1;
            }

            let start = j;
            while j < len && chars[j].is_ascii_digit() {
                j += 1;
            }
            if j == start {
                return Err(iae("can't determine argument number"));
            }

            let index: usize = chars[start..j].iter().collect::<String>().parse().map_err(|_| iae("can't determine argument number"))?;
            if index >= 10000 {
                return Err(iae("Argument index too large"));
            }
            while j < len && chars[j] == ' ' {
                j += 1;
            }

            if j >= len {
                return Err(iae("Unmatched braces in the pattern"));
            }
            let (kind, style, next) = if chars[j] == '}' {
                (MfKind::None, None, j + 1)
            } else if chars[j] == ',' {
                j += 1;
                let tstart = j;

                while j < len && chars[j] != ',' && chars[j] != '}' {
                    j += 1;
                }
                if j >= len {
                    return Err(iae("Unmatched braces in the pattern"));
                }

                let type_str: String = chars[tstart..j].iter().collect::<String>().trim().to_string();
                let kind = match type_str.as_str() {
                    "number" => MfKind::Number,
                    "date" => MfKind::Date,
                    "time" => MfKind::Time,
                    "choice" => MfKind::Choice,
                    _ => return Err(iae("unknown format type")),
                };

                if chars[j] == '}' {
                    if kind == MfKind::Choice {
                        return Err(iae("Choice Pattern is required"));
                    }
                    (kind, None, j + 1)
                } else {
                    let sstart = j + 1;
                    let mut depth = 1i32;
                    let mut k = sstart;
                    let mut q = false;
                    let mut end = None;

                    while k < len {
                        let ch = chars[k];
                        if ch == '\'' {
                            if k + 1 < len && chars[k + 1] == '\'' {
                                k += 2;
                                continue;
                            }

                            q = !q;
                            k += 1;
                            continue;
                        }
                        if !q {
                            if ch == '{' {
                                depth += 1;
                            } else if ch == '}' {
                                depth -= 1;

                                if depth == 0 {
                                    end = Some(k);
                                    break;
                                }
                            }
                        }

                        k += 1;
                    }
                    let e = match end {
                        Some(e) => e,
                        None => return Err(iae("Unmatched braces in the pattern")),
                    };

                    let style: String = chars[sstart..e].iter().collect::<String>().trim().to_string();
                    if kind == MfKind::Choice {
                        cf_parse(&style)?;
                    }
                    (kind, Some(style), e + 1)
                }
            } else {
                return Err(iae("Unmatched braces in the pattern"));
            };

            if !lit.is_empty() {
                segs.push(MfSeg::Lit(std::mem::take(&mut lit)));
            }
            segs.push(MfSeg::Arg(MfArg { index, kind, style }));
            i = next;
            continue;
        }

        lit.push(c);
        i += 1;
    }
    if !lit.is_empty() {
        segs.push(MfSeg::Lit(lit));
    }

    Ok(segs)
}

fn mf_literal_text(segs: &[MfSeg]) -> String {
    let mut out = String::new();
    for seg in segs {
        if let MfSeg::Lit(s) = seg {
            out.push_str(s);
        }
    }

    out
}

fn mf_args_of(segs: &[MfSeg]) -> Vec<&MfArg> {
    segs.iter().filter_map(|s| match s {
        MfSeg::Arg(a) => Some(a),
        _ => None,
    }).collect()
}

fn mf_to_pattern(segs: &[MfSeg]) -> String {
    let mut out = String::new();
    for seg in segs {
        match seg {
            MfSeg::Lit(s) => {
                for c in s.chars() {
                    match c {
                        '\'' => out.push_str("''"),
                        '{' => out.push_str("'{'"),
                        _ => out.push(c),
                    }
                }
            }

            MfSeg::Arg(a) => {
                out.push('{');
                out.push_str(&a.index.to_string());
                match a.kind {
                    MfKind::None => {}
                    MfKind::Number => {
                        out.push_str(",number");

                        if let Some(s) = &a.style {
                            out.push(',');
                            out.push_str(s);
                        }
                    }
                    MfKind::Date => {
                        out.push_str(",date");

                        if let Some(s) = &a.style {
                            out.push(',');
                            out.push_str(s);
                        }
                    }
                    MfKind::Time => {
                        out.push_str(",time");

                        if let Some(s) = &a.style {
                            out.push(',');
                            out.push_str(s);
                        }
                    }
                    MfKind::Choice => {
                        out.push_str(",choice,");

                        if let Ok(cf_segs) = cf_parse(a.style.as_deref().unwrap_or("")) {
                            out.push_str(&cf_to_pattern(&cf_segs));
                        }
                    }
                }
                out.push('}');
            }
        }
    }

    out
}

fn mf_number_pattern(style: &Option<String>) -> String {
    match style.as_deref() {
        None => "#,##0.###".to_string(),
        Some("integer") => "#,##0".to_string(),
        Some("currency") => "$#,##0.00".to_string(),
        Some("percent") => "#,##0%".to_string(),
        Some(s) => s.to_string(),
    }
}

fn mf_date_pattern(style: &Option<String>, is_time: bool) -> String {
    match (is_time, style.as_deref()) {
        (false, None) | (false, Some("medium")) => "MMM d, yyyy".to_string(),
        (false, Some("short")) => "M/d/yy".to_string(),
        (false, Some("long")) => "MMMM d, yyyy".to_string(),
        (false, Some("full")) => "EEEE, MMMM d, yyyy".to_string(),
        (true, None) | (true, Some("medium")) => "h:mm:ss a".to_string(),
        (true, Some("short")) => "h:mm a".to_string(),
        (true, Some("long")) => "h:mm:ss a z".to_string(),
        (true, Some("full")) => "h:mm:ss a z".to_string(),
        (_, Some(s)) => s.to_string(),
    }
}

struct CfSeg {
    limit: f64,
    less: bool,
    format: String,
}

fn cf_parse(pattern: &str) -> Result<Vec<CfSeg>, String> {
    let chars: Vec<char> = pattern.chars().collect();
    let len = chars.len();
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut q = false;
    let mut i = 0usize;

    while i < len {
        let c = chars[i];
        if c == '\'' {
            if i + 1 < len && chars[i + 1] == '\'' {
                cur.push('\'');
                cur.push('\'');
                i += 2;

                continue;
            }
            q = !q;
            cur.push(c);
            i += 1;
            continue;
        }

        if c == '|' && !q {
            parts.push(std::mem::take(&mut cur));
            i += 1;
            continue;
        }
        cur.push(c);
        i += 1;
    }

    parts.push(cur);
    let mut segs = Vec::new();
    for part in &parts {
        let pchars: Vec<char> = part.chars().collect();
        let plen = pchars.len();
        let mut sep: Option<(usize, bool)> = None;
        let mut pq = false;
        let mut k = 0usize;

        while k < plen {
            let c = pchars[k];
            if c == '\'' {
                if k + 1 < plen && pchars[k + 1] == '\'' {
                    k += 2;
                    continue;
                }

                pq = !pq;
                k += 1;
                continue;
            }
            if !pq && (c == '#' || c == '<') {
                sep = Some((k, c == '<'));

                break;
            }
            k += 1;
        }
        let (at, less) = match sep {
            Some(v) => v,
            None => return Err(iae("Choice Pattern is invalid")),
        };

        let limit_str: String = pchars[..at].iter().collect::<String>().trim().to_string();
        let limit = if limit_str == "∞" {
            f64::INFINITY
        } else if limit_str == "-∞" {
            f64::NEG_INFINITY
        } else {
            match limit_str.parse::<f64>() {
                Ok(v) => v,
                Err(_) => return Err(iae("Choice Pattern is invalid")),
            }
        };

        let raw_format: String = pchars[at + 1..].iter().collect();
        let mut format = String::new();
        let fchars: Vec<char> = raw_format.chars().collect();
        let flen = fchars.len();
        let mut fq = false;
        let mut m = 0usize;

        while m < flen {
            let c = fchars[m];
            if c == '\'' {
                if m + 1 < flen && fchars[m + 1] == '\'' {
                    format.push('\'');
                    m += 2;

                    continue;
                }
                fq = !fq;
                m += 1;
                continue;
            }

            format.push(c);
            m += 1;
        }
        segs.push(CfSeg { limit, less, format });
    }
    if segs.is_empty() {
        return Err(iae("Choice Pattern is invalid"));
    }

    Ok(segs)
}

fn cf_effective(seg: &CfSeg) -> f64 {
    if seg.less {
        next_up_f64(seg.limit)
    } else {
        seg.limit
    }
}

fn cf_select(segs: &[CfSeg], x: f64) -> String {
    let mut idx = 0usize;
    for (i, seg) in segs.iter().enumerate() {
        if x >= cf_effective(seg) {
            idx = i;
        }
    }

    segs.get(idx).map(|s| s.format.clone()).unwrap_or_default()
}

fn cf_quote_format(format: &str) -> String {
    let needs = format.contains('#') || format.contains('<') || format.contains('|') || format.contains('\'')
        || format.starts_with(|c: char| c.is_whitespace()) || format.ends_with(|c: char| c.is_whitespace());
    if needs {
        format!("'{}'", format.replace('\'', "''"))
    } else {
        format.to_string()
    }
}

fn cf_to_pattern(segs: &[CfSeg]) -> String {
    let mut out = String::new();
    for (i, seg) in segs.iter().enumerate() {
        if i > 0 {
            out.push('|');
        }

        out.push_str(&format_java_double(seg.limit));
        out.push(if seg.less { '<' } else { '#' });
        out.push_str(&cf_quote_format(&seg.format));
    }
    out
}

fn cf_store(vm: &mut Vm, id: u32, segs: &[CfSeg]) {
    let eff: Vec<f64> = segs.iter().map(cf_effective).collect();
    let orig: Vec<f64> = segs.iter().map(|s| s.limit).collect();
    let rel: Vec<i32> = segs.iter().map(|s| if s.less { 1 } else { 0 }).collect();
    let fmt_ids: Vec<u32> = segs.iter().map(|s| vm.heap.alloc_string(&s.format)).collect();
    let eff_id = vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("D"), data: ArrayData::Double(eff) });
    let orig_id = vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("D"), data: ArrayData::Double(orig) });
    let rel_id = vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("I"), data: ArrayData::Int(rel) });
    let fmt_id = vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("Ljava/lang/String;"), data: ArrayData::Object(fmt_ids) });
    set_field(vm, id, "cf_limits", eff_id);
    set_field(vm, id, "cf_orig", orig_id);
    set_field(vm, id, "cf_rel", rel_id);
    set_field(vm, id, "cf_formats", fmt_id);
}

fn cf_load(vm: &Vm, id: u32) -> Vec<CfSeg> {
    let orig = match vm.heap.get(field_u32(vm, id, "cf_orig")) {
        Some(DalvikObject::Array { data: ArrayData::Double(v), .. }) => v.clone(),
        _ => Vec::new(),
    };
    let rel = match vm.heap.get(field_u32(vm, id, "cf_rel")) {
        Some(DalvikObject::Array { data: ArrayData::Int(v), .. }) => v.clone(),
        _ => Vec::new(),
    };

    let fmts = match vm.heap.get(field_u32(vm, id, "cf_formats")) {
        Some(DalvikObject::Array { data: ArrayData::Object(v), .. }) => v.clone(),
        _ => Vec::new(),
    };
    let mut segs = Vec::new();
    for (i, limit) in orig.iter().enumerate() {
        let fmt_id = fmts.get(i).copied().unwrap_or(0);
        let format = vm.heap.get_string(fmt_id).map(|s| s.to_string()).unwrap_or_default();
        segs.push(CfSeg { limit: *limit, less: rel.get(i).copied().unwrap_or(0) != 0, format });
    }

    segs
}

fn object_array_elems(vm: &Vm, arr_id: u32) -> Vec<u32> {
    match vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data: ArrayData::Object(v), .. }) => v.clone(),
        _ => Vec::new(),
    }
}

fn arg_to_string(vm: &mut Vm, id: u32) -> String {
    if id == 0 {
        return "null".to_string();
    }
    if let Some(s) = vm.heap.get_string(id) {
        return s.to_string();
    }

    match invoke_instance_method(vm, id, crate::vm::METHOD_TO_STRING, &[]) {
        Ok(v) => vm.heap.get_string(v as u32).map(|s| s.to_string()).unwrap_or_else(|| "null".to_string()),
        Err(_) => "null".to_string(),
    }
}

fn format_via_object(vm: &mut Vm, fmt_id: u32, arg_id: u32) -> Result<String, String> {
    let v = invoke_instance_method(vm, fmt_id, "format", &[arg_id])?;
    Ok(vm.heap.get_string(v as u32).map(|s| s.to_string()).unwrap_or_default())
}

fn make_subformat(vm: &mut Vm, a: &MfArg) -> u32 {
    match a.kind {
        MfKind::None => 0,
        MfKind::Number => {
            let pat = mf_number_pattern(&a.style);
            let pid = vm.heap.alloc_string(&pat);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_PATTERN.to_string(), pid);
            vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/text/DecimalFormat;"), fields: fields.into() })
        }

        MfKind::Date => {
            let pat = mf_date_pattern(&a.style, false);
            let pid = vm.heap.alloc_string(&pat);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_PATTERN.to_string(), pid);
            vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/text/SimpleDateFormat;"), fields: fields.into() })
        }

        MfKind::Time => {
            let pat = mf_date_pattern(&a.style, true);
            let pid = vm.heap.alloc_string(&pat);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_PATTERN.to_string(), pid);
            vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/text/SimpleDateFormat;"), fields: fields.into() })
        }

        MfKind::Choice => {
            let id = vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/text/ChoiceFormat;"), fields: crate::hash::InternalMap::default().into() });
            if let Ok(segs) = cf_parse(a.style.as_deref().unwrap_or("")) {
                cf_store(vm, id, &segs);
            }
            id
        }
    }
}

fn mf_format(vm: &mut Vm, pattern: &str, args: &[u32], mf_id: u32) -> Result<String, String> {
    let segs = mf_parse(pattern)?;
    let mut out = String::new();
    let mut elem_idx = 0usize;
    for seg in &segs {
        match seg {
            MfSeg::Lit(s) => out.push_str(s),
            MfSeg::Arg(a) => {
                let this_elem = elem_idx;
                elem_idx += 1;

                if a.index >= args.len() {
                    out.push_str(&format!("{{{}}}", a.index));
                    continue;
                }
                let arg_id = args[a.index];
                if arg_id == 0 {
                    out.push_str("null");

                    continue;
                }
                if mf_id != 0 {
                    let ovr = field_u32(vm, mf_id, &format!("ovr_{}", this_elem));
                    if ovr != 0 {
                        out.push_str(&format_via_object(vm, ovr, arg_id)?);

                        continue;
                    }
                }
                match a.kind {
                    MfKind::None => {
                        if let Some(nv) = number_value(vm, arg_id) {
                            let pat = parse_df_pattern("#,##0.###");
                            let s = match nv {
                                NumVal::Long(v) => df_format_long(&pat, v),
                                NumVal::Double(v) => df_format_double(&pat, v),
                            };

                            out.push_str(&s);
                        } else if let Some(ms) = date_millis(vm, arg_id) {
                            out.push_str(&sdf_format("M/d/yy, h:mm a", ms, 0));
                        } else {
                            out.push_str(&arg_to_string(vm, arg_id));
                        }
                    }

                    MfKind::Number => {
                        let nv = match number_value(vm, arg_id) {
                            Some(nv) => nv,
                            None => return Err(iae("Cannot format given Object as a Number")),
                        };
                        let pat = parse_df_pattern(&mf_number_pattern(&a.style));
                        let s = match nv {
                            NumVal::Long(v) => df_format_long(&pat, v),
                            NumVal::Double(v) => df_format_double(&pat, v),
                        };

                        out.push_str(&s);
                    }
                    MfKind::Date | MfKind::Time => {
                        let ms = match date_millis(vm, arg_id) {
                            Some(ms) => ms,
                            None => match number_value(vm, arg_id) {
                                Some(NumVal::Long(v)) => v,
                                _ => return Err(iae("Cannot format given Object as a Date")),
                            },
                        };

                        let pat = mf_date_pattern(&a.style, a.kind == MfKind::Time);
                        out.push_str(&sdf_format(&pat, ms, 0));
                    }
                    MfKind::Choice => {
                        let dv = match number_value(vm, arg_id) {
                            Some(NumVal::Long(v)) => v as f64,
                            Some(NumVal::Double(v)) => v,
                            None => return Err(iae("Cannot format given Object as a Number")),
                        };

                        let cf_segs = cf_parse(a.style.as_deref().unwrap_or(""))?;
                        let text = cf_select(&cf_segs, dv);
                        if text.contains('{') {
                            out.push_str(&mf_format(vm, &text, args, 0)?);
                        } else {
                            out.push_str(&text);
                        }
                    }
                }
            }
        }
    }

    Ok(out)
}

fn is_buffer_form(ctx: &NativeCall) -> bool {
    if ctx.sig_has_param("Ljava/lang/StringBuffer;") {
        return true;
    }
    if ctx.args.len() >= 4
        && let Some(DalvikObject::Instance { class_name, .. }) = ctx.vm.heap.get(ctx.arg(2)) {
        return class_name.contains("StringBuffer") || class_name.contains("StringBuilder");
    }

    false
}

fn make_string_buffer(vm: &mut Vm) -> u32 {
    let empty = vm.heap.alloc_string("");
    let mut fields = crate::hash::InternalMap::default();
    fields.insert(crate::vm::FIELD_VALUE.to_string(), empty);
    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/lang/StringBuffer;"), fields: fields.into() })
}

fn receiver_class(vm: &Vm, id: u32) -> String {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { class_name, .. }) => class_name.to_string(),
        _ => String::new(),
    }
}

pub fn invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    let class = ctx.class;
    let method = ctx.method;
    match (class, method) {
        ("java/text/MessageFormat", "<init>") => {
            let this_id = ctx.this();
            let text = if ctx.args.len() > 1 { ctx.string_arg(1) } else { String::new() };

            if let Err(e) = mf_parse(&text) {
                return Some(Err(e));
            }
            let pid = ctx.vm.heap.alloc_string(&text);
            set_field(ctx.vm, this_id, crate::vm::FIELD_PATTERN, pid);
            let locale = if ctx.sig_has_param("Ljava/util/Locale;") { ctx.arg(2) } else { 0 };
            set_field(ctx.vm, this_id, "locale", locale);
            Some(ctx.ok_void())
        }

        ("java/text/MessageFormat", "applyPattern") => {
            let this_id = ctx.this();
            let text = ctx.string_arg(1);
            if let Err(e) = mf_parse(&text) {
                return Some(Err(e));
            }

            let pid = ctx.vm.heap.alloc_string(&text);
            set_field(ctx.vm, this_id, crate::vm::FIELD_PATTERN, pid);
            Some(ctx.ok_void())
        }

        ("java/text/MessageFormat", "toPattern") => {
            let this_id = ctx.this();
            let pattern = pattern_of(ctx.vm, this_id, "");
            match mf_parse(&pattern) {
                Ok(segs) => {
                    let id = ctx.vm.heap.alloc_string(&mf_to_pattern(&segs));
                    Some(ctx.ok_val(id as u64))
                }
                Err(e) => Some(Err(e)),
            }
        }

        ("java/text/MessageFormat", "setLocale") => {
            let this_id = ctx.this();
            let loc = ctx.arg(1);
            set_field(ctx.vm, this_id, "locale", loc);
            Some(ctx.ok_void())
        }

        ("java/text/MessageFormat", "getLocale") => {
            let this_id = ctx.this();
            Some(ctx.ok_val(field_u32(ctx.vm, this_id, "locale") as u64))
        }

        ("java/text/MessageFormat", "setFormat") => {
            let this_id = ctx.this();
            let pattern = pattern_of(ctx.vm, this_id, "");
            let segs = match mf_parse(&pattern) {
                Ok(s) => s,
                Err(e) => return Some(Err(e)),
            };

            let count = mf_args_of(&segs).len();
            let idx = ctx.arg_i32(1);
            if idx < 0 || idx as usize >= count {
                return Some(Err(format!("java.lang.ArrayIndexOutOfBoundsException: {}", idx)));
            }
            let fmt = ctx.arg(2);
            set_field(ctx.vm, this_id, &format!("ovr_{}", idx), fmt);
            Some(ctx.ok_void())
        }

        ("java/text/MessageFormat", "setFormatByArgumentIndex") => {
            let this_id = ctx.this();
            let pattern = pattern_of(ctx.vm, this_id, "");
            let segs = match mf_parse(&pattern) {
                Ok(s) => s,
                Err(e) => return Some(Err(e)),
            };

            let arg_idx = ctx.arg(1) as usize;
            let fmt = ctx.arg(2);
            for (i, a) in mf_args_of(&segs).iter().enumerate() {
                if a.index == arg_idx {
                    set_field(ctx.vm, this_id, &format!("ovr_{}", i), fmt);
                }
            }

            Some(ctx.ok_void())
        }

        ("java/text/MessageFormat", "setFormats") => {
            let this_id = ctx.this();
            let arr = object_array_elems(ctx.vm, ctx.arg(1));
            for (i, fmt) in arr.iter().enumerate() {
                set_field(ctx.vm, this_id, &format!("ovr_{}", i), *fmt);
            }

            Some(ctx.ok_void())
        }

        ("java/text/MessageFormat", "getFormats") => {
            let this_id = ctx.this();
            let pattern = pattern_of(ctx.vm, this_id, "");
            let segs = match mf_parse(&pattern) {
                Ok(s) => s,
                Err(e) => return Some(Err(e)),
            };

            let mut ids = Vec::new();
            for (i, a) in mf_args_of(&segs).iter().enumerate() {
                let ovr = field_u32(ctx.vm, this_id, &format!("ovr_{}", i));
                if ovr != 0 {
                    ids.push(ovr);
                } else {
                    ids.push(make_subformat(ctx.vm, a));
                }
            }

            let arr = ctx.vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("Ljava/text/Format;"), data: ArrayData::Object(ids) });
            Some(ctx.ok_val(arr as u64))
        }

        ("java/text/MessageFormat", "getFormatsByArgumentIndex") => {
            let this_id = ctx.this();
            let pattern = pattern_of(ctx.vm, this_id, "");
            let segs = match mf_parse(&pattern) {
                Ok(s) => s,
                Err(e) => return Some(Err(e)),
            };

            let elems = mf_args_of(&segs);
            let len = elems.iter().map(|a| a.index + 1).max().unwrap_or(0);
            let mut ids = vec![0u32; len];
            for (i, a) in elems.iter().enumerate() {
                let ovr = field_u32(ctx.vm, this_id, &format!("ovr_{}", i));
                let f = if ovr != 0 { ovr } else { make_subformat(ctx.vm, a) };
                ids[a.index] = f;
            }

            let arr = ctx.vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("Ljava/text/Format;"), data: ArrayData::Object(ids) });
            Some(ctx.ok_val(arr as u64))
        }

        (c, crate::vm::METHOD_EQUALS) if (c == "java/text/MessageFormat" || c == "java/text/Format") && receiver_class(ctx.vm, ctx.this()).contains("MessageFormat") => {
            let this_id = ctx.this();
            let other = ctx.arg(1);
            if other == this_id {
                return Some(ctx.ok_bool(true));
            }

            let is_mf = matches!(ctx.vm.heap.get(other), Some(DalvikObject::Instance { class_name, .. }) if class_name.contains("MessageFormat"));
            if !is_mf {
                return Some(ctx.ok_bool(false));
            }
            let same = pattern_of(ctx.vm, this_id, "") == pattern_of(ctx.vm, other, "")
                && field_u32(ctx.vm, this_id, "locale") == field_u32(ctx.vm, other, "locale");
            Some(ctx.ok_bool(same))
        }

        (c, crate::vm::METHOD_HASH_CODE) if (c == "java/text/MessageFormat" || c == "java/text/Format") && receiver_class(ctx.vm, ctx.this()).contains("MessageFormat") => {
            let this_id = ctx.this();
            let pattern = pattern_of(ctx.vm, this_id, "");
            match mf_parse(&pattern) {
                Ok(segs) => Some(ctx.ok_val(java_string_hash(&mf_literal_text(&segs)) as u32 as u64)),
                Err(e) => Some(Err(e)),
            }
        }

        (c, "clone") if (c == "java/text/MessageFormat" || c == "java/text/Format" || c == "java/text/ChoiceFormat") && (receiver_class(ctx.vm, ctx.this()).contains("MessageFormat") || receiver_class(ctx.vm, ctx.this()).contains("ChoiceFormat")) => {
            let this_id = ctx.this();
            let (class_name, fields) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, fields }) => (*class_name, fields.clone()),
                _ => return Some(ctx.ok_val(this_id as u64)),
            };

            let id = ctx.vm.heap.alloc(DalvikObject::Instance { class_name, fields });
            Some(ctx.ok_val(id as u64))
        }

        ("java/text/ChoiceFormat", "<init>") => {
            let this_id = ctx.this();
            if ctx.sig.is_some_and(|sg| sg.starts_with("([D")) {
                let limits = match ctx.vm.heap.get(ctx.arg(1)) {
                    Some(DalvikObject::Array { data: ArrayData::Double(v), .. }) => v.clone(),
                    _ => Vec::new(),
                };

                let fmts = object_array_elems(ctx.vm, ctx.arg(2));
                let segs: Vec<CfSeg> = limits.iter().enumerate().map(|(i, l)| {
                    let fid = fmts.get(i).copied().unwrap_or(0);
                    CfSeg { limit: *l, less: false, format: ctx.vm.heap.get_string(fid).map(|s| s.to_string()).unwrap_or_default() }
                }).collect();
                cf_store(ctx.vm, this_id, &segs);
                Some(ctx.ok_void())
            } else {
                let text = ctx.string_arg(1);

                match cf_parse(&text) {
                    Ok(segs) => {
                        cf_store(ctx.vm, this_id, &segs);
                        Some(ctx.ok_void())
                    }
                    Err(e) => Some(Err(e)),
                }
            }
        }

        ("java/text/ChoiceFormat", "applyPattern") => {
            let this_id = ctx.this();
            let text = ctx.string_arg(1);
            match cf_parse(&text) {
                Ok(segs) => {
                    cf_store(ctx.vm, this_id, &segs);
                    Some(ctx.ok_void())
                }
                Err(e) => Some(Err(e)),
            }
        }

        ("java/text/ChoiceFormat", "toPattern") => {
            let this_id = ctx.this();
            let segs = cf_load(ctx.vm, this_id);
            let id = ctx.vm.heap.alloc_string(&cf_to_pattern(&segs));
            Some(ctx.ok_val(id as u64))
        }

        ("java/text/ChoiceFormat", "getLimits") => {
            let this_id = ctx.this();
            let limits = match ctx.vm.heap.get(field_u32(ctx.vm, this_id, "cf_limits")) {
                Some(DalvikObject::Array { data: ArrayData::Double(v), .. }) => v.clone(),
                _ => Vec::new(),
            };

            let arr = ctx.vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("D"), data: ArrayData::Double(limits) });
            Some(ctx.ok_val(arr as u64))
        }

        ("java/text/ChoiceFormat", "getFormats") => {
            let this_id = ctx.this();
            let fmts = object_array_elems(ctx.vm, field_u32(ctx.vm, this_id, "cf_formats"));
            let arr = ctx.vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("Ljava/lang/String;"), data: ArrayData::Object(fmts) });
            Some(ctx.ok_val(arr as u64))
        }

        ("java/text/ChoiceFormat", "setChoices") => {
            let this_id = ctx.this();
            let limits = match ctx.vm.heap.get(ctx.arg(1)) {
                Some(DalvikObject::Array { data: ArrayData::Double(v), .. }) => v.clone(),
                _ => Vec::new(),
            };

            let fmts = object_array_elems(ctx.vm, ctx.arg(2));
            let segs: Vec<CfSeg> = limits.iter().enumerate().map(|(i, l)| {
                let fid = fmts.get(i).copied().unwrap_or(0);
                CfSeg { limit: *l, less: false, format: ctx.vm.heap.get_string(fid).map(|s| s.to_string()).unwrap_or_default() }
            }).collect();
            cf_store(ctx.vm, this_id, &segs);
            Some(ctx.ok_void())
        }

        ("java/text/ChoiceFormat", "nextDouble") => {
            let d = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val(next_up_f64(d).to_bits()))
        }

        ("java/text/ChoiceFormat", "previousDouble") => {
            let d = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val(next_down_f64(d).to_bits()))
        }

        ("java/text/FieldPosition", "<init>") => {
            let this_id = ctx.this();
            if ctx.sig.is_some_and(|sg| sg.contains("Field")) {
                let attr = ctx.arg(1);
                let f = match ctx.vm.heap.get(attr) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get("field").copied().unwrap_or(0),
                    _ => 0,
                };

                set_field(ctx.vm, this_id, "field", f);
                set_field(ctx.vm, this_id, "field_attribute", attr);
            } else {
                let f = ctx.arg(1);
                set_field(ctx.vm, this_id, "field", f);
            }

            Some(ctx.ok_void())
        }

        ("java/text/FieldPosition", "getField") => {
            let this_id = ctx.this();
            Some(ctx.ok_val(field_u32(ctx.vm, this_id, "field") as u64))
        }

        ("java/text/FieldPosition", "getFieldAttribute") => {
            let this_id = ctx.this();
            Some(ctx.ok_val(field_u32(ctx.vm, this_id, "field_attribute") as u64))
        }

        ("java/text/FieldPosition", "getBeginIndex") => {
            let this_id = ctx.this();
            Some(ctx.ok_val(field_u32(ctx.vm, this_id, "begin_index") as u64))
        }

        ("java/text/FieldPosition", "getEndIndex") => {
            let this_id = ctx.this();
            Some(ctx.ok_val(field_u32(ctx.vm, this_id, "end_index") as u64))
        }

        ("java/text/FieldPosition", "setBeginIndex") => {
            let this_id = ctx.this();
            let v = ctx.arg(1);
            set_field(ctx.vm, this_id, "begin_index", v);
            Some(ctx.ok_void())
        }

        ("java/text/FieldPosition", "setEndIndex") => {
            let this_id = ctx.this();
            let v = ctx.arg(1);
            set_field(ctx.vm, this_id, "end_index", v);
            Some(ctx.ok_void())
        }

        ("java/text/FieldPosition", crate::vm::METHOD_EQUALS) => {
            let this_id = ctx.this();
            let other = ctx.arg(1);
            if other == this_id {
                return Some(ctx.ok_bool(true));
            }

            let is_fp = matches!(ctx.vm.heap.get(other), Some(DalvikObject::Instance { class_name, .. }) if class_name.contains("FieldPosition"));
            if !is_fp {
                return Some(ctx.ok_bool(false));
            }
            let same = field_u32(ctx.vm, this_id, "field") == field_u32(ctx.vm, other, "field")
                && field_u32(ctx.vm, this_id, "begin_index") == field_u32(ctx.vm, other, "begin_index")
                && field_u32(ctx.vm, this_id, "end_index") == field_u32(ctx.vm, other, "end_index");
            Some(ctx.ok_bool(same))
        }

        ("java/text/ParsePosition", "<init>") => {
            let this_id = ctx.this();
            let idx = ctx.arg(1);
            set_field(ctx.vm, this_id, "index", idx);
            set_field(ctx.vm, this_id, "error_index", u32::MAX);
            Some(ctx.ok_void())
        }

        ("java/text/ParsePosition", "getIndex") => {
            let this_id = ctx.this();
            Some(ctx.ok_val(field_u32(ctx.vm, this_id, "index") as u64))
        }

        ("java/text/ParsePosition", "setIndex") => {
            let this_id = ctx.this();
            let v = ctx.arg(1);
            set_field(ctx.vm, this_id, "index", v);
            Some(ctx.ok_void())
        }

        ("java/text/ParsePosition", "getErrorIndex") => {
            let this_id = ctx.this();
            Some(ctx.ok_val(field_u32(ctx.vm, this_id, "error_index") as u64))
        }

        ("java/text/ParsePosition", "setErrorIndex") => {
            let this_id = ctx.this();
            let v = ctx.arg(1);
            set_field(ctx.vm, this_id, "error_index", v);
            Some(ctx.ok_void())
        }

        ("java/text/SimpleDateFormat", "<init>") | ("java/text/DateFormat", "<init>") | ("java/text/DecimalFormat", "<init>") => {
            let this_id = ctx.this();
            if ctx.args.len() > 1 {
                let p = ctx.arg(1);
                if ctx.vm.heap.get_string(p).is_some() {
                    set_field(ctx.vm, this_id, crate::vm::FIELD_PATTERN, p);
                }
            }

            Some(ctx.ok_void())
        }

        ("java/text/SimpleDateFormat", "applyPattern") | ("java/text/DecimalFormat", "applyPattern") => {
            let this_id = ctx.this();
            let p = ctx.arg(1);
            if ctx.vm.heap.get_string(p).is_some() {
                set_field(ctx.vm, this_id, crate::vm::FIELD_PATTERN, p);
            }

            Some(ctx.ok_void())
        }

        ("java/text/SimpleDateFormat", "toPattern") | ("java/text/DecimalFormat", "toPattern") => {
            let this_id = ctx.this();
            let pid = field_u32(ctx.vm, this_id, crate::vm::FIELD_PATTERN);
            if pid != 0 {
                return Some(ctx.ok_val(pid as u64));
            }

            let id = ctx.vm.heap.alloc_string("");
            Some(ctx.ok_val(id as u64))
        }

        (c, "setTimeZone") if c == "java/text/DateFormat" || c == "java/text/SimpleDateFormat" => {
            let this_id = ctx.this();
            let tz_arg = ctx.arg(1);
            let (off, zsid) = match ctx.vm.heap.get(tz_arg) {
                Some(DalvikObject::Instance { fields, .. }) => (fields.get(crate::vm::FIELD_RAW_OFFSET).copied().unwrap_or(0), fields.get(crate::vm::FIELD_TZ_ID).copied().unwrap_or(0)),
                _ => (0, 0),
            };

            set_field(ctx.vm, this_id, "tz_offset", off);
            set_field(ctx.vm, this_id, crate::vm::FIELD_TZ_ID, zsid);
            let calendar_id = field_u32(ctx.vm, this_id, "calendar");
            if calendar_id != 0 {
                set_field(ctx.vm, calendar_id, "tz_offset", off);
                set_field(ctx.vm, calendar_id, crate::vm::FIELD_TZ_ID, zsid);
            }
            Some(ctx.ok_void())
        }

        (c, "setCalendar") if c == "java/text/DateFormat" || c == "java/text/SimpleDateFormat" => {
            let this_id = ctx.this();
            let calendar_id = ctx.arg(1);
            if calendar_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            set_field(ctx.vm, this_id, "calendar", calendar_id);
            set_field(ctx.vm, this_id, "tz_offset", field_u32(ctx.vm, calendar_id, "tz_offset"));
            set_field(ctx.vm, this_id, crate::vm::FIELD_TZ_ID, field_u32(ctx.vm, calendar_id, crate::vm::FIELD_TZ_ID));
            Some(ctx.ok_void())
        }

        (c, "getCalendar") if c == "java/text/DateFormat" || c == "java/text/SimpleDateFormat" => {
            let this_id = ctx.this();
            let stored = field_u32(ctx.vm, this_id, "calendar");
            if stored != 0 {
                return Some(ctx.ok_val(stored as u64));
            }
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("tz_offset".to_string(), field_u32(ctx.vm, this_id, "tz_offset"));
            fields.insert(crate::vm::FIELD_TZ_ID.to_string(), field_u32(ctx.vm, this_id, crate::vm::FIELD_TZ_ID));
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/GregorianCalendar;"),
                fields: fields.into(),
            });
            set_field(ctx.vm, this_id, "calendar", id);
            Some(ctx.ok_val(id as u64))
        }

        (c, "getTimeZone") if c == "java/text/DateFormat" || c == "java/text/SimpleDateFormat" => {
            let this_id = ctx.this();
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_TZ_ID.to_string(), field_u32(ctx.vm, this_id, crate::vm::FIELD_TZ_ID));
            fields.insert(crate::vm::FIELD_RAW_OFFSET.to_string(), field_u32(ctx.vm, this_id, "tz_offset"));
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/TimeZone;"),
                fields: fields.into(),
            });
            Some(ctx.ok_val(id as u64))
        }

        ("java/text/NumberFormat", "setGroupingUsed") => {
            let this_id = ctx.this();
            set_field(ctx.vm, this_id, "groupingUsed", if ctx.arg(1) != 0 { 2 } else { 1 });
            Some(ctx.ok_void())
        }

        ("java/text/NumberFormat", "isGroupingUsed") => {
            let this_id = ctx.this();
            let stored = field_u32(ctx.vm, this_id, "groupingUsed");
            let used = if stored != 0 {
                stored == 2
            } else {
                parse_df_pattern(&pattern_of(ctx.vm, this_id, "#,##0.###")).grouping
            };
            Some(ctx.ok_bool(used))
        }

        ("java/text/NumberFormat", "getInstance") | ("java/text/NumberFormat", "getNumberInstance") => {
            let id = alloc_with_pattern(ctx, "Ljava/text/DecimalFormat;", "#,##0.###");
            Some(ctx.ok_val(id as u64))
        }

        ("java/text/NumberFormat", "getIntegerInstance") => {
            let id = alloc_with_pattern(ctx, "Ljava/text/DecimalFormat;", "#,##0");
            Some(ctx.ok_val(id as u64))
        }

        ("java/text/NumberFormat", "getCurrencyInstance") => {
            let id = alloc_with_pattern(ctx, "Ljava/text/DecimalFormat;", "$#,##0.00");
            Some(ctx.ok_val(id as u64))
        }

        ("java/text/NumberFormat", "getPercentInstance") => {
            let id = alloc_with_pattern(ctx, "Ljava/text/DecimalFormat;", "#,##0%");
            Some(ctx.ok_val(id as u64))
        }

        (c, "getInstance") if c == "java/text/DecimalFormatSymbols" || c == "java/text/DateFormatSymbols" => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name(&format!("L{};", c)),
                fields: crate::hash::InternalMap::default().into(),
            });
            Some(ctx.ok_val(id as u64))
        }

        ("java/text/DecimalFormatSymbols", "<init>") | ("java/text/DateFormatSymbols", "<init>") => Some(ctx.ok_void()),
        ("java/text/DecimalFormatSymbols", "getDecimalSeparator") => Some(ctx.ok_val('.' as u64)),
        ("java/text/DecimalFormatSymbols", "getGroupingSeparator") => Some(ctx.ok_val(',' as u64)),
        ("java/text/DecimalFormatSymbols", "getPercent") => Some(ctx.ok_val('%' as u64)),
        ("java/text/DecimalFormatSymbols", "getMinusSign") => Some(ctx.ok_val('-' as u64)),
        ("java/text/DecimalFormatSymbols", "getZeroDigit") => Some(ctx.ok_val('0' as u64)),
        ("java/text/DecimalFormatSymbols", "getDigit") => Some(ctx.ok_val('#' as u64)),
        ("java/text/DecimalFormatSymbols", "getPatternSeparator") => Some(ctx.ok_val(';' as u64)),
        ("java/text/DecimalFormatSymbols", "getCurrencySymbol") => {
            let id = ctx.vm.heap.alloc_string("$");
            Some(ctx.ok_val(id as u64))
        }

        ("java/text/DecimalFormatSymbols", "getInternationalCurrencySymbol") => {
            let id = ctx.vm.heap.alloc_string("USD");
            Some(ctx.ok_val(id as u64))
        }

        (_, "format") => {
            if ctx.is_static && class == "java/text/MessageFormat" {
                let pattern = ctx.string_arg(0);
                let elems = object_array_elems(ctx.vm, ctx.arg(1));
                return match mf_format(ctx.vm, &pattern, &elems, 0) {
                    Ok(s) => {
                        let id = ctx.vm.heap.alloc_string(&s);
                        Some(ctx.ok_val(id as u64))
                    }
                    Err(e) => Some(Err(e)),
                };
            }

            let this_id = ctx.this();
            let rcv_class = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, .. }) => *class_name,
                _ => "",
            };
            let is_mf = rcv_class.contains("MessageFormat");
            let is_cf = rcv_class.contains("ChoiceFormat");

            if ctx.sig_is(&["(Ljava/lang/Object;)Ljava/lang/String;"])
                && (is_mf || is_cf || rcv_class.contains("SimpleDateFormat") || rcv_class.contains("DecimalFormat") || class == "java/text/Format" || class == "java/text/MessageFormat" || class == "java/text/ChoiceFormat") {
                let obj = ctx.arg(1);
                let sb_id = make_string_buffer(ctx.vm);
                return match invoke_instance_method(ctx.vm, this_id, "format", &[obj, sb_id, 0]) {
                    Ok(_) => {
                        let sid = field_u32(ctx.vm, sb_id, crate::vm::FIELD_VALUE);
                        Some(ctx.ok_val(sid as u64))
                    }
                    Err(e) => Some(Err(e)),
                };
            }

            if is_mf {
                let pattern = pattern_of(ctx.vm, this_id, "");
                let elems = object_array_elems(ctx.vm, ctx.arg(1));
                return match mf_format(ctx.vm, &pattern, &elems, this_id) {
                    Ok(s) => {
                        if is_buffer_form(ctx) {
                            let sb_id = ctx.arg(2);
                            append_to_buffer(ctx, sb_id, &s);
                            Some(ctx.ok_val(sb_id as u64))
                        } else {
                            let id = ctx.vm.heap.alloc_string(&s);
                            Some(ctx.ok_val(id as u64))
                        }
                    }

                    Err(e) => Some(Err(e)),
                };
            }
            if is_cf {
                let segs = cf_load(ctx.vm, this_id);
                let (value, buffer) = if ctx.sig.is_some_and(|sg| sg.starts_with("(D")) {
                    (f64::from_bits(ctx.arg_u64(1)), if is_buffer_form(ctx) { ctx.arg(3) } else { 0 })
                } else if ctx.sig.is_some_and(|sg| sg.starts_with("(J")) {
                    (ctx.arg_u64(1) as i64 as f64, if is_buffer_form(ctx) { ctx.arg(3) } else { 0 })
                } else {
                    match number_value(ctx.vm, ctx.arg(1)) {
                        Some(NumVal::Long(v)) => (v as f64, if is_buffer_form(ctx) { ctx.arg(2) } else { 0 }),
                        Some(NumVal::Double(v)) => (v, if is_buffer_form(ctx) { ctx.arg(2) } else { 0 }),
                        None => return Some(Err(iae("Cannot format given Object as a Number"))),
                    }
                };

                let s = cf_select(&segs, value);
                if buffer != 0 {
                    append_to_buffer(ctx, buffer, &s);
                    return Some(ctx.ok_val(buffer as u64));
                }
                let id = ctx.vm.heap.alloc_string(&s);

                return Some(ctx.ok_val(id as u64));
            }
            if rcv_class.contains("SimpleDateFormat") || class == "java/text/DateFormat" || class == "java/text/SimpleDateFormat" {
                let pattern = pattern_of(ctx.vm, this_id, "yyyy-MM-dd");
                let arg_id = ctx.arg(1);
                let ms = match date_millis(ctx.vm, arg_id) {
                    Some(ms) => ms,
                    None => match number_value(ctx.vm, arg_id) {
                        Some(NumVal::Long(v)) => v,
                        Some(NumVal::Double(v)) => v as i64,
                        None => return Some(Err("java.lang.IllegalArgumentException: Cannot format given Object as a Date".to_string())),
                    },
                };

                let offset = tz_offset_at(ctx.vm, this_id, ms);
                let s = sdf_format(&pattern, ms, offset);
                if is_buffer_form(ctx) {
                    let sb_id = ctx.arg(2);
                    append_to_buffer(ctx, sb_id, &s);
                    return Some(ctx.ok_val(sb_id as u64));
                }

                let id = ctx.vm.heap.alloc_string(&s);
                return Some(ctx.ok_val(id as u64));
            }
            if rcv_class.contains("DecimalFormat") || class == "java/text/NumberFormat" || class == "java/text/DecimalFormat" {
                let pattern = pattern_of(ctx.vm, this_id, "#,##0.###");
                let mut pat = parse_df_pattern(&pattern);
                let grouping_stored = field_u32(ctx.vm, this_id, "groupingUsed");
                if grouping_stored != 0 {
                    pat.grouping = grouping_stored == 2 && pat.grouping;
                }
                let s = if ctx.sig.is_some_and(|s| s.starts_with("(D")) {
                    df_format_double(&pat, f64::from_bits(ctx.arg_u64(1)))
                } else if ctx.sig.is_some_and(|s| s.starts_with("(F")) {
                    df_format_double(&pat, f32::from_bits(ctx.arg(1)) as f64)
                } else if ctx.sig.is_some_and(|s| s.starts_with("(J")) {
                    df_format_long(&pat, ctx.arg_u64(1) as i64)
                } else {
                    match number_value(ctx.vm, ctx.arg(1)) {
                        Some(NumVal::Long(v)) => df_format_long(&pat, v),
                        Some(NumVal::Double(v)) => df_format_double(&pat, v),
                        None => return Some(Err("java.lang.IllegalArgumentException: Cannot format given Object as a Number".to_string())),
                    }
                };

                if is_buffer_form(ctx) {
                    let sb_id = ctx.arg(2);
                    append_to_buffer(ctx, sb_id, &s);
                    return Some(ctx.ok_val(sb_id as u64));
                }
                let id = ctx.vm.heap.alloc_string(&s);

                return Some(ctx.ok_val(id as u64));
            }
            None
        }

        (_, "parseObject") => {
            let this_id = ctx.this();
            let rcv_class = receiver_class(ctx.vm, this_id);
            let is_sdf = rcv_class.contains("SimpleDateFormat") || class == "java/text/DateFormat" || class == "java/text/SimpleDateFormat";
            let is_df = rcv_class.contains("DecimalFormat") || class == "java/text/NumberFormat" || class == "java/text/DecimalFormat";
            if !is_sdf && !is_df {
                return None;
            }

            if ctx.sig.is_some_and(|sg| sg.contains("ParsePosition")) || ctx.args.len() >= 3 {
                let text = ctx.string_arg(1);
                let pp = ctx.arg(2);
                if is_sdf {
                    let pattern = pattern_of(ctx.vm, this_id, "yyyy-MM-dd");
                    let offset = tz_offset_of(ctx.vm, this_id);

                    return match sdf_parse(&pattern, &text, offset) {
                        Ok(ms0) => {
                            let total = tz_offset_at(ctx.vm, this_id, ms0);
                            let ms = if total != offset { ms0 + offset - total } else { ms0 };
                            if pp != 0 {
                                set_field(ctx.vm, pp, "index", text.chars().count() as u32);
                            }

                            let id = make_date(ctx.vm, ms);
                            Some(ctx.ok_val(id as u64))
                        }
                        Err(_) => {
                            if pp != 0 {
                                set_field(ctx.vm, pp, "error_index", 0);
                            }

                            Some(ctx.ok_val(0))
                        }
                    };
                }
                return match df_parse(&text) {
                    Ok(nv) => {
                        if pp != 0 {
                            set_field(ctx.vm, pp, "index", text.chars().count() as u32);
                        }

                        let id = make_number(ctx.vm, nv);
                        Some(ctx.ok_val(id as u64))
                    }
                    Err(_) => {
                        if pp != 0 {
                            set_field(ctx.vm, pp, "error_index", 0);
                        }

                        Some(ctx.ok_val(0))
                    }
                };
            }
            let text_id = ctx.arg(1);
            let mut pp_fields = crate::hash::InternalMap::default();
            pp_fields.insert("index".to_string(), 0);
            pp_fields.insert("error_index".to_string(), u32::MAX);
            let pp_id = ctx.vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/text/ParsePosition;"), fields: pp_fields.into() });

            match invoke_instance_method(ctx.vm, this_id, "parseObject", &[text_id, pp_id]) {
                Ok(v) if v != 0 => Some(ctx.ok_val(v)),
                Ok(_) => {
                    let text = ctx.vm.heap.get_string(text_id).map(|s| s.to_string()).unwrap_or_default();
                    Some(Err(format!("java.text.ParseException: Unparseable text: \"{}\"", text)))
                }
                Err(e) => Some(Err(e)),
            }
        }

        (_, "parse") => {
            let this_id = ctx.this();
            let rcv_class = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, .. }) => *class_name,
                _ => "",
            };

            let text = ctx.string_arg(1);
            if rcv_class.contains("SimpleDateFormat") || class == "java/text/DateFormat" || class == "java/text/SimpleDateFormat" {
                let pattern = pattern_of(ctx.vm, this_id, "yyyy-MM-dd");
                let offset = tz_offset_of(ctx.vm, this_id);
                return match sdf_parse(&pattern, &text, offset) {
                    Ok(ms0) => {
                        let total = tz_offset_at(ctx.vm, this_id, ms0);
                        let ms = if total != offset { ms0 + offset - total } else { ms0 };
                        let id = make_date(ctx.vm, ms);
                        Some(ctx.ok_val(id as u64))
                    }

                    Err(_) => Some(Err(format!("java.text.ParseException: Unparseable date: \"{}\"", text))),
                };
            }
            if rcv_class.contains("DecimalFormat") || class == "java/text/NumberFormat" || class == "java/text/DecimalFormat" {
                return match df_parse(&text) {
                    Ok(nv) => {
                        let id = make_number(ctx.vm, nv);
                        Some(ctx.ok_val(id as u64))
                    }
                    Err(e) => Some(Err(e)),
                };
            }

            None
        }

        _ => None,
    }
}
