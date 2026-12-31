use crate::native::common::{clean_class_name, format_arg, to_i8_vec};
use crate::native::call::NativeCall;
use crate::native::bodies::{check_receiver, BUILDER_RECEIVERS};
use crate::vm::{ArrayData, DalvikObject, NativeResource, Vm};

#[derive(Clone)]
enum FmtArg {
    Int(i64, u32),
    Float(f64),
    Text(String, u32),
    Bool(bool),
    Char(char),
    Null,
    Obj(String, u32),
}

impl FmtArg {
    fn as_text(&self) -> String {
        match self {
            FmtArg::Int(v, _) => v.to_string(),
            FmtArg::Float(v) => crate::native::common::format_java_double(*v),
            FmtArg::Text(s, _) => s.clone(),
            FmtArg::Bool(b) => b.to_string(),
            FmtArg::Char(c) => c.to_string(),
            FmtArg::Null => "null".to_string(),
            FmtArg::Obj(s, _) => s.clone(),
        }
    }
}

fn classify_format_arg(vm: &mut crate::vm::Vm, oid: u32) -> FmtArg {
    if oid == 0 {
        return FmtArg::Null;
    }
    if let Some(s) = vm.heap.get_string(oid) {
        return FmtArg::Text(s.to_string(), oid);
    }
    if let Some(DalvikObject::Instance { class_name, fields }) = vm.heap.get(oid).cloned() {
        let value = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0);
        let value_high = fields.get(crate::vm::FIELD_VALUE_HIGH).copied().unwrap_or(0);

        return match clean_class_name(class_name) {
            "java/lang/Integer" => FmtArg::Int(value as i32 as i64, 32),
            "java/lang/Long" => FmtArg::Int((value as u64 | ((value_high as u64) << 32)) as i64, 64),
            "java/lang/Short" => FmtArg::Int(value as u16 as i16 as i64, 16),
            "java/lang/Byte" => FmtArg::Int(value as u8 as i8 as i64, 8),
            "java/lang/Character" => FmtArg::Char(char::from_u32(value).unwrap_or('\u{FFFD}')),
            "java/lang/Boolean" => FmtArg::Bool(value != 0),
            "java/lang/Double" => FmtArg::Float(f64::from_bits(value as u64 | ((value_high as u64) << 32))),
            "java/lang/Float" => FmtArg::Float(f32::from_bits(value) as f64),
            _ => FmtArg::Obj(crate::native::util::value_to_string(vm, oid), oid),
        };
    }

    FmtArg::Obj(crate::native::util::value_to_string(vm, oid), oid)
}

fn fmt_pad(body: &str, width: Option<usize>, left: bool, zero: bool) -> String {
    let w = match width {
        Some(w) => w,
        None => return body.to_string(),
    };

    let cur = body.chars().count();
    if cur >= w {
        return body.to_string();
    }
    let padn = w - cur;

    if left {
        format!("{}{}", body, " ".repeat(padn))
    } else if zero {
        let (sign, rest) = if let Some(r) = body.strip_prefix('-') {
            ("-", r)
        } else if let Some(r) = body.strip_prefix('+') {
            ("+", r)
        } else if let Some(r) = body.strip_prefix(' ') {
            (" ", r)
        } else {
            ("", body)
        };

        let (prefix, rest2) = if let Some(r) = rest.strip_prefix("0x") {
            ("0x", r)
        } else if let Some(r) = rest.strip_prefix("0X") {
            ("0X", r)
        } else {
            ("", rest)
        };

        format!("{}{}{}{}", sign, prefix, "0".repeat(padn), rest2)
    } else {
        format!("{}{}", " ".repeat(padn), body)
    }
}

fn fmt_group_digits(int_part: &str) -> String {
    let bytes = int_part.as_bytes();
    let mut out = String::new();

    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }

        out.push(*b as char);
    }

    out
}

fn shortest_digits(v: f64) -> (String, i32) {
    let s = crate::native::common::format_java_double(v);
    let (mant, exp_part) = match s.split_once(['E', 'e']) {
        Some((m, e)) => (m, e.parse::<i32>().unwrap_or(0)),
        None => (s.as_str(), 0),
    };

    let (int_part, frac_part) = match mant.split_once('.') {
        Some((a, b)) => (a, b),
        None => (mant, ""),
    };

    let all = format!("{}{}", int_part, frac_part);
    let bytes = all.as_bytes();
    let mut first = 0usize;

    while first < bytes.len() && bytes[first] == b'0' {
        first += 1;
    }

    let mut digits = all[first..].to_string();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }

    let exp = int_part.len() as i32 - 1 - first as i32 + exp_part;
    (digits, exp)
}

fn round_half_up_digits(digits: &str, exp: i32, keep: usize) -> (String, i32) {
    if digits.len() <= keep {
        return (digits.to_string(), exp);
    }
    let kept = &digits[..keep];

    if digits.as_bytes()[keep] < b'5' {
        return (kept.to_string(), exp);
    }
    let mut out: Vec<u8> = kept.bytes().collect();
    let mut pos = out.len();
    let mut carry = true;

    while carry && pos > 0 {
        pos -= 1;
        if out[pos] == b'9' {
            out[pos] = b'0';
        } else {
            out[pos] += 1;
            carry = false;
        }
    }

    if carry {
        return ("1".to_string(), exp + 1);
    }

    (String::from_utf8(out).unwrap(), exp)
}

fn render_fixed(digits: &str, exp: i32, frac_digits: usize) -> String {
    let int_part: String;
    let mut frac_part = String::new();

    if exp >= 0 {
        let int_len = (exp + 1) as usize;
        if digits.len() >= int_len {
            int_part = digits[..int_len].to_string();
            frac_part = digits[int_len..].to_string();
        } else {
            let mut s = digits.to_string();
            while s.len() < int_len {
                s.push('0');
            }

            int_part = s;
        }
    } else {
        int_part = "0".to_string();

        for _ in 0..(-exp - 1) {
            frac_part.push('0');
        }

        frac_part.push_str(digits);
    }

    while frac_part.len() < frac_digits {
        frac_part.push('0');
    }

    frac_part.truncate(frac_digits);
    if frac_digits == 0 {
        int_part
    } else {
        format!("{}.{}", int_part, frac_part)
    }
}

fn fmt_sign(v: f64, plus: bool, space: bool) -> &'static str {
    if v.is_sign_negative() {
        "-"
    } else if plus {
        "+"
    } else if space {
        " "
    } else {
        ""
    }
}

fn double_hex_body(v: f64) -> String {
    if v == 0.0 {
        return "0.0p0".to_string();
    }
    let bits = v.to_bits();
    let exp_field = ((bits >> 52) & 0x7ff) as i32;
    let mant = bits & ((1u64 << 52) - 1);
    let hex = format!("{:013x}", mant);
    let hex = hex.trim_end_matches('0');
    let frac = if hex.is_empty() { "0" } else { hex };

    if exp_field == 0 {
        format!("0.{}p-1022", frac)
    } else {
        format!("1.{}p{}", frac, exp_field - 1023)
    }
}

fn hex_double(d: f64, prec: i32) -> String {
    if d == 0.0 || prec == 0 || prec >= 13 {
        return double_hex_body(d);
    }
    let mut dd = d;
    let exp_field = ((dd.to_bits() >> 52) & 0x7ff) as i32;
    let subnormal = exp_field == 0;

    if subnormal {
        dd *= 18014398509481984.0;
    }

    let precision_bits = 1 + prec * 4;
    let shift = 53 - precision_bits;
    let doppel = dd.to_bits();
    let mut new_signif = (doppel & 0x7fff_ffff_ffff_ffff) >> shift;
    let rounding_bits = doppel & ((1u64 << shift) - 1);
    let least_zero = new_signif & 1 == 0;
    let round = ((1u64 << (shift - 1)) & rounding_bits) != 0;
    let sticky = shift > 1 && ((!(1u64 << (shift - 1))) & rounding_bits) != 0;

    if (least_zero && round && sticky) || (!least_zero && round) {
        new_signif += 1;
    }

    let result = f64::from_bits(new_signif << shift);
    if result.is_infinite() {
        return "1.0p1024".to_string();
    }
    let res = double_hex_body(result);

    if !subnormal {
        return res;
    }
    let (mant_part, exp_part) = res.split_once('p').unwrap();
    let e: i32 = exp_part.parse().unwrap();

    format!("{}p{}", mant_part, e - 54)
}

fn hex_format_a(v: f64, precision: Option<usize>) -> String {
    let prec: i32 = match precision {
        None => 0,
        Some(0) => 1,
        Some(p) => p as i32,
    };

    let s = hex_double(v, prec);
    if prec == 0 {
        return s;
    }
    let (mant_part, exp_part) = s.split_once('p').unwrap();
    let (ip, fp) = mant_part.split_once('.').unwrap();
    let mut frac = fp.to_string();

    while (frac.len() as i32) < prec {
        frac.push('0');
    }

    format!("{}.{}p{}", ip, frac, exp_part)
}

// Shared varargs formatting for String.format and Console.format/printf:
// one Formatter implementation, so the two surfaces cannot drift.
pub(crate) fn format_varargs(vm: &mut Vm, fmt_id: u32, varargs_id: u32) -> Result<String, String> {
    let fmt_str = match vm.heap.get_string(fmt_id) {
        Some(s) => s.to_string(),
        None => return Err("java.lang.NullPointerException".to_string()),
    };
    let mut fmt_args: Vec<FmtArg> = Vec::new();
    if let Some(DalvikObject::Array { data: ArrayData::Object(obj_ids), .. }) = vm.heap.get(varargs_id) {
        let ids = obj_ids.clone();
        for oid in ids {
            fmt_args.push(classify_format_arg(vm, oid));
        }
    }
    java_format(&fmt_str, &fmt_args)
}

