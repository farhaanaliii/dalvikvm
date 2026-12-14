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
        element_type: crate::vm::intern_class_name("B"),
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
    let mut fields = crate::fast_hash::FastHashMap::default();
    fields.insert("bytes".to_string(), arr_id);
    vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/math/BigInteger;"),
        fields: fields.into(),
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
        Some(DalvikObject::Instance { class_name: name, .. }) => &**name == class_name,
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

fn bmod(a: &BigInt, n: &BigInt) -> BigInt {
    ((a % n) + n) % n
}

fn rnd_next_int(vm: &mut Vm, rnd_id: u32) -> Result<i32, String> {
    let v = crate::interp::invoke_instance_method(vm, rnd_id, "nextInt", &[])?;
    Ok(v as i32)
}

fn rnd_next_bytes(vm: &mut Vm, rnd_id: u32, num_bytes: usize) -> Result<Vec<u8>, String> {
    let mut bytes = vec![0u8; num_bytes];
    let mut i = 0usize;
    while i < num_bytes {
        let mut bits = rnd_next_int(vm, rnd_id)?;
        for _ in 0..4 {
            if i >= num_bytes {
                break;
            }

            bytes[i] = (bits & 0xff) as u8;
            i += 1;
            bits >>= 8;
        }
    }
    Ok(bytes)
}

fn random_bits_bigint(vm: &mut Vm, rnd_id: u32, num_bits: i32) -> Result<BigInt, String> {
    let num_bytes = ((num_bits + 7) / 8) as usize;
    let mut bytes = rnd_next_bytes(vm, rnd_id, num_bytes)?;
    if num_bytes > 0 {
        let excess = 8 * num_bytes as i32 - num_bits;
        bytes[0] &= ((1u32 << (8 - excess)) - 1) as u8;
    }

    Ok(BigInt::from_bytes_be(Sign::Plus, &bytes))
}

fn prime_rounds(certainty: i32, size_bits: u64) -> i32 {
    let n = (certainty.min(i32::MAX - 1) + 1) / 2;
    let table = if size_bits < 100 {
        50
    } else if size_bits < 256 {
        27
    } else if size_bits < 512 {
        15
    } else if size_bits < 768 {
        8
    } else if size_bits < 1024 {
        4
    } else {
        2
    };

    n.min(table)
}

fn miller_rabin_pass(w: &BigInt, m: &BigInt, a: u32, base: &BigInt) -> bool {
    let w_minus_one = w - 1;
    let one = BigInt::from(1);
    let mut j = 0i32;
    let mut z = base.modpow(m, w);
    loop {
        if (j == 0 && z == one) || z == w_minus_one {
            return true;
        }

        if j > 0 && z == one {
            return false;
        }
        j += 1;
        if j == a as i32 {
            return false;
        }

        z = (&z * &z) % w;
    }
}

fn mr_decompose(w: &BigInt) -> (BigInt, u32) {
    let w_minus_one = w.clone() - BigInt::from(1);
    let mut a = 0u32;
    while !w_minus_one.bit(a as u64) {
        a += 1;
    }

    (w_minus_one >> a, a)
}

