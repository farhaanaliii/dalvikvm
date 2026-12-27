use crate::native::call::NativeCall;
use crate::vm::{ArrayData, DalvikObject};

fn class_desc(ctx: &NativeCall, id: u32) -> Option<String> {
    match ctx.vm.heap.get(id) {
        Some(DalvikObject::Class(desc)) => Some(match desc.as_str() {
            "boolean" => "Z".to_string(),
            "byte" => "B".to_string(),
            "char" => "C".to_string(),
            "short" => "S".to_string(),
            "int" => "I".to_string(),
            "long" => "J".to_string(),
            "float" => "F".to_string(),
            "double" => "D".to_string(),
            "void" => "V".to_string(),
            other if other.starts_with('L') || other.starts_with('[') => other.to_string(),
            other => format!("L{};", other.replace('.', "/")),
        }),
        _ => None,
    }
}

fn string_arg(ctx: &NativeCall, id: u32) -> Option<String> {
    ctx.vm.heap.get_string(id).map(str::to_string)
}

fn type_sig(ctx: &NativeCall, id: u32) -> Option<String> {
    crate::interp::type_sig_of(ctx.vm, id)
}

fn split_sig(sig: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let bytes = sig.as_bytes();
    let mut i = 1;
    while i < bytes.len() && bytes[i] != b')' {
        let start = i;
        while i < bytes.len() && bytes[i] == b'[' {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'L' {
            while i < bytes.len() && bytes[i] != b';' {
                i += 1;
            }
        }
        i = (i + 1).min(bytes.len());
        parts.push(sig[start..i].to_string());
    }
    if i + 1 < bytes.len() {
        parts.push(sig[i + 1..].to_string());
    }
    parts
}

pub fn invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    let clean = crate::native::common::clean_class_name(ctx.class);
    let result = match (clean, ctx.method) {
        ("java/lang/invoke/MethodHandles", "lookup") => {
            Ok(Some(crate::interp::lookup_object(ctx.vm, "Ljava/lang/Object;") as u64))
        }
        ("java/lang/invoke/MethodHandles$Lookup", "lookupClass") => {
            let caller = match ctx.vm.heap.get(ctx.arg(0)) {
                Some(DalvikObject::Instance { fields, .. }) => fields
                    .get(crate::interp::invoke_handle::HANDLE_CLASS)
                    .and_then(|id| ctx.vm.heap.get_string(*id))
                    .unwrap_or("Ljava/lang/Object;")
                    .to_string(),
                _ => "Ljava/lang/Object;".to_string(),
            };
            Ok(Some(ctx.vm.get_or_create_class_object(&caller) as u64))
        }
        ("java/lang/invoke/MethodHandles$Lookup", "findStatic" | "findVirtual" | "findSpecial") => {
            let kind = match ctx.method {
                "findStatic" => 4,
                "findVirtual" => 5,
                _ => 7,
            };
            match (class_desc(ctx, ctx.arg(1)), string_arg(ctx, ctx.arg(2)), type_sig(ctx, ctx.arg(3))) {
                (Some(class), Some(name), Some(sig)) => {
                    Ok(Some(crate::interp::handle_object(ctx.vm, kind, &class, &name, &sig) as u64))
                }
                _ => Err(format!("java.lang.NoSuchMethodException: Lookup.{} argument is not a class, name, and method type", ctx.method)),
            }
        }
        ("java/lang/invoke/MethodHandles$Lookup", "findConstructor") => {
            match (class_desc(ctx, ctx.arg(1)), type_sig(ctx, ctx.arg(2))) {
                (Some(class), Some(sig)) => {
                    Ok(Some(crate::interp::handle_object(ctx.vm, 6, &class, "<init>", &sig) as u64))
                }
                _ => Err("java.lang.NoSuchMethodException: Lookup.findConstructor argument is not a class and method type".to_string()),
            }
        }
        ("java/lang/invoke/MethodHandles$Lookup", "findGetter" | "findSetter" | "findStaticGetter" | "findStaticSetter") => {
            let kind = match ctx.method {
                "findStaticSetter" => 0,
                "findStaticGetter" => 1,
                "findSetter" => 2,
                _ => 3,
            };
            match (class_desc(ctx, ctx.arg(1)), string_arg(ctx, ctx.arg(2)), class_desc(ctx, ctx.arg(3))) {
                (Some(class), Some(name), Some(ty)) => {
                    Ok(Some(crate::interp::handle_object(ctx.vm, kind, &class, &name, &ty) as u64))
                }
                _ => Err(format!("java.lang.NoSuchFieldException: Lookup.{} argument is not a class, name, and field type", ctx.method)),
            }
        }
        ("java/lang/invoke/MethodType", "methodType") => {
            let ret = class_desc(ctx, ctx.arg(0));
            let params: Vec<String> = match ctx.vm.heap.get(ctx.arg(1)) {
                Some(DalvikObject::Array { data: ArrayData::Object(ids), .. }) => {
                    ids.clone().iter().filter_map(|id| class_desc(ctx, *id)).collect()
                }
                _ => Vec::new(),
            };
            match ret {
                Some(ret) => {
                    let sig = format!("({}){}", params.concat(), ret);
                    Ok(Some(crate::interp::type_object(ctx.vm, &sig) as u64))
                }
                None => Err("java.lang.NullPointerException: MethodType.methodType return type is null".to_string()),
            }
        }
        ("java/lang/invoke/MethodType", "returnType") => match type_sig(ctx, ctx.arg(0)) {
            Some(sig) => {
                let ret = split_sig(&sig).pop().unwrap_or_else(|| "V".to_string());
                Ok(Some(ctx.vm.get_or_create_class_object(&ret) as u64))
            }
            None => Err("java.lang.IncompatibleClassChangeError: MethodType.returnType receiver is not a method type this VM built".to_string()),
        },
        ("java/lang/invoke/MethodType", "parameterCount") => match type_sig(ctx, ctx.arg(0)) {
            Some(sig) => Ok(Some(split_sig(&sig).len().saturating_sub(1) as u64)),
            None => Err("java.lang.IncompatibleClassChangeError: MethodType.parameterCount receiver is not a method type this VM built".to_string()),
        },
        ("java/lang/invoke/MethodType", "parameterType") => match type_sig(ctx, ctx.arg(0)) {
            Some(sig) => {
                let parts = split_sig(&sig);
                match parts.get(ctx.arg(1) as usize) {
                    Some(param) if ctx.arg(1) as usize + 1 < parts.len() => {
                        let param = param.clone();
                        Ok(Some(ctx.vm.get_or_create_class_object(&param) as u64))
                    }
                    _ => Err(format!("java.lang.IndexOutOfBoundsException: MethodType.parameterType {}", ctx.arg(1))),
                }
            }
            None => Err("java.lang.IncompatibleClassChangeError: MethodType.parameterType receiver is not a method type this VM built".to_string()),
        },
        ("java/lang/invoke/MethodType", "toString") => match type_sig(ctx, ctx.arg(0)) {
            Some(sig) => Ok(Some(ctx.vm.heap.alloc_string(&sig) as u64)),
            None => Err("java.lang.IncompatibleClassChangeError: MethodType.toString receiver is not a method type this VM built".to_string()),
        },
        ("java/lang/invoke/CallSite" | "java/lang/invoke/ConstantCallSite"
            | "java/lang/invoke/MutableCallSite" | "java/lang/invoke/VolatileCallSite", "<init>") => {
            let target = ctx.arg(1);
            match ctx.vm.heap.get_mut(ctx.arg(0)) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.insert(crate::interp::invoke_handle::SITE_TARGET.to_string(), target);
                    Ok(None)
                }
                _ => Err(format!("java.lang.IncompatibleClassChangeError: {}.<init> receiver is not a call site", clean.replace('/', "."))),
            }
        }
        ("java/lang/invoke/CallSite" | "java/lang/invoke/ConstantCallSite"
            | "java/lang/invoke/MutableCallSite" | "java/lang/invoke/VolatileCallSite", "getTarget") => {
            let target = match ctx.vm.heap.get(ctx.arg(0)) {
                Some(DalvikObject::Instance { fields, .. }) => fields
                    .get(crate::interp::invoke_handle::SITE_TARGET)
                    .copied()
                    .unwrap_or(0),
                _ => 0,
            };
            Ok(Some(target as u64))
        }
        ("java/lang/invoke/MutableCallSite" | "java/lang/invoke/VolatileCallSite", "setTarget") => {
            let target = ctx.arg(1);
            match ctx.vm.heap.get_mut(ctx.arg(0)) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.insert(crate::interp::invoke_handle::SITE_TARGET.to_string(), target);
                    Ok(None)
                }
                _ => Err(format!("java.lang.IncompatibleClassChangeError: {}.setTarget receiver is not a call site", clean.replace('/', "."))),
            }
        }
        ("java/lang/invoke/LambdaMetafactory", "metafactory" | "altMetafactory") => {
            Err(format!("java.lang.BootstrapMethodError: LambdaMetafactory.{} runs through invoke-custom, not a direct call", ctx.method))
        }
        _ => return None,
    };
    Some(result)
}