fn java_format(fmt: &str, args: &[FmtArg]) -> Result<String, String> {
    let chars: Vec<char> = fmt.chars().collect();
    let mut out = String::new();
    let mut i = 0usize;
    let mut ordinary = 0usize;
    let mut last_used: Option<usize> = None;

    while i < chars.len() {
        if chars[i] != '%' {
            out.push(chars[i]);
            i += 1;
            continue;
        }

        i += 1;
        if i >= chars.len() {
            return Err("java.util.UnknownFormatConversionException: Conversion = '%'".to_string());
        }
        if chars[i] == '%' {
            out.push('%');
            i += 1;
            continue;
        }

        if chars[i] == 'n' {
            out.push('\n');
            i += 1;
            continue;
        }

        let mut explicit: Option<usize> = None;
        {
            let mut j = i;
            let mut num = String::new();

            while j < chars.len() && chars[j].is_ascii_digit() {
                num.push(chars[j]);
                j += 1;
            }

            if j < chars.len() && chars[j] == '$' && !num.is_empty() {
                explicit = Some(num.parse::<usize>().unwrap_or(0));
                i = j + 1;
            }
        }

        let mut left = false;
        let mut zero = false;
        let mut plus = false;
        let mut space = false;
        let mut group = false;
        let mut alt = false;
        let mut reuse = false;

        while i < chars.len() {
            match chars[i] {
                '-' => left = true,
                '0' => zero = true,
                '+' => plus = true,
                ' ' => space = true,
                ',' => group = true,
                '#' => alt = true,
                '<' => reuse = true,
                _ => break,
            }

            i += 1;
        }

        let mut width: Option<usize> = None;
        {
            let mut num = String::new();

            while i < chars.len() && chars[i].is_ascii_digit() {
                num.push(chars[i]);
                i += 1;
            }

            if !num.is_empty() {
                width = num.parse::<usize>().ok();
            }
        }

        let mut precision: Option<usize> = None;
        if i < chars.len() && chars[i] == '.' {
            i += 1;
            let mut num = String::new();

            while i < chars.len() && chars[i].is_ascii_digit() {
                num.push(chars[i]);
                i += 1;
            }

            precision = num.parse::<usize>().ok();
        }

        if i >= chars.len() {
            return Err("java.util.UnknownFormatConversionException: Conversion = '%'".to_string());
        }
        let conv = chars[i];
        i += 1;

        if conv == '%' {
            out.push_str(&fmt_pad("%", width, left, false));
            continue;
        }

        if conv == 'n' {
            out.push('\n');
            continue;
        }

        let arg_idx = if let Some(e) = explicit {
            if e == 0 {
                return Err("java.util.MissingFormatArgumentException: Format specifier expects an argument".to_string());
            }
            e - 1
        } else if reuse {
            match last_used {
                Some(u) => u,
                None => return Err("java.util.MissingFormatArgumentException: Format specifier '<' expects a preceding argument".to_string()),
            }
        } else {
            let idx = ordinary;
            ordinary += 1;
            idx
        };

        let arg = match args.get(arg_idx) {
            Some(a) => {
                last_used = Some(arg_idx);
                a.clone()
            }

            None => return Err(format!("java.util.MissingFormatArgumentException: Format specifier '%{}'", conv)),
        };

        let rendered: String = match conv {
            'd' => {
                if precision.is_some() {
                    return Err("java.util.IllegalFormatPrecisionException".to_string());
                }
                let v = match arg {
                    FmtArg::Int(v, _) => v,
                    _ => return Err("java.util.IllegalFormatConversionException: d".to_string()),
                };

                let digits = if group { fmt_group_digits(&v.unsigned_abs().to_string()) } else { v.unsigned_abs().to_string() };
                let sign = if v < 0 { "-" } else if plus { "+" } else if space { " " } else { "" };

                fmt_pad(&format!("{}{}", sign, digits), width, left, zero && !group)
            }

            'x' | 'X' => {
                if precision.is_some() {
                    return Err("java.util.IllegalFormatPrecisionException".to_string());
                }
                let (v, bits) = match arg {
                    FmtArg::Int(v, bits) => (v, bits),
                    _ => return Err("java.util.IllegalFormatConversionException: x".to_string()),
                };

                let mask: u64 = if bits >= 64 { u64::MAX } else { (1u64 << bits) - 1 };
                let raw = format!("{:x}", (v as u64) & mask);
                let raw = if conv == 'X' { raw.to_uppercase() } else { raw };
                let prefix = if alt { if conv == 'X' { "0X" } else { "0x" } } else { "" };

                fmt_pad(&format!("{}{}", prefix, raw), width, left, zero)
            }

            'o' => {
                if precision.is_some() {
                    return Err("java.util.IllegalFormatPrecisionException".to_string());
                }
                let (v, bits) = match arg {
                    FmtArg::Int(v, bits) => (v, bits),
                    _ => return Err("java.util.IllegalFormatConversionException: o".to_string()),
                };

                let mask: u64 = if bits >= 64 { u64::MAX } else { (1u64 << bits) - 1 };
                let prefix = if alt { "0" } else { "" };

                fmt_pad(&format!("{}{:o}", prefix, (v as u64) & mask), width, left, zero)
            }

            'f' => {
                let v = match arg {
                    FmtArg::Float(v) => v,
                    _ => return Err("java.util.IllegalFormatConversionException: f".to_string()),
                };

                if v.is_nan() {
                    fmt_pad("NaN", width, left, false)
                } else if v.is_infinite() {
                    let body = if v < 0.0 { "-Infinity" } else if plus { "+Infinity" } else if space { " Infinity" } else { "Infinity" };
                    fmt_pad(body, width, left, false)
                } else {
                    let p = precision.unwrap_or(6);
                    let body = if v == 0.0 {
                        render_fixed("0", 0, p)
                    } else {
                        let (digits, exp) = shortest_digits(v.abs());
                        let keep = exp + 1 + p as i32;
                        let (rdigits, rexp) = if keep < 0 {
                            ("0".to_string(), 0)
                        } else if keep == 0 {
                            if digits.as_bytes()[0] >= b'5' {
                                ("1".to_string(), exp + 1)
                            } else {
                                ("0".to_string(), 0)
                            }
                        } else {
                            round_half_up_digits(&digits, exp, keep as usize)
                        };

                        render_fixed(&rdigits, rexp, p)
                    };

                    let body = if group {
                        let (ip, fp) = body.split_once('.').unwrap_or((&body, ""));
                        let grouped = fmt_group_digits(ip);

                        if fp.is_empty() {
                            grouped
                        } else {
                            format!("{}.{}", grouped, fp)
                        }
                    } else {
                        body
                    };

                    fmt_pad(&format!("{}{}", fmt_sign(v, plus, space), body), width, left, zero && !group)
                }
            }

            'e' | 'E' => {
                let v = match arg {
                    FmtArg::Float(v) => v,
                    _ => return Err("java.util.IllegalFormatConversionException: e".to_string()),
                };

                if v.is_nan() {
                    fmt_pad("NaN", width, left, false)
                } else if v.is_infinite() {
                    let body = if v < 0.0 { "-Infinity" } else if plus { "+Infinity" } else if space { " Infinity" } else { "Infinity" };
                    fmt_pad(body, width, left, false)
                } else {
                    let p = precision.unwrap_or(6);
                    let (digits, exp) = if v == 0.0 { ("0".to_string(), 0) } else { shortest_digits(v.abs()) };
                    let (rdigits, rexp) = round_half_up_digits(&digits, exp, p + 1);
                    let mut mant = rdigits[..1].to_string();

                    if p > 0 {
                        mant.push('.');
                        let frac = if rdigits.len() > 1 { &rdigits[1..] } else { "" };
                        mant.push_str(frac);

                        for _ in frac.len()..p {
                            mant.push('0');
                        }
                    }

                    let mut body = format!("{}{}e{:+03}", fmt_sign(v, plus, space), mant, rexp);
                    if conv == 'E' {
                        body = body.to_uppercase();
                    }
                    fmt_pad(&body, width, left, zero)
                }
            }

            'g' | 'G' => {
                let v = match arg {
                    FmtArg::Float(v) => v,
                    _ => return Err("java.util.IllegalFormatConversionException: g".to_string()),
                };

                if v.is_nan() {
                    fmt_pad("NaN", width, left, false)
                } else if v.is_infinite() {
                    let body = if v < 0.0 { "-Infinity" } else if plus { "+Infinity" } else { "Infinity" };
                    fmt_pad(body, width, left, false)
                } else {
                    let p = match precision {
                        None => 6,
                        Some(0) => 1,
                        Some(p) => p,
                    };

                    let body = if v == 0.0 {
                        render_fixed("0", 0, p - 1)
                    } else {
                        let (digits, exp) = shortest_digits(v.abs());
                        let (rdigits, rexp) = round_half_up_digits(&digits, exp, p);

                        if rexp >= -4 && rexp < p as i32 {
                            render_fixed(&rdigits, rexp, (p as i32 - 1 - rexp) as usize)
                        } else {
                            let mut mant = rdigits[..1].to_string();
                            if p > 1 {
                                mant.push('.');
                                let frac = if rdigits.len() > 1 { &rdigits[1..] } else { "" };
                                mant.push_str(frac);

                                for _ in frac.len()..(p - 1) {
                                    mant.push('0');
                                }
                            }

                            format!("{}e{:+03}", mant, rexp)
                        }
                    };

                    let mut body = format!("{}{}", fmt_sign(v, plus, space), body);
                    if conv == 'G' {
                        body = body.to_uppercase();
                    }
                    fmt_pad(&body, width, left, zero)
                }
            }

            'a' | 'A' => {
                let v = match arg {
                    FmtArg::Float(v) => v,
                    _ => return Err("java.util.IllegalFormatConversionException: a".to_string()),
                };

                let body = if v.is_nan() {
                    "NaN".to_string()
                } else if v.is_infinite() {
                    if v < 0.0 { "-Infinity".to_string() } else if plus { "+Infinity".to_string() } else { "Infinity".to_string() }
                } else {
                    format!("{}0x{}", fmt_sign(v, plus, space), hex_format_a(v.abs(), precision))
                };

                let body = if conv == 'A' { body.to_uppercase() } else { body };
                fmt_pad(&body, width, left, false)
            }

            's' | 'S' => {
                let mut text = arg.as_text();
                if let Some(p) = precision {
                    text = text.chars().take(p).collect();
                }
                if conv == 'S' {
                    text = text.to_uppercase();
                }

                fmt_pad(&text, width, left, false)
            }

            'b' | 'B' => {
                let mut text = match arg {
                    FmtArg::Null => "false".to_string(),
                    FmtArg::Bool(b) => b.to_string(),
                    _ => "true".to_string(),
                };

                if let Some(p) = precision {
                    text = text.chars().take(p).collect();
                }
                if conv == 'B' {
                    text = text.to_uppercase();
                }

                fmt_pad(&text, width, left, false)
            }

            'c' | 'C' => {
                let ch = match arg {
                    FmtArg::Char(c) => c,

                    FmtArg::Int(v, _) => match char::from_u32(v as u32) {
                        Some(c) => c,
                        None => return Err("java.util.IllegalFormatCodePointException".to_string()),
                    },

                    _ => return Err("java.util.IllegalFormatConversionException: c".to_string()),
                };

                fmt_pad(&ch.to_string(), width, left, false)
            }

            'h' | 'H' => {
                let raw = match &arg {
                    FmtArg::Null => "null".to_string(),
                    FmtArg::Obj(_, id) => format!("{:x}", id),
                    FmtArg::Text(_, id) => format!("{:x}", id),
                    FmtArg::Int(v, _) => format!("{:x}", v),
                    FmtArg::Bool(b) => format!("{:x}", if *b { 1231 } else { 1237 }),
                    FmtArg::Char(c) => format!("{:x}", *c as u32),
                    FmtArg::Float(v) => format!("{:x}", v.to_bits() as u32 ^ (v.to_bits() >> 32) as u32),
                };

                let raw = if conv == 'H' { raw.to_uppercase() } else { raw };
                fmt_pad(&raw, width, left, false)
            }

            _ => return Err(format!("java.util.UnknownFormatConversionException: Conversion = '{}'", conv)),
        };

        out.push_str(&rendered);
    }

    Ok(out)
}

fn utf16_slice_text(src: &str, ascii: bool, start: i32, end: i32) -> String {
    if ascii {
        return src[start as usize..end as usize].to_string();
    }

    let mut units = 0i32;
    let mut start_byte = None;
    let mut end_byte = None;
    for (byte, ch) in src.char_indices() {
        if units == start {
            start_byte = Some(byte);
        }
        if units == end {
            end_byte = Some(byte);
        }

        units += ch.len_utf16() as i32;
        if units > end {
            break;
        }
    }

    if units == start {
        start_byte = Some(src.len());
    }
    if units == end {
        end_byte = Some(src.len());
    }

    match (start_byte, end_byte) {
        (Some(start_byte), Some(end_byte)) => src[start_byte..end_byte].to_string(),
        _ => {
            let units: Vec<u16> = src.encode_utf16().collect();
            String::from_utf16_lossy(&units[start as usize..end as usize])
        }
    }
}

fn builder_string(ctx: &NativeCall, this_id: u32) -> String {
    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
        && let Some(&str_id) = fields.get(crate::vm::FIELD_VALUE) {
        return ctx.vm.heap.get_string(str_id).unwrap_or("").to_string();
    }

    String::new()
}

fn set_builder_string(ctx: &mut NativeCall, this_id: u32, s: &str) {
    set_builder_string_owned(ctx, this_id, s.to_string());
}

// The one place builder state is stored: attach the layout first so
// insert lands in the declared slot when one exists, and drop any
// stale extra entry so the declared value cannot be shadowed.
fn set_builder_string_owned(ctx: &mut NativeCall, this_id: u32, s: String) {
    let str_id = ctx.vm.heap.alloc_string_owned(s);
    ctx.vm.attach_layout(this_id);

    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
        fields.remove_extra(crate::vm::FIELD_VALUE);
        fields.insert(crate::vm::FIELD_VALUE.to_string(), str_id);
    }
}

fn builder_units(ctx: &NativeCall, this_id: u32) -> Vec<u16> {
    builder_string(ctx, this_id).encode_utf16().collect()
}

fn set_builder_units(ctx: &mut NativeCall, this_id: u32, units: &[u16]) {
    let s = String::from_utf16_lossy(units);
    set_builder_string_owned(ctx, this_id, s);
}

fn char_array_text(data: &ArrayData) -> Option<String> {
    match data {
        ArrayData::Char(c) => Some(c.iter().map(|&ch| char::from_u32(ch as u32).unwrap_or('\u{FFFD}')).collect()),
        ArrayData::Short(s) => Some(s.iter().map(|&ch| char::from_u32((ch as u16) as u32).unwrap_or('\u{FFFD}')).collect()),
        _ => None,
    }
}

