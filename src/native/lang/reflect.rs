use crate::interp::{execute_method, invoke_instance_method};
use crate::native::context::NativeContext;
use crate::vm::{ArrayData, DalvikObject};

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    let clean = ctx.class.trim_matches(['L', ';']);
    match (clean, ctx.method) {
        ("java/lang/reflect/Array", "newInstance") => {
            let comp_type_id = ctx.arg(0);
            let length = ctx.arg(1) as usize;
            let comp_type_name = match ctx.vm.heap.get(comp_type_id) {
                Some(DalvikObject::Class(name)) => name.clone(),
                _ => "Ljava/lang/Object;".to_string(),
            };
            let elem_type = if comp_type_name.starts_with('[') || comp_type_name.starts_with('L') {
                comp_type_name
            } else {
                format!("L{};", comp_type_name)
            };
            let data = match elem_type.as_str() {
                "Z" | "boolean" => ArrayData::Boolean(vec![0; length]),
                "B" | "byte" => ArrayData::Byte(vec![0; length]),
                "C" | "char" => ArrayData::Char(vec![0; length]),
                "S" | "short" => ArrayData::Short(vec![0; length]),
                "I" | "int" => ArrayData::Int(vec![0; length]),
                "J" | "long" => ArrayData::Long(vec![0; length]),
                "F" | "float" => ArrayData::Float(vec![0.0; length]),
                "D" | "double" => ArrayData::Double(vec![0.0; length]),
                _ => ArrayData::Object(vec![0; length]),
            };
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: elem_type,
                data,
            });
            Some(ctx.ok_val(arr_id as u64))
        }
        ("java/lang/reflect/Array", "getLength") => {
            let arr_id = ctx.arg(0);
            let len = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data, .. }) => data.len(),
                _ => 0,
            };
            Some(ctx.ok_val(len as u64))
        }
        ("java/lang/reflect/Array", "get") => {
            let arr_id = ctx.arg(0);
            let idx = ctx.arg(1) as usize;
            match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array {
                    data: ArrayData::Object(objs),
                    ..
                }) => {
                    let val = objs.get(idx).copied().unwrap_or(0);
                    Some(ctx.ok_val(val as u64))
                }
                _ => Some(ctx.ok_val(0)),
            }
        }
        ("java/lang/reflect/Array", "set") => {
            let arr_id = ctx.arg(0);
            let idx = ctx.arg(1) as usize;
            let val = ctx.arg(2);
            if let Some(DalvikObject::Array {
                data: ArrayData::Object(objs),
                ..
            }) = ctx.vm.heap.get_mut(arr_id)
            {
                if idx < objs.len() {
                    objs[idx] = val;
                }
            }
            Some(ctx.ok_void())
        }
        ("java/lang/reflect/Method", "setAccessible") => Some(ctx.ok_void()),
        ("java/lang/reflect/Method", "invoke") => {
            let this_id = ctx.arg(0);
            let target_obj = ctx.arg(1);
            let args_arr_id = ctx.arg(2);
            let (method_name, declaring_class_id) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let mname = fields
                        .get("name")
                        .and_then(|&id| ctx.vm.heap.get_string(id))
                        .unwrap_or("")
                        .to_string();
                    let dclass = fields.get("declaringClass").copied().unwrap_or(0);
                    (mname, dclass)
                }
                _ => (String::new(), 0),
            };
            if method_name.is_empty() {
                return Some(ctx.ok_val(0));
            }
            let call_args: Vec<u32> = match ctx.vm.heap.get(args_arr_id) {
                Some(DalvikObject::Array {
                    data: ArrayData::Object(elems),
                    ..
                }) => elems.clone(),
                _ => Vec::new(),
            };
            if target_obj != 0 {
                let res = match invoke_instance_method(ctx.vm, target_obj, &method_name, &call_args) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };
                Some(ctx.ok_val(res))
            } else if declaring_class_id != 0 {
                let class_desc = match ctx.vm.heap.get(declaring_class_id) {
                    Some(DalvikObject::Class(desc)) => desc.clone(),
                    _ => String::new(),
                };
                if !class_desc.is_empty() {
                    if let Some((target_dex, _, enc_method, proto)) =
                        ctx.vm.find_method(&class_desc, &method_name, None)
                    {
                        if let Some(code) = enc_method.code.clone() {
                            let res = match execute_method(
                                ctx.vm,
                                &target_dex,
                                &class_desc,
                                &method_name,
                                &proto,
                                code,
                                &call_args,
                            ) {
                                Ok(v) => v,
                                Err(e) => return Some(Err(e)),
                            };
                            return Some(ctx.ok_val(res));
                        }
                    }
                }
                Some(ctx.ok_val(0))
            } else {
                Some(ctx.ok_val(0))
            }
        }
        _ => None,
    }
}
