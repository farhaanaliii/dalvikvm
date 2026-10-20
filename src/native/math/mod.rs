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

fn store_bigint(vm: &mut Vm, this_id: u32, bi: BigInt) {
    let bytes = bi.to_signed_bytes_be();
    let i8_vec: Vec<i8> = bytes.into_iter().map(|b| b as i8).collect();
    let arr_id = vm.heap.alloc(DalvikObject::Array {
        element_type: "B".to_string(),
        data: ArrayData::Byte(i8_vec),
    });
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        fields.insert("bytes".to_string(), arr_id);
    }
}

fn alloc_bigint(vm: &mut Vm, bi: BigInt) -> u32 {
    let bytes = bi.to_signed_bytes_be();
    let i8_vec: Vec<i8> = bytes.into_iter().map(|b| b as i8).collect();
    let arr_id = vm.heap.alloc(DalvikObject::Array {
        element_type: "B".to_string(),
        data: ArrayData::Byte(i8_vec),
    });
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

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    let clean = crate::native::common::clean_class_name(ctx.class);
    match (clean, ctx.method) {
        ("java/math/BigInteger", "<init>") => {
            let this_id = ctx.this();
            if ctx.args.len() >= 3 {
                let signum = ctx.arg_i32(1);
                let mag_id = ctx.arg(2);
                let bytes = get_bytes(ctx.vm, mag_id);
                let sign = match signum.cmp(&0) {
                    std::cmp::Ordering::Greater => Sign::Plus,
                    std::cmp::Ordering::Less => Sign::Minus,
                    std::cmp::Ordering::Equal => Sign::NoSign,
                };
                let bi = BigInt::from_bytes_be(sign, &bytes);
                store_bigint(ctx.vm, this_id, bi);
            } else if ctx.args.len() == 2 {
                let arg1 = ctx.arg(1);
                match ctx.vm.heap.get(arg1) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(_), .. }) => {
                        let bytes = get_bytes(ctx.vm, arg1);
                        let bi = BigInt::from_signed_bytes_be(&bytes);
                        store_bigint(ctx.vm, this_id, bi);
                    }
                    _ => {
                        let s = ctx.string_arg(1);
                        let bi = s.parse::<BigInt>().unwrap_or_default();
                        store_bigint(ctx.vm, this_id, bi);
                    }
                }
            }
            Some(Ok(None))
        }
        ("java/math/BigInteger", "valueOf") => {
            let val = ctx.arg_u64(0) as i64;
            let bi = BigInt::from(val);
            let id = alloc_bigint(ctx.vm, bi);
            Some(Ok(Some(id as u64)))
        }
        ("java/math/BigInteger", "toByteArray") => {
            let this_id = ctx.this();
            let arr_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("bytes").copied().unwrap_or(0),
                _ => 0,
            };
            if arr_id != 0 {
                return Some(Ok(Some(arr_id as u64)));
            }
            let bi = load_bigint(ctx.vm, this_id);
            let bytes = bi.to_signed_bytes_be();
            let i8_vec: Vec<i8> = bytes.into_iter().map(|b| b as i8).collect();
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "B".to_string(),
                data: ArrayData::Byte(i8_vec),
            });
            Some(Ok(Some(arr_id as u64)))
        }
        ("java/math/BigInteger", "intValue") => {
            let this_id = ctx.this();
            let bi = load_bigint(ctx.vm, this_id);
            let val = bi.to_i32().unwrap_or(0);
            Some(Ok(Some(val as u32 as u64)))
        }
        ("java/math/BigInteger", "longValue") => {
            let this_id = ctx.this();
            let bi = load_bigint(ctx.vm, this_id);
            let val = bi.to_i64().unwrap_or(0);
            Some(Ok(Some(val as u64)))
        }
        ("java/math/BigInteger", "bitLength") => {
            let this_id = ctx.this();
            let bi = load_bigint(ctx.vm, this_id);
            let len = bi.bits();
            Some(Ok(Some(len as u64)))
        }
        ("java/math/BigInteger", "compareTo") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            let a = load_bigint(ctx.vm, this_id);
            let b = load_bigint(ctx.vm, other_id);
            let cmp = match a.cmp(&b) {
                std::cmp::Ordering::Less => -1i32,
                std::cmp::Ordering::Equal => 0i32,
                std::cmp::Ordering::Greater => 1i32,
            };
            Some(Ok(Some(cmp as u32 as u64)))
        }
        ("java/math/BigInteger", "equals") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if this_id == other_id {
                return Some(Ok(Some(1)));
            }
            let a = load_bigint(ctx.vm, this_id);
            let b = load_bigint(ctx.vm, other_id);
            Some(Ok(Some(if a == b { 1 } else { 0 })))
        }
        ("java/math/BigInteger", "hashCode") => {
            let this_id = ctx.this();
            let bi = load_bigint(ctx.vm, this_id);
            let h = bi.to_i32().unwrap_or(0);
            Some(Ok(Some(h as u32 as u64)))
        }
        ("java/math/BigInteger", "toString") => {
            let this_id = ctx.this();
            let bi = load_bigint(ctx.vm, this_id);
            let radix = if ctx.args.len() > 1 { ctx.arg_i32(1) } else { 10 };
            let s = if radix == 16 {
                bi.to_str_radix(16)
            } else {
                bi.to_string()
            };
            let id = ctx.vm.heap.alloc_string(&s);
            Some(Ok(Some(id as u64)))
        }
        _ => None,
    }
}
