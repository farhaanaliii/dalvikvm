use super::context::NativeContext;
use super::util::{civil_from_days, days_from_civil, iana_offsets_at};
use crate::vm::{DalvikObject, Vm};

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

fn ms_from_parts(year: i32, month: u32, day: u32, hour: u32, min: u32, sec: u32, millis: u32, offset: i64) -> i64 {
    let total_months = year as i64 * 12 + month as i64;
    let y = total_months.div_euclid(12) as i32;
    let m0 = total_months.rem_euclid(12) as u32;
    let days = days_from_civil(y, m0, 1) + (day as i64 - 1);
    days * 86400000 + hour as i64 * 3600000 + min as i64 * 60000 + sec as i64 * 1000 + millis as i64 - offset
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
                'h' => out.push_str(&pad_num(if p.hour % 12 == 0 { 12 } else { p.hour % 12 }, count)),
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
                'w' => out.push_str(&pad_num((p.doy - 1) / 7 + 1, count)),
                'W' => out.push_str(&pad_num((p.day - 1) / 7 + 1, count)),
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
    Ok(ms_from_parts(year, month, day, hour, min, sec, millis, offset))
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
    let multiplier = if prefix.contains('%') || suffix.contains('%') || neg_prefix.as_deref().map_or(false, |p| p.contains('%')) {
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

fn get_field(vm: &Vm, id: u32, name: &str) -> u32 {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(name).copied().unwrap_or(0),
        _ => 0,
    }
}

fn set_field(vm: &mut Vm, id: u32, name: &str, val: u32) {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id) {
        fields.insert(name.to_string(), val);
    }
}

fn pattern_of(vm: &Vm, id: u32, default: &str) -> String {
    let pid = get_field(vm, id, "pattern");
    if pid != 0 {
        if let Some(s) = vm.heap.get_string(pid) {
            return s.to_string();
        }
    }
    default.to_string()
}

fn tz_offset_of(vm: &Vm, id: u32) -> i64 {
    get_field(vm, id, "tz_offset") as i32 as i64
}

fn tz_offset_at(vm: &Vm, id: u32, ms: i64) -> i64 {
    let zid = get_field(vm, id, "tz_id");
    if zid != 0 {
        if let Some(zs) = vm.heap.get_string(zid) {
            if let Some((raw, dst)) = iana_offsets_at(zs, ms) {
                return (raw + dst) as i64;
            }
        }
    }
    tz_offset_of(vm, id)
}

