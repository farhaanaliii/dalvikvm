use num_bigint::{BigInt, Sign};
use num_traits::ToPrimitive;
use crate::native::context::NativeContext;
use crate::vm::{ArrayData, DalvikObject, Vm};

fn get_bytes(vm: &Vm, arr_id: u32) -> Vec<u8> {
    match vm.heap.get(arr_id) {
        Some(DalvikObject::Array {
            data: ArrayData::Byte(b),
            ..
        }) => b.iter().map(|&x| x as u8).collect(),
        _ => Vec::new(),
    }
}

fn alloc_byte_array(vm: &mut Vm, bytes: &[u8]) -> u32 {
    let i8_vec: Vec<i8> = bytes.iter().map(|&b| b as i8).collect();
    vm.heap.alloc(DalvikObject::Array {
        element_type: "B".to_string(),
        data: ArrayData::Byte(i8_vec),
    })
}

fn store_bigint(vm: &mut Vm, this_id: u32, bi: &BigInt) {
    let arr_id = alloc_byte_array(vm, &bi.to_signed_bytes_be());
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        fields.insert("bytes".to_string(), arr_id);
    }
}

fn alloc_bigint(vm: &mut Vm, bi: &BigInt) -> u32 {
    let arr_id = alloc_byte_array(vm, &bi.to_signed_bytes_be());
    let mut fields = std::collections::HashMap::new();
    fields.insert("bytes".to_string(), arr_id);
    vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/math/BigInteger;".to_string(),
        fields,
    })
}

fn load_bigint(vm: &Vm, this_id: u32) -> BigInt {
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let arr_id = fields.get("bytes").copied().unwrap_or(0);
            let bytes = get_bytes(vm, arr_id);
            if bytes.is_empty() {
                BigInt::from(0)
            } else {
                BigInt::from_signed_bytes_be(&bytes)
            }
        }
        _ => BigInt::from(0),
    }
}

fn is_instance_of(vm: &Vm, id: u32, class_name: &str) -> bool {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { class_name: name, .. }) => name == class_name,
        _ => false,
    }
}

fn pow10(n: i64) -> BigInt {
    BigInt::from(10).pow(n as u32)
}

fn euclid_gcd(a: &BigInt, b: &BigInt) -> BigInt {
    let mut x: BigInt = a.magnitude().clone().into();
    let mut y: BigInt = b.magnitude().clone().into();
    while y != BigInt::from(0) {
        let r = &x % &y;
        x = y;
        y = r;
    }
    x
}

fn bigint_hash(bi: &BigInt) -> i32 {
    let (sign, bytes) = bi.to_bytes_be();
    let mut h: i32 = 0;
    let mut i = 0;
    let first = if bytes.len() % 4 == 0 { 4 } else { bytes.len() % 4 };
    while i < bytes.len() {
        let take = if i == 0 { first } else { 4 };
        let mut word: u32 = 0;
        for k in 0..take {
            word = (word << 8) | bytes[i + k] as u32;
        }
        h = h.wrapping_mul(31).wrapping_add(word as i32);
        i += take;
    }
    let signum = match sign {
        Sign::Minus => -1,
        Sign::NoSign => 0,
        Sign::Plus => 1,
    };
    h.wrapping_mul(signum)
}

fn low_bits_i64(bi: &BigInt) -> i64 {
    let modulus = BigInt::from(1) << 64;
    let mut r: BigInt = ((bi % &modulus) + &modulus) % &modulus;
    if r >= (BigInt::from(1) << 63) {
        r -= &modulus;
    }
    r.to_i64().unwrap_or(0)
}

fn low_bits_i32(bi: &BigInt) -> i32 {
    low_bits_i64(&(bi.clone() & BigInt::from(0xffff_ffffu64))) as i32
}

fn parse_bigint(s: &str, radix: i32) -> Result<BigInt, String> {
    if !(2..=36).contains(&radix) || s.is_empty() {
        return Err("java.lang.NumberFormatException".to_string());
    }
    let s = s.strip_prefix('+').unwrap_or(s);
    BigInt::parse_bytes(s.as_bytes(), radix as u32).ok_or_else(|| "java.lang.NumberFormatException".to_string())
}

fn bigint_from_signum_mag(signum: i32, bytes: &[u8]) -> Result<BigInt, String> {
    if !(-1..=1).contains(&signum) {
        return Err("java.lang.NumberFormatException".to_string());
    }
    if signum == 0 {
        if bytes.iter().any(|&b| b != 0) {
            return Err("java.lang.NumberFormatException".to_string());
        }
        return Ok(BigInt::from(0));
    }
    if bytes.is_empty() {
        return Err("java.lang.NumberFormatException".to_string());
    }
    let sign = if signum > 0 { Sign::Plus } else { Sign::Minus };
    Ok(BigInt::from_bytes_be(sign, bytes))
}

fn mod_inverse(a: &BigInt, m: &BigInt) -> Option<BigInt> {
    let mut old_r = a.clone();
    let mut r = m.clone();
    let mut old_s = BigInt::from(1);
    let mut s = BigInt::from(0);
    while r != BigInt::from(0) {
        let q = &old_r / &r;
        let next_r = &old_r - &q * &r;
        old_r = r;
        r = next_r;
        let next_s = &old_s - &q * &s;
        old_s = s;
        s = next_s;
    }
    if old_r != BigInt::from(1) {
        return None;
    }
    let mut inv = old_s % m;
    if inv < BigInt::from(0) {
        inv += m;
    }
    Some(inv)
}

fn store_bigdecimal(vm: &mut Vm, this_id: u32, unscaled: &BigInt, scale: i32) {
    let arr_id = alloc_byte_array(vm, &unscaled.to_signed_bytes_be());
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        fields.insert("unscaled_bytes".to_string(), arr_id);
        fields.insert("scale".to_string(), scale as u32);
    }
}

fn alloc_bigdecimal(vm: &mut Vm, unscaled: &BigInt, scale: i32) -> u32 {
    let arr_id = alloc_byte_array(vm, &unscaled.to_signed_bytes_be());
    let mut fields = std::collections::HashMap::new();
    fields.insert("unscaled_bytes".to_string(), arr_id);
    fields.insert("scale".to_string(), scale as u32);
    vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/math/BigDecimal;".to_string(),
        fields,
    })
}

fn load_bigdecimal(vm: &Vm, this_id: u32) -> (BigInt, i32) {
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let arr_id = fields.get("unscaled_bytes").copied().unwrap_or(0);
            let bytes = get_bytes(vm, arr_id);
            let unscaled = if bytes.is_empty() { BigInt::from(0) } else { BigInt::from_signed_bytes_be(&bytes) };
            let scale = fields.get("scale").copied().unwrap_or(0) as i32;
            (unscaled, scale)
        }
        _ => (BigInt::from(0), 0),
    }
}

fn digit_count(bi: &BigInt) -> usize {
    if *bi == BigInt::from(0) {
        return 1;
    }
    bi.magnitude().to_str_radix(10).len()
}

fn rounding_mode_of(vm: &Vm, mode_id: u32) -> i32 {
    match vm.heap.get(mode_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("ordinal").copied().unwrap_or(4) as i32,
        _ => 4,
    }
}

fn math_context_of(vm: &Vm, mc_id: u32) -> (i32, i32) {
    match vm.heap.get(mc_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let precision = fields.get("precision").copied().unwrap_or(0) as i32;
            let mode_id = fields.get("roundingMode").copied().unwrap_or(0);
            (precision, rounding_mode_of(vm, mode_id))
        }
        _ => (0, 4),
    }
}