// Object-to-text conversion shared by append and insert. The native
// toString fallback is append-only, matching the previous arms.
fn builder_object_text(ctx: &mut NativeCall, obj_id: u32, fallback_shorty: &str, rest_args: &[u32], native_fallback: bool) -> String {
    if obj_id == 0 {
        return "null".to_string();
    }

    if let Some(s) = ctx.vm.heap.get_string(obj_id) {
        return s.to_string();
    }

    if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get(obj_id) {
        if let Some(text) = char_array_text(data) {
            return text;
        }

        return format_arg(ctx.vm, fallback_shorty, rest_args);
    }

    if let Ok(s_id) = crate::interp::invoke_instance_method(ctx.vm, obj_id, crate::vm::METHOD_TO_STRING, &[]) {
        return ctx.vm.heap.get_string(s_id as u32).unwrap_or("").to_string();
    }

    if native_fallback {
        let obj_class = match ctx.vm.heap.get(obj_id) {
            Some(DalvikObject::Instance { class_name, .. }) => *class_name,
            _ => "",
        };

        let clean_class = clean_class_name(obj_class).to_string();
        if let Ok(Some(s_id)) = crate::native::invoke_native(ctx.vm, &clean_class, crate::vm::METHOD_TO_STRING, "L", None, false, &[obj_id]) {
            return ctx.vm.heap.get_string(s_id as u32).unwrap_or("").to_string();
        }
    }

    format_arg(ctx.vm, fallback_shorty, rest_args)
}

fn builder_subrange_text(ctx: &mut NativeCall, rest_args: &[u32]) -> Result<String, String> {
    let obj_id = rest_args.first().copied().unwrap_or(0);
    let start = rest_args.get(1).copied().unwrap_or(0) as i32;
    let end = rest_args.get(2).copied().unwrap_or(0) as i32;
    let text_id = if ctx.vm.heap.get_string(obj_id).is_some() {
        obj_id
    } else {
        match ctx.vm.heap.get(obj_id) {
            Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0),
            _ => 0,
        }
    };

    if text_id != 0
        && let Some(src) = ctx.vm.heap.get_string(text_id) {
        let ascii = ctx.vm.heap.string_ascii_cached(text_id).unwrap_or_else(|| src.is_ascii());
        let len = ctx.vm.heap.string_len_cached(text_id).map(|len| len as i32).unwrap_or_else(|| src.encode_utf16().count() as i32);
        if start < 0 || start > end || end < 0 || end > len {
            return Err(format!("java.lang.IndexOutOfBoundsException: start {}, end {}, length {}", start, end, len));
        }

        return Ok(utf16_slice_text(src, ascii, start, end));
    }

    let units = subrange_units(ctx, obj_id, start, end)?;
    Ok(String::from_utf16_lossy(&units))
}

fn char_sequence_units(ctx: &mut NativeCall, obj_id: u32) -> Vec<u16> {
    if obj_id == 0 {
        return "null".encode_utf16().collect();
    }
    if let Some(s) = ctx.vm.heap.get_string(obj_id) {
        return s.encode_utf16().collect();
    }
    if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get(obj_id) {
        match data {
            ArrayData::Char(c) => return c.to_vec(),
            ArrayData::Short(s) => return s.iter().map(|&ch| ch as u16).collect(),
            _ => {}
        }
    }

    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(obj_id)
        && fields.contains_key(crate::vm::FIELD_VALUE) {
        return builder_string(ctx, obj_id).encode_utf16().collect();
    }

    if let Ok(s_id) = crate::interp::invoke_instance_method(ctx.vm, obj_id, crate::vm::METHOD_TO_STRING, &[])
        && let Some(s) = ctx.vm.heap.get_string(s_id as u32) {
        return s.encode_utf16().collect();
    }

    Vec::new()
}

fn subrange_units(ctx: &mut NativeCall, obj_id: u32, start: i32, end: i32) -> Result<Vec<u16>, String> {
    let units = char_sequence_units(ctx, obj_id);
    if start < 0 || start > end || end < 0 || end as usize > units.len() {
        return Err(format!("java.lang.IndexOutOfBoundsException: start {}, end {}, length {}", start, end, units.len()));
    }

    Ok(units[start as usize..end as usize].to_vec())
}

fn is_high_surrogate(u: u16) -> bool {
    (0xD800..0xDC00).contains(&u)
}

fn is_low_surrogate(u: u16) -> bool {
    (0xDC00..0xE000).contains(&u)
}

fn combine_surrogates(high: u16, low: u16) -> u32 {
    0x10000 + (((high as u32 - 0xD800) << 10) | (low as u32 - 0xDC00))
}

fn code_point_at_units(units: &[u16], index: usize) -> u32 {
    let u = units[index];
    if is_high_surrogate(u) && index + 1 < units.len() && is_low_surrogate(units[index + 1]) {
        combine_surrogates(u, units[index + 1])
    } else {
        u as u32
    }
}

fn offset_by_code_points(units: &[u16], index: i32, offset: i32) -> Result<i32, ()> {
    if index < 0 || index as usize > units.len() {
        return Err(());
    }
    let mut pos = index as usize;

    if offset >= 0 {
        let mut remaining = offset;
        while remaining > 0 {
            if pos >= units.len() {
                return Err(());
            }
            if is_high_surrogate(units[pos]) && pos + 1 < units.len() && is_low_surrogate(units[pos + 1]) {
                pos += 1;
            }

            pos += 1;
            remaining -= 1;
        }
    } else {
        let mut remaining = -offset;
        while remaining > 0 {
            if pos == 0 {
                return Err(());
            }
            pos -= 1;

            if is_low_surrogate(units[pos]) && pos >= 1 && is_high_surrogate(units[pos - 1]) {
                pos -= 1;
            }

            remaining -= 1;
        }
    }

    Ok(pos as i32)
}

// CharSequence.isEmpty is a default method: length() == 0 on the
// receiver, whatever implements the interface. Reading builder state
// here reported every String and CharBuffer as empty, since neither
// carries a builder value field. Kept out of line: the callback into
// the interpreter bloats the hot string match around it.
#[cold]
#[inline(never)]
fn char_sequence_is_empty(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    let this_id = ctx.arg(0);
    if this_id == 0 {
        return Some(Err("java.lang.NullPointerException".to_string()));
    }

    if let Some(s) = ctx.vm.heap.get_string(this_id) {
        return Some(ctx.ok_bool(s.is_empty()));
    }

    match crate::interp::invoke_instance_method(ctx.vm, this_id, "length", &[]) {
        Ok(len) => Some(ctx.ok_bool(len == 0)),
        Err(e) => Some(Err(e)),
    }
}

