use super::*;

// MethodHandle, MethodType, CallSite and Lookup guest objects carry
// their target in hidden fields with a prefix no guest field uses.
// One home for the encoding: const-method-handle, const-method-type,
// annotation and static-initial values, bootstrap arguments and the
// native invoke surface all build and read through here.
pub(crate) const HANDLE_KIND: &str = "$dalvikvm$handle_kind";
pub(crate) const HANDLE_CLASS: &str = "$dalvikvm$handle_class";
pub(crate) const HANDLE_NAME: &str = "$dalvikvm$handle_name";
pub(crate) const HANDLE_SIG: &str = "$dalvikvm$handle_sig";
pub(crate) const TYPE_SIG: &str = "$dalvikvm$type_sig";
pub(crate) const SITE_TARGET: &str = "$dalvikvm$site_target";
pub(crate) const LAMBDA_HANDLE: &str = "$dalvikvm$lambda_handle";
pub(crate) const LAMBDA_NAME: &str = "$dalvikvm$lambda_name";
pub(crate) const LAMBDA_CAPTURED: &str = "$dalvikvm$lambda_captured";

fn object(vm: &mut Vm, class: &str, fields: &[(&str, u32)]) -> u32 {
    let mut map = crate::hash::InternalMap::default();
    for (name, value) in fields {
        map.insert(name.to_string(), *value);
    }
    vm.alloc_instance(class, map.into())
}

fn field(vm: &Vm, id: u32, name: &str) -> u32 {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(name).copied().unwrap_or(0),
        _ => 0,
    }
}

fn text(vm: &Vm, id: u32, name: &str) -> Option<String> {
    vm.heap.get_string(field(vm, id, name)).map(str::to_string)
}

pub(crate) fn handle_object(vm: &mut Vm, kind: u32, class: &str, name: &str, sig: &str) -> u32 {
    let class_id = vm.heap.alloc_string(class);
    let name_id = vm.heap.alloc_string(name);
    let sig_id = vm.heap.alloc_string(sig);
    object(vm, "Ljava/lang/invoke/MethodHandle;", &[
        (HANDLE_KIND, kind), (HANDLE_CLASS, class_id), (HANDLE_NAME, name_id), (HANDLE_SIG, sig_id),
    ])
}

pub(crate) fn type_object(vm: &mut Vm, sig: &str) -> u32 {
    let sig_id = vm.heap.alloc_string(sig);
    object(vm, "Ljava/lang/invoke/MethodType;", &[(TYPE_SIG, sig_id)])
}

pub(crate) fn lookup_object(vm: &mut Vm, caller: &str) -> u32 {
    let caller_id = vm.heap.alloc_string(caller);
    object(vm, "Ljava/lang/invoke/MethodHandles$Lookup;", &[(HANDLE_CLASS, caller_id)])
}

fn proto_sig(program: &crate::ir::Program, proto: crate::ir::ProtoId) -> Result<String, String> {
    let proto = program.protos.get(proto.index())
        .ok_or_else(|| format!("method type {} out of range", proto.0))?;
    let ty = |id: crate::ir::TypeId| program.types.get(id.index())
        .and_then(|name| program.strings.get(name.index()))
        .map(|name| name.to_string())
        .ok_or_else(|| format!("method type descriptor {} out of range", id.0));
    let mut sig = String::from("(");
    for param in &proto.parameters {
        sig.push_str(&ty(*param)?);
    }
    sig.push(')');
    sig.push_str(&ty(proto.return_type)?);
    Ok(sig)
}

pub(crate) fn handle_object_for(vm: &mut Vm, dex: &DexFile, id: crate::ir::MethodHandleId) -> Result<u32, String> {
    let program = dex.program()?;
    let handle = program.method_handles.get(id.index())
        .ok_or_else(|| format!("method handle {} out of range", id.0))?;
    let (kind, target) = (handle.kind as u32, handle.target);
    let (class, name, sig) = match target {
        crate::ir::HandleTarget::Field(field) => {
            let (class, ty, name) = dex.get_field(field.0)
                .ok_or_else(|| format!("method handle {} field {} out of range", id.0, field.0))?;
            (class.to_string(), name.to_string(), ty.to_string())
        }
        crate::ir::HandleTarget::Method(method) => {
            let (class, name, proto) = dex.get_method(method.0)
                .ok_or_else(|| format!("method handle {} method {} out of range", id.0, method.0))?;
            (class.to_string(), name.to_string(), proto.signature.clone())
        }
    };
    Ok(handle_object(vm, kind, &class, &name, &sig))
}

