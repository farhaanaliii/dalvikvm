use super::*;
pub(super) fn lcg_next(seed: &mut u64, bits: u32) -> u32 {
    *seed = seed.wrapping_mul(0x5DEECE66Du64).wrapping_add(0xBu64) & ((1u64 << 48) - 1);
    (*seed >> (48 - bits)) as u32
}
pub(super) fn get_random_seed(vm: &Vm, this_id: u32) -> u64 {
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let low = fields.get("seed_low").copied().unwrap_or(0) as u64;
            let high = fields.get("seed_high").copied().unwrap_or(0) as u64;
            low | (high << 32)
        }
        _ => 0,
    }
}
pub(super) fn set_random_seed(vm: &mut Vm, this_id: u32, seed: u64) {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        fields.insert("seed_low".to_string(), seed as u32);
        fields.insert("seed_high".to_string(), (seed >> 32) as u32);
    }
}
pub(super) fn format_throwable(vm: &Vm, tr_id: u32) -> String {
    if tr_id == 0 {
        return String::new();
    }
    match vm.heap.get(tr_id) {
        Some(DalvikObject::Instance { class_name, fields }) => {
            let clean_name = crate::native::common::clean_class_name(class_name).replace('/', ".");
            let msg = fields
                .get(crate::vm::FIELD_DETAIL_MESSAGE)
                .and_then(|&id| vm.heap.get_string(id))
                .unwrap_or("");
            if msg.is_empty() {
                clean_name
            } else {
                format!("{}: {}", clean_name, msg)
            }
        }
        _ => String::new(),
    }
}

pub(super) fn log_print(vm: &Vm, level: char, tag_id: u32, arg2: u32, arg3: Option<u32>) -> usize {
    let tag = vm.heap.get_string(tag_id).unwrap_or("?");
    let (msg, tr_id) = match vm.heap.get(arg2) {
        Some(DalvikObject::String(s)) => (s.clone(), arg3),
        Some(DalvikObject::Instance { .. }) => (format_throwable(vm, arg2), None),
        _ => (String::new(), arg3),
    };

    let mut full_msg = msg;
    if let Some(t_id) = tr_id {
        if t_id != 0 {
            let tr_str = format_throwable(vm, t_id);
            if !tr_str.is_empty() {
                if !full_msg.is_empty() {
                    full_msg.push('\n');
                }

                full_msg.push_str(&tr_str);
            }
        }
    }

    eprintln!("{}/{}: {}", level, tag, full_msg);
    full_msg.len() + 10
}