pub fn invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    let clean = clean_class_name(ctx.class);
    match (clean, ctx.method) {
        ("java/lang/StringBuilder", "<init>") | ("java/lang/StringBuffer", "<init>") => {
            let this_id = ctx.arg(0);
            let init_str = if ctx.sig_is(&["(Ljava/lang/String;)V", "(Ljava/lang/CharSequence;)V"]) || (ctx.sig.is_none() && ctx.args.len() > 1 && ctx.vm.heap.get_string(ctx.arg(1)).is_some()) {
                let str_id = ctx.arg(1);
                ctx.vm.heap.get_string(str_id).unwrap_or("").to_string()
            } else {
                String::new()
            };

            let capacity = if ctx.sig_is(&["(I)V"]) {
                let cap = ctx.arg(1) as i32;
                if cap < 0 {
                    return Some(Err(format!("java.lang.NegativeArraySizeException: {}", cap)));
                }
                cap as u32
            } else if ctx.args.len() <= 1 {
                16
            } else {
                16 + init_str.encode_utf16().count() as u32
            };

            set_builder_string_owned(ctx, this_id, init_str);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_CAPACITY.to_string(), capacity);
            }

            Some(ctx.ok_void())
        }

        ("java/lang/StringBuilder", "append") | ("java/lang/StringBuffer", "append") => {
            let this_id = ctx.arg(0);
            let rest_args = if ctx.args.len() > 1 { ctx.rest_args(1) } else { &[] };
            if ctx.sig_is(&["(Ljava/lang/CharSequence;)Ljava/lang/StringBuilder;", "(Ljava/lang/CharSequence;)Ljava/lang/StringBuffer;", "(Ljava/lang/Object;)Ljava/lang/StringBuilder;", "(Ljava/lang/Object;)Ljava/lang/StringBuffer;"]) {
                let obj_id = rest_args.first().copied().unwrap_or(0);
                let value_id = builder_value_id(ctx.vm, this_id);
                if value_id != 0 && obj_id != 0 && ctx.vm.heap.get_string(obj_id).is_some() && ctx.vm.heap.append_to_string(value_id, obj_id) {
                    return Some(ctx.ok_val(this_id as u64));
                }

                let obj_value_id = match ctx.vm.heap.get(obj_id) {
                    Some(DalvikObject::Instance { class_name, fields }) if matches!(clean_class_name(class_name), "java/lang/StringBuilder" | "java/lang/StringBuffer") => fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0),
                    _ => 0,
                };
                if value_id != 0 && obj_value_id != 0 && ctx.vm.heap.append_to_string(value_id, obj_value_id) {
                    return Some(ctx.ok_val(this_id as u64));
                }
            }

            let append_str = if ctx.sig_is(&["([C)Ljava/lang/StringBuilder;", "([C)Ljava/lang/StringBuffer;"]) {
                let arr_id = rest_args.first().copied().unwrap_or(0);
                match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data, .. }) => char_array_text(data).unwrap_or_default(),
                    _ => "null".to_string(),
                }
            } else if ctx.sig_is(&["([CII)Ljava/lang/StringBuilder;", "([CII)Ljava/lang/StringBuffer;"]) {
                let arr_id = rest_args.first().copied().unwrap_or(0);
                let offset = rest_args.get(1).copied().unwrap_or(0) as usize;
                let len = rest_args.get(2).copied().unwrap_or(0) as usize;

                match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data, .. }) => match data {
                        ArrayData::Char(c) => c.iter().skip(offset).take(len).map(|&ch| char::from_u32(ch as u32).unwrap_or('\u{FFFD}')).collect(),
                        ArrayData::Short(s) => s.iter().skip(offset).take(len).map(|&ch| char::from_u32((ch as u16) as u32).unwrap_or('\u{FFFD}')).collect(),
                        _ => String::new(),
                    },

                    _ => String::new(),
                }
            } else if ctx.sig_is(&["(Ljava/lang/CharSequence;II)Ljava/lang/StringBuilder;", "(Ljava/lang/CharSequence;II)Ljava/lang/StringBuffer;"]) {
                match builder_subrange_text(ctx, rest_args) {
                    Ok(text) => text,
                    Err(e) => return Some(Err(e)),
                }
            } else if ctx.shorty == "LL" || ctx.shorty.starts_with("LL") {
                let obj_id = rest_args.first().copied().unwrap_or(0);
                builder_object_text(ctx, obj_id, ctx.shorty, rest_args, true)
            } else {
                format_arg(ctx.vm, ctx.shorty, rest_args)
            };

            let value_id = builder_value_id(ctx.vm, this_id);
            let done = value_id != 0 && ctx.vm.heap.append_str_to_string(value_id, &append_str);
            if !done {
                set_builder_string(ctx, this_id, &append_str);
            }

            Some(ctx.ok_val(this_id as u64))
        }

        ("java/lang/StringBuilder", "insert") | ("java/lang/StringBuffer", "insert") => {
            let this_id = ctx.arg(0);
            let offset = ctx.arg(1) as i32;
            let cur_len = builder_units(ctx, this_id).len() as i32;

            if offset < 0 || offset > cur_len {
                return Some(Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", offset)));
            }
            let offset = offset as usize;
            let rest_args = if ctx.args.len() > 2 { ctx.rest_args(2) } else { &[] };
            let param_char = ctx.shorty.chars().nth(2).unwrap_or('L');

            let insert_str = if ctx.sig_is(&["(ILjava/lang/CharSequence;II)Ljava/lang/StringBuilder;", "(ILjava/lang/CharSequence;II)Ljava/lang/StringBuffer;"]) {
                match builder_subrange_text(ctx, rest_args) {
                    Ok(text) => text,
                    Err(e) => return Some(Err(e)),
                }
            } else if param_char == 'L' {
                let obj_id = rest_args.first().copied().unwrap_or(0);
                builder_object_text(ctx, obj_id, &format!("L{}", param_char), rest_args, false)
            } else {
                format_arg(ctx.vm, &format!("L{}", param_char), rest_args)
            };

            let mut chars = builder_units(ctx, this_id);
            let ins_chars: Vec<u16> = insert_str.encode_utf16().collect();
            let off = offset.min(chars.len());

            chars.splice(off..off, ins_chars);
            set_builder_units(ctx, this_id, &chars);

            Some(ctx.ok_val(this_id as u64))
        }

        ("java/lang/StringBuilder", "length") | ("java/lang/StringBuffer", "length") => Some(string_builder_length(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/StringBuilder", crate::vm::METHOD_IS_EMPTY) | ("java/lang/StringBuffer", crate::vm::METHOD_IS_EMPTY) => {
            let this_id = ctx.arg(0);
            let value_id = builder_value_id(ctx.vm, this_id);
            let empty = match ctx.vm.heap.string_len_cached(value_id) {
                Some(len) => len == 0,
                None => builder_units(ctx, this_id).is_empty(),
            };

            Some(ctx.ok_val(empty as u64))
        }

        ("java/lang/CharSequence", crate::vm::METHOD_IS_EMPTY) => char_sequence_is_empty(ctx),

        ("java/lang/StringBuilder", "getChars") | ("java/lang/StringBuffer", "getChars") => {
            let this_id = ctx.arg(0);
            let src_begin = ctx.arg(1) as usize;
            let src_end = ctx.arg(2) as usize;
            let dst_id = ctx.arg(3);
            let dst_begin = ctx.arg(4) as usize;
            let chars = builder_units(ctx, this_id);
            if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get_mut(dst_id) {
                let count = src_end.saturating_sub(src_begin);
                match data {
                    ArrayData::Char(dst) => {
                        for i in 0..count {
                            if src_begin + i < chars.len() && dst_begin + i < dst.len() {
                                dst[dst_begin + i] = chars[src_begin + i];
                            }
                        }
                    }

                    ArrayData::Short(dst) => {
                        for i in 0..count {
                            if src_begin + i < chars.len() && dst_begin + i < dst.len() {
                                dst[dst_begin + i] = chars[src_begin + i] as i16;
                            }
                        }
                    }

                    _ => {}
                }
            }

            Some(ctx.ok_void())
        }

        ("java/lang/StringBuilder", "setLength") | ("java/lang/StringBuffer", "setLength") => {
            let this_id = ctx.arg(0);
            let new_len_raw = ctx.arg(1) as i32;
            if new_len_raw < 0 {
                return Some(Err(format!("java.lang.StringIndexOutOfBoundsException: Negative length: {}", new_len_raw)));
            }
            let new_len = new_len_raw as usize;
            let mut units = builder_units(ctx, this_id);
            units.resize(new_len, 0);
            set_builder_units(ctx, this_id, &units);

            Some(ctx.ok_void())
        }

        ("java/lang/StringBuilder", "charAt") | ("java/lang/StringBuffer", "charAt") => {
            let this_id = ctx.arg(0);
            let index = ctx.arg(1) as i32;
            if index < 0 {
                return Some(Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", index)));
            }

            let value_id = builder_value_id(ctx.vm, this_id);
            if let Some((len, true)) = ctx.vm.heap.string_len_ascii_cached(value_id) {
                if index as u32 >= len {
                    return Some(Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", index)));
                }

                let src = ctx.vm.heap.get_string(value_id).unwrap_or("");
                return Some(ctx.ok_val(src.as_bytes()[index as usize] as u64));
            }

            let units = builder_units(ctx, this_id);
            if index as usize >= units.len() {
                return Some(Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", index)));
            }

            Some(ctx.ok_val(units[index as usize] as u64))
        }

        ("java/lang/StringBuilder", "delete") | ("java/lang/StringBuffer", "delete") => {
            let this_id = ctx.arg(0);
            let start = ctx.arg(1) as i32;
            let end = ctx.arg(2) as i32;
            let mut units = builder_units(ctx, this_id);

            if start < 0 {
                return Some(Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", start)));
            }
            let end_clamped = end.min(units.len() as i32);
            if start > end_clamped {
                return Some(Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", start)));
            }
            units.drain(start as usize..end_clamped as usize);
            set_builder_units(ctx, this_id, &units);

            Some(ctx.ok_val(this_id as u64))
        }

        ("java/lang/StringBuilder", "deleteCharAt") | ("java/lang/StringBuffer", "deleteCharAt") => {
            let this_id = ctx.arg(0);
            let index = ctx.arg(1) as i32;
            let mut units = builder_units(ctx, this_id);

            if index < 0 || index as usize >= units.len() {
                return Some(Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", index)));
            }
            units.remove(index as usize);
            set_builder_units(ctx, this_id, &units);

            Some(ctx.ok_val(this_id as u64))
        }

        ("java/lang/StringBuilder", "setCharAt") | ("java/lang/StringBuffer", "setCharAt") => {
            let this_id = ctx.arg(0);
            let index = ctx.arg(1) as i32;
            let ch = ctx.arg(2) as u16;
            let mut units = builder_units(ctx, this_id);

            if index < 0 || index as usize >= units.len() {
                return Some(Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", index)));
            }
            units[index as usize] = ch;
            set_builder_units(ctx, this_id, &units);

            Some(ctx.ok_void())
        }

        ("java/lang/StringBuilder", "reverse") | ("java/lang/StringBuffer", "reverse") => {
            let this_id = ctx.arg(0);
            let cur = builder_string(ctx, this_id);
            let reversed: String = cur.chars().rev().collect();
            set_builder_string_owned(ctx, this_id, reversed);

            Some(ctx.ok_val(this_id as u64))
        }

        ("java/lang/StringBuilder", "capacity") | ("java/lang/StringBuffer", "capacity") => {
            let this_id = ctx.arg(0);
            let len = builder_units(ctx, this_id).len();
            let stored = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_CAPACITY).copied(),
                _ => None,
            };
            let capacity = stored.map(|c| c as usize).unwrap_or(16).max(len);

            Some(ctx.ok_val(capacity as u64))
        }

        ("java/lang/StringBuilder", crate::vm::METHOD_TO_STRING) | ("java/lang/StringBuffer", crate::vm::METHOD_TO_STRING) => Some(string_builder_to_string(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/StringBuilder", "appendCodePoint") | ("java/lang/StringBuffer", "appendCodePoint") => {
            let this_id = ctx.arg(0);
            let cp = ctx.arg(1) as i32;
            if !(0..=0x10FFFF).contains(&cp) {
                return Some(Err(format!("java.lang.IllegalArgumentException: Not a valid Unicode code point: 0x{:X}", cp)));
            }
            let mut s = builder_string(ctx, this_id);

            if let Some(ch) = char::from_u32(cp as u32) {
                s.push(ch);
            }

            set_builder_string(ctx, this_id, &s);
            Some(ctx.ok_val(this_id as u64))
        }

        ("java/lang/StringBuilder", "replace") | ("java/lang/StringBuffer", "replace") => {
            let this_id = ctx.arg(0);
            let start = ctx.arg(1) as i32;
            let end = ctx.arg(2) as i32;
            let str_id = ctx.arg(3);

            if str_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let replacement = ctx.vm.heap.get_string(str_id).unwrap_or("").to_string();
            let mut units = builder_units(ctx, this_id);

            if start < 0 || start as usize > units.len() || start > end {
                return Some(Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", start)));
            }
            let end_clamped = (end as usize).min(units.len());
            let rep_units: Vec<u16> = replacement.encode_utf16().collect();
            let mut new_units: Vec<u16> = Vec::with_capacity(units.len() - (end_clamped - start as usize) + rep_units.len());

            new_units.extend_from_slice(&units[..start as usize]);
            new_units.extend_from_slice(&rep_units);
            new_units.extend_from_slice(&units[end_clamped..]);
            units = new_units;
            set_builder_units(ctx, this_id, &units);

            Some(ctx.ok_val(this_id as u64))
        }

        ("java/lang/StringBuilder", "indexOf") | ("java/lang/StringBuffer", "indexOf") => {
            let this_id = ctx.arg(0);
            let needle_id = ctx.arg(1);
            if needle_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let needle: Vec<u16> = ctx.vm.heap.get_string(needle_id).unwrap_or("").encode_utf16().collect();
            let from = if ctx.args.len() > 2 { ctx.arg(2) as i32 } else { 0 };
            let units = builder_units(ctx, this_id);
            let start = from.max(0) as usize;

            if needle.is_empty() {
                return Some(ctx.ok_val(start.min(units.len()) as u64));
            }
            if start >= units.len() {
                return Some(ctx.ok_val((-1i32) as u32 as u64));
            }
            let mut result = -1i32;

            if needle.len() <= units.len() - start {
                for i in start..=(units.len() - needle.len()) {
                    if units[i..i + needle.len()] == needle[..] {
                        result = i as i32;
                        break;
                    }
                }
            }

            Some(ctx.ok_val(result as u32 as u64))
        }

        ("java/lang/StringBuilder", "lastIndexOf") | ("java/lang/StringBuffer", "lastIndexOf") => {
            let this_id = ctx.arg(0);
            let needle_id = ctx.arg(1);
            if needle_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let needle: Vec<u16> = ctx.vm.heap.get_string(needle_id).unwrap_or("").encode_utf16().collect();
            let units = builder_units(ctx, this_id);
            let from = if ctx.args.len() > 2 { ctx.arg(2) as i32 } else { units.len() as i32 };

            if from < 0 {
                return Some(ctx.ok_val((-1i32) as u32 as u64));
            }
            if needle.is_empty() {
                return Some(ctx.ok_val((from as usize).min(units.len()) as u64));
            }
            let max_start = (units.len() as i32 - needle.len() as i32).min(from);
            let mut result = -1i32;
            let mut i = max_start;

            while i >= 0 {
                if units[i as usize..i as usize + needle.len()] == needle[..] {
                    result = i;
                    break;
                }

                i -= 1;
            }

            Some(ctx.ok_val(result as u32 as u64))
        }

        ("java/lang/StringBuilder", "substring") | ("java/lang/StringBuffer", "substring") | ("java/lang/StringBuilder", "subSequence") | ("java/lang/StringBuffer", "subSequence") => {
            let this_id = ctx.arg(0);
            let start = ctx.arg(1) as i32;
            let value_id = builder_value_id(ctx.vm, this_id);
            let src = if value_id != 0 { ctx.vm.heap.get_string(value_id).unwrap_or("") } else { "" };
            let ascii = ctx.vm.heap.string_ascii_cached(value_id).unwrap_or_else(|| src.is_ascii());
            let len = ctx.vm.heap.string_len_cached(value_id).map(|len| len as i32).unwrap_or_else(|| src.encode_utf16().count() as i32);
            let end = if ctx.args.len() > 2 { ctx.arg(2) as i32 } else { len };

            if start < 0 || end < 0 || end > len || start > end {
                return Some(Err(format!("java.lang.StringIndexOutOfBoundsException: begin {}, end {}, length {}", start, end, len)));
            }
            let s = utf16_slice_text(src, ascii, start, end);
            let str_id = ctx.vm.heap.alloc_string_owned(s);

            Some(ctx.ok_val(str_id as u64))
        }

        ("java/lang/StringBuilder", "codePointAt") | ("java/lang/StringBuffer", "codePointAt") => {
            let this_id = ctx.arg(0);
            let index = ctx.arg(1) as i32;
            let units = builder_units(ctx, this_id);

            if index < 0 || index as usize >= units.len() {
                return Some(Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", index)));
            }
            let cp = code_point_at_units(&units, index as usize);

            Some(ctx.ok_val(cp as u64))
        }

        ("java/lang/StringBuilder", "codePointBefore") | ("java/lang/StringBuffer", "codePointBefore") => {
            let this_id = ctx.arg(0);
            let index = ctx.arg(1) as i32;
            let units = builder_units(ctx, this_id);

            if index < 1 || index as usize > units.len() {
                return Some(Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", index)));
            }
            let i = index as usize;
            let cp = if i >= 2 && is_low_surrogate(units[i - 1]) && is_high_surrogate(units[i - 2]) {
                combine_surrogates(units[i - 2], units[i - 1])
            } else {
                units[i - 1] as u32
            };

            Some(ctx.ok_val(cp as u64))
        }

        ("java/lang/StringBuilder", "codePointCount") | ("java/lang/StringBuffer", "codePointCount") => {
            let this_id = ctx.arg(0);
            let begin = ctx.arg(1) as i32;
            let end = ctx.arg(2) as i32;
            let units = builder_units(ctx, this_id);

            if begin < 0 || end as usize > units.len() || begin > end {
                return Some(Err(format!("java.lang.StringIndexOutOfBoundsException: begin {}, end {}, length {}", begin, end, units.len())));
            }
            let mut count = 0u32;
            let mut i = begin as usize;

            while i < end as usize {
                if is_high_surrogate(units[i]) && i + 1 < end as usize && is_low_surrogate(units[i + 1]) {
                    i += 1;
                }

                count += 1;
                i += 1;
            }

            Some(ctx.ok_val(count as u64))
        }

        ("java/lang/StringBuilder", "offsetByCodePoints") | ("java/lang/StringBuffer", "offsetByCodePoints") => {
            let this_id = ctx.arg(0);
            let index = ctx.arg(1) as i32;
            let offset = ctx.arg(2) as i32;
            let units = builder_units(ctx, this_id);

            match offset_by_code_points(&units, index, offset) {
                Ok(pos) => Some(ctx.ok_val(pos as u64)),
                Err(()) => Some(Err("java.lang.IndexOutOfBoundsException".to_string())),
            }
        }

        ("java/lang/StringBuilder", "ensureCapacity") | ("java/lang/StringBuffer", "ensureCapacity") => {
            let this_id = ctx.arg(0);
            let minimum = ctx.arg(1) as i32;

            if minimum > 0 {
                let current = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    fields.get(crate::vm::FIELD_CAPACITY).copied().unwrap_or(16)
                } else {
                    16
                };

                if (minimum as u32) > current {
                    let grown = (current as u64 * 2 + 2).max(minimum as u64);
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        fields.insert(crate::vm::FIELD_CAPACITY.to_string(), grown as u32);
                    }
                }
            }

            Some(ctx.ok_void())
        }

        ("java/lang/StringBuilder", "trimToSize") | ("java/lang/StringBuffer", "trimToSize") => {
            let this_id = ctx.arg(0);
            let len = builder_units(ctx, this_id).len() as u32;

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_CAPACITY.to_string(), len);
            }

            Some(ctx.ok_void())
        }

        ("java/lang/StringBuilder", crate::vm::METHOD_COMPARE_TO) | ("java/lang/StringBuffer", crate::vm::METHOD_COMPARE_TO) => {
            let this_id = ctx.arg(0);
            let other_id = ctx.arg(1);
            if other_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let a = builder_units(ctx, this_id);
            let b = builder_units(ctx, other_id);
            let mut result = 0i32;
            let shared = a.len().min(b.len());

            for i in 0..shared {
                if a[i] != b[i] {
                    result = a[i] as i32 - b[i] as i32;
                    break;
                }
            }

            if result == 0 {
                result = a.len() as i32 - b.len() as i32;
            }

            Some(ctx.ok_val(result as u32 as u64))
        }

        ("java/lang/String", "<init>") => {
            let this_id = ctx.arg(0);

            let charset_name = if ctx.sig_is(&["([BLjava/nio/charset/Charset;)V"]) {
                Some(crate::native::nio::charset_name_of(ctx.vm, ctx.arg(2)))
            } else if ctx.sig_is(&["([BIILjava/nio/charset/Charset;)V"]) {
                Some(crate::native::nio::charset_name_of(ctx.vm, ctx.arg(4)))
            } else if ctx.sig_is(&["([BLjava/lang/String;)V"]) {
                ctx.vm.heap.get_string(ctx.arg(2)).map(|s| s.to_string())
            } else if ctx.sig_is(&["([BIILjava/lang/String;)V"]) {
                ctx.vm.heap.get_string(ctx.arg(4)).map(|s| s.to_string())
            } else {
                None
            };

            let decode = |bytes: &[u8]| -> String {
                match &charset_name {
                    Some(name) => crate::native::nio::decode_bytes(bytes, name).unwrap_or_else(|_| String::from_utf8_lossy(bytes).into_owned()),
                    None => String::from_utf8_lossy(bytes).into_owned(),
                }
            };
            let init_str = if ctx.args.len() == 1 {
                String::new()
            } else if ctx.args.len() == 2 {
                let arg1 = ctx.arg(1);
                match ctx.vm.heap.get(arg1) {
                    Some(DalvikObject::String(s)) => s.clone(),
                    Some(DalvikObject::Instance { class_name, fields }) if &**class_name == "Ljava/lang/String;" => {
                        fields.get(crate::vm::FIELD_VALUE).and_then(|&vid| ctx.vm.heap.get_string(vid)).unwrap_or("").to_string()
                    }

                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                        let u8_vec: Vec<u8> = b.iter().map(|&x| x as u8).collect();
                        decode(&u8_vec)
                    }

                    Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => {
                        c.iter().map(|&ch| char::from_u32(ch as u32).unwrap_or('\u{FFFD}')).collect()
                    }
                    Some(DalvikObject::Array { data: ArrayData::Short(s), .. }) => {
                        s.iter().map(|&ch| char::from_u32((ch as u16) as u32).unwrap_or('\u{FFFD}')).collect()
                    }
                    _ => String::new(),
                }
            } else if ctx.args.len() == 3 {
                let arg1 = ctx.arg(1);
                match ctx.vm.heap.get(arg1) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                        let u8_vec: Vec<u8> = b.iter().map(|&x| x as u8).collect();
                        decode(&u8_vec)
                    }

                    Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => {
                        c.iter().map(|&ch| char::from_u32(ch as u32).unwrap_or('\u{FFFD}')).collect()
                    }
                    Some(DalvikObject::Array { data: ArrayData::Short(s), .. }) => {
                        s.iter().map(|&ch| char::from_u32((ch as u16) as u32).unwrap_or('\u{FFFD}')).collect()
                    }
                    _ => String::new(),
                }
            } else if ctx.args.len() == 4 {
                let (arr_arg, offset, count) = if let Some(DalvikObject::Array { .. }) = ctx.vm.heap.get(ctx.arg(1)) {
                    (ctx.arg(1), ctx.arg(2) as usize, ctx.arg(3) as usize)
                } else {
                    (ctx.arg(3), ctx.arg(1) as usize, ctx.arg(2) as usize)
                };

                match ctx.vm.heap.get(arr_arg) {
                    Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => {
                        chars
                            .iter()
                            .skip(offset)
                            .take(count)
                            .map(|&c| char::from_u32(c as u32).unwrap_or('\u{FFFD}'))
                            .collect()
                    }

                    Some(DalvikObject::Array { data: ArrayData::Short(s), .. }) => {
                        s
                            .iter()
                            .skip(offset)
                            .take(count)
                            .map(|&c| char::from_u32((c as u16) as u32).unwrap_or('\u{FFFD}'))
                            .collect()
                    }

                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                        let end = (offset + count).min(b.len());
                        if offset < b.len() {
                            let u8_vec: Vec<u8> = b[offset..end].iter().map(|&x| x as u8).collect();
                            decode(&u8_vec)
                        } else {
                            String::new()
                        }
                    }

                    // String(int[] codePoints, int offset, int count)
                    Some(DalvikObject::Array { data: ArrayData::Int(cps), .. }) => {
                        cps.iter()
                            .skip(offset)
                            .take(count)
                            .map(|&cp| char::from_u32(cp as u32).unwrap_or('\u{FFFD}'))
                            .collect()
                    }

                    _ => String::new(),
                }
            } else if ctx.args.len() >= 5 {
                let arg1 = ctx.arg(1);
                let offset = ctx.arg(2) as usize;
                let count = ctx.arg(3) as usize;

                match ctx.vm.heap.get(arg1) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                        let end = (offset + count).min(b.len());
                        if offset < b.len() {
                            let u8_vec: Vec<u8> = b[offset..end].iter().map(|&x| x as u8).collect();
                            decode(&u8_vec)
                        } else {
                            String::new()
                        }
                    }

                    _ => String::new(),
                }
            } else {
                String::new()
            };

            let str_id = ctx.vm.heap.alloc_string_owned(init_str);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_VALUE.to_string(), str_id);
            }

            Some(ctx.ok_void())
        }

        ("java/lang/String", "getChars") | ("java/lang/String", "_getChars") => {
            let this_id = ctx.arg(0);
            let src_begin = ctx.arg(1) as i32;
            let src_end = ctx.arg(2) as i32;
            let dst_id = ctx.arg(3);
            let dst_begin = ctx.arg(4) as i32;
            let s = ctx.vm.heap.get_string(this_id).unwrap_or("").to_string();
            let chars: Vec<u16> = s.encode_utf16().collect();
            let dst_len = match ctx.vm.heap.get(dst_id) {
                Some(DalvikObject::Array { data, .. }) => data.len() as i32,
                _ => 0,
            };

            if src_begin < 0 || src_begin > src_end || src_end > chars.len() as i32 || dst_begin < 0 || dst_begin + (src_end - src_begin) > dst_len {
                return Some(Err(format!("java.lang.StringIndexOutOfBoundsException: srcBegin {}, srcEnd {}, length {}, dstBegin {}, dst length {}", src_begin, src_end, chars.len(), dst_begin, dst_len)));
            }
            if let Some(DalvikObject::Array { data: ArrayData::Char(dst), .. }) = ctx.vm.heap.get_mut(dst_id) {
                for i in 0..(src_end - src_begin) as usize {
                    dst[dst_begin as usize + i] = chars[src_begin as usize + i];
                }
            }

            Some(ctx.ok_void())
        }

        ("java/lang/String", "join") => {
            let delimiter_id = ctx.arg(0);
            let elements_id = ctx.arg(1);
            if delimiter_id == 0 || elements_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let delimiter = String::from_utf16_lossy(&char_sequence_units(ctx, delimiter_id));
            let mut parts: Vec<String> = Vec::new();
            if ctx.sig_is(&["(Ljava/lang/CharSequence;[Ljava/lang/CharSequence;)Ljava/lang/String;"]) {
                let items = match ctx.vm.heap.get(elements_id) {
                    Some(DalvikObject::Array { data: ArrayData::Object(items), .. }) => items.clone(),
                    _ => return Some(Err("java.lang.ClassCastException".to_string())),
                };

                for item in items {
                    parts.push(String::from_utf16_lossy(&char_sequence_units(ctx, item)));
                }
            } else {
                let iterator_id = match crate::interp::invoke_instance_method(ctx.vm, elements_id, crate::vm::METHOD_ITERATOR, &[]) {
                    Ok(id) => id as u32,
                    Err(e) => return Some(Err(e)),
                };

                if iterator_id == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }

                loop {
                    let has_next = match crate::interp::invoke_instance_method(ctx.vm, iterator_id, crate::vm::METHOD_HAS_NEXT, &[]) {
                        Ok(v) => v,
                        Err(e) => return Some(Err(e)),
                    };

                    if has_next == 0 {
                        break;
                    }

                    let item = match crate::interp::invoke_instance_method(ctx.vm, iterator_id, crate::vm::METHOD_NEXT, &[]) {
                        Ok(v) => v as u32,
                        Err(e) => return Some(Err(e)),
                    };

                    parts.push(String::from_utf16_lossy(&char_sequence_units(ctx, item)));
                }
            }

            Some(ctx.ok_string(&parts.join(&delimiter)))
        }

        ("java/lang/String", crate::vm::METHOD_VALUE_OF) => {
            if ctx.sig_is(&["([C)Ljava/lang/String;"]) || (ctx.shorty == "LL" && ctx.args.len() == 1) {
                let arr_id = ctx.arg(0);
                if arr_id == 0 {
                    let id = ctx.vm.heap.alloc_string("null");
                    return Some(ctx.ok_val(id as u64));
                }
                if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get(arr_id) {
                    let s: String = match data {
                        ArrayData::Char(c) => c.iter().map(|&ch| char::from_u32(ch as u32).unwrap_or('\u{FFFD}')).collect(),
                        ArrayData::Short(s) => s.iter().map(|&ch| char::from_u32((ch as u16) as u32).unwrap_or('\u{FFFD}')).collect(),

                        ArrayData::Byte(b) => {
                            let u8_vec: Vec<u8> = b.iter().map(|&x| x as u8).collect();
                            String::from_utf8_lossy(&u8_vec).into_owned()
                        }

                        _ => String::new(),
                    };

                    let id = ctx.vm.heap.alloc_string_owned(s);
                    return Some(ctx.ok_val(id as u64));
                }
            }

            if ctx.sig_is(&["([CII)Ljava/lang/String;"]) || (ctx.shorty == "LLII" && ctx.args.len() >= 3) {
                let arr_id = ctx.arg(0);
                let offset = ctx.arg(1) as usize;
                let count = ctx.arg(2) as usize;

                let s: String = match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data, .. }) => match data {
                        ArrayData::Char(c) => c.iter().skip(offset).take(count).map(|&ch| char::from_u32(ch as u32).unwrap_or('\u{FFFD}')).collect(),
                        ArrayData::Short(s) => s.iter().skip(offset).take(count).map(|&ch| char::from_u32((ch as u16) as u32).unwrap_or('\u{FFFD}')).collect(),
                        ArrayData::Byte(b) => {
                            let end = (offset + count).min(b.len());
                            if offset < b.len() {
                                let u8_vec: Vec<u8> = b[offset..end].iter().map(|&x| x as u8).collect();
                                String::from_utf8_lossy(&u8_vec).into_owned()
                            } else {
                                String::new()
                            }
                        }

                        _ => String::new(),
                    },

                    _ => String::new(),
                };

                let id = ctx.vm.heap.alloc_string_owned(s);
                return Some(ctx.ok_val(id as u64));
            }

            if ctx.shorty == "LL" || ctx.shorty.starts_with("LL") {
                let obj_id = ctx.arg(0);
                if obj_id == 0 {
                    let id = ctx.vm.heap.alloc_string("null");
                    return Some(ctx.ok_val(id as u64));
                }
                if let Some(DalvikObject::String(_)) = ctx.vm.heap.get(obj_id) {
                    return Some(ctx.ok_val(obj_id as u64));
                }
                if let Some(DalvikObject::Instance { class_name, fields }) = ctx.vm.heap.get(obj_id)
                    && &**class_name == "Ljava/lang/String;"
                    && let Some(&vid) = fields.get(crate::vm::FIELD_VALUE) {
                    return Some(ctx.ok_val(vid as u64));
                }

                if let Ok(res_id) = crate::interp::invoke_instance_method(ctx.vm, obj_id, crate::vm::METHOD_TO_STRING, &[]) {
                    return Some(ctx.ok_val(res_id));
                }
            }

            let text = format_arg(ctx.vm, ctx.shorty, ctx.args);
            let id = ctx.vm.heap.alloc_string_owned(text);

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/String", crate::vm::METHOD_TO_STRING) => Some(string_to_string(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/String", "intern") => {
            // Interned strings are GC roots for the life of the Vm, so
            // an unbounded table lets guest code pin memory forever by
            // interning distinct strings. Bound the table: new entries
            // past the cap fail with OutOfMemoryError instead of
            // silently returning a non-canonical string, and strings
            // already interned still resolve to their canonical id.
            const MAX_INTERNED_STRINGS: usize = 262_144;
            let total = ctx.vm.interned_strings.len() + ctx.vm.interned_overflow.len();
            if total >= MAX_INTERNED_STRINGS {
                let text = ctx.vm.heap.get_string(ctx.this()).unwrap_or("").to_string();
                if let Some(&id) = ctx.vm.interned_overflow.get(&text) {
                    return Some(ctx.ok_val(id as u64));
                }

                let existing = ctx.vm.interned_strings.values().copied().find(|&id| ctx.vm.heap.get_string(id) == Some(text.as_str()));
                if let Some(id) = existing {
                    return Some(ctx.ok_val(id as u64));
                }

                return Some(Err("java.lang.OutOfMemoryError: interned string table full".to_string()));
            }

            let id = ctx.vm.intern_string_id(ctx.this());
            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/String", "format") => {
            let (fmt_id, varargs_id) = if ctx.args.len() >= 3 && ctx.vm.heap.get_string(ctx.arg(0)).is_none() {
                (ctx.arg(1), ctx.arg(2))
            } else {
                (ctx.arg(0), ctx.args.get(1).copied().unwrap_or(0))
            };

            let formatted = match format_varargs(ctx.vm, fmt_id, varargs_id) {
                Ok(f) => f,
                Err(e) => return Some(Err(e)),
            };

            let id = ctx.vm.heap.alloc_string_owned(formatted);
            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/String", "codePointBefore") => {
            let this_id = ctx.arg(0);
            let index = ctx.arg(1) as i32;
            let units: Vec<u16> = ctx.vm.heap.get_string(this_id).map(|s| s.encode_utf16().collect()).unwrap_or_default();

            if index < 1 || index as usize > units.len() {
                return Some(Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", index)));
            }
            let i = index as usize;
            let cp = if i >= 2 && is_low_surrogate(units[i - 1]) && is_high_surrogate(units[i - 2]) {
                combine_surrogates(units[i - 2], units[i - 1])
            } else {
                units[i - 1] as u32
            };

            Some(ctx.ok_val(cp as u64))
        }

        ("java/lang/String", "codePointCount") => {
            let this_id = ctx.arg(0);
            let begin = ctx.arg(1) as i32;
            let end = ctx.arg(2) as i32;
            let units: Vec<u16> = ctx.vm.heap.get_string(this_id).map(|s| s.encode_utf16().collect()).unwrap_or_default();

            if begin < 0 || end as usize > units.len() || begin > end {
                return Some(Err(format!("java.lang.StringIndexOutOfBoundsException: begin {}, end {}, length {}", begin, end, units.len())));
            }
            let mut count = 0u32;
            let mut i = begin as usize;

            while i < end as usize {
                if is_high_surrogate(units[i]) && i + 1 < end as usize && is_low_surrogate(units[i + 1]) {
                    i += 1;
                }

                count += 1;
                i += 1;
            }

            Some(ctx.ok_val(count as u64))
        }

        ("java/lang/String", "offsetByCodePoints") => {
            let this_id = ctx.arg(0);
            let index = ctx.arg(1) as i32;
            let offset = ctx.arg(2) as i32;
            let units: Vec<u16> = ctx.vm.heap.get_string(this_id).map(|s| s.encode_utf16().collect()).unwrap_or_default();

            match offset_by_code_points(&units, index, offset) {
                Ok(pos) => Some(ctx.ok_val(pos as u64)),
                Err(()) => Some(Err("java.lang.IndexOutOfBoundsException".to_string())),
            }
        }

        ("java/lang/String", "length") => Some(string_length(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/String", "charAt") => Some(string_char_at(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/String", "codePointAt") => Some(string_code_point_at(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/String", crate::vm::METHOD_EQUALS) => Some(string_equals(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/String", crate::vm::METHOD_HASH_CODE) => Some(string_hash_code(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/String", crate::vm::METHOD_IS_EMPTY) => Some(string_is_empty(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/String", "startsWith") => Some(string_starts_with(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/String", "regionMatches") => {
            let this_id = ctx.arg(0);
            let (ignore_case, toffset, other_id, ooffset, len) = if ctx.args.len() >= 6 {
                (ctx.arg(1) != 0, ctx.arg(2) as i64, ctx.arg(3), ctx.arg(4) as i64, ctx.arg(5) as i64)
            } else {
                (false, ctx.arg(1) as i64, ctx.arg(2), ctx.arg(3) as i64, ctx.arg(4) as i64)
            };

            let a: Vec<u16> = ctx.vm.heap.get_string(this_id).map(|s| s.encode_utf16().collect()).unwrap_or_default();
            let b: Vec<u16> = ctx.vm.heap.get_string(other_id).map(|s| s.encode_utf16().collect()).unwrap_or_default();
            let mut matches = false;

            if toffset >= 0 && ooffset >= 0 && len >= 0 && toffset + len <= a.len() as i64 && ooffset + len <= b.len() as i64 {
                matches = true;

                for k in 0..len as usize {
                    let ca = a[toffset as usize + k];
                    let cb = b[ooffset as usize + k];
                    if ca == cb {
                        continue;
                    }
                    if !ignore_case {
                        matches = false;
                        break;
                    }

                    let fa = char::from_u32(ca as u32);
                    let fb = char::from_u32(cb as u32);
                    let eq = match (fa, fb) {
                        (Some(x), Some(y)) => x.to_uppercase().to_string() == y.to_uppercase().to_string() || x.to_lowercase().to_string() == y.to_lowercase().to_string(),
                        _ => false,
                    };

                    if !eq {
                        matches = false;
                        break;
                    }
                }
            }

            Some(ctx.ok_bool(matches))
        }

        ("java/lang/String", "endsWith") => Some(string_ends_with(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/String", "substring") | ("java/lang/String", "subSequence") => Some(string_substring(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/String", "getBytes") => {
            let this_id = ctx.arg(0);
            let text = ctx.vm.heap.get_string(this_id).unwrap_or("").to_string();

            let charset_name = if ctx.sig_is(&["(Ljava/nio/charset/Charset;)[B"]) {
                if ctx.arg(1) == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }

                crate::native::nio::charset_name_of(ctx.vm, ctx.arg(1))
            } else if ctx.sig_is(&["(Ljava/lang/String;)[B"]) {
                if ctx.arg(1) == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }

                match ctx.vm.heap.get_string(ctx.arg(1)) {
                    Some(name) => name.to_string(),
                    None => return Some(Err("java.lang.NullPointerException".to_string())),
                }
            } else {
                "UTF-8".to_string()
            };

            let encoded = match crate::native::nio::encode_text(&text, &charset_name) {
                Ok(bytes) => bytes,
                Err(_) => return Some(Err(format!("java.io.UnsupportedEncodingException: {}", charset_name))),
            };

            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(to_i8_vec(&encoded)),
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
            let id = ctx.vm.heap.alloc_string_owned(trimmed);

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/String", "strip") => {
            let this_id = ctx.arg(0);
            let out = ctx.vm.heap.get_string(this_id).map(|s| s.trim_matches(|c: char| c.is_whitespace()).to_string()).unwrap_or_default();
            let id = ctx.vm.heap.alloc_string_owned(out);

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/String", "stripLeading") => {
            let this_id = ctx.arg(0);
            let out = ctx.vm.heap.get_string(this_id).map(|s| s.trim_start_matches(|c: char| c.is_whitespace()).to_string()).unwrap_or_default();
            let id = ctx.vm.heap.alloc_string_owned(out);

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/String", "stripTrailing") => {
            let this_id = ctx.arg(0);
            let out = ctx.vm.heap.get_string(this_id).map(|s| s.trim_end_matches(|c: char| c.is_whitespace()).to_string()).unwrap_or_default();
            let id = ctx.vm.heap.alloc_string_owned(out);

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/String", "concat") => {
            let this_id = ctx.arg(0);
            let other_id = ctx.arg(1);
            if other_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let base = ctx.vm.heap.get_string(this_id).unwrap_or("").to_string();
            let other = ctx.vm.heap.get_string(other_id).unwrap_or("");
            let id = ctx.vm.heap.alloc_string_owned(format!("{}{}", base, other));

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
            let id = ctx.vm.heap.alloc_string_owned(lower);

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
            let id = ctx.vm.heap.alloc_string_owned(upper);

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

            let id = ctx.vm.heap.alloc_string_owned(res);
            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/String", "replaceAll") => {
            let this_id = ctx.arg(0);
            let pattern_id = ctx.arg(1);
            let replacement_id = ctx.arg(2);
            let (s, pattern) = match (
                ctx.vm.heap.get_string(this_id),
                ctx.vm.heap.get_string(pattern_id),
            ) {
                (Some(s), Some(pattern)) => (s.to_string(), pattern.to_string()),
                _ => return Some(ctx.ok_val(0)),
            };

            let replacement = ctx.vm.heap.get_string(replacement_id).unwrap_or("").to_string();
            let translated = crate::native::common::java_regex_translate(&pattern);
            let re = match regex::Regex::new(&translated) {
                Ok(re) => re,
                Err(e) => return Some(Err(format!("java.util.regex.PatternSyntaxException: {}", e))),
            };

            match crate::native::common::regex_replace_java(&re, &s, &replacement, false) {
                Ok(res) => {
                    let id = ctx.vm.heap.alloc_string_owned(res);
                    Some(ctx.ok_val(id as u64))
                }

                Err(e) => Some(Err(e)),
            }
        }

        ("java/lang/String", "replaceFirst") => {
            let this_id = ctx.arg(0);
            let pattern_id = ctx.arg(1);
            let replacement_id = ctx.arg(2);
            let (s, pattern) = match (
                ctx.vm.heap.get_string(this_id),
                ctx.vm.heap.get_string(pattern_id),
            ) {
                (Some(s), Some(pattern)) => (s.to_string(), pattern.to_string()),
                _ => return Some(ctx.ok_val(0)),
            };

            let replacement = ctx.vm.heap.get_string(replacement_id).unwrap_or("").to_string();
            let translated = crate::native::common::java_regex_translate(&pattern);
            let re = match regex::Regex::new(&translated) {
                Ok(re) => re,
                Err(e) => return Some(Err(format!("java.util.regex.PatternSyntaxException: {}", e))),
            };

            match crate::native::common::regex_replace_java(&re, &s, &replacement, true) {
                Ok(res) => {
                    let id = ctx.vm.heap.alloc_string_owned(res);
                    Some(ctx.ok_val(id as u64))
                }

                Err(e) => Some(Err(e)),
            }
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

        ("java/lang/String", "equalsIgnoreCase") => Some(string_equals_ignore_case(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/String$CaseInsensitiveComparator", "compare") => {
            match crate::interp::invoke_instance_method(ctx.vm, ctx.arg(1), "compareToIgnoreCase", &[ctx.arg(2)]) {
                Ok(res) => Some(Ok(Some(res))),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/lang/String", crate::vm::METHOD_COMPARE_TO) => {
            if ctx.arg(1) == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            Some(string_compare_to(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state))
        }

        ("java/lang/String", "compareToIgnoreCase") => {
            let a_id = ctx.arg(0);
            let b_id = ctx.arg(1);
            if b_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let cmp = match (ctx.vm.heap.get_string(a_id), ctx.vm.heap.get_string(b_id)) {
                (Some(a), Some(b)) => {
                    let mut a_units = a.encode_utf16();
                    let mut b_units = b.encode_utf16();
                    let mut result = 0i32;
                    loop {
                        match (a_units.next(), b_units.next()) {
                            (Some(mut x), Some(mut y)) => {
                                if x != y {
                                    x = char::from_u32(x as u32).map(|c| c.to_uppercase().next().unwrap_or(c) as u16).unwrap_or(x);
                                    y = char::from_u32(y as u32).map(|c| c.to_uppercase().next().unwrap_or(c) as u16).unwrap_or(y);
                                    if x != y {
                                        x = char::from_u32(x as u32).map(|c| c.to_lowercase().next().unwrap_or(c) as u16).unwrap_or(x);
                                        y = char::from_u32(y as u32).map(|c| c.to_lowercase().next().unwrap_or(c) as u16).unwrap_or(y);
                                    }
                                }

                                if x != y {
                                    result = x as i32 - y as i32;
                                    break;
                                }
                            }
                            (Some(_), None) => {
                                result = 1 + a_units.count() as i32;
                                break;
                            }
                            (None, Some(_)) => {
                                result = -1 - b_units.count() as i32;
                                break;
                            }
                            (None, None) => break,
                        }
                    }

                    result
                }
                _ => 0,
            };

            Some(ctx.ok_val(cmp as u32 as u64))
        }

        ("java/lang/String", "chars") | ("java/lang/String", "codePoints") | ("java/lang/CharSequence", "chars") | ("java/lang/CharSequence", "codePoints") => {
            let this_id = ctx.arg(0);
            if this_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let units = char_sequence_units(ctx, this_id);
            let vals: Vec<u32> = if ctx.method == "chars" {
                units.iter().map(|unit| *unit as u32).collect()
            } else {
                let mut points = Vec::with_capacity(units.len());
                let mut index = 0;
                while index < units.len() {
                    points.push(code_point_at_units(&units, index));
                    index += if is_high_surrogate(units[index]) && index + 1 < units.len() && is_low_surrogate(units[index + 1]) { 2 } else { 1 };
                }

                points
            };

            let id = ctx.vm.heap.alloc(DalvikObject::Native(NativeResource::Stream(crate::vm::StreamData::elems(0, vals.into_iter().map(|v| v as u64).collect()))));
            Some(Ok(Some(id as u64)))
        }

        ("java/lang/String", "matches") => {
            let this_id = ctx.arg(0);
            let regex_id = ctx.arg(1);
            let s = ctx.vm.heap.get_string(this_id).unwrap_or("");
            let re_str = ctx.vm.heap.get_string(regex_id).unwrap_or("");
            let anchored = format!("^(?:{})$", crate::native::common::java_regex_translate(re_str));

            match regex::Regex::new(&anchored) {
                Ok(re) => Some(ctx.ok_bool(re.is_match(s))),
                Err(e) => Some(Err(format!("java.util.regex.PatternSyntaxException: {}", e))),
            }
        }

        ("java/lang/String", "split") => {
            let this_id = ctx.arg(0);
            let delim_id = ctx.arg(1);
            let s = ctx.vm.heap.get_string(this_id).unwrap_or("").to_string();
            let delim = ctx.vm.heap.get_string(delim_id).unwrap_or("");
            let limit = if ctx.args.len() > 2 { ctx.arg_i32(2) } else { 0 };
            let translated = crate::native::common::java_regex_translate(delim);
            let parts: Vec<String> = if delim.is_empty() {
                vec![s]
            } else if let Ok(re) = regex::Regex::new(&translated) {
                if limit > 0 {
                    re.splitn(&s, limit as usize).map(|p| p.to_string()).collect()
                } else {
                    let mut list: Vec<String> = re.split(&s).map(|p| p.to_string()).collect();
                    if limit == 0 {
                        while list.last().map(|p| p.is_empty()).unwrap_or(false) {
                            list.pop();
                        }
                    }

                    list
                }
            } else {
                s.split(delim).map(|p| p.to_string()).collect()
            };

            let mut obj_ids = Vec::with_capacity(parts.len());

            for p in &parts {
                obj_ids.push(ctx.vm.heap.alloc_string(p));
            }

            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/String;"),
                data: ArrayData::Object(obj_ids),
            });

            Some(ctx.ok_val(arr_id as u64))
        }

        ("java/lang/String", "toCharArray") => Some(string_to_char_array(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        _ => None,
    }
}

// Registered native bodies: registration resolves each declaring
// identity to exactly one of these through the one native route.

pub(crate) fn string_to_char_array<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let chars: Vec<u16> = vm.heap.get_string(this_id).unwrap_or("").encode_utf16().collect();
    let arr_id = vm.heap.alloc(DalvikObject::Array {
        element_type: crate::vm::intern_class_name("C"),
        data: ArrayData::Char(chars),
    });

    Ok(Some(arr_id as u64))

}

pub(crate) fn string_length<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let len = match vm.heap.string_len_ascii_cached(this_id) {
        Some(meta) => meta.0,
        None => vm.heap.string_len_ascii(this_id).map(|meta| meta.0).unwrap_or(0),
    };

    Ok(Some(len as u64))

}

pub(crate) fn string_char_at<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let idx = args.get(1).copied().unwrap_or(0) as i32;
    if idx > 64 && vm.heap.string_ascii_cached(this_id).is_none() {
        vm.heap.string_len_ascii(this_id);
    }

    let s = vm.heap.get_string(this_id).unwrap_or("");

    if idx >= 0 && (idx as usize) < s.len() && (vm.heap.string_ascii_cached(this_id) == Some(true) || s.as_bytes()[..=idx as usize].is_ascii()) {
        return Ok(Some(s.as_bytes()[idx as usize] as u64));
    }

    if idx < 0 {
        return Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", idx));
    }

    match s.encode_utf16().nth(idx as usize) {
        Some(unit) => Ok(Some(unit as u64)),
        None => Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", idx)),
    }

}

pub(crate) fn string_code_point_at<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let idx = args.get(1).copied().unwrap_or(0) as i32;
    if idx > 64 && vm.heap.string_ascii_cached(this_id).is_none() {
        vm.heap.string_len_ascii(this_id);
    }

    let s = vm.heap.get_string(this_id).unwrap_or("");

    if idx >= 0 && (idx as usize) < s.len() && (vm.heap.string_ascii_cached(this_id) == Some(true) || s.as_bytes()[..=idx as usize].is_ascii()) {
        return Ok(Some(s.as_bytes()[idx as usize] as u64));
    }

    if idx < 0 {
        return Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", idx));
    }

    let mut units = s.encode_utf16().skip(idx as usize);
    let first = match units.next() {
        Some(unit) => unit,
        None => return Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", idx)),
    };

    if (0xD800..0xDC00).contains(&first)
        && let Some(second) = units.next()
        && (0xDC00..0xE000).contains(&second) {
        let cp = 0x10000 + (((first as u32 - 0xD800) << 10) | (second as u32 - 0xDC00));
        return Ok(Some(cp as u64));
    }

    Ok(Some(first as u64))

}

pub(crate) fn string_starts_with<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let prefix_id = args.get(1).copied().unwrap_or(0);
    let offset = args.get(2).copied().unwrap_or(0) as i32;
    vm.heap.string_len_ascii(this_id);
    vm.heap.string_len_ascii(prefix_id);

    let matches = match (
        vm.heap.get_string(this_id),
        vm.heap.get_string(prefix_id),
    ) {
        (Some(s), Some(pre)) => {
            if offset < 0 {
                false
            } else if vm.heap.string_ascii_cached(this_id).unwrap_or_else(|| s.is_ascii()) && vm.heap.string_ascii_cached(prefix_id).unwrap_or_else(|| pre.is_ascii()) {
                s.get(offset as usize..).is_some_and(|tail| tail.starts_with(pre))
            } else {
                let units: Vec<u16> = s.encode_utf16().collect();
                let pre_units: Vec<u16> = pre.encode_utf16().collect();

                units.get(offset as usize..).is_some_and(|tail| tail.starts_with(&pre_units))
            }
        }

        _ => false,
    };

    Ok(Some(if matches { 1 } else { 0 }))

}

