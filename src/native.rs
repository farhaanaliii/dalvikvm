pub mod common;
pub mod context;
pub mod fast;
pub mod io;
pub mod lang;
pub mod math;
pub mod net;
pub mod nio;
pub mod security;
pub mod text;
pub mod util;

pub use common::objects_equal;
pub use fast::FastNativeFn;

use context::NativeContext;
use crate::vm::{ArrayData, DalvikObject, Vm};

pub fn is_native_class(class_name: &str) -> bool {
    let clean = common::clean_class_name(class_name);
    (clean.starts_with("java/") && !clean.starts_with("java/text/"))
        || clean.starts_with("javax/")
        || clean.starts_with("android/")
        || clean.starts_with("sun/")
        || clean.starts_with("com/sun/")
}

pub fn is_native_override_class(class_name: &str) -> bool {
    let clean = common::clean_class_name(class_name);
    matches!(clean,
        "java/lang/StringBuffer"
            | "java/text/DateFormat"
            | "java/text/SimpleDateFormat"
            | "java/text/NumberFormat"
            | "java/text/DecimalFormat"
            | "java/text/DecimalFormatSymbols"
            | "java/text/DateFormatSymbols"
            | "java/text/Format"
            | "java/text/MessageFormat"
            | "java/text/ChoiceFormat"
            | "java/text/FieldPosition"
            | "java/text/ParsePosition")
}

pub fn native_route(clean_class: &str) -> u8 {
    if clean_class.starts_with("java/lang/") {
        1
    } else if clean_class.starts_with("java/util/") || clean_class.starts_with("android/") {
        2
    } else if clean_class.starts_with("java/io/") {
        3
    } else if clean_class.starts_with("java/nio/") {
        4
    } else if clean_class.starts_with("java/security/") || clean_class.starts_with("javax/") {
        5
    } else if clean_class.starts_with("java/net/") || clean_class.starts_with("sun/net/") {
        6
    } else if clean_class.starts_with("java/text/") {
        7
    } else if clean_class.starts_with("java/math/") {
        8
    } else {
        0
    }
}

pub fn invoke_native(
    vm: &mut Vm,
    class_name: &str,
    method_name: &str,
    shorty: &str,
    sig: Option<&str>,
    is_static: bool,
    args: &[u32],
) -> Result<Option<u64>, String> {
    let route = native_route(common::clean_class_name(class_name));
    invoke_native_routed(vm, class_name, method_name, shorty, sig, is_static, args, route)
}

pub fn invoke_native_routed(
    vm: &mut Vm,
    class_name: &str,
    method_name: &str,
    shorty: &str,
    sig: Option<&str>,
    is_static: bool,
    args: &[u32],
    route: u8,
) -> Result<Option<u64>, String> {
    let clean_class = common::clean_class_name(class_name);
    if vm.profiling {
        vm.profiler.native_invocations += 1;
        *vm.profiler.native_counts.entry((clean_class.to_string(), method_name.to_string())).or_default() += 1;
    }
    let mut ctx = NativeContext::new(vm, clean_class, method_name, shorty, sig, is_static, args);

    let result = match route {
        1 => lang::invoke(&mut ctx).or_else(|| util::invoke(&mut ctx)),
        2 => util::invoke(&mut ctx),
        3 => io::invoke(&mut ctx),
        4 => nio::invoke(&mut ctx),
        5 => security::invoke(&mut ctx),
        6 => net::invoke(&mut ctx),
        7 => text::invoke(&mut ctx),
        8 => math::invoke(&mut ctx),
        _ => None,
    };

    if let Some(res) = result {
        return res;
    }

    if vm.profiling {
        vm.profiler.native_fallthroughs += 1;
    }

    match method_name {
        "<init>" => Ok(None),
        "hashCode" => {
            let this_id = args.first().copied().unwrap_or(0);
            Ok(Some(this_id as u64))
        }
        "equals" => {
            let a = args.first().copied().unwrap_or(0);
            let b = args.get(1).copied().unwrap_or(0);
            Ok(Some(if a == b { 1 } else { 0 }))
        }
        "wait" => {
            let this_id = args.first().copied().unwrap_or(0);
            if this_id == 0 {
                return Err("java.lang.NullPointerException".to_string());
            }
            let timeout = if args.len() >= 3 {
                let low = args.get(1).copied().unwrap_or(0) as u64;
                let high = args.get(2).copied().unwrap_or(0) as u64;
                (low | (high << 32)) as i64
            } else if args.len() == 2 {
                args.get(1).copied().unwrap_or(0) as i32 as i64
            } else {
                0
            };
            if timeout < 0 {
                return Err("java.lang.IllegalArgumentException: timeout value is negative".to_string());
            }
            let cur_thread = { let id = crate::threading::current_thread(); if id != 0 { id } else { vm.get_static_field("java/lang/Thread", "__currentThread") as u32 } };
            if cur_thread != 0 {
                if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(cur_thread) {
                    if fields.get("interrupted") == Some(&1) {
                        fields.insert("interrupted".to_string(), 0);
                        return Err("java.lang.InterruptedException".to_string());
                    }
                }
            }
            let held = vm.release_monitors();
            if timeout > 0 {
                crate::threading::sleep_releasing(std::time::Duration::from_millis(timeout as u64));
            } else {
                crate::threading::yield_releasing();
            }
            vm.reacquire_monitors(held);
            Ok(None)
        }
        "notify" | "notifyAll" => {
            let this_id = args.first().copied().unwrap_or(0);
            if this_id == 0 {
                return Err("java.lang.NullPointerException".to_string());
            }
            Ok(None)
        }
        "toString" => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::String(_)) = vm.heap.get(this_id) {
                return Ok(Some(this_id as u64));
            }
            if clean_class == "java/util/jar/Attributes$Name" {
                if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                    if let Some(&name_id) = fields.get("name") {
                        return Ok(Some(name_id as u64));
                    }
                }
            }
            let s = format!("{}@{:x}", clean_class.replace('/', "."), this_id);
            let id = vm.heap.alloc_string(&s);
            Ok(Some(id as u64))
        }
        "getClass" => {
            let this_id = args.first().copied().unwrap_or(0);
            let class_str = match vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, .. }) => class_name.clone(),
                Some(DalvikObject::String(_)) => "Ljava/lang/String;".to_string(),
                Some(DalvikObject::Array { element_type, .. }) => format!("[{}", element_type),
                _ => format!("L{};", clean_class),
            };
            let id = vm.get_or_create_class_object(&class_str);
            Ok(Some(id as u64))
        }
        "ordinal" => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                if let Some(&ord) = fields.get("ordinal") {
                    return Ok(Some(ord as u64));
                }
            }
            let ret = shorty.chars().next().unwrap_or('V');
            if ret == 'V' {
                Ok(None)
            } else {
                Ok(Some(0))
            }
        }
        "values" => {
            let key = format!("L{};", clean_class);
            if let Some(ids) = vm.enum_values.get(&key).cloned() {
                let id = vm.heap.alloc(DalvikObject::Array {
                    element_type: key,
                    data: ArrayData::Object(ids),
                });
                return Ok(Some(id as u64));
            }
            let ret = shorty.chars().next().unwrap_or('V');
            if ret == 'V' {
                Ok(None)
            } else {
                Ok(Some(0))
            }
        }
        _ => {
            vm.report_unimplemented_native(&clean_class, method_name, sig, shorty);
            let ret = shorty.chars().next().unwrap_or('V');
            if ret == 'V' {
                Ok(None)
            } else {
                Ok(Some(0))
            }
        }
    }
}