fn round_div(num: &BigInt, den: &BigInt, mode: i32) -> Result<BigInt, String> {
    if *den == BigInt::from(0) {
        return Err("java.lang.ArithmeticException".to_string());
    }
    let q = num / den;
    let r = num % den;
    if r == BigInt::from(0) {
        return Ok(q);
    }
    if mode == 7 {
        return Err("java.lang.ArithmeticException".to_string());
    }
    let positive = num.sign() == den.sign();
    let cmp = (BigInt::from(r.magnitude().clone()) * BigInt::from(2)).cmp(&BigInt::from(den.magnitude().clone()));
    let increment = match mode {
        0 => true,
        1 => false,
        2 => positive,
        3 => !positive,
        4 => cmp != std::cmp::Ordering::Less,
        5 => cmp == std::cmp::Ordering::Greater,
        6 => cmp == std::cmp::Ordering::Greater || (cmp == std::cmp::Ordering::Equal && q.bit(0)),
        _ => false,
    };
    if increment {
        if positive {
            Ok(q + 1)
        } else {
            Ok(q - 1)
        }
    } else {
        Ok(q)
    }
}

fn rescale(unscaled: &BigInt, from_scale: i32, to_scale: i32, mode: i32) -> Result<BigInt, String> {
    if to_scale == from_scale {
        return Ok(unscaled.clone());
    }
    if to_scale > from_scale {
        if unscaled == &BigInt::from(0) {
            return Ok(BigInt::from(0));
        }
        return Ok(unscaled * pow10((to_scale - from_scale) as i64));
    }
    round_div(unscaled, &pow10((from_scale - to_scale) as i64), mode)
}

fn round_to_precision(unscaled: &BigInt, scale: i32, precision: i32, mode: i32) -> Result<(BigInt, i32), String> {
    if precision <= 0 || *unscaled == BigInt::from(0) {
        return Ok((unscaled.clone(), scale));
    }
    let digits = digit_count(unscaled) as i32;
    if digits <= precision {
        return Ok((unscaled.clone(), scale));
    }
    let drop = (digits - precision) as i64;
    let mut rounded = round_div(unscaled, &pow10(drop), mode)?;
    let mut new_scale = scale - drop as i32;
    while digit_count(&rounded) as i32 > precision && &rounded % BigInt::from(10) == BigInt::from(0) {
        rounded /= 10;
        new_scale -= 1;
    }
    Ok((rounded, new_scale))
}

fn exact_quotient(u1: &BigInt, s1: i32, u2: &BigInt, s2: i32) -> Option<(BigInt, i32)> {
    if *u2 == BigInt::from(0) {
        return None;
    }
    let shift = (s2 - s1) as i64;
    let mut num = u1.clone();
    let mut den = u2.clone();
    if shift > 0 {
        num *= pow10(shift);
    } else if shift < 0 {
        den *= pow10(-shift);
    }
    if den < BigInt::from(0) {
        den = -den;
        num = -num;
    }
    let g = euclid_gcd(&num, &den);
    num /= &g;
    den /= &g;
    let mut a = 0i32;
    let mut b = 0i32;
    let mut rest = den.clone();
    let two = BigInt::from(2);
    let five = BigInt::from(5);
    while &rest % &two == BigInt::from(0) {
        rest /= &two;
        a += 1;
    }
    while &rest % &five == BigInt::from(0) {
        rest /= &five;
        b += 1;
    }
    if rest != BigInt::from(1) {
        return None;
    }
    let scale = a.max(b);
    let unscaled = num * two.pow((scale - a) as u32) * five.pow((scale - b) as u32);
    Some((unscaled, scale))
}

fn divide_at_scale(u1: &BigInt, s1: i32, u2: &BigInt, s2: i32, target_scale: i32, mode: i32) -> Result<BigInt, String> {
    let shift = (s2 - s1 + target_scale) as i64;
    let mut num = u1.clone();
    let mut den = u2.clone();
    if shift > 0 {
        num *= pow10(shift);
    } else if shift < 0 {
        den *= pow10(-shift);
    }
    round_div(&num, &den, mode)
}

fn bd_compare(u1: &BigInt, s1: i32, u2: &BigInt, s2: i32) -> std::cmp::Ordering {
    if s1 == s2 {
        return u1.cmp(u2);
    }
    let diff = (s2 - s1) as i64;
    if diff > 0 {
        (u1 * pow10(diff)).cmp(u2)
    } else {
        u1.cmp(&(u2 * pow10(-diff)))
    }
}

fn bd_to_string(unscaled: &BigInt, scale: i32, engineering: bool, plain: bool) -> String {
    let negative = *unscaled < BigInt::from(0);
    let digits = unscaled.magnitude().to_str_radix(10);
    let adjusted = digits.len() as i32 - 1 - scale;
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    if !plain && (scale < 0 || adjusted < -6) {
        if engineering {
            let rem = ((adjusted % 3) + 3) % 3;
            let exp = adjusted - rem;
            let int_digits = (rem + 1) as usize;
            let mut coeff = digits.clone();
            while coeff.len() < int_digits {
                coeff.push('0');
            }
            out.push_str(&coeff[..int_digits]);
            if coeff.len() > int_digits {
                out.push('.');
                out.push_str(&coeff[int_digits..]);
            }
            out.push('E');
            if exp >= 0 {
                out.push('+');
            }
            out.push_str(&exp.to_string());
        } else {
            out.push_str(&digits[..1]);
            if digits.len() > 1 {
                out.push('.');
                out.push_str(&digits[1..]);
            }
            out.push('E');
            if adjusted >= 0 {
                out.push('+');
            }
            out.push_str(&adjusted.to_string());
        }
        return out;
    }
    if scale == 0 {
        out.push_str(&digits);
    } else if scale > 0 {
        if digits.len() > scale as usize {
            let split = digits.len() - scale as usize;
            out.push_str(&digits[..split]);
            out.push('.');
            out.push_str(&digits[split..]);
        } else {
            out.push_str("0.");
            for _ in 0..(scale as usize - digits.len()) {
                out.push('0');
            }
            out.push_str(&digits);
        }
    } else {
        out.push_str(&digits);
        for _ in 0..(-scale) {
            out.push('0');
        }
    }
    out
}

fn parse_bigdecimal(s: &str) -> Result<(BigInt, i32), String> {
    let err = || "java.lang.NumberFormatException".to_string();
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return Err(err());
    }
    let mut idx = 0usize;
    let mut negative = false;
    if bytes[idx] == b'-' {
        negative = true;
        idx += 1;
    } else if bytes[idx] == b'+' {
        idx += 1;
    }
    let mut digits = String::new();
    let mut frac_digits: i64 = 0;
    let mut seen_dot = false;
    let mut seen_digit = false;
    while idx < bytes.len() {
        let c = bytes[idx];
        if c.is_ascii_digit() {
            digits.push(c as char);
            seen_digit = true;
            if seen_dot {
                frac_digits += 1;
            }
            idx += 1;
        } else if c == b'.' && !seen_dot {
            seen_dot = true;
            idx += 1;
        } else {
            break;
        }
    }
    if !seen_digit {
        return Err(err());
    }
    let mut exponent: i64 = 0;
    if idx < bytes.len() && (bytes[idx] == b'e' || bytes[idx] == b'E') {
        idx += 1;
        let exp_start = idx;
        if idx < bytes.len() && (bytes[idx] == b'-' || bytes[idx] == b'+') {
            idx += 1;
        }
        let digits_start = idx;
        while idx < bytes.len() && bytes[idx].is_ascii_digit() {
            idx += 1;
        }
        if idx == digits_start {
            return Err(err());
        }
        exponent = s[exp_start..idx].parse::<i64>().map_err(|_| err())?;
    }
    if idx != bytes.len() {
        return Err(err());
    }
    let scale = frac_digits - exponent;
    if scale > i32::MAX as i64 || scale < i32::MIN as i64 {
        return Err(err());
    }
    let mut unscaled = BigInt::parse_bytes(digits.as_bytes(), 10).ok_or_else(err)?;
    if negative {
        unscaled = -unscaled;
    }
    Ok((unscaled, scale as i32))
}

