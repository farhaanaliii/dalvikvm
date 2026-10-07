use std::collections::HashMap;

use crate::native::context::NativeContext;
use crate::vm::DalvikObject;

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    let clean = ctx.class.trim_matches(['L', ';']);
    match (clean, ctx.method) {
        ("java/lang/Double", "isNaN") => {
            let val = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_bool(val.is_nan()))
        }
        ("java/lang/Double", "isInfinite") => {
            let val = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_bool(val.is_infinite()))
        }
        ("java/lang/Double", "doubleToRawLongBits") | ("java/lang/Double", "doubleToLongBits") => {
            Some(ctx.ok_val(ctx.arg_u64(0)))
        }
        ("java/lang/Double", "longBitsToDouble") => {
            Some(ctx.ok_val(ctx.arg_u64(0)))
        }
        ("java/lang/Double", "valueOf") => {
            let low = ctx.arg(0);
            let high = ctx.arg(1);
            let mut fields = HashMap::new();
            fields.insert("value".to_string(), low);
            fields.insert("value_high".to_string(), high);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Double;".to_string(),
                fields,
            });
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Double", "doubleValue") => {
            let this_id = ctx.arg(0);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let low = fields.get("value").copied().unwrap_or(0) as u64;
                let high = fields.get("value_high").copied().unwrap_or(0) as u64;
                return Some(ctx.ok_val(low | (high << 32)));
            }
            Some(ctx.ok_val(0))
        }

        ("java/lang/Float", "isNaN") => {
            let bits = ctx.arg(0);
            let val = f32::from_bits(bits);
            Some(ctx.ok_bool(val.is_nan()))
        }
        ("java/lang/Float", "isInfinite") => {
            let bits = ctx.arg(0);
            let val = f32::from_bits(bits);
            Some(ctx.ok_bool(val.is_infinite()))
        }
        ("java/lang/Float", "floatToRawIntBits") | ("java/lang/Float", "floatToIntBits") => {
            let bits = ctx.arg(0);
            Some(ctx.ok_val(bits as u64))
        }
        ("java/lang/Float", "intBitsToFloat") => {
            let bits = ctx.arg(0);
            Some(ctx.ok_val(bits as u64))
        }
        ("java/lang/Float", "valueOf") => {
            let bits = ctx.arg(0);
            let mut fields = HashMap::new();
            fields.insert("value".to_string(), bits);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Float;".to_string(),
                fields,
            });
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Float", "floatValue") => {
            let this_id = ctx.arg(0);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let bits = fields.get("value").copied().unwrap_or(0);
                return Some(ctx.ok_val(bits as u64));
            }
            Some(ctx.ok_val(0))
        }

        ("java/lang/Integer", "valueOf") => {
            let val = ctx.arg(0);
            let mut fields = HashMap::new();
            fields.insert("value".to_string(), val);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Integer;".to_string(),
                fields,
            });
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Integer", "intValue") => {
            let this_id = ctx.arg(0);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let val = fields.get("value").copied().unwrap_or(0);
                return Some(ctx.ok_val(val as u64));
            }
            Some(ctx.ok_val(0))
        }
        ("java/lang/Integer", "parseInt") => {
            let s_id = ctx.arg(0);
            let radix = ctx.args.get(1).copied().unwrap_or(10);
            let s = ctx.vm.heap.get_string(s_id).unwrap_or("0");
            let val = i32::from_str_radix(s.trim(), radix).unwrap_or(0);
            Some(ctx.ok_val(val as u32 as u64))
        }
        ("java/lang/Integer", "toHexString") => {
            let val = ctx.arg(0);
            let s = format!("{:x}", val);
            Some(ctx.ok_string(&s))
        }
        ("java/lang/Integer", "toBinaryString") => {
            let val = ctx.arg(0);
            let s = format!("{:b}", val);
            Some(ctx.ok_string(&s))
        }
        ("java/lang/Integer", "toOctalString") => {
            let val = ctx.arg(0);
            let s = format!("{:o}", val);
            Some(ctx.ok_string(&s))
        }
        ("java/lang/Integer", "numberOfLeadingZeros") => {
            let val = ctx.arg(0);
            Some(ctx.ok_val(val.leading_zeros() as u64))
        }
        ("java/lang/Integer", "numberOfTrailingZeros") => {
            let val = ctx.arg(0);
            Some(ctx.ok_val(val.trailing_zeros() as u64))
        }
        ("java/lang/Integer", "bitCount") => {
            let val = ctx.arg(0);
            Some(ctx.ok_val(val.count_ones() as u64))
        }
        ("java/lang/Integer", "highestOneBit") => {
            let val = ctx.arg(0);
            let res = if val == 0 {
                0
            } else {
                1u32 << (31 - val.leading_zeros())
            };
            Some(ctx.ok_val(res as u64))
        }
        ("java/lang/Integer", "lowestOneBit") => {
            let val = ctx.arg_i32(0);
            let res = (val & -val) as u32;
            Some(ctx.ok_val(res as u64))
        }
        ("java/lang/Integer", "rotateLeft") => {
            let val = ctx.arg(0);
            let dist = ctx.arg(1);
            Some(ctx.ok_val(val.rotate_left(dist) as u64))
        }
        ("java/lang/Integer", "rotateRight") => {
            let val = ctx.arg(0);
            let dist = ctx.arg(1);
            Some(ctx.ok_val(val.rotate_right(dist) as u64))
        }
        ("java/lang/Integer", "reverse") => {
            let val = ctx.arg(0);
            Some(ctx.ok_val(val.reverse_bits() as u64))
        }
        ("java/lang/Integer", "reverseBytes") => {
            let val = ctx.arg(0);
            Some(ctx.ok_val(val.swap_bytes() as u64))
        }
        ("java/lang/Integer", "toString") => {
            let val = ctx.arg_i32(0);
            Some(ctx.ok_string(&val.to_string()))
        }

        ("java/lang/Long", "numberOfLeadingZeros") => {
            let val = ctx.arg_u64(0);
            Some(ctx.ok_val(val.leading_zeros() as u64))
        }
        ("java/lang/Long", "numberOfTrailingZeros") => {
            let val = ctx.arg_u64(0);
            Some(ctx.ok_val(val.trailing_zeros() as u64))
        }
        ("java/lang/Long", "bitCount") => {
            let val = ctx.arg_u64(0);
            Some(ctx.ok_val(val.count_ones() as u64))
        }
        ("java/lang/Long", "highestOneBit") => {
            let val = ctx.arg_u64(0);
            let res = if val == 0 {
                0
            } else {
                1u64 << (63 - val.leading_zeros())
            };
            Some(ctx.ok_val(res))
        }
        ("java/lang/Long", "lowestOneBit") => {
            let val = ctx.arg_u64(0) as i64;
            let res = (val & -val) as u64;
            Some(ctx.ok_val(res))
        }
        ("java/lang/Long", "rotateLeft") => {
            let val = ctx.arg_u64(0);
            let dist = ctx.arg(2);
            Some(ctx.ok_val(val.rotate_left(dist)))
        }
        ("java/lang/Long", "rotateRight") => {
            let val = ctx.arg_u64(0);
            let dist = ctx.arg(2);
            Some(ctx.ok_val(val.rotate_right(dist)))
        }
        ("java/lang/Long", "reverse") => {
            let val = ctx.arg_u64(0);
            Some(ctx.ok_val(val.reverse_bits()))
        }
        ("java/lang/Long", "reverseBytes") => {
            let val = ctx.arg_u64(0);
            Some(ctx.ok_val(val.swap_bytes()))
        }
        ("java/lang/Long", "toString") => {
            let val = ctx.arg_u64(0) as i64;
            Some(ctx.ok_string(&val.to_string()))
        }
        ("java/lang/Long", "valueOf") => {
            let low = ctx.arg(0);
            let high = ctx.arg(1);
            let mut fields = HashMap::new();
            fields.insert("value".to_string(), low);
            fields.insert("value_high".to_string(), high);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Long;".to_string(),
                fields,
            });
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Long", "longValue") => {
            let this_id = ctx.arg(0);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let low = fields.get("value").copied().unwrap_or(0) as u64;
                let high = fields.get("value_high").copied().unwrap_or(0) as u64;
                return Some(ctx.ok_val(low | (high << 32)));
            }
            Some(ctx.ok_val(0))
        }
        ("java/lang/Long", "parseLong") => {
            let s_id = ctx.arg(0);
            let radix = ctx.args.get(1).copied().unwrap_or(10);
            let s = ctx.vm.heap.get_string(s_id).unwrap_or("0");
            let val = i64::from_str_radix(s.trim(), radix).unwrap_or(0) as u64;
            Some(ctx.ok_val(val))
        }
        ("java/lang/Long", "toHexString") => {
            let val = ctx.arg_u64(0);
            let s = format!("{:x}", val);
            Some(ctx.ok_string(&s))
        }

        ("java/lang/Boolean", "valueOf") => {
            let val = ctx.arg(0);
            let mut fields = HashMap::new();
            fields.insert("value".to_string(), val);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Boolean;".to_string(),
                fields,
            });
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Boolean", "booleanValue") => {
            let this_id = ctx.arg(0);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let val = fields.get("value").copied().unwrap_or(0);
                return Some(ctx.ok_val(val as u64));
            }
            Some(ctx.ok_val(0))
        }
        ("java/lang/Boolean", "parseBoolean") => {
            let s_id = ctx.arg(0);
            let s = ctx.vm.heap.get_string(s_id).unwrap_or("");
            let val = s.eq_ignore_ascii_case("true");
            Some(ctx.ok_bool(val))
        }

        ("java/lang/Character", "charCount") => {
            let cp = ctx.arg(0);
            Some(ctx.ok_val(if cp >= 0x10000 { 2 } else { 1 }))
        }
        _ => None,
    }
}