pub(crate) fn utf16_index(s: &str, byte_idx: usize, ascii: bool) -> i32 {
    if ascii {
        byte_idx as i32
    } else {
        s[..byte_idx].encode_utf16().count() as i32
    }
}

pub(crate) fn byte_index_for_utf16(s: &str, utf16_idx: i32, ascii: bool) -> Option<usize> {
    if utf16_idx < 0 {
        return None;
    }

    if ascii {
        return if (utf16_idx as usize) <= s.len() { Some(utf16_idx as usize) } else { None };
    }

    let mut count = 0usize;

    for (byte_idx, ch) in s.char_indices() {
        if count == utf16_idx as usize {
            return Some(byte_idx);
        }

        count += ch.len_utf16();

        if count > utf16_idx as usize {
            return Some(byte_idx);
        }
    }

    if count == utf16_idx as usize { Some(s.len()) } else { None }
}

pub(crate) fn string_index_of<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let ascii = vm.heap.string_ascii_cached(this_id);
    let s = vm.heap.get_string(this_id).unwrap_or("");
    let ascii = ascii.unwrap_or_else(|| s.is_ascii());
    let from = if args.len() > 2 { args[2] as i32 } else { 0 };
    let from_byte = match byte_index_for_utf16(s, from.max(0), ascii) {
        Some(b) => b,
        None => return Ok(Some((-1i32) as u32 as u64)),
    };

    let target_id = args.get(1).copied().unwrap_or(0);
    let found = match vm.heap.get_string(target_id) {
        Some("") => Some(from_byte),
        Some(sub) => s[from_byte..].find(sub).map(|i| i + from_byte),
        None => None,
    };

    let idx = found.map(|b| utf16_index(s, b, ascii)).unwrap_or(-1);

    Ok(Some(idx as u32 as u64))

}