fn bigdecimal_from_f64(d: f64) -> Result<(BigInt, i32), String> {
    if !d.is_finite() {
        return Err("java.lang.NumberFormatException".to_string());
    }
    if d == 0.0 {
        return Ok((BigInt::from(0), 0));
    }
    let bits = d.to_bits();
    let negative = (bits >> 63) != 0;
    let exp_field = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & ((1u64 << 52) - 1);
    let (mantissa, e) = if exp_field == 0 {
        (frac, -1022)
    } else {
        (frac | (1u64 << 52), exp_field - 1023)
    };
    let shift = e - 52;
    let (unscaled, scale) = if shift >= 0 {
        (BigInt::from(mantissa) << (shift as usize), 0)
    } else {
        let mut m = mantissa;
        let mut sh = shift;
        while m % 2 == 0 && sh < 0 {
            m /= 2;
            sh += 1;
        }
        (BigInt::from(m) * BigInt::from(5).pow((-sh) as u32), -sh)
    };
    Ok((if negative { -unscaled } else { unscaled }, scale))
}

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    let clean = crate::native::common::clean_class_name(ctx.class);
    match (clean, ctx.method) {
        ("java/math/BigInteger", "<init>") => {
            let this_id = ctx.this();
            let sig = ctx.sig.unwrap_or("");
            let result = if sig == "([B)V" || sig == "([BII)V" {
                let mut bytes = get_bytes(ctx.vm, ctx.arg(1));
                if sig == "([BII)V" {
                    let off = ctx.arg_i32(2) as usize;
                    let len = ctx.arg_i32(3) as usize;
                    bytes = bytes.get(off..off + len).map(|s| s.to_vec()).unwrap_or_default();
                }
                if bytes.is_empty() {
                    Err("java.lang.NumberFormatException".to_string())
                } else {
                    Ok(BigInt::from_signed_bytes_be(&bytes))
                }
            } else if sig.starts_with("(I[B") {
                let signum = ctx.arg_i32(1);
                let mut bytes = get_bytes(ctx.vm, ctx.arg(2));
                if sig == "(I[BII)V" {
                    let off = ctx.arg_i32(3) as usize;
                    let len = ctx.arg_i32(4) as usize;
                    bytes = bytes.get(off..off + len).map(|s| s.to_vec()).unwrap_or_default();
                }
                bigint_from_signum_mag(signum, &bytes)
            } else if sig == "(Ljava/lang/String;I)V" {
                parse_bigint(&ctx.string_arg(1), ctx.arg_i32(2))
            } else if sig == "(ILjava/util/Random;)V" {
                let num_bits = ctx.arg_i32(1);
                if num_bits < 0 {
                    Err("java.lang.ArithmeticException".to_string())
                } else {
                    let rnd_id = ctx.arg(2);
                    let num_bytes = ((num_bits + 7) / 8) as usize;
                    let mut bytes = vec![0u8; num_bytes];
                    let mut i = 0usize;
                    let mut gen_err: Option<String> = None;
                    while i < num_bytes {
                        match crate::interp::invoke_instance_method(ctx.vm, rnd_id, "nextInt", &[]) {
                            Ok(v) => {
                                let mut bits = v as i32;
                                for _ in 0..4 {
                                    if i >= num_bytes {
                                        break;
                                    }
                                    bytes[i] = (bits & 0xff) as u8;
                                    i += 1;
                                    bits >>= 8;
                                }
                            }
                            Err(e) => {
                                gen_err = Some(e);
                                break;
                            }
                        }
                    }
                    match gen_err {
                        Some(e) => Err(e),
                        None => {
                            if num_bytes > 0 {
                                let excess = 8 * num_bytes as i32 - num_bits;
                                bytes[0] &= ((1u32 << (8 - excess)) - 1) as u8;
                            }
                            Ok(BigInt::from_bytes_be(Sign::Plus, &bytes))
                        }
                    }
                }
            } else if sig == "(Ljava/lang/String;)V" {
                parse_bigint(&ctx.string_arg(1), 10)
            } else {
                Ok(BigInt::from(0))
            };
            match result {
                Ok(bi) => {
                    store_bigint(ctx.vm, this_id, &bi);
                    Some(Ok(None))
                }
                Err(e) => Some(Err(e)),
            }
        }
        ("java/math/BigInteger", "valueOf") => {
            let val = ctx.arg_u64(0) as i64;
            let id = alloc_bigint(ctx.vm, &BigInt::from(val));
            Some(Ok(Some(id as u64)))
        }
        ("java/math/BigInteger", "add") => {
            let r = load_bigint(ctx.vm, ctx.this()) + load_bigint(ctx.vm, ctx.arg(1));
            Some(Ok(Some(alloc_bigint(ctx.vm, &r) as u64)))
        }
        ("java/math/BigInteger", "subtract") => {
            let r = load_bigint(ctx.vm, ctx.this()) - load_bigint(ctx.vm, ctx.arg(1));
            Some(Ok(Some(alloc_bigint(ctx.vm, &r) as u64)))
        }
        ("java/math/BigInteger", "multiply") => {
            let r = load_bigint(ctx.vm, ctx.this()) * load_bigint(ctx.vm, ctx.arg(1));
            Some(Ok(Some(alloc_bigint(ctx.vm, &r) as u64)))
        }
        ("java/math/BigInteger", "divide") => {
            let a = load_bigint(ctx.vm, ctx.this());
            let b = load_bigint(ctx.vm, ctx.arg(1));
            if b == BigInt::from(0) {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            Some(Ok(Some(alloc_bigint(ctx.vm, &(&a / &b)) as u64)))
        }
        ("java/math/BigInteger", "remainder") => {
            let a = load_bigint(ctx.vm, ctx.this());
            let b = load_bigint(ctx.vm, ctx.arg(1));
            if b == BigInt::from(0) {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            Some(Ok(Some(alloc_bigint(ctx.vm, &(&a % &b)) as u64)))
        }
        ("java/math/BigInteger", "divideAndRemainder") => {
            let a = load_bigint(ctx.vm, ctx.this());
            let b = load_bigint(ctx.vm, ctx.arg(1));
            if b == BigInt::from(0) {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            let q_id = alloc_bigint(ctx.vm, &(&a / &b));
            let r_id = alloc_bigint(ctx.vm, &(&a % &b));
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "Ljava/math/BigInteger;".to_string(),
                data: ArrayData::Object(vec![q_id, r_id]),
            });
            Some(Ok(Some(arr_id as u64)))
        }
        ("java/math/BigInteger", "negate") => {
            let r = -load_bigint(ctx.vm, ctx.this());
            Some(Ok(Some(alloc_bigint(ctx.vm, &r) as u64)))
        }
        ("java/math/BigInteger", "abs") => {
            let a = load_bigint(ctx.vm, ctx.this());
            let r = if a < BigInt::from(0) { -a } else { a };
            Some(Ok(Some(alloc_bigint(ctx.vm, &r) as u64)))
        }
        ("java/math/BigInteger", "pow") => {
            let exp = ctx.arg_i32(1);
            if exp < 0 {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            let r = load_bigint(ctx.vm, ctx.this()).pow(exp as u32);
            Some(Ok(Some(alloc_bigint(ctx.vm, &r) as u64)))
        }
        ("java/math/BigInteger", "gcd") => {
            let a = load_bigint(ctx.vm, ctx.this());
            let b = load_bigint(ctx.vm, ctx.arg(1));
            Some(Ok(Some(alloc_bigint(ctx.vm, &euclid_gcd(&a, &b)) as u64)))
        }
        ("java/math/BigInteger", "mod") => {
            let a = load_bigint(ctx.vm, ctx.this());
            let m = load_bigint(ctx.vm, ctx.arg(1));
            if m <= BigInt::from(0) {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            let r = ((&a % &m) + &m) % &m;
            Some(Ok(Some(alloc_bigint(ctx.vm, &r) as u64)))
        }
        ("java/math/BigInteger", "modPow") => {
            let base = load_bigint(ctx.vm, ctx.this());
            let mut exp = load_bigint(ctx.vm, ctx.arg(1));
            let m = load_bigint(ctx.vm, ctx.arg(2));
            if m <= BigInt::from(0) {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            let mut b = base;
            if exp < BigInt::from(0) {
                match mod_inverse(&b, &m) {
                    Some(inv) => {
                        b = inv;
                        exp = -exp;
                    }
                    None => return Some(Err("java.lang.ArithmeticException".to_string())),
                }
            }
            let r = b.modpow(&exp, &m);
            Some(Ok(Some(alloc_bigint(ctx.vm, &r) as u64)))
        }
        ("java/math/BigInteger", "modInverse") => {
            let a = load_bigint(ctx.vm, ctx.this());
            let m = load_bigint(ctx.vm, ctx.arg(1));
            if m <= BigInt::from(0) {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            match mod_inverse(&((&a % &m + &m) % &m), &m) {
                Some(inv) => Some(Ok(Some(alloc_bigint(ctx.vm, &inv) as u64))),
                None => Some(Err("java.lang.ArithmeticException".to_string())),
            }
        }
        ("java/math/BigInteger", "signum") => {
            let a = load_bigint(ctx.vm, ctx.this());
            let s = if a > BigInt::from(0) {
                1i32
            } else if a < BigInt::from(0) {
                -1i32
            } else {
                0i32
            };
            Some(Ok(Some(s as u32 as u64)))
        }
        ("java/math/BigInteger", "min") => {
            let a = load_bigint(ctx.vm, ctx.this());
            let b = load_bigint(ctx.vm, ctx.arg(1));
            Some(Ok(Some(alloc_bigint(ctx.vm, &a.min(b)) as u64)))
        }
        ("java/math/BigInteger", "max") => {
            let a = load_bigint(ctx.vm, ctx.this());
            let b = load_bigint(ctx.vm, ctx.arg(1));
            Some(Ok(Some(alloc_bigint(ctx.vm, &a.max(b)) as u64)))
        }
        ("java/math/BigInteger", "shiftLeft") => {
            let a = load_bigint(ctx.vm, ctx.this());
            let n = ctx.arg_i32(1);
            let r = if n >= 0 { a << (n as usize) } else { a >> ((-n) as usize) };
            Some(Ok(Some(alloc_bigint(ctx.vm, &r) as u64)))
        }
        ("java/math/BigInteger", "shiftRight") => {
            let a = load_bigint(ctx.vm, ctx.this());
            let n = ctx.arg_i32(1);
            let r = if n >= 0 { a >> (n as usize) } else { a << ((-n) as usize) };
            Some(Ok(Some(alloc_bigint(ctx.vm, &r) as u64)))
        }
        ("java/math/BigInteger", "and") => {
            let r = load_bigint(ctx.vm, ctx.this()) & load_bigint(ctx.vm, ctx.arg(1));
            Some(Ok(Some(alloc_bigint(ctx.vm, &r) as u64)))
        }
        ("java/math/BigInteger", "or") => {
            let r = load_bigint(ctx.vm, ctx.this()) | load_bigint(ctx.vm, ctx.arg(1));
            Some(Ok(Some(alloc_bigint(ctx.vm, &r) as u64)))
        }
        ("java/math/BigInteger", "xor") => {
            let r = load_bigint(ctx.vm, ctx.this()) ^ load_bigint(ctx.vm, ctx.arg(1));
            Some(Ok(Some(alloc_bigint(ctx.vm, &r) as u64)))
        }
        ("java/math/BigInteger", "not") => {
            let r = !load_bigint(ctx.vm, ctx.this());
            Some(Ok(Some(alloc_bigint(ctx.vm, &r) as u64)))
        }
        ("java/math/BigInteger", "andNot") => {
            let a = load_bigint(ctx.vm, ctx.this());
            let b = load_bigint(ctx.vm, ctx.arg(1));
            let r = a & !b;
            Some(Ok(Some(alloc_bigint(ctx.vm, &r) as u64)))
        }
        ("java/math/BigInteger", "testBit") => {
            let n = ctx.arg_i32(1);
            if n < 0 {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            let a = load_bigint(ctx.vm, ctx.this());
            Some(Ok(Some(if a.bit(n as u64) { 1 } else { 0 })))
        }
        ("java/math/BigInteger", "setBit") => {
            let n = ctx.arg_i32(1);
            if n < 0 {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            let a = load_bigint(ctx.vm, ctx.this());
            let r = a | (BigInt::from(1) << (n as usize));
            Some(Ok(Some(alloc_bigint(ctx.vm, &r) as u64)))
        }
        ("java/math/BigInteger", "clearBit") => {
            let n = ctx.arg_i32(1);
            if n < 0 {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            let a = load_bigint(ctx.vm, ctx.this());
            let r = a & !(BigInt::from(1) << (n as usize));
            Some(Ok(Some(alloc_bigint(ctx.vm, &r) as u64)))
        }
        ("java/math/BigInteger", "flipBit") => {
            let n = ctx.arg_i32(1);
            if n < 0 {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            let a = load_bigint(ctx.vm, ctx.this());
            let r = a ^ (BigInt::from(1) << (n as usize));
            Some(Ok(Some(alloc_bigint(ctx.vm, &r) as u64)))
        }
        ("java/math/BigInteger", "bitLength") => {
            let a = load_bigint(ctx.vm, ctx.this());
            let len = if a >= BigInt::from(0) {
                a.bits()
            } else {
                (-a - BigInt::from(1)).bits()
            };
            Some(Ok(Some(len)))
        }
        ("java/math/BigInteger", "bitCount") => {
            let a = load_bigint(ctx.vm, ctx.this());
            let target = if a >= BigInt::from(0) { a } else { -a - 1 };
            let count: u64 = target.magnitude().to_bytes_be().iter().map(|b| b.count_ones() as u64).sum();
            Some(Ok(Some(count)))
        }
        ("java/math/BigInteger", "getLowestSetBit") => {
            let a = load_bigint(ctx.vm, ctx.this());
            if a == BigInt::from(0) {
                return Some(Ok(Some((-1i32) as u32 as u64)));
            }
            let lowest = &a & -&a;
            Some(Ok(Some(lowest.bits() - 1)))
        }
        ("java/math/BigInteger", "toByteArray") => {
            let bi = load_bigint(ctx.vm, ctx.this());
            let arr_id = alloc_byte_array(ctx.vm, &bi.to_signed_bytes_be());
            Some(Ok(Some(arr_id as u64)))
        }
        ("java/math/BigInteger", "intValue") => {
            let bi = load_bigint(ctx.vm, ctx.this());
            Some(Ok(Some(low_bits_i32(&bi) as u32 as u64)))
        }
        ("java/math/BigInteger", "longValue") => {
            let bi = load_bigint(ctx.vm, ctx.this());
            Some(Ok(Some(low_bits_i64(&bi) as u64)))
        }
        ("java/math/BigInteger", "byteValue") => {
            let bi = load_bigint(ctx.vm, ctx.this());
            Some(Ok(Some((low_bits_i32(&bi) as i8) as i32 as u32 as u64)))
        }
        ("java/math/BigInteger", "shortValue") => {
            let bi = load_bigint(ctx.vm, ctx.this());
            Some(Ok(Some((low_bits_i32(&bi) as i16) as i32 as u32 as u64)))
        }
        ("java/math/BigInteger", "intValueExact") => {
            let bi = load_bigint(ctx.vm, ctx.this());
            if bi < BigInt::from(i32::MIN) || bi > BigInt::from(i32::MAX) {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            Some(Ok(Some(bi.to_i32().unwrap_or(0) as u32 as u64)))
        }
        ("java/math/BigInteger", "longValueExact") => {
            let bi = load_bigint(ctx.vm, ctx.this());
            if bi < BigInt::from(i64::MIN) || bi > BigInt::from(i64::MAX) {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            Some(Ok(Some(bi.to_i64().unwrap_or(0) as u64)))
        }
        ("java/math/BigInteger", "shortValueExact") => {
            let bi = load_bigint(ctx.vm, ctx.this());
            if bi < BigInt::from(i16::MIN) || bi > BigInt::from(i16::MAX) {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            Some(Ok(Some(bi.to_i32().unwrap_or(0) as u32 as u64)))
        }
        ("java/math/BigInteger", "byteValueExact") => {
            let bi = load_bigint(ctx.vm, ctx.this());
            if bi < BigInt::from(i8::MIN) || bi > BigInt::from(i8::MAX) {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            Some(Ok(Some(bi.to_i32().unwrap_or(0) as u32 as u64)))
        }
        ("java/math/BigInteger", "floatValue") => {
            let bi = load_bigint(ctx.vm, ctx.this());
            let v = bi.to_f64().unwrap_or(if bi < BigInt::from(0) { f64::NEG_INFINITY } else { f64::INFINITY }) as f32;
            Some(Ok(Some(v.to_bits() as u64)))
        }
        ("java/math/BigInteger", "doubleValue") => {
            let bi = load_bigint(ctx.vm, ctx.this());
            let v = bi.to_f64().unwrap_or(if bi < BigInt::from(0) { f64::NEG_INFINITY } else { f64::INFINITY });
            Some(Ok(Some(v.to_bits())))
        }
        ("java/math/BigInteger", "compareTo") => {
            let a = load_bigint(ctx.vm, ctx.this());
            let b = load_bigint(ctx.vm, ctx.arg(1));
            let cmp = match a.cmp(&b) {
                std::cmp::Ordering::Less => -1i32,
                std::cmp::Ordering::Equal => 0i32,
                std::cmp::Ordering::Greater => 1i32,
            };
            Some(Ok(Some(cmp as u32 as u64)))
        }
        ("java/math/BigInteger", "equals") => {
            let other_id = ctx.arg(1);
            if !is_instance_of(ctx.vm, other_id, "Ljava/math/BigInteger;") {
                return Some(Ok(Some(0)));
            }
            let a = load_bigint(ctx.vm, ctx.this());
            let b = load_bigint(ctx.vm, other_id);
            Some(Ok(Some(if a == b { 1 } else { 0 })))
        }
        ("java/math/BigInteger", "hashCode") => {
            let bi = load_bigint(ctx.vm, ctx.this());
            Some(Ok(Some(bigint_hash(&bi) as u32 as u64)))
        }
        ("java/math/BigInteger", "toString") => {
            let bi = load_bigint(ctx.vm, ctx.this());
            let radix = if ctx.args.len() > 1 { ctx.arg_i32(1) } else { 10 };
            let s = if (2..=36).contains(&radix) {
                bi.to_str_radix(radix as u32)
            } else {
                bi.to_string()
            };
            let id = ctx.vm.heap.alloc_string(&s);
            Some(Ok(Some(id as u64)))
        }
        ("java/math/BigDecimal", "<init>") => {
            let this_id = ctx.this();
            let sig = ctx.sig.unwrap_or("");
            let base: Result<(BigInt, i32), String> = if sig.starts_with("(Ljava/lang/String;") {
                parse_bigdecimal(&ctx.string_arg(1))
            } else if sig.starts_with("([C") {
                let arr_id = ctx.arg(1);
                let chars: Vec<u16> = match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data: ArrayData::Char(v), .. }) => v.clone(),
                    _ => Vec::new(),
                };
                let (off, len) = if sig == "([CII)V" {
                    (ctx.arg_i32(2) as usize, ctx.arg_i32(3) as usize)
                } else {
                    (0, chars.len())
                };
                let s: String = chars.get(off..off + len).map(|part| part.iter().map(|&c| char::from_u32(c as u32).unwrap_or('\u{FFFD}')).collect()).unwrap_or_default();
                parse_bigdecimal(&s)
            } else if sig.starts_with("(D") {
                bigdecimal_from_f64(f64::from_bits(ctx.arg_u64(1)))
            } else if sig.starts_with("(J") {
                Ok((BigInt::from(ctx.arg_u64(1) as i64), 0))
            } else if sig.starts_with("(I") {
                Ok((BigInt::from(ctx.arg_i32(1)), 0))
            } else if sig.starts_with("(Ljava/math/BigInteger;I)") {
                Ok((load_bigint(ctx.vm, ctx.arg(1)), ctx.arg_i32(2)))
            } else if sig.starts_with("(Ljava/math/BigInteger;") {
                Ok((load_bigint(ctx.vm, ctx.arg(1)), 0))
            } else {
                Err("java.lang.NumberFormatException".to_string())
            };
            let with_mc = if sig.contains("MathContext") {
                let mc_id = ctx.arg(ctx.args.len() - 1);
                Some(math_context_of(ctx.vm, mc_id))
            } else {
                None
            };
            match base {
                Ok((u, s)) => {
                    let (u, s) = match with_mc {
                        Some((p, m)) => match round_to_precision(&u, s, p, m) {
                            Ok(r) => r,
                            Err(e) => return Some(Err(e)),
                        },
                        None => (u, s),
                    };
                    store_bigdecimal(ctx.vm, this_id, &u, s);
                    Some(Ok(None))
                }
                Err(e) => Some(Err(e)),
            }
        }
        ("java/math/BigDecimal", "valueOf") => {
            let sig = ctx.sig.unwrap_or("");
            if sig.starts_with("(D") {
                let d = f64::from_bits(ctx.arg_u64(0));
                match crate::native::common::format_java_double(d).as_str() {
                    "NaN" | "Infinity" | "-Infinity" => Some(Err("java.lang.NumberFormatException".to_string())),
                    text => match parse_bigdecimal(text) {
                        Ok((u, s)) => Some(Ok(Some(alloc_bigdecimal(ctx.vm, &u, s) as u64))),
                        Err(e) => Some(Err(e)),
                    },
                }
            } else if sig == "(JI)Ljava/math/BigDecimal;" {
                let v = ctx.arg_u64(0) as i64;
                let scale = ctx.arg_i32(2);
                Some(Ok(Some(alloc_bigdecimal(ctx.vm, &BigInt::from(v), scale) as u64)))
            } else {
                let v = ctx.arg_u64(0) as i64;
                Some(Ok(Some(alloc_bigdecimal(ctx.vm, &BigInt::from(v), 0) as u64)))
            }
        }
        ("java/math/BigDecimal", "add") => {
            let (u1, s1) = load_bigdecimal(ctx.vm, ctx.this());
            let (u2, s2) = load_bigdecimal(ctx.vm, ctx.arg(1));
            let scale = s1.max(s2);
            let r = match rescale(&u1, s1, scale, 1).and_then(|a| rescale(&u2, s2, scale, 1).map(|b| a + b)) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            match finish_mc(ctx, &r, scale) {
                Ok((u, s)) => Some(Ok(Some(alloc_bigdecimal(ctx.vm, &u, s) as u64))),
                Err(e) => Some(Err(e)),
            }
        }
        ("java/math/BigDecimal", "subtract") => {
            let (u1, s1) = load_bigdecimal(ctx.vm, ctx.this());
            let (u2, s2) = load_bigdecimal(ctx.vm, ctx.arg(1));
            let scale = s1.max(s2);
            let r = match rescale(&u1, s1, scale, 1).and_then(|a| rescale(&u2, s2, scale, 1).map(|b| a - b)) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            match finish_mc(ctx, &r, scale) {
                Ok((u, s)) => Some(Ok(Some(alloc_bigdecimal(ctx.vm, &u, s) as u64))),
                Err(e) => Some(Err(e)),
            }
        }
        ("java/math/BigDecimal", "multiply") => {
            let (u1, s1) = load_bigdecimal(ctx.vm, ctx.this());
            let (u2, s2) = load_bigdecimal(ctx.vm, ctx.arg(1));
            let r = u1 * u2;
            match finish_mc(ctx, &r, s1 + s2) {
                Ok((u, s)) => Some(Ok(Some(alloc_bigdecimal(ctx.vm, &u, s) as u64))),
                Err(e) => Some(Err(e)),
            }
        }
        ("java/math/BigDecimal", "divide") => {
            let (u1, s1) = load_bigdecimal(ctx.vm, ctx.this());
            let (u2, s2) = load_bigdecimal(ctx.vm, ctx.arg(1));
            if u2 == BigInt::from(0) {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            let sig = ctx.sig.unwrap_or("");
            let result: Result<(BigInt, i32), String> = if sig.contains("MathContext") {
                let (p, m) = math_context_of(ctx.vm, ctx.arg(2));
                divide_mc(&u1, s1, &u2, s2, p, m)
            } else if sig == "(Ljava/math/BigDecimal;ILjava/math/RoundingMode;)Ljava/math/BigDecimal;" {
                let target = ctx.arg_i32(2);
                let mode = rounding_mode_of(ctx.vm, ctx.arg(3));
                divide_at_scale(&u1, s1, &u2, s2, target, mode).map(|u| (u, target))
            } else if sig == "(Ljava/math/BigDecimal;II)Ljava/math/BigDecimal;" {
                let target = ctx.arg_i32(2);
                let mode = ctx.arg_i32(3);
                divide_at_scale(&u1, s1, &u2, s2, target, mode).map(|u| (u, target))
            } else if sig.contains("RoundingMode") || sig == "(Ljava/math/BigDecimal;I)Ljava/math/BigDecimal;" {
                let mode = if sig.contains("RoundingMode") {
                    rounding_mode_of(ctx.vm, ctx.arg(2))
                } else {
                    ctx.arg_i32(2)
                };
                match divide_exact_padded(&u1, s1, &u2, s2) {
                    Some(r) => Ok(r),
                    None => {
                        let target = s1 - s2;
                        divide_at_scale(&u1, s1, &u2, s2, target, mode).map(|u| (u, target))
                    }
                }
            } else {
                match divide_exact_padded(&u1, s1, &u2, s2) {
                    Some(r) => Ok(r),
                    None => Err("java.lang.ArithmeticException".to_string()),
                }
            };
            match result {
                Ok((u, s)) => Some(Ok(Some(alloc_bigdecimal(ctx.vm, &u, s) as u64))),
                Err(e) => Some(Err(e)),
            }
        }
        ("java/math/BigDecimal", "divideToIntegralValue") => {
            let (u1, s1) = load_bigdecimal(ctx.vm, ctx.this());
            let (u2, s2) = load_bigdecimal(ctx.vm, ctx.arg(1));
            if u2 == BigInt::from(0) {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            match divide_at_scale(&u1, s1, &u2, s2, 0, 1) {
                Ok(q) => {
                    if ctx.sig.unwrap_or("").contains("MathContext") {
                        let (p, _) = math_context_of(ctx.vm, ctx.arg(2));
                        if p > 0 && digit_count(&q) as i32 > p {
                            return Some(Err("java.lang.ArithmeticException".to_string()));
                        }
                    }
                    let scale = (s1 - s2).max(0);
                    let u = if scale > 0 { q * pow10(scale as i64) } else { q };
                    Some(Ok(Some(alloc_bigdecimal(ctx.vm, &u, scale) as u64)))
                }
                Err(e) => Some(Err(e)),
            }
        }
        ("java/math/BigDecimal", "remainder") | ("java/math/BigDecimal", "divideAndRemainder") => {
            let (u1, s1) = load_bigdecimal(ctx.vm, ctx.this());
            let (u2, s2) = load_bigdecimal(ctx.vm, ctx.arg(1));
            if u2 == BigInt::from(0) {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            let q = match divide_at_scale(&u1, s1, &u2, s2, 0, 1) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let int_scale = (s1 - s2).max(0);
            let int_u = if int_scale > 0 { &q * pow10(int_scale as i64) } else { q.clone() };
            let prod_scale = int_scale + s2;
            let scale = s1.max(prod_scale);
            let rem = match (rescale(&u1, s1, scale, 1), rescale(&(&int_u * &u2), prod_scale, scale, 1)) {
                (Ok(a), Ok(b)) => a - b,
                _ => return Some(Err("java.lang.ArithmeticException".to_string())),
            };
            if ctx.method == "remainder" {
                return Some(Ok(Some(alloc_bigdecimal(ctx.vm, &rem, scale) as u64)));
            }
            let int_id = alloc_bigdecimal(ctx.vm, &int_u, int_scale);
            let rem_id = alloc_bigdecimal(ctx.vm, &rem, scale);
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "Ljava/math/BigDecimal;".to_string(),
                data: ArrayData::Object(vec![int_id, rem_id]),
            });
            Some(Ok(Some(arr_id as u64)))
        }
        ("java/math/BigDecimal", "pow") => {
            let n = ctx.arg_i32(1);
            if n < -999_999_999 || n > 999_999_999 {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            let mc = if ctx.sig.unwrap_or("").contains("MathContext") {
                Some(math_context_of(ctx.vm, ctx.arg(2)))
            } else {
                None
            };
            if n == 0 {
                return Some(Ok(Some(alloc_bigdecimal(ctx.vm, &BigInt::from(1), 0) as u64)));
            }
            if n < 0 && mc.is_none() {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            let pos_n = n.unsigned_abs();
            let pow_scale = (s as i64) * (pos_n as i64);
            if pow_scale > i32::MAX as i64 || pow_scale < i32::MIN as i64 {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            let pow_u = u.pow(pos_n);
            let result: Result<(BigInt, i32), String> = if n > 0 {
                match mc {
                    Some((p, m)) => round_to_precision(&pow_u, pow_scale as i32, p, m),
                    None => Ok((pow_u, pow_scale as i32)),
                }
            } else {
                let (p, m) = mc.unwrap_or((0, 4));
                divide_mc(&BigInt::from(1), 0, &pow_u, pow_scale as i32, p, m)
            };
            match result {
                Ok((u, s)) => Some(Ok(Some(alloc_bigdecimal(ctx.vm, &u, s) as u64))),
                Err(e) => Some(Err(e)),
            }
        }
        ("java/math/BigDecimal", "round") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            let (p, m) = math_context_of(ctx.vm, ctx.arg(1));
            match round_to_precision(&u, s, p, m) {
                Ok((u, s)) => Some(Ok(Some(alloc_bigdecimal(ctx.vm, &u, s) as u64))),
                Err(e) => Some(Err(e)),
            }
        }
        ("java/math/BigDecimal", "setScale") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            let target = ctx.arg_i32(1);
            let mode = if ctx.sig.unwrap_or("").contains("RoundingMode") {
                rounding_mode_of(ctx.vm, ctx.arg(2))
            } else {
                7
            };
            match rescale(&u, s, target, mode) {
                Ok(nu) => Some(Ok(Some(alloc_bigdecimal(ctx.vm, &nu, target) as u64))),
                Err(e) => Some(Err(e)),
            }
        }
        ("java/math/BigDecimal", "scale") => {
            let (_, s) = load_bigdecimal(ctx.vm, ctx.this());
            Some(Ok(Some(s as u32 as u64)))
        }
        ("java/math/BigDecimal", "precision") => {
            let (u, _) = load_bigdecimal(ctx.vm, ctx.this());
            Some(Ok(Some(digit_count(&u) as u64)))
        }
        ("java/math/BigDecimal", "unscaledValue") => {
            let (u, _) = load_bigdecimal(ctx.vm, ctx.this());
            Some(Ok(Some(alloc_bigint(ctx.vm, &u) as u64)))
        }
        ("java/math/BigDecimal", "signum") => {
            let (u, _) = load_bigdecimal(ctx.vm, ctx.this());
            let s = if u > BigInt::from(0) {
                1i32
            } else if u < BigInt::from(0) {
                -1i32
            } else {
                0i32
            };
            Some(Ok(Some(s as u32 as u64)))
        }
        ("java/math/BigDecimal", "abs") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            let r = if u < BigInt::from(0) { -u } else { u };
            match finish_mc(ctx, &r, s) {
                Ok((u, s)) => Some(Ok(Some(alloc_bigdecimal(ctx.vm, &u, s) as u64))),
                Err(e) => Some(Err(e)),
            }
        }
        ("java/math/BigDecimal", "negate") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            match finish_mc(ctx, &-u, s) {
                Ok((u, s)) => Some(Ok(Some(alloc_bigdecimal(ctx.vm, &u, s) as u64))),
                Err(e) => Some(Err(e)),
            }
        }
        ("java/math/BigDecimal", "plus") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            match finish_mc(ctx, &u, s) {
                Ok((u, s)) => Some(Ok(Some(alloc_bigdecimal(ctx.vm, &u, s) as u64))),
                Err(e) => Some(Err(e)),
            }
        }
        ("java/math/BigDecimal", "min") => {
            let (u1, s1) = load_bigdecimal(ctx.vm, ctx.this());
            let (u2, s2) = load_bigdecimal(ctx.vm, ctx.arg(1));
            let (u, s) = if bd_compare(&u1, s1, &u2, s2) == std::cmp::Ordering::Greater { (u2, s2) } else { (u1, s1) };
            Some(Ok(Some(alloc_bigdecimal(ctx.vm, &u, s) as u64)))
        }
        ("java/math/BigDecimal", "max") => {
            let (u1, s1) = load_bigdecimal(ctx.vm, ctx.this());
            let (u2, s2) = load_bigdecimal(ctx.vm, ctx.arg(1));
            let (u, s) = if bd_compare(&u1, s1, &u2, s2) == std::cmp::Ordering::Less { (u2, s2) } else { (u1, s1) };
            Some(Ok(Some(alloc_bigdecimal(ctx.vm, &u, s) as u64)))
        }
        ("java/math/BigDecimal", "compareTo") => {
            let (u1, s1) = load_bigdecimal(ctx.vm, ctx.this());
            let (u2, s2) = load_bigdecimal(ctx.vm, ctx.arg(1));
            let cmp = match bd_compare(&u1, s1, &u2, s2) {
                std::cmp::Ordering::Less => -1i32,
                std::cmp::Ordering::Equal => 0i32,
                std::cmp::Ordering::Greater => 1i32,
            };
            Some(Ok(Some(cmp as u32 as u64)))
        }
        ("java/math/BigDecimal", "equals") => {
            let other_id = ctx.arg(1);
            if !is_instance_of(ctx.vm, other_id, "Ljava/math/BigDecimal;") {
                return Some(Ok(Some(0)));
            }
            let (u1, s1) = load_bigdecimal(ctx.vm, ctx.this());
            let (u2, s2) = load_bigdecimal(ctx.vm, other_id);
            Some(Ok(Some(if u1 == u2 && s1 == s2 { 1 } else { 0 })))
        }
        ("java/math/BigDecimal", "hashCode") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            let h = bigint_hash(&u).wrapping_mul(31).wrapping_add(s);
            Some(Ok(Some(h as u32 as u64)))
        }
        ("java/math/BigDecimal", "toString") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            let id = ctx.vm.heap.alloc_string(&bd_to_string(&u, s, false, false));
            Some(Ok(Some(id as u64)))
        }
        ("java/math/BigDecimal", "toPlainString") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            let id = ctx.vm.heap.alloc_string(&bd_to_string(&u, s, false, true));
            Some(Ok(Some(id as u64)))
        }
        ("java/math/BigDecimal", "toEngineeringString") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            let id = ctx.vm.heap.alloc_string(&bd_to_string(&u, s, true, false));
            Some(Ok(Some(id as u64)))
        }
        ("java/math/BigDecimal", "movePointLeft") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            let ns = (s as i64) + (ctx.arg_i32(1) as i64);
            if ns > i32::MAX as i64 || ns < i32::MIN as i64 {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            Some(Ok(Some(alloc_bigdecimal(ctx.vm, &u, ns as i32) as u64)))
        }
        ("java/math/BigDecimal", "movePointRight") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            let ns = (s as i64) - (ctx.arg_i32(1) as i64);
            if ns > i32::MAX as i64 || ns < i32::MIN as i64 {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            Some(Ok(Some(alloc_bigdecimal(ctx.vm, &u, ns as i32) as u64)))
        }
        ("java/math/BigDecimal", "scaleByPowerOfTen") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            let ns = (s as i64) - (ctx.arg_i32(1) as i64);
            if ns > i32::MAX as i64 || ns < i32::MIN as i64 {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            Some(Ok(Some(alloc_bigdecimal(ctx.vm, &u, ns as i32) as u64)))
        }
        ("java/math/BigDecimal", "stripTrailingZeros") => {
            let (mut u, mut s) = load_bigdecimal(ctx.vm, ctx.this());
            if u == BigInt::from(0) {
                return Some(Ok(Some(alloc_bigdecimal(ctx.vm, &u, 0) as u64)));
            }
            while &u % BigInt::from(10) == BigInt::from(0) {
                u /= 10;
                s -= 1;
            }
            Some(Ok(Some(alloc_bigdecimal(ctx.vm, &u, s) as u64)))
        }
        ("java/math/BigDecimal", "ulp") => {
            let (_, s) = load_bigdecimal(ctx.vm, ctx.this());
            Some(Ok(Some(alloc_bigdecimal(ctx.vm, &BigInt::from(1), s) as u64)))
        }
        ("java/math/BigDecimal", "toBigInteger") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            let t = truncate_decimal(&u, s);
            Some(Ok(Some(alloc_bigint(ctx.vm, &t) as u64)))
        }
        ("java/math/BigDecimal", "toBigIntegerExact") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            if s > 0 && &u % pow10(s as i64) != BigInt::from(0) {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            let t = truncate_decimal(&u, s);
            Some(Ok(Some(alloc_bigint(ctx.vm, &t) as u64)))
        }
        ("java/math/BigDecimal", "intValue") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            Some(Ok(Some(low_bits_i32(&truncate_decimal(&u, s)) as u32 as u64)))
        }
        ("java/math/BigDecimal", "longValue") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            Some(Ok(Some(low_bits_i64(&truncate_decimal(&u, s)) as u64)))
        }
        ("java/math/BigDecimal", "intValueExact") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            match exact_decimal_int(&u, s, BigInt::from(i32::MIN), BigInt::from(i32::MAX)) {
                Ok(v) => Some(Ok(Some(v.to_i32().unwrap_or(0) as u32 as u64))),
                Err(e) => Some(Err(e)),
            }
        }
        ("java/math/BigDecimal", "longValueExact") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            match exact_decimal_int(&u, s, BigInt::from(i64::MIN), BigInt::from(i64::MAX)) {
                Ok(v) => Some(Ok(Some(v.to_i64().unwrap_or(0) as u64))),
                Err(e) => Some(Err(e)),
            }
        }
        ("java/math/BigDecimal", "shortValueExact") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            match exact_decimal_int(&u, s, BigInt::from(i16::MIN), BigInt::from(i16::MAX)) {
                Ok(v) => Some(Ok(Some(v.to_i32().unwrap_or(0) as u32 as u64))),
                Err(e) => Some(Err(e)),
            }
        }
        ("java/math/BigDecimal", "byteValueExact") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            match exact_decimal_int(&u, s, BigInt::from(i8::MIN), BigInt::from(i8::MAX)) {
                Ok(v) => Some(Ok(Some(v.to_i32().unwrap_or(0) as u32 as u64))),
                Err(e) => Some(Err(e)),
            }
        }
        ("java/math/BigDecimal", "doubleValue") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            let v: f64 = bd_to_string(&u, s, false, true).parse().unwrap_or(f64::INFINITY);
            Some(Ok(Some(v.to_bits())))
        }
        ("java/math/BigDecimal", "floatValue") => {
            let (u, s) = load_bigdecimal(ctx.vm, ctx.this());
            let v: f32 = bd_to_string(&u, s, false, true).parse().unwrap_or(f32::INFINITY);
            Some(Ok(Some(v.to_bits() as u64)))
        }
        ("java/math/RoundingMode", "toString") | ("java/math/RoundingMode", "name") => {
            let name_id = match ctx.vm.heap.get(ctx.this()) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("name").copied().unwrap_or(0),
                _ => 0,
            };
            Some(Ok(Some(name_id as u64)))
        }
        ("java/math/RoundingMode", "ordinal") => {
            let ordinal = match ctx.vm.heap.get(ctx.this()) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("ordinal").copied().unwrap_or(0),
                _ => 0,
            };
            Some(Ok(Some(ordinal as u64)))
        }
        ("java/math/MathContext", "<init>") => {
            let this_id = ctx.this();
            let sig = ctx.sig.unwrap_or("");
            let (precision, mode_id) = if sig == "(Ljava/lang/String;)V" {
                let text = ctx.string_arg(1);
                let mut precision: Option<i32> = None;
                let mut mode_name: Option<String> = None;
                for token in text.split(' ') {
                    if let Some((key, value)) = token.split_once('=') {
                        if key == "precision" {
                            precision = value.parse::<i32>().ok();
                        } else if key == "roundingMode" {
                            mode_name = Some(value.to_string());
                        }
                    }
                }
                match (precision, mode_name) {
                    (Some(p), Some(name)) => (p, ctx.vm.get_static_field("Ljava/math/RoundingMode;", &name) as u32),
                    _ => return Some(Err("java.lang.IllegalArgumentException".to_string())),
                }
            } else if sig == "(ILjava/math/RoundingMode;)V" {
                (ctx.arg_i32(1), ctx.arg(2))
            } else {
                (ctx.arg_i32(1), ctx.vm.get_static_field("Ljava/math/RoundingMode;", "HALF_UP") as u32)
            };
            if precision < 0 || mode_id == 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("precision".to_string(), precision as u32);
                fields.insert("roundingMode".to_string(), mode_id);
            }
            Some(Ok(None))
        }
        ("java/math/MathContext", "getPrecision") => {
            let (p, _) = math_context_of(ctx.vm, ctx.this());
            Some(Ok(Some(p as u32 as u64)))
        }
        ("java/math/MathContext", "getRoundingMode") => {
            let id = match ctx.vm.heap.get(ctx.this()) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("roundingMode").copied().unwrap_or(0),
                _ => 0,
            };
            Some(Ok(Some(id as u64)))
        }
        ("java/math/MathContext", "toString") => {
            let (p, mode) = math_context_of(ctx.vm, ctx.this());
            let name = match mode {
                0 => "UP",
                1 => "DOWN",
                2 => "CEILING",
                3 => "FLOOR",
                4 => "HALF_UP",
                5 => "HALF_DOWN",
                6 => "HALF_EVEN",
                _ => "UNNECESSARY",
            };
            let id = ctx.vm.heap.alloc_string(&format!("precision={} roundingMode={}", p, name));
            Some(Ok(Some(id as u64)))
        }
        ("java/math/MathContext", "equals") => {
            let other_id = ctx.arg(1);
            if !is_instance_of(ctx.vm, other_id, "Ljava/math/MathContext;") {
                return Some(Ok(Some(0)));
            }
            let a = math_context_of(ctx.vm, ctx.this());
            let b = math_context_of(ctx.vm, other_id);
            Some(Ok(Some(if a == b { 1 } else { 0 })))
        }
        _ => None,
    }
}