#[cold]
#[inline(never)]
pub(super) fn random_invoke(clean: &str, ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match (clean, ctx.method) {
        ("android/util/Log", "v") => {
            let tr_id = if ctx.args.len() >= 3 { Some(ctx.arg(2)) } else { None };
            let written = log_print(ctx.vm, 'V', ctx.arg(0), ctx.arg(1), tr_id);
            Some(Ok(Some(written as u64)))
        }

        ("android/util/Log", "d") => {
            let tr_id = if ctx.args.len() >= 3 { Some(ctx.arg(2)) } else { None };
            let written = log_print(ctx.vm, 'D', ctx.arg(0), ctx.arg(1), tr_id);
            Some(Ok(Some(written as u64)))
        }

        ("android/util/Log", "i") => {
            let tr_id = if ctx.args.len() >= 3 { Some(ctx.arg(2)) } else { None };
            let written = log_print(ctx.vm, 'I', ctx.arg(0), ctx.arg(1), tr_id);
            Some(Ok(Some(written as u64)))
        }

        ("android/util/Log", "w") => {
            let tr_id = if ctx.args.len() >= 3 { Some(ctx.arg(2)) } else { None };
            let written = log_print(ctx.vm, 'W', ctx.arg(0), ctx.arg(1), tr_id);
            Some(Ok(Some(written as u64)))
        }

        ("android/util/Log", "e") => {
            let tr_id = if ctx.args.len() >= 3 { Some(ctx.arg(2)) } else { None };
            let written = log_print(ctx.vm, 'E', ctx.arg(0), ctx.arg(1), tr_id);
            Some(Ok(Some(written as u64)))
        }

        ("android/util/Log", "wtf") => {
            let tr_id = if ctx.args.len() >= 3 { Some(ctx.arg(2)) } else { None };
            let written = log_print(ctx.vm, 'A', ctx.arg(0), ctx.arg(1), tr_id);
            Some(Ok(Some(written as u64)))
        }

        ("android/util/Log", "println") => {
            let priority = ctx.arg_i32(0);
            let level = match priority {
                2 => 'V',
                3 => 'D',
                4 => 'I',
                5 => 'W',
                6 => 'E',
                7 => 'A',
                _ => 'I',
            };

            let written = log_print(ctx.vm, level, ctx.arg(1), ctx.arg(2), None);
            Some(Ok(Some(written as u64)))
        }

        ("android/util/Log", "isLoggable") => Some(Ok(Some(1))),

        ("android/util/Log", "getStackTraceString") => {
            let s = format_throwable(ctx.vm, ctx.arg(0));
            let id = ctx.vm.heap.alloc_string(&s);
            Some(Ok(Some(id as u64)))
        }

        ("android/util/Log", "<init>") => Some(Ok(None)),

        ("java/util/Random", "<init>") => {
            let this_id = ctx.this();
            let seed_val = if ctx.args.len() > 1 {
                ctx.arg_u64(1)
            } else {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(0x123456789ABCDEF0)
            };

            let initial_seed = (seed_val ^ 0x5DEECE66Du64) & ((1u64 << 48) - 1);
            set_random_seed(ctx.vm, this_id, initial_seed);
            Some(ctx.ok_void())
        }

        ("java/util/Random", "setSeed") => {
            let this_id = ctx.this();
            let seed_val = ctx.arg_u64(1);
            let initial_seed = (seed_val ^ 0x5DEECE66Du64) & ((1u64 << 48) - 1);
            set_random_seed(ctx.vm, this_id, initial_seed);

            Some(ctx.ok_void())
        }

        ("java/util/Random", "nextInt") => {
            let this_id = ctx.this();
            let mut seed = get_random_seed(ctx.vm, this_id);
            let val = if ctx.args.len() > 1 {
                let bound = ctx.arg_i32(1);
                if bound <= 0 {
                    return Some(Err("java.lang.IllegalArgumentException: bound must be positive".to_string()));
                }

                let mut r = lcg_next(&mut seed, 31) as i32;
                if (bound & (bound - 1)) == 0 {
                    r = ((bound as i64 * r as i64) >> 31) as i32;
                } else {
                    let mut u = r;
                    loop {
                        r = u % bound;
                        if u - r + (bound - 1) >= 0 {
                            break;
                        }

                        u = lcg_next(&mut seed, 31) as i32;
                    }
                }

                r as u32
            } else {
                lcg_next(&mut seed, 32)
            };

            set_random_seed(ctx.vm, this_id, seed);
            Some(ctx.ok_val(val as u64))
        }

        ("java/util/Random", "nextLong") => {
            let this_id = ctx.this();
            let mut seed = get_random_seed(ctx.vm, this_id);
            let high = lcg_next(&mut seed, 32) as i32 as i64;
            let low = lcg_next(&mut seed, 32) as i32 as i64;
            set_random_seed(ctx.vm, this_id, seed);

            Some(ctx.ok_val(((high << 32) + low) as u64))
        }

        ("java/util/Random", "nextDouble") => {
            let this_id = ctx.this();
            let mut seed = get_random_seed(ctx.vm, this_id);
            let high = lcg_next(&mut seed, 26) as u64;
            let low = lcg_next(&mut seed, 27) as u64;
            let d = ((high << 27) + low) as f64 / ((1u64 << 53) as f64);
            set_random_seed(ctx.vm, this_id, seed);

            Some(ctx.ok_val(d.to_bits()))
        }

        ("java/util/Random", "nextFloat") => {
            let this_id = ctx.this();
            let mut seed = get_random_seed(ctx.vm, this_id);
            let n = lcg_next(&mut seed, 24);
            let f = n as f32 / ((1u32 << 24) as f32);
            set_random_seed(ctx.vm, this_id, seed);

            Some(ctx.ok_val(f.to_bits() as u64))
        }

        ("java/util/Random", "nextBoolean") => {
            let this_id = ctx.this();
            let mut seed = get_random_seed(ctx.vm, this_id);
            let b = lcg_next(&mut seed, 1) != 0;
            set_random_seed(ctx.vm, this_id, seed);

            Some(ctx.ok_bool(b))
        }

        ("java/util/Random", "nextBytes") => {
            let this_id = ctx.this();
            let arr_id = ctx.arg(1);
            if arr_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let mut seed = get_random_seed(ctx.vm, this_id);
            let len = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                Some(DalvikObject::Array { data: ArrayData::Boolean(b), .. }) => b.len(),
                _ => 0,
            };

            let mut filled: Vec<i8> = Vec::with_capacity(len);
            let mut i = 0;
            while i < len {
                let mut rnd = lcg_next(&mut seed, 32) as i32;
                let mut n = (len - i).min(4);
                while n > 0 {
                    filled.push((rnd & 0xff) as i8);
                    rnd >>= 8;
                    n -= 1;
                    i += 1;
                }
            }

            if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get_mut(arr_id) {
                match data {
                    ArrayData::Byte(b) => {
                        for (dst, src) in b.iter_mut().zip(filled.iter()) {
                            *dst = *src;
                        }
                    }
                    ArrayData::Boolean(b) => {
                        for (dst, src) in b.iter_mut().zip(filled.iter()) {
                            *dst = *src as u8;
                        }
                    }
                    _ => {}
                }
            }

            set_random_seed(ctx.vm, this_id, seed);
            Some(ctx.ok_void())
        }

        _ => None,
    }
}