pub(crate) fn type_object_for(vm: &mut Vm, dex: &DexFile, id: crate::ir::ProtoId) -> Result<u32, String> {
    let sig = proto_sig(dex.program()?, id)?;
    Ok(type_object(vm, &sig))
}

pub(crate) fn type_sig_of(vm: &Vm, id: u32) -> Option<String> {
    text(vm, id, TYPE_SIG)
}

struct Handle {
    kind: u32,
    class: String,
    name: String,
    sig: String,
}

fn read_handle(vm: &Vm, id: u32, what: &str) -> Result<Handle, String> {
    let class = text(vm, id, HANDLE_CLASS);
    let name = text(vm, id, HANDLE_NAME);
    let sig = text(vm, id, HANDLE_SIG);
    match (class, name, sig) {
        (Some(class), Some(name), Some(sig)) => Ok(Handle {
            kind: field(vm, id, HANDLE_KIND), class, name, sig,
        }),
        _ if id == 0 => Err(format!("java.lang.NullPointerException: {what} on a null method handle")),
        _ => Err(format!("java.lang.IncompatibleClassChangeError: {what} receiver is not a method handle this VM built")),
    }
}

fn shorty_of(sig: &str) -> String {
    let mut shorty = String::new();
    let bytes = sig.as_bytes();
    let mut i;
    let mut push = |byte: u8| shorty.push(match byte {
        b'L' | b'[' => 'L',
        other => other as char,
    });
    if bytes.first() == Some(&b'(') {
        i = 1;
        while i < bytes.len() && bytes[i] != b')' {
            push(bytes[i]);
            i = skip_type(sig, i);
        }
        if i + 1 < bytes.len() {
            let mut ret = String::new();
            ret.push(match bytes[i + 1] { b'L' | b'[' => 'L', other => other as char });
            return ret + &shorty;
        }
    }
    shorty
}

fn skip_type(sig: &str, mut i: usize) -> usize {
    let bytes = sig.as_bytes();
    while i < bytes.len() && bytes[i] == b'[' {
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'L' {
        while i < bytes.len() && bytes[i] != b';' {
            i += 1;
        }
    }
    (i + 1).min(bytes.len())
}

pub(super) struct NamedCall<'a> {
    actual: &'a str,
    class: &'a str,
    name: &'a str,
    sig: &'a str,
    is_static: bool,
}

pub(super) fn call_named(
    vm: &mut Vm,
    dex: &DexFile,
    frame: &CallFrame,
    pre: &crate::opcode::PredecodedCode,
    call: NamedCall<'_>,
    args: &[u32],
) -> Result<Option<usize>, VmError> {
    let NamedCall { actual, class, name, sig, is_static } = call;
    if is_static {
        ensure_class_initialized_vm_error(vm, class)?;
    }
    let resolved = vm.resolve_method_target(actual, class, name, Some(sig), Some(is_static));
    let target = match resolved {
        crate::vm::ResolvedMethodTarget::Dex { dex: d, code: c, proto: p } => {
            Some(bake_dex_target(vm, d, c, p)?)
        }
        crate::vm::ResolvedMethodTarget::Native(nat_class) => {
            let shorty = shorty_of(sig);
            Some(InlineTarget::Native(Box::leak(Box::new(bake_native(vm, NativeBake {
                nat_class, method: name, shorty: &shorty, sig: Some(sig), is_static,
                pinned_receiver: None, expected_override: None,
            })))))
        }
        crate::vm::ResolvedMethodTarget::NotFound => None,
    };
    let Some(target) = target else {
        return Err(format!("java.lang.NoSuchMethodError: {}.{}{}", clean_class_name(class).replace('/', "."), name, sig).into());
    };
    let (kind, payload) = target.kind_payload();
    dispatch_hit::<false>(vm, dex, pre, frame, DispatchHit {
        kind, payload, actual_class: actual, target_method: name,
    }, CallArgs::contiguous(args))
}