fn finish_mc(ctx: &NativeContext, unscaled: &BigInt, scale: i32) -> Result<(BigInt, i32), String> {
    if ctx.sig.unwrap_or("").contains("MathContext") {
        let mc_id = ctx.arg(ctx.args.len() - 1);
        let (p, m) = math_context_of(ctx.vm, mc_id);
        return round_to_precision(unscaled, scale, p, m);
    }
    Ok((unscaled.clone(), scale))
}

fn divide_exact_padded(u1: &BigInt, s1: i32, u2: &BigInt, s2: i32) -> Option<(BigInt, i32)> {
    let (mut u, mut s_nat) = exact_quotient(u1, s1, u2, s2)?;
    if u != BigInt::from(0) {
        while &u % BigInt::from(10) == BigInt::from(0) {
            u /= 10;
            s_nat -= 1;
        }
    }
    let preferred = s1 - s2;
    if s_nat >= preferred {
        return Some((u, s_nat));
    }
    rescale(&u, s_nat, preferred, 1).ok().map(|padded| (padded, preferred))
}

fn divide_mc(u1: &BigInt, s1: i32, u2: &BigInt, s2: i32, precision: i32, mode: i32) -> Result<(BigInt, i32), String> {
    if precision <= 0 {
        return match divide_exact_padded(u1, s1, u2, s2) {
            Some(r) => Ok(r),
            None => Err("java.lang.ArithmeticException".to_string()),
        };
    }
    if let Some((u, s)) = divide_exact_padded(u1, s1, u2, s2) {
        if digit_count(&u) as i32 <= precision {
            return Ok((u, s));
        }
        return round_to_precision(&u, s, precision, mode);
    }
    let est = digit_count(u1) as i32 - digit_count(u2) as i32 - s1 + s2;
    let mut target = precision - 1 - est;
    loop {
        let u = divide_at_scale(u1, s1, u2, s2, target, mode)?;
        let d = digit_count(&u) as i32;
        if d > precision {
            if &u % BigInt::from(10) == BigInt::from(0) {
                return round_to_precision(&u, target, precision, mode);
            }
            target -= 1;
        } else if d < precision {
            target += 1;
        } else {
            return Ok((u, target));
        }
    }
}

fn truncate_decimal(unscaled: &BigInt, scale: i32) -> BigInt {
    if scale <= 0 {
        unscaled * pow10((-scale) as i64)
    } else {
        unscaled / pow10(scale as i64)
    }
}

fn exact_decimal_int(unscaled: &BigInt, scale: i32, min: BigInt, max: BigInt) -> Result<BigInt, String> {
    if scale > 0 && unscaled % pow10(scale as i64) != BigInt::from(0) {
        return Err("java.lang.ArithmeticException".to_string());
    }
    let v = truncate_decimal(unscaled, scale);
    if v < min || v > max {
        return Err("java.lang.ArithmeticException".to_string());
    }
    Ok(v)
}