pub(crate) fn string_last_index_of<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let ascii = vm.heap.string_ascii_cached(this_id);
    let s = vm.heap.get_string(this_id).unwrap_or("");
    let ascii = ascii.unwrap_or_else(|| s.is_ascii());
    let target_id = args.get(1).copied().unwrap_or(0);
    let limit_byte = if args.len() > 2 {
        let from = args[2] as i32;
        if from < 0 {
            return Ok(Some((-1i32) as u32 as u64));
        }

        byte_index_for_utf16(s, from, ascii).unwrap_or(s.len())
    } else {
        s.len()
    };

    let found = match vm.heap.get_string(target_id) {
        Some("") => Some(limit_byte.min(s.len())),
        Some(sub) => s[..limit_byte.min(s.len())].rfind(sub),
        None => None,
    };

    let idx = found.map(|b| utf16_index(s, b, ascii)).unwrap_or(-1);

    Ok(Some(idx as u32 as u64))

}

pub(crate) fn string_contains<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let target_id = args.get(1).copied().unwrap_or(0);
    let found = match (vm.heap.get_string(this_id), vm.heap.get_string(target_id)) {
        (Some(s), Some(sub)) => s.contains(sub),
        _ => false,
    };

    Ok(Some(if found { 1 } else { 0 }))

}