fn wide(sig: &str) -> bool {
    matches!(sig, "J" | "D")
}

pub(super) fn execute_handle(
    vm: &mut Vm,
    dex: &DexFile,
    frame: &CallFrame,
    pre: &crate::opcode::PredecodedCode,
    handle_id: u32,
    args: &[u32],
    what: &str,
) -> Result<Option<usize>, VmError> {
    let handle = read_handle(vm, handle_id, what)?;
    match handle.kind {
        0 | 1 => {
            ensure_class_initialized_vm_error(vm, &handle.class)?;
            let decl = vm.find_static_field_declaring_class(&handle.class, &handle.name)
                .ok_or_else(|| format!("java.lang.NoSuchFieldError: {}.{}", clean_class_name(&handle.class).replace('/', "."), handle.name))?;
            if handle.kind == 1 {
                vm.return_val = vm.get_static_field_resolved(&decl, &handle.name);
            } else {
                let value = if wide(&handle.sig) {
                    args.first().copied().unwrap_or(0) as u64
                        | ((args.get(1).copied().unwrap_or(0) as u64) << 32)
                } else {
                    args.first().copied().unwrap_or(0) as u64
                };
                vm.set_static_field_resolved(&decl, &handle.name, value);
                vm.return_val = 0;
            }
            Ok(None)
        }
        2 | 3 => {
            let receiver = args.first().copied().unwrap_or(0);
            if receiver == 0 {
                return Err(format!("java.lang.NullPointerException: {what} field {}.{} on a null object reference", clean_class_name(&handle.class).replace('/', "."), handle.name).into());
            }
            if handle.kind == 3 {
                let low = field(vm, receiver, &handle.name) as u64;
                let high = field(vm, receiver, &format!("{}_high", handle.name)) as u64;
                vm.return_val = if wide(&handle.sig) { low | (high << 32) } else { low };
                return Ok(None);
            }
            let value = args.get(1).copied().unwrap_or(0);
            let high = if wide(&handle.sig) { args.get(2).copied().unwrap_or(0) } else { 0 };
            match vm.heap.get_mut(receiver) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.insert(handle.name.clone(), value);
                    if wide(&handle.sig) {
                        fields.insert(format!("{}_high", handle.name), high);
                    }
                }
                _ => return Err(format!("java.lang.IncompatibleClassChangeError: {what} field {}.{} receiver is not an instance", clean_class_name(&handle.class).replace('/', "."), handle.name).into()),
            }
            vm.return_val = 0;
            Ok(None)
        }
        4 => call_named(vm, dex, frame, pre, NamedCall { actual: &handle.class, class: &handle.class, name: &handle.name, sig: &handle.sig, is_static: true }, args),
        5 | 8 => {
            let receiver = args.first().copied().unwrap_or(0);
            if receiver == 0 {
                return Err(format!("java.lang.NullPointerException: {what} {}.{}{} on a null object reference", clean_class_name(&handle.class).replace('/', "."), handle.name, handle.sig).into());
            }
            let actual = match vm.heap.get(receiver) {
                Some(DalvikObject::Instance { class_name, .. }) => class_name.to_string(),
                Some(DalvikObject::String(_)) => "Ljava/lang/String;".to_string(),
                Some(DalvikObject::Class(_)) => "Ljava/lang/Class;".to_string(),
                Some(DalvikObject::Array { element_type, .. }) => format!("[{}", element_type),
                _ => handle.class.clone(),
            };
            call_named(vm, dex, frame, pre, NamedCall { actual: &actual, class: &handle.class, name: &handle.name, sig: &handle.sig, is_static: false }, args)
        }
        6 => {
            ensure_class_initialized_vm_error(vm, &handle.class)?;
            let id = vm.alloc_instance(&handle.class, crate::hash::InternalMap::default().into());
            let mut full = Vec::with_capacity(args.len() + 1);
            full.push(id);
            full.extend_from_slice(args);
            let redirect = call_named(vm, dex, frame, pre, NamedCall { actual: &handle.class, class: &handle.class, name: "<init>", sig: &handle.sig, is_static: false }, &full)?;
            if redirect.is_none() {
                vm.return_val = id as u64;
            }
            Ok(redirect)
        }
        7 => call_named(vm, dex, frame, pre, NamedCall { actual: &handle.class, class: &handle.class, name: &handle.name, sig: &handle.sig, is_static: false }, args),
        kind => Err(format!("java.lang.IncompatibleClassChangeError: {what} method handle kind {kind} for {}.{}{} is not implemented", clean_class_name(&handle.class).replace('/', "."), handle.name, handle.sig).into()),
    }
}

