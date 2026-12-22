use super::*;
pub(super) fn generate_random_uuid() -> Result<(u64, u64), String> {
    let bytes = crate::crypto::os_random_bytes(16)?;
    let mut msb = u64::from_be_bytes(bytes[0..8].try_into().unwrap());
    let mut lsb = u64::from_be_bytes(bytes[8..16].try_into().unwrap());
    msb = (msb & 0xFFFFFFFFFFFF0FFFu64) | 0x0000000000004000u64;
    lsb = (lsb & 0x3FFFFFFFFFFFFFFFu64) | 0x8000000000000000u64;
    Ok((msb, lsb))
}
pub(super) fn parse_uuid_string(s: &str) -> Result<(u64, u64), String> {
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 5 {
        return Err(format!("java.lang.IllegalArgumentException: Invalid UUID string: {}", s));
    }
    if parts[0].len() != 8 || parts[1].len() != 4 || parts[2].len() != 4 || parts[3].len() != 4 || parts[4].len() != 12 {
        return Err(format!("java.lang.IllegalArgumentException: Invalid UUID string: {}", s));
    }
    let p0 = u64::from_str_radix(parts[0], 16)
        .map_err(|_| format!("java.lang.IllegalArgumentException: Invalid UUID string: {}", s))?;
    let p1 = u64::from_str_radix(parts[1], 16)
        .map_err(|_| format!("java.lang.IllegalArgumentException: Invalid UUID string: {}", s))?;
    let p2 = u64::from_str_radix(parts[2], 16)
        .map_err(|_| format!("java.lang.IllegalArgumentException: Invalid UUID string: {}", s))?;
    let p3 = u64::from_str_radix(parts[3], 16)
        .map_err(|_| format!("java.lang.IllegalArgumentException: Invalid UUID string: {}", s))?;
    let p4 = u64::from_str_radix(parts[4], 16)
        .map_err(|_| format!("java.lang.IllegalArgumentException: Invalid UUID string: {}", s))?;
    let msb = (p0 << 32) | (p1 << 16) | p2;
    let lsb = (p3 << 48) | p4;

    Ok((msb, lsb))
}

pub(super) fn format_uuid(msb: u64, lsb: u64) -> String {
    let p0 = (msb >> 32) as u32;
    let p1 = ((msb >> 16) & 0xFFFF) as u16;
    let p2 = (msb & 0xFFFF) as u16;
    let p3 = (lsb >> 48) as u16;
    let p4 = lsb & 0xFFFFFFFFFFFFu64;
    format!("{:08x}-{:04x}-{:04x}-{:04x}-{:012x}", p0, p1, p2, p3, p4)
}