pub(crate) fn string_compare_to<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let a_id = args.first().copied().unwrap_or(0);
    let b_id = args.get(1).copied().unwrap_or(0);
    let a_ascii = vm.heap.string_len_ascii(a_id).map(|m| m.1).unwrap_or(false);
    let b_ascii = vm.heap.string_len_ascii(b_id).map(|m| m.1).unwrap_or(false);
    let cmp = match (vm.heap.get_string(a_id), vm.heap.get_string(b_id)) {
        (Some(a), Some(b)) => {
            if a_ascii && b_ascii {
                let mut result = 0i32;
                for (x, y) in a.bytes().zip(b.bytes()) {
                    if x != y {
                        result = x as i32 - y as i32;
                        break;
                    }
                }

                if result == 0 {
                    result = a.len() as i32 - b.len() as i32;
                }

                result
            } else {
                let mut result = 0i32;
                let mut ai = a.encode_utf16();
                let mut bi = b.encode_utf16();

                loop {
                    match (ai.next(), bi.next()) {
                        (Some(x), Some(y)) if x == y => continue,
                        (Some(x), Some(y)) => { result = x as i32 - y as i32; break; }
                        (Some(_), None) => { result = 1 + ai.count() as i32; break; }
                        (None, Some(_)) => { result = -1 - bi.count() as i32; break; }
                        (None, None) => break,
                    }
                }

                result
            }
        }

        _ => 0,
    };

    Ok(Some(cmp as u32 as u64))

}

