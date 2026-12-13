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

pub type NativeHandlerFn = for<'a, 'b> fn(&mut NativeContext<'a, 'b>, u8) -> Option<Result<Option<u64>, String>>;

fn lang_handler(ctx: &mut NativeContext, sub: u8) -> Option<Result<Option<u64>, String>> {
    lang::invoke(ctx, sub).or_else(|| if ctx.class == "java/lang/Iterable" { util::invoke(ctx, 0) } else { None })
}

fn util_handler(ctx: &mut NativeContext, sub: u8) -> Option<Result<Option<u64>, String>> {
    util::invoke(ctx, sub)
}

fn io_handler(ctx: &mut NativeContext, sub: u8) -> Option<Result<Option<u64>, String>> {
    io::invoke(ctx, sub)
}

fn nio_handler(ctx: &mut NativeContext, _sub: u8) -> Option<Result<Option<u64>, String>> {
    nio::invoke(ctx)
}

fn security_handler(ctx: &mut NativeContext, _sub: u8) -> Option<Result<Option<u64>, String>> {
    security::invoke(ctx)
}

fn net_handler(ctx: &mut NativeContext, _sub: u8) -> Option<Result<Option<u64>, String>> {
    net::invoke(ctx)
}

fn text_handler(ctx: &mut NativeContext, _sub: u8) -> Option<Result<Option<u64>, String>> {
    text::invoke(ctx)
}

fn math_handler(ctx: &mut NativeContext, _sub: u8) -> Option<Result<Option<u64>, String>> {
    math::invoke(ctx)
}

pub fn native_handler(route: u8) -> Option<NativeHandlerFn> {
    match route & 0x0f {
        1 => Some(lang_handler),
        2 => Some(util_handler),
        3 => Some(io_handler),
        4 => Some(nio_handler),
        5 => Some(security_handler),
        6 => Some(net_handler),
        7 => Some(text_handler),
        8 => Some(math_handler),
        _ => None,
    }
}

use context::NativeContext;

use crate::vm::{ArrayData, DalvikObject, Vm};

pub fn is_native_class(class_name: &str) -> bool {
    let clean = common::clean_class_name(class_name);
    match clean.as_bytes().first() {
        Some(b'j') => (clean.starts_with("java/") && !clean.starts_with("java/text/")) || clean.starts_with("javax/"),
        Some(b'a') => clean.starts_with("android/"),
        Some(b's') => clean.starts_with("sun/"),
        Some(b'c') => clean.starts_with("com/sun/"),
        _ => false,
    }
}

pub fn is_native_override_class(class_name: &str) -> bool {
    let clean = common::clean_class_name(class_name);
    if !clean.starts_with("java/text/") && clean != "java/lang/StringBuffer" {
        return false;
    }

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
    let top = if let Some(rest) = clean_class.strip_prefix("java/") {
        match rest.as_bytes().first() {
            Some(b'l') if rest.starts_with("lang/") => 1,
            Some(b'u') if rest.starts_with("util/") => 2,
            Some(b'i') if rest.starts_with("io/") => 3,
            Some(b'n') if rest.starts_with("nio/") => 4,
            Some(b's') if rest.starts_with("security/") => 5,
            Some(b'n') if rest.starts_with("net/") => 6,
            Some(b't') if rest.starts_with("text/") => 7,
            Some(b'm') if rest.starts_with("math/") => 8,
            _ => 0,
        }
    } else {
        match clean_class.as_bytes().first() {
            Some(b'a') if clean_class.starts_with("android/") => 2,
            Some(b'j') if clean_class.starts_with("javax/") => 5,
            Some(b's') if clean_class.starts_with("sun/net/") => 6,
            _ => 0,
        }
    };

    let sub = match top {
        1 => {
            if clean_class.starts_with("java/lang/reflect") {
                1
            } else if matches!(clean_class, "java/lang/String" | "java/lang/StringBuilder" | "java/lang/StringBuffer" | "java/lang/AbstractStringBuilder") {
                2
            } else if matches!(clean_class, "java/lang/Boolean" | "java/lang/Byte" | "java/lang/Character" | "java/lang/Double" | "java/lang/Float" | "java/lang/Integer" | "java/lang/Long" | "java/lang/Short") {
                3
            } else {
                0
            }
        }

        2 => {
            if clean_class.starts_with("java/util/Base64") || clean_class == "java/util/StringTokenizer" || clean_class == "java/util/logging/Logger" {
                1
            } else if clean_class.starts_with("java/util/zip/") {
                2
            } else if clean_class.starts_with("java/util/concurrent/") && !matches!(clean_class, "java/util/concurrent/ConcurrentHashMap" | "java/util/concurrent/ConcurrentLinkedQueue") {
                3
            } else {
                0
            }
        }

        3 => {
            if matches!(clean_class, "java/io/File" | "java/io/FileInputStream" | "java/io/FileOutputStream" | "java/io/RandomAccessFile") {
                1
            } else {
                0
            }
        }

        _ => 0,
    };

    top | (sub << 4)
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
    invoke_native_handled(vm, class_name, method_name, shorty, sig, is_static, args, native_handler(route), route >> 4)
}

pub fn invoke_native_handled(
    vm: &mut Vm,
    class_name: &str,
    method_name: &str,
    shorty: &str,
    sig: Option<&str>,
    is_static: bool,
    args: &[u32],
    handler: Option<NativeHandlerFn>,
    sub: u8,
) -> Result<Option<u64>, String> {
    let clean_class = common::clean_class_name(class_name);
    if vm.profiling {
        vm.profiler.native_invocations += 1;
        *vm.profiler.native_counts.entry((clean_class.to_string(), method_name.to_string())).or_default() += 1;
    }

    let mut ctx = NativeContext::new(vm, clean_class, method_name, shorty, sig, is_static, args);

    let result = match handler {
        Some(handler) => handler(&mut ctx, sub),
        None => None,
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
            if let Some(id) = vm.heap.class_object_for(this_id) {
                return Ok(Some(id as u64));
            }

            let class_str = match vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, .. }) => *class_name,
                Some(DalvikObject::String(_)) => crate::vm::intern_class_name("Ljava/lang/String;"),
                Some(DalvikObject::Array { element_type, .. }) => crate::vm::intern_class_name(&format!("[{}", element_type)),
                _ => crate::vm::intern_class_name(&format!("L{};", clean_class)),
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
                    element_type: crate::vm::intern_class_name(&key),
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