#[cold]
#[inline(never)]
pub(super) fn uuid_invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match ctx.method {
    "<init>" => {
        let this_id = ctx.this();
        let msb = ctx.arg_u64(1);
        let lsb = ctx.arg_u64(3);

        if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
            fields.insert("mostSigBits_low".to_string(), msb as u32);
            fields.insert("mostSigBits_high".to_string(), (msb >> 32) as u32);
            fields.insert("leastSigBits_low".to_string(), lsb as u32);
            fields.insert("leastSigBits_high".to_string(), (lsb >> 32) as u32);
        }

        Some(ctx.ok_void())
    }

    "randomUUID" => {
        let (msb, lsb) = match generate_random_uuid() {
            Ok(pair) => pair,
            Err(e) => return Some(Err(e)),
        };
        let mut fields = crate::hash::InternalMap::default();
        fields.insert("mostSigBits_low".to_string(), msb as u32);
        fields.insert("mostSigBits_high".to_string(), (msb >> 32) as u32);
        fields.insert("leastSigBits_low".to_string(), lsb as u32);
        fields.insert("leastSigBits_high".to_string(), (lsb >> 32) as u32);

        let id = ctx.vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/UUID;"),
            fields: fields.into(),
        });

        Some(ctx.ok_val(id as u64))
    }

    "fromString" => {
        let name_id = ctx.arg(0);
        if name_id == 0 {
            return Some(Err("java.lang.NullPointerException".to_string()));
        }

        let s = ctx.string_arg(0);
        let (msb, lsb) = match parse_uuid_string(&s) {
            Ok(pair) => pair,
            Err(e) => return Some(Err(e)),
        };

        let mut fields = crate::hash::InternalMap::default();
        fields.insert("mostSigBits_low".to_string(), msb as u32);
        fields.insert("mostSigBits_high".to_string(), (msb >> 32) as u32);
        fields.insert("leastSigBits_low".to_string(), lsb as u32);
        fields.insert("leastSigBits_high".to_string(), (lsb >> 32) as u32);

        let id = ctx.vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/UUID;"),
            fields: fields.into(),
        });

        Some(ctx.ok_val(id as u64))
    }

    crate::vm::METHOD_TO_STRING => {
        let this_id = ctx.this();
        let (msb, lsb) = match ctx.vm.heap.get(this_id) {
            Some(DalvikObject::Instance { fields, .. }) => {
                let m_low = fields.get("mostSigBits_low").copied().unwrap_or(0) as u64;
                let m_high = fields.get("mostSigBits_high").copied().unwrap_or(0) as u64;
                let l_low = fields.get("leastSigBits_low").copied().unwrap_or(0) as u64;
                let l_high = fields.get("leastSigBits_high").copied().unwrap_or(0) as u64;
                (m_low | (m_high << 32), l_low | (l_high << 32))
            }
            _ => (0, 0),
        };

        let s = format_uuid(msb, lsb);
        let id = ctx.vm.heap.alloc_string(&s);
        Some(ctx.ok_val(id as u64))
    }

    "getMostSignificantBits" => {
        let this_id = ctx.this();
        let msb = match ctx.vm.heap.get(this_id) {
            Some(DalvikObject::Instance { fields, .. }) => {
                let low = fields.get("mostSigBits_low").copied().unwrap_or(0) as u64;
                let high = fields.get("mostSigBits_high").copied().unwrap_or(0) as u64;
                low | (high << 32)
            }
            _ => 0,
        };

        Some(ctx.ok_val(msb))
    }

    "getLeastSignificantBits" => {
        let this_id = ctx.this();
        let lsb = match ctx.vm.heap.get(this_id) {
            Some(DalvikObject::Instance { fields, .. }) => {
                let low = fields.get("leastSigBits_low").copied().unwrap_or(0) as u64;
                let high = fields.get("leastSigBits_high").copied().unwrap_or(0) as u64;
                low | (high << 32)
            }
            _ => 0,
        };

        Some(ctx.ok_val(lsb))
    }

    crate::vm::METHOD_EQUALS => {
        let this_id = ctx.this();
        let other_id = ctx.arg(1);
        if other_id == 0 {
            return Some(ctx.ok_bool(false));
        }

        let get_bits = |id: u32| match ctx.vm.heap.get(id) {
            Some(DalvikObject::Instance { fields, .. }) => {
                let m_low = fields.get("mostSigBits_low").copied().unwrap_or(0) as u64;
                let m_high = fields.get("mostSigBits_high").copied().unwrap_or(0) as u64;
                let l_low = fields.get("leastSigBits_low").copied().unwrap_or(0) as u64;
                let l_high = fields.get("leastSigBits_high").copied().unwrap_or(0) as u64;
                (m_low | (m_high << 32), l_low | (l_high << 32))
            }
            _ => (0, 0),
        };

        let (m1, l1) = get_bits(this_id);
        let (m2, l2) = get_bits(other_id);
        Some(ctx.ok_bool(m1 == m2 && l1 == l2))
    }

    crate::vm::METHOD_HASH_CODE => {
        let this_id = ctx.this();
        let (msb, lsb) = match ctx.vm.heap.get(this_id) {
            Some(DalvikObject::Instance { fields, .. }) => {
                let m_low = fields.get("mostSigBits_low").copied().unwrap_or(0) as u64;
                let m_high = fields.get("mostSigBits_high").copied().unwrap_or(0) as u64;
                let l_low = fields.get("leastSigBits_low").copied().unwrap_or(0) as u64;
                let l_high = fields.get("leastSigBits_high").copied().unwrap_or(0) as u64;
                (m_low | (m_high << 32), l_low | (l_high << 32))
            }
            _ => (0, 0),
        };

        let hilo = msb ^ lsb;
        let h = ((hilo >> 32) ^ hilo) as i32;
        Some(ctx.ok_val(h as u32 as u64))
    }

        _ => None,
    }
}