pub(crate) fn string_equals_ignore_case<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let a_id = args.first().copied().unwrap_or(0);
    let b_id = args.get(1).copied().unwrap_or(0);
    let eq = match (vm.heap.get_string(a_id), vm.heap.get_string(b_id)) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => false,
    };

    Ok(Some(if eq { 1 } else { 0 }))

}

pub(crate) fn string_ends_with<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let suffix_id = args.get(1).copied().unwrap_or(0);
    let matches = match (
        vm.heap.get_string(this_id),
        vm.heap.get_string(suffix_id),
    ) {
        (Some(s), Some(suf)) => s.ends_with(suf),
        _ => false,
    };

    Ok(Some(if matches { 1 } else { 0 }))

}

pub(crate) fn string_equals<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let a_id = args.first().copied().unwrap_or(0);
    let b_id = args.get(1).copied().unwrap_or(0);
    if a_id == b_id {
        return Ok(Some(1));
    }

    if let (Some(a), Some(b)) = (vm.heap.string_len_hash_cached(a_id), vm.heap.string_len_hash_cached(b_id))
        && (a.0 != b.0 || (a.1.is_some() && b.1.is_some() && a.1 != b.1)) {
        return Ok(Some(0));
    }

    let eq = match (vm.heap.get_string(a_id), vm.heap.get_string(b_id)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    };

    Ok(Some(if eq { 1 } else { 0 }))

}

pub(crate) fn string_is_empty<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let empty = match vm.heap.string_len_cached(this_id) {
        Some(len) => len == 0,
        None => vm.heap.get_string(this_id).map(|s| s.is_empty()).unwrap_or(true),
    };

    Ok(Some(if empty { 1 } else { 0 }))

}

pub(crate) fn string_hash_code<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let h = vm.heap.string_meta(this_id).map(|meta| meta.1 as u32).unwrap_or(0);

    Ok(Some(h as u64))

}

pub(crate) fn string_to_string<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    Ok(Some(this_id as u64))

}

pub(crate) fn string_builder_length<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let str_id = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.value_field(),
        _ => 0,
    };

    let len = vm.heap.string_len_ascii(str_id).map(|meta| meta.0 as usize).unwrap_or(0);

    Ok(Some(len as u64))

}

pub(crate) fn string_builder_to_string<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let value_id = builder_value_id(vm, this_id);
    let result_id = match vm.heap.alloc_string_clone(value_id) {
        Some(id) => id,
        None => {
            let text = if value_id != 0 {
                vm.heap.get_string(value_id).unwrap_or("").to_string()
            } else {
                String::new()
            };
            vm.heap.alloc_string_owned(text)
        }
    };

    Ok(Some(result_id as u64))

}

pub(crate) fn builder_value_id(vm: &Vm, this_id: u32) -> u32 {
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.value_field(),
        _ => 0,
    }
}

pub(crate) fn set_builder_value(vm: &mut Vm, this_id: u32, new_str_id: u32) {
    vm.attach_layout(this_id);
    let class_name = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { class_name, .. }) => Some(*class_name),
        _ => None,
    };

    let slot = class_name.and_then(|c| vm.get_or_compute_field_slot(c, crate::vm::FIELD_VALUE));

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        fields.remove_extra(crate::vm::FIELD_VALUE);
    }

    match slot {
        Some(s) => vm.heap.set_slot(this_id, s as usize, new_str_id),
        None => {
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_VALUE.to_string(), new_str_id);
            }
        }
    }
}

pub(crate) fn string_builder_append_string<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, BUILDER_RECEIVERS)?;
    if this_id == 0 {
        return Ok(Some(0));
    }

    let str_arg_id = args.get(1).copied().unwrap_or(0);
    let value_id = builder_value_id(vm, this_id);

    if value_id != 0 {
        if str_arg_id == 0 {
            if vm.heap.append_str_to_string(value_id, "null") {
                return Ok(Some(this_id as u64));
            }
        } else if vm.heap.append_to_string(value_id, str_arg_id) {
            return Ok(Some(this_id as u64));
        }
    }

    let init = if str_arg_id != 0 {
        vm.heap.get_string(str_arg_id).unwrap_or("").to_string()
    } else {
        "null".to_string()
    };

    let new_str_id = vm.heap.alloc_string_owned(init);
    set_builder_value(vm, this_id, new_str_id);

    Ok(Some(this_id as u64))

}

pub(crate) fn string_builder_append_char<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, BUILDER_RECEIVERS)?;
    if this_id == 0 {
        return Ok(Some(0));
    }

    let char_code = args.get(1).copied().unwrap_or(0);
    let ch = char::from_u32(char_code).unwrap_or('?');
    let value_id = builder_value_id(vm, this_id);

    if value_id != 0 && vm.heap.push_to_string(value_id, ch) {
        return Ok(Some(this_id as u64));
    }

    let mut s = String::with_capacity(4);
    s.push(ch);
    let new_str_id = vm.heap.alloc_string_owned(s);
    set_builder_value(vm, this_id, new_str_id);

    Ok(Some(this_id as u64))

}

pub(crate) fn append_builder_text(vm: &mut Vm, this_id: u32, text: &str) -> Result<Option<u64>, String> {
    if this_id == 0 {
        return Ok(Some(0));
    }

    let value_id = builder_value_id(vm, this_id);

    if value_id != 0 && vm.heap.append_str_to_string(value_id, text) {
        return Ok(Some(this_id as u64));
    }

    let new_str_id = vm.heap.alloc_string(text);
    set_builder_value(vm, this_id, new_str_id);

    Ok(Some(this_id as u64))
}

pub(crate) fn string_builder_append_int<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, BUILDER_RECEIVERS)?;
    let value = args.get(1).copied().unwrap_or(0) as i32;
    let mut buf = [0u8; 12];
    let text = format_int(value as i64, &mut buf);

    append_builder_text(vm, this_id, text)

}

pub(crate) fn string_builder_append_long<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, BUILDER_RECEIVERS)?;
    let low = args.get(1).copied().unwrap_or(0) as u64;
    let high = args.get(2).copied().unwrap_or(0) as u64;
    let value = (low | (high << 32)) as i64;
    let mut buf = [0u8; 20];
    let text = format_int(value, &mut buf);

    append_builder_text(vm, this_id, text)

}

pub(crate) fn string_builder_append_bool<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, BUILDER_RECEIVERS)?;
    let value = args.get(1).copied().unwrap_or(0) != 0;

    append_builder_text(vm, this_id, if value { "true" } else { "false" })

}

pub(crate) fn format_int(value: i64, buf: &mut [u8]) -> &str {
    let mut pos = buf.len();
    let mut n = value.unsigned_abs();
    loop {
        pos -= 1;
        buf[pos] = b'0' + (n % 10) as u8;
        n /= 10;

        if n == 0 {
            break;
        }
    }

    if value < 0 {
        pos -= 1;
        buf[pos] = b'-';
    }

    std::str::from_utf8(&buf[pos..]).unwrap_or("0")
}

pub(crate) fn string_index_of_char<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let ascii = vm.heap.string_ascii_cached(this_id);
    let s = vm.heap.get_string(this_id).unwrap_or("");
    let ascii = ascii.unwrap_or_else(|| s.is_ascii());
    let from = if args.len() > 2 { args[2] as i32 } else { 0 };
    let from_byte = match byte_index_for_utf16(s, from.max(0), ascii) {
        Some(b) => b,
        None => return Ok(Some((-1i32) as u32 as u64)),
    };

    let code = args.get(1).copied().unwrap_or(0);
    let found = char::from_u32(code).and_then(|ch| s[from_byte..].find(ch).map(|i| i + from_byte));
    let idx = found.map(|b| utf16_index(s, b, ascii)).unwrap_or(-1);

    Ok(Some(idx as u32 as u64))

}

pub(crate) fn string_last_index_of_char<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let ascii = vm.heap.string_ascii_cached(this_id);
    let s = vm.heap.get_string(this_id).unwrap_or("");
    let ascii = ascii.unwrap_or_else(|| s.is_ascii());
    let limit_byte = if args.len() > 2 {
        let from = args[2] as i32;
        if from < 0 {
            return Ok(Some((-1i32) as u32 as u64));
        }

        byte_index_for_utf16(s, from, ascii).unwrap_or(s.len())
    } else {
        s.len()
    };

    let code = args.get(1).copied().unwrap_or(0);
    let found = char::from_u32(code).and_then(|ch| s[..limit_byte.min(s.len())].rfind(ch));
    let idx = found.map(|b| utf16_index(s, b, ascii)).unwrap_or(-1);

    Ok(Some(idx as u32 as u64))

}

pub(crate) fn string_substring<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    if this_id == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    let start = args.get(1).copied().unwrap_or(0) as i32;
    let ascii = vm.heap.string_ascii_cached(this_id);
    let src = vm.heap.get_string(this_id).unwrap_or("");
    let ascii = ascii.unwrap_or_else(|| src.is_ascii());
    let len = if ascii {
        src.len() as i32
    } else {
        vm.heap.string_len_cached(this_id).map(|len| len as i32).unwrap_or_else(|| src.encode_utf16().count() as i32)
    };

    let end = if args.len() > 2 { args[2] as i32 } else { len };
    if start < 0 || end > len || start > end {
        return Err(format!("java.lang.StringIndexOutOfBoundsException: begin {}, end {}, length {}", start, end, len));
    }

    let text = utf16_slice_text(src, ascii, start, end);
    let id = vm.heap.alloc_string_owned(text);
    Ok(Some(id as u64))

}