fn materialize(vm: &mut Vm, dex: &DexFile, value: &crate::ir::AnnotationValue) -> Result<(u32, u32), String> {
    use crate::ir::AnnotationValue as V;
    Ok(match value {
        V::Byte(v) => (*v as u8 as u32, 0),
        V::Short(v) => (*v as u16 as u32, 0),
        V::Char(v) => (*v as u32, 0),
        V::Int(v) => (*v as u32, 0),
        V::Long(v) => (*v as u32, (*v >> 32) as u32),
        V::Float(v) => (v.to_bits(), 0),
        V::Double(v) => (v.to_bits() as u32, (v.to_bits() >> 32) as u32),
        V::Boolean(v) => (*v as u32, 0),
        V::Null => (0, 0),
        V::String(id) => {
            let text = dex.program()?.strings.get(id.index())
                .ok_or_else(|| format!("call site string {} out of range", id.0))?;
            (vm.heap.alloc_string(text), 0)
        }
        V::Type(id) => {
            let program = dex.program()?;
            let desc = program.types.get(id.index())
                .and_then(|name| program.strings.get(name.index()))
                .ok_or_else(|| format!("call site type {} out of range", id.0))?;
            (vm.get_or_create_class_object(desc), 0)
        }
        V::Field(id) | V::Enum(id) => {
            let (class, _, name) = dex.get_field(id.0)
                .ok_or_else(|| format!("call site field {} out of range", id.0))?;
            let (class, name) = (class.to_string(), name.to_string());
            ensure_class_initialized_vm_error(vm, &class).map_err(|e| e.into_message())?;
            let value = vm.get_static_field_resolved(&class, &name);
            (value as u32, (value >> 32) as u32)
        }
        V::MethodHandle(id) => (handle_object_for(vm, dex, *id)?, 0),
        V::MethodType(id) => (type_object_for(vm, dex, *id)?, 0),
        V::Array(_) => {
            return Err("java.lang.BootstrapMethodError: call site array argument is not implemented".to_string());
        }
        V::Annotation(_) => {
            return Err("java.lang.BootstrapMethodError: call site annotation argument is not implemented".to_string());
        }
    })
}

fn lambda_site(
    vm: &mut Vm,
    frame: &CallFrame,
    name: &str,
    site_sig: &str,
    boot_args: &[u32],
    args: &[u32],
) -> Result<Option<usize>, VmError> {
    // boot_args: lookup, name, invoked type, sam type, impl handle,
    // instantiated type, then altMetafactory flags and extras.
    let impl_handle = boot_args.get(4).copied().unwrap_or(0);
    if impl_handle == 0 {
        return Err(format!("java.lang.BootstrapMethodError: lambda site {name}{site_sig} has no implementation handle").into());
    }
    if let Some(flags) = boot_args.get(6)
        && *flags != 0 {
            return Err(format!("java.lang.BootstrapMethodError: lambda site {name}{site_sig} altMetafactory flags {flags} are not implemented").into());
    }
    let interface = site_sig.rsplit(')').next().unwrap_or("");
    if !interface.starts_with('L') {
        return Err(format!("java.lang.BootstrapMethodError: lambda site {name}{site_sig} return type is not an interface").into());
    }
    let captured: Vec<i32> = args.iter().map(|v| *v as i32).collect();
    let captured_id = vm.heap.alloc(DalvikObject::Array {
        element_type: crate::vm::intern_class_name("I"),
        data: ArrayData::Int(captured),
    });
    let name_id = vm.heap.alloc_string(name);
    let id = object(vm, interface, &[
        (LAMBDA_HANDLE, impl_handle), (LAMBDA_NAME, name_id), (LAMBDA_CAPTURED, captured_id),
    ]);
    let _ = frame;
    vm.return_val = id as u64;
    Ok(None)
}