fn passes_miller_rabin_rnd(vm: &mut Vm, w: &BigInt, iterations: i32, rnd_id: u32) -> Result<bool, String> {
    let (m, a) = mr_decompose(w);
    let one = BigInt::from(1);
    for _ in 0..iterations {
        let mut b = random_bits_bigint(vm, rnd_id, w.bits() as i32)?;
        while b <= one || b >= *w {
            b = random_bits_bigint(vm, rnd_id, w.bits() as i32)?;
        }

        if !miller_rabin_pass(w, &m, a, &b) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn passes_miller_rabin_det(w: &BigInt, iterations: i32) -> bool {
    let (m, a) = mr_decompose(w);
    let mut primes: Vec<i64> = vec![2];
    let mut cand = 3i64;
    while (primes.len() as i32) < iterations {
        if primes.iter().all(|&q| cand % q != 0) {
            primes.push(cand);
        }

        cand += 2;
    }
    for base in primes {
        let b = BigInt::from(base);
        if b >= *w {
            continue;
        }

        if !miller_rabin_pass(w, &m, a, &b) {
            return false;
        }
    }
    true
}

fn jacobi_symbol(p_in: i32, n: &BigInt) -> i32 {
    let mut p = p_in;
    if p == 0 {
        return 0;
    }
    let mut j: i32 = 1;
    let mut u: i32 = n.to_u32_digits().1.first().copied().unwrap_or(0) as i32;

    if p < 0 {
        p = -p;
        let n8 = u & 7;
        if n8 == 3 || n8 == 7 {
            j = -j;
        }
    }

    while (p & 3) == 0 {
        p >>= 2;
    }
    if (p & 1) == 0 {
        p >>= 1;
        if ((u ^ (u >> 1)) & 2) != 0 {
            j = -j;
        }
    }

    if p == 1 {
        return j;
    }
    if (p & u & 2) != 0 {
        j = -j;
    }

    u = (n % BigInt::from(p)).to_i32().unwrap_or(0);
    while u != 0 {
        while (u & 3) == 0 {
            u >>= 2;
        }
        if (u & 1) == 0 {
            u >>= 1;

            if ((p ^ (p >> 1)) & 2) != 0 {
                j = -j;
            }
        }
        if u == 1 {
            return j;
        }

        std::mem::swap(&mut u, &mut p);
        if (u & p & 2) != 0 {
            j = -j;
        }
        u %= p;
    }

    0
}

fn lucas_lehmer_sequence(z: i32, k: &BigInt, n: &BigInt) -> BigInt {
    let d = BigInt::from(z);
    let mut u = BigInt::from(1);
    let mut v = BigInt::from(1);
    let mut i = k.bits() as i64 - 2;
    while i >= 0 {
        let mut u2 = bmod(&(&u * &v), n);
        let mut v2 = bmod(&(&v * &v + &d * (&u * &u)), n);

        if v2.bit(0) {
            v2 -= n;
        }
        v2 >>= 1;
        u = u2;
        v = v2;

        if k.bit(i as u64) {
            u2 = bmod(&(&u + &v), n);
            if u2.bit(0) {
                u2 -= n;
            }
            u2 >>= 1;
            v2 = bmod(&(&v + &d * &u), n);

            if v2.bit(0) {
                v2 -= n;
            }
            v2 >>= 1;
            u = u2;
            v = v2;
        }

        i -= 1;
    }
    u
}

fn passes_lucas_lehmer(w: &BigInt) -> bool {
    let w_plus_one = w + 1;
    let mut d = 5i32;
    while jacobi_symbol(d, w) != -1 {
        d = if d < 0 { d.abs() + 2 } else { -(d + 2) };
    }

    let u = lucas_lehmer_sequence(d, &w_plus_one, w);
    bmod(&u, w) == BigInt::from(0)
}

fn prime_to_certainty_det(w: &BigInt, certainty: i32) -> bool {
    let size = w.bits();
    if !passes_miller_rabin_det(w, prime_rounds(certainty, size)) {
        return false;
    }
    size < 100 || passes_lucas_lehmer(w)
}

fn prime_to_certainty_rnd(vm: &mut Vm, w: &BigInt, certainty: i32, rnd_id: u32) -> Result<bool, String> {
    let size = w.bits();
    if !passes_miller_rabin_rnd(vm, w, prime_rounds(certainty, size), rnd_id)? {
        return Ok(false);
    }
    if size < 100 {
        return Ok(true);
    }

    Ok(passes_lucas_lehmer(w))
}

const SMALL_PRIMES: [i64; 12] = [3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41];

fn small_prime(vm: &mut Vm, bit_length: i32, certainty: i32, rnd_id: u32) -> Result<BigInt, String> {
    let mag_len = ((bit_length + 31) >> 5) as usize;
    let high_bit: i32 = 1i32 << ((bit_length + 31) & 0x1f);
    let high_mask: i32 = (high_bit << 1) - 1;
    let product = BigInt::from(152125131763605i64);
    loop {
        let mut temp: Vec<i32> = Vec::with_capacity(mag_len);

        for _ in 0..mag_len {
            temp.push(rnd_next_int(vm, rnd_id)?);
        }
        temp[0] = (temp[0] & high_mask) | high_bit;
        if bit_length > 2 {
            let last = mag_len - 1;
            temp[last] |= 1;
        }

        let mut bytes = Vec::with_capacity(mag_len * 4);
        for t in &temp {
            bytes.extend_from_slice(&t.to_be_bytes());
        }
        let p = BigInt::from_bytes_be(Sign::Plus, &bytes);
        if bit_length > 6 {
            let r = (&p % &product).to_i64().unwrap_or(0);

            if SMALL_PRIMES.iter().any(|&q| r % q == 0) {
                continue;
            }
        }
        if bit_length < 4 {
            return Ok(p);
        }

        if prime_to_certainty_rnd(vm, &p, certainty, rnd_id)? {
            return Ok(p);
        }
    }
}

fn sieve_search(bits: &[u64], limit: usize, start: usize) -> Option<usize> {
    if start >= limit {
        return None;
    }
    let mut index = start;
    loop {
        if bits[index >> 6] & (1u64 << (index & 63)) == 0 {
            return Some(index);
        }

        index += 1;
        if index >= limit - 1 {
            return None;
        }
    }
}

fn small_sieve_bits() -> Vec<u64> {
    let length = 150 * 64usize;
    let mut bits = vec![0u64; (length - 1) / 64 + 1];
    bits[0] |= 1;
    let mut next_index = 1usize;
    let mut next_prime = 3i32;

    loop {
        let mut s = next_index + next_prime as usize;
        while s < length {
            bits[s >> 6] |= 1u64 << (s & 63);
            s += next_prime as usize;
        }

        match sieve_search(&bits, length, next_index + 1) {
            Some(idx) => {
                next_index = idx;
                next_prime = 2 * idx as i32 + 1;
                if next_prime >= length as i32 {
                    break;
                }
            }

            None => break,
        }
    }
    bits
}

fn bit_sieve(base: &BigInt, search_len: i32, small_bits: &[u64]) -> Vec<u64> {
    let mut bits = vec![0u64; (((search_len - 1) >> 6) + 1) as usize];
    let mut step = sieve_search(small_bits, 150 * 64, 0);
    while let Some(idx) = step {
        let prime = 2 * idx as i64 + 1;
        let rem = (base % BigInt::from(prime)).to_i64().unwrap_or(0);
        let mut start = prime - rem;

        if start % 2 == 0 {
            start += prime;
        }
        let mut bit_idx = (start - 1) / 2;
        while bit_idx < search_len as i64 {
            bits[(bit_idx >> 6) as usize] |= 1u64 << (bit_idx & 63);
            bit_idx += prime;
        }

        step = sieve_search(small_bits, 150 * 64, idx + 1);
    }
    bits
}

fn bit_sieve_retrieve(vm: &mut Vm, bits: &[u64], init: &BigInt, certainty: i32, rnd_id: u32) -> Result<Option<BigInt>, String> {
    let mut offset: i64 = 1;
    for unit in bits {
        let mut next_long = !unit;
        for _ in 0..64 {
            if next_long & 1 == 1 {
                let candidate = init + BigInt::from(offset);

                if prime_to_certainty_rnd(vm, &candidate, certainty, rnd_id)? {
                    return Ok(Some(candidate));
                }
            }
            next_long >>= 1;
            offset += 2;
        }
    }

    Ok(None)
}

fn large_prime(vm: &mut Vm, bit_length: i32, certainty: i32, rnd_id: u32) -> Result<BigInt, String> {
    let small_bits = small_sieve_bits();
    let search_len = bit_length / 20 * 64;
    let mut p = random_bits_bigint(vm, rnd_id, bit_length)?;
    p |= BigInt::from(1) << ((bit_length - 1) as usize);
    if p.bit(0) {
        p -= 1;
    }

    loop {
        let sieve = bit_sieve(&p, search_len, &small_bits);
        let candidate = bit_sieve_retrieve(vm, &sieve, &p, certainty, rnd_id)?;
        if let Some(c) = &candidate {
            if c.bits() == bit_length as u64 {
                return Ok(c.clone());
            }
        }

        p += BigInt::from(2 * search_len);
        if p.bits() != bit_length as u64 {
            p = random_bits_bigint(vm, rnd_id, bit_length)?;
            p |= BigInt::from(1) << ((bit_length - 1) as usize);
        }
        if p.bit(0) {
            p -= 1;
        }
    }
}

fn prime_with_certainty(vm: &mut Vm, bit_length: i32, certainty: i32, rnd_id: u32) -> Result<BigInt, String> {
    if bit_length < 95 {
        small_prime(vm, bit_length, certainty, rnd_id)
    } else {
        large_prime(vm, bit_length, certainty, rnd_id)
    }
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
    let mut fields = crate::fast_hash::FastHashMap::default();
    fields.insert("unscaled_bytes".to_string(), arr_id);
    fields.insert("scale".to_string(), scale as u32);
    vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/math/BigDecimal;"),
        fields: fields.into(),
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

// JDK: precision + roundingMode.hashCode() * 59. Enum hashCode is the
// identity hash, which in this VM is the heap id of the enum singleton,
// so equal MathContexts (same precision, same RoundingMode) hash equal.
fn math_context_hash_code(precision: i32, rounding_mode_id: u32) -> i32 {
    precision.wrapping_add((rounding_mode_id as i32).wrapping_mul(59))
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
                    random_bits_bigint(ctx.vm, ctx.arg(2), num_bits)
                }
            } else if sig == "(IILjava/util/Random;)V" {
                let bit_length = ctx.arg_i32(1);
                let certainty = ctx.arg_i32(2);

                if bit_length < 2 {
                    Err("java.lang.ArithmeticException".to_string())
                } else {
                    prime_with_certainty(ctx.vm, bit_length, certainty, ctx.arg(3))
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

        ("java/math/BigInteger", "probablePrime") => {
            let bit_length = ctx.arg_i32(0);
            if bit_length < 2 {
                return Some(Err("java.lang.ArithmeticException".to_string()));
            }
            match prime_with_certainty(ctx.vm, bit_length, 100, ctx.arg(1)) {
                Ok(p) => Some(Ok(Some(alloc_bigint(ctx.vm, &p) as u64))),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/math/BigInteger", "isProbablePrime") => {
            let certainty = ctx.arg_i32(1);
            if certainty <= 0 {
                return Some(Ok(Some(1)));
            }
            let bi = load_bigint(ctx.vm, ctx.this());
            let w = if bi < BigInt::from(0) { -bi } else { bi };
            let result = if w == BigInt::from(2) {
                true
            } else if !w.bit(0) || w == BigInt::from(1) {
                false
            } else {
                prime_to_certainty_det(&w, certainty)
            };

            Some(Ok(Some(if result { 1 } else { 0 })))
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
                element_type: crate::vm::intern_class_name("Ljava/math/BigInteger;"),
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

        ("java/math/BigInteger", "shiftLeft") | ("java/math/BigInteger", "shiftRight") => {
            let a = load_bigint(ctx.vm, ctx.this());
            let n = ctx.arg_i32(1) as i64;
            let left = if ctx.method == "shiftLeft" { n } else { -n };

            // A guest-controlled shift must not panic on i32::MIN
            // negation or force an unbounded allocation. Shifts past
            // the supported range fail the way the JDK reports an
            // overflowing BigInteger; huge right shifts saturate to
            // the sign value, matching arithmetic shift semantics.
            const MAX_SHIFT_BITS: i64 = 100_000_000;
            let r = if left >= 0 {
                if left > MAX_SHIFT_BITS && a != BigInt::from(0) {
                    return Some(Err("java.lang.ArithmeticException: BigInteger would overflow supported range".to_string()));
                }
                if a == BigInt::from(0) { a } else { a << (left as usize) }
            } else if -left > MAX_SHIFT_BITS {
                if a < BigInt::from(0) { BigInt::from(-1) } else { BigInt::from(0) }
            } else {
                a >> ((-left) as usize)
            };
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
                element_type: crate::vm::intern_class_name("Ljava/math/BigDecimal;"),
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

            let id = ctx.vm.heap.alloc_string_owned(format!("precision={} roundingMode={}", p, name));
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

        ("java/math/MathContext", "hashCode") => {
            let (precision, mode_id) = match ctx.vm.heap.get(ctx.this()) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let precision = fields.get("precision").copied().unwrap_or(0) as i32;
                    let mode_id = fields.get("roundingMode").copied().unwrap_or(0);
                    (precision, mode_id)
                }
                _ => (0, 0),
            };
            let hash = math_context_hash_code(precision, mode_id);
            Some(Ok(Some(hash as u32 as u64)))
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

#[cfg(test)]
mod tests {
    use super::math_context_hash_code;

    #[test]
    fn math_context_hash_code_matches_jdk_formula() {
        assert_eq!(math_context_hash_code(0, 0), 0);
        assert_eq!(math_context_hash_code(7, 10), 7 + 10 * 59);
        assert_eq!(math_context_hash_code(34, 3), 34 + 3 * 59);
    }

    #[test]
    fn math_context_hash_code_equal_inputs_hash_equal() {
        assert_eq!(math_context_hash_code(16, 42), math_context_hash_code(16, 42));
        assert_ne!(math_context_hash_code(16, 42), math_context_hash_code(16, 43));
        assert_ne!(math_context_hash_code(16, 42), math_context_hash_code(17, 42));
    }

    #[test]
    fn math_context_hash_code_wraps_like_java_int() {
        assert_eq!(math_context_hash_code(i32::MAX, u32::MAX), i32::MAX.wrapping_add(-59));
    }
}