fn date_millis(vm: &Vm, id: u32) -> Option<i64> {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            if fields.contains_key("time_low") || fields.contains_key("time_high") {
                let low = fields.get("time_low").copied().unwrap_or(0) as u64;
                let high = fields.get("time_high").copied().unwrap_or(0) as u64;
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
            let low = fields.get("value").copied().unwrap_or(0);
            let high = fields.get("value_high").copied().unwrap_or(0);
            if class_name.contains("Double") {
                Some(NumVal::Double(f64::from_bits((low as u64) | ((high as u64) << 32))))
            } else if class_name.contains("Float") {
                Some(NumVal::Double(f32::from_bits(low) as f64))
            } else if class_name.contains("Long") {
                Some(NumVal::Long(((low as u64) | ((high as u64) << 32)) as i64))
            } else if class_name.contains("Integer") || class_name.contains("Short") || class_name.contains("Byte") {
                Some(NumVal::Long(low as i32 as i64))
            } else if class_name.contains("BigInteger") || class_name.contains("BigDecimal") {
                None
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
    let mut fields = std::collections::HashMap::new();
    fields.insert("value".to_string(), low);
    fields.insert("value_high".to_string(), high);
    vm.heap.alloc(DalvikObject::Instance { class_name: class_name.to_string(), fields })
}

fn make_date(vm: &mut Vm, ms: i64) -> u32 {
    let mut fields = std::collections::HashMap::new();
    fields.insert("time_low".to_string(), ms as u32);
    fields.insert("time_high".to_string(), (ms >> 32) as u32);
    vm.heap.alloc(DalvikObject::Instance { class_name: "Ljava/util/Date;".to_string(), fields })
}

fn append_to_buffer(ctx: &mut NativeContext, sb_id: u32, text: &str) {
    let cur = match ctx.vm.heap.get(sb_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let vid = fields.get("value").copied().unwrap_or(0);
            ctx.vm.heap.get_string(vid).map(|s| s.to_string()).unwrap_or_default()
        }
        _ => String::new(),
    };
    let new_id = ctx.vm.heap.alloc_string(&format!("{}{}", cur, text));
    set_field(ctx.vm, sb_id, "value", new_id);
}

fn alloc_with_pattern(ctx: &mut NativeContext, class_name: &str, pattern: &str) -> u32 {
    let pid = ctx.vm.heap.alloc_string(pattern);
    let mut fields = std::collections::HashMap::new();
    fields.insert("pattern".to_string(), pid);
    ctx.vm.heap.alloc(DalvikObject::Instance { class_name: class_name.to_string(), fields })
}

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    let class = ctx.class;
    let method = ctx.method;
    match (class, method) {
        ("java/text/SimpleDateFormat", "<init>") | ("java/text/DateFormat", "<init>") => {
            let this_id = ctx.this();
            if ctx.args.len() > 1 {
                let p = ctx.arg(1);
                if ctx.vm.heap.get_string(p).is_some() {
                    set_field(ctx.vm, this_id, "pattern", p);
                }
            }
            Some(ctx.ok_void())
        }
        ("java/text/SimpleDateFormat", "applyPattern") | ("java/text/DecimalFormat", "applyPattern") => {
            let this_id = ctx.this();
            let p = ctx.arg(1);
            if ctx.vm.heap.get_string(p).is_some() {
                set_field(ctx.vm, this_id, "pattern", p);
            }
            Some(ctx.ok_void())
        }
        ("java/text/SimpleDateFormat", "toPattern") | ("java/text/DecimalFormat", "toPattern") => {
            let this_id = ctx.this();
            let pid = get_field(ctx.vm, this_id, "pattern");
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
                Some(DalvikObject::Instance { fields, .. }) => (fields.get("raw_offset").copied().unwrap_or(0), fields.get("tz_id").copied().unwrap_or(0)),
                _ => (0, 0),
            };
            set_field(ctx.vm, this_id, "tz_offset", off);
            set_field(ctx.vm, this_id, "tz_id", zsid);
            Some(ctx.ok_void())
        }
        ("java/text/DecimalFormat", "<init>") => {
            let this_id = ctx.this();
            if ctx.args.len() > 1 {
                let p = ctx.arg(1);
                if ctx.vm.heap.get_string(p).is_some() {
                    set_field(ctx.vm, this_id, "pattern", p);
                }
            }
            Some(ctx.ok_void())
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
                class_name: format!("L{};", c),
                fields: std::collections::HashMap::new(),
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
            let this_id = ctx.this();
            let rcv_class = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, .. }) => class_name.clone(),
                _ => String::new(),
            };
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
                if ctx.sig.map_or(false, |sg| sg.contains("Ljava/lang/StringBuffer;")) {
                    let sb_id = ctx.arg(2);
                    append_to_buffer(ctx, sb_id, &s);
                    return Some(ctx.ok_val(sb_id as u64));
                }
                let id = ctx.vm.heap.alloc_string(&s);
                return Some(ctx.ok_val(id as u64));
            }
            if rcv_class.contains("DecimalFormat") || class == "java/text/NumberFormat" || class == "java/text/DecimalFormat" {
                let pattern = pattern_of(ctx.vm, this_id, "#,##0.###");
                let pat = parse_df_pattern(&pattern);
                let s = if ctx.sig.map_or(false, |s| s.starts_with("(D")) {
                    df_format_double(&pat, f64::from_bits(ctx.arg_u64(1)))
                } else if ctx.sig.map_or(false, |s| s.starts_with("(F")) {
                    df_format_double(&pat, f32::from_bits(ctx.arg(1)) as f64)
                } else if ctx.sig.map_or(false, |s| s.starts_with("(J")) {
                    df_format_long(&pat, ctx.arg_u64(1) as i64)
                } else {
                    match number_value(ctx.vm, ctx.arg(1)) {
                        Some(NumVal::Long(v)) => df_format_long(&pat, v),
                        Some(NumVal::Double(v)) => df_format_double(&pat, v),
                        None => return Some(Err("java.lang.IllegalArgumentException: Cannot format given Object as a Number".to_string())),
                    }
                };
                if ctx.sig.map_or(false, |sg| sg.contains("Ljava/lang/StringBuffer;")) {
                    let sb_id = ctx.arg(2);
                    append_to_buffer(ctx, sb_id, &s);
                    return Some(ctx.ok_val(sb_id as u64));
                }
                let id = ctx.vm.heap.alloc_string(&s);
                return Some(ctx.ok_val(id as u64));
            }
            None
        }
        (_, "parse") => {
            let this_id = ctx.this();
            let rcv_class = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, .. }) => class_name.clone(),
                _ => String::new(),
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
                    Err(e) => Some(Err(e)),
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
