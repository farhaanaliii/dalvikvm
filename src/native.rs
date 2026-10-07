pub mod common;
pub mod context;
pub mod io;
pub mod lang;
pub mod net;
pub mod nio;
pub mod security;
pub mod text;
pub mod util;

pub use common::objects_equal;

use context::NativeContext;
use crate::vm::{ArrayData, DalvikObject, Vm};

pub fn is_native_class(class_name: &str) -> bool {
    let clean = class_name.trim_matches(['L', ';']);
    clean.starts_with("java/")
        || clean.starts_with("javax/")
        || clean.starts_with("sun/")
        || clean.starts_with("com/sun/")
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
    let clean_class = class_name.trim_matches(['L', ';']);
    let mut ctx = NativeContext::new(vm, class_name, method_name, shorty, sig, is_static, args);

    let result = if clean_class.starts_with("java/lang/") {
        lang::invoke(&mut ctx)
    } else if clean_class.starts_with("java/util/") {
        util::invoke(&mut ctx)
    } else if clean_class.starts_with("java/io/") {
        io::invoke(&mut ctx)
    } else if clean_class.starts_with("java/nio/") {
        nio::invoke(&mut ctx)
    } else if clean_class.starts_with("java/security/") || clean_class.starts_with("javax/") {
        security::invoke(&mut ctx)
    } else if clean_class.starts_with("java/net/") {
        net::invoke(&mut ctx)
    } else if clean_class.starts_with("java/text/") {
        text::invoke(&mut ctx)
    } else {
        None
    };

    if let Some(res) = result {
        return res;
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
        "toString" => {
            let this_id = args.first().copied().unwrap_or(0);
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
            let id = vm.heap.alloc(DalvikObject::Class(class_str));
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
            let ret = shorty.chars().next().unwrap_or('V');
            if ret == 'V' {
                Ok(None)
            } else {
                Ok(Some(0))
            }
        }
    }
}