pub(super) fn lambda_dispatch(
    vm: &mut Vm,
    dex: &DexFile,
    frame: &CallFrame,
    pre: &crate::opcode::PredecodedCode,
    receiver: u32,
    method: &str,
    args: &[u32],
) -> Option<Result<Option<usize>, VmError>> {
    let handle = field(vm, receiver, LAMBDA_HANDLE);
    if handle == 0 || text(vm, receiver, LAMBDA_NAME).as_deref() != Some(method) {
        return None;
    }
    let captured = match vm.heap.get(field(vm, receiver, LAMBDA_CAPTURED)) {
        Some(DalvikObject::Array { data: ArrayData::Int(values), .. }) => values.iter().map(|v| *v as u32).collect(),
        _ => Vec::new(),
    };
    let mut full = captured;
    full.extend_from_slice(args);
    Some(execute_handle(vm, dex, frame, pre, handle, &full, "lambda"))
}

pub(super) fn invoke_custom(
    vm: &mut Vm,
    dex: &DexFile,
    frame: &CallFrame,
    pre: &crate::opcode::PredecodedCode,
    site_idx: u32,
    args: &[u32],
) -> Result<Option<usize>, VmError> {
    let program = dex.program().map_err(VmError::from)?;
    let site = program.call_sites.get(site_idx as usize)
        .ok_or_else(|| format!("java.lang.BootstrapMethodError: call site {site_idx} out of range"))?;
    let name = program.strings.get(site.name.index())
        .ok_or_else(|| format!("java.lang.BootstrapMethodError: call site {site_idx} name out of range"))?
        .to_string();
    let sig = proto_sig(program, site.proto)
        .map_err(|e| format!("java.lang.BootstrapMethodError: call site {name}: {e}"))?;
    let bootstrap = handle_object_for(vm, dex, site.bootstrap)
        .map_err(|e| format!("java.lang.BootstrapMethodError: call site {name}{sig}: {e}"))?;
    let boot = read_handle(vm, bootstrap, "invoke-custom")?;
    let lookup = lookup_object(vm, frame.class_name);
    let name_id = vm.heap.alloc_string(&name);
    let type_id = type_object(vm, &sig);
    let mut boot_args = vec![lookup, name_id, type_id];
    for value in &site.args {
        let (low, high) = materialize(vm, dex, value)
            .map_err(|e| format!("{e} at call site {name}{sig}"))?;
        boot_args.push(low);
        if matches!(value, crate::ir::AnnotationValue::Long(_) | crate::ir::AnnotationValue::Double(_)) {
            boot_args.push(high);
        }
    }
    if boot.class == "Ljava/lang/invoke/LambdaMetafactory;"
        && matches!(boot.name.as_str(), "metafactory" | "altMetafactory") {
        return lambda_site(vm, frame, &name, &sig, &boot_args, args);
    }
    if boot.kind != 4 {
        return Err(format!("java.lang.BootstrapMethodError: call site {name}{sig} bootstrap {}.{}{} kind {} is not invoke-static", clean_class_name(&boot.class).replace('/', "."), boot.name, boot.sig, boot.kind).into());
    }
    let redirect = call_named(vm, dex, frame, pre, NamedCall { actual: &boot.class, class: &boot.class, name: &boot.name, sig: &boot.sig, is_static: true }, &boot_args)?;
    if redirect.is_some() {
        return Ok(redirect);
    }
    let site_id = vm.return_val as u32;
    let target = field(vm, site_id, SITE_TARGET);
    if target == 0 {
        let target_field = field(vm, site_id, crate::vm::FIELD_TARGET);
        if target_field == 0 {
            return Err(format!("java.lang.BootstrapMethodError: call site {name}{sig} bootstrap {}.{} returned no target handle", clean_class_name(&boot.class).replace('/', "."), boot.name).into());
        }
        return execute_handle(vm, dex, frame, pre, target_field, args, "invoke-custom");
    }
    execute_handle(vm, dex, frame, pre, target, args, "invoke-custom")
}
