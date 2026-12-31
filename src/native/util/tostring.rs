use super::*;
pub(crate) fn value_to_string(vm: &mut Vm, id: u32) -> String {
    if id == 0 {
        return "null".to_string();
    }
    match vm.heap.get(id).cloned() {
        Some(DalvikObject::String(_)) => vm.heap.get_string(id).unwrap_or("").to_string(),
        Some(DalvikObject::Instance { class_name, .. }) => {
            match invoke_instance_method(vm, id, crate::vm::METHOD_TO_STRING, &[]) {
                Ok(s_id) if s_id != 0 => vm.heap.get_string(s_id as u32).unwrap_or("").to_string(),
                _ => format!("{}@{:x}", clean_class_name(class_name).replace('/', "."), id),
            }
        }
        Some(DalvikObject::Array { element_type, .. }) => {
            let desc = format!("[{}", element_type);
            format!("{}@{:x}", clean_class_name(&desc).replace('/', "."), id)
        }
        Some(DalvikObject::Class(_)) => match invoke_instance_method(vm, id, crate::vm::METHOD_TO_STRING, &[]) {
            Ok(s_id) if s_id != 0 => vm.heap.get_string(s_id as u32).unwrap_or("").to_string(),
            _ => "class java.lang.Object".to_string(),
        },
        _ => format!("object@{:x}", id),
    }
}
pub(super) fn primitive_array_string(data: &ArrayData) -> Option<String> {
    let parts: Vec<String> = match data {
        ArrayData::Boolean(v) => v.iter().map(|&x| if x != 0 { "true".to_string() } else { "false".to_string() }).collect(),
        ArrayData::Byte(v) => v.iter().map(|&x| x.to_string()).collect(),
        ArrayData::Char(v) => v.iter().map(|&x| char::from_u32(x as u32).unwrap_or('\u{FFFD}').to_string()).collect(),
        ArrayData::Short(v) => v.iter().map(|&x| x.to_string()).collect(),
        ArrayData::Int(v) => v.iter().map(|&x| x.to_string()).collect(),
        ArrayData::Long(v) => v.iter().map(|&x| x.to_string()).collect(),
        ArrayData::Float(v) => v.iter().map(|&x| crate::native::common::format_java_float(x)).collect(),
        ArrayData::Double(v) => v.iter().map(|&x| crate::native::common::format_java_double(x)).collect(),
        ArrayData::Object(_) => return None,
    };

    Some(format!("[{}]", parts.join(", ")))
}

pub(super) fn deep_array_string(vm: &mut Vm, arr_id: u32, seen: &mut Vec<u32>) -> String {
    if seen.contains(&arr_id) {
        return "[...]".to_string();
    }

    seen.push(arr_id);
    let result = match vm.heap.get(arr_id).cloned() {
        Some(DalvikObject::Array { data: ArrayData::Object(elems), .. }) => {
            let mut parts: Vec<String> = Vec::new();
            for e in elems {
                if e == 0 {
                    parts.push("null".to_string());
                } else if let Some(DalvikObject::Array { data, .. }) = vm.heap.get(e).cloned() {
                    match data {
                        ArrayData::Object(_) => parts.push(deep_array_string(vm, e, seen)),
                        ref prim => parts.push(primitive_array_string(prim).unwrap_or_default()),
                    }
                } else {
                    parts.push(value_to_string(vm, e));
                }
            }

            format!("[{}]", parts.join(", "))
        }

        Some(DalvikObject::Array { data, .. }) => primitive_array_string(&data).unwrap_or_default(),
        _ => value_to_string(vm, arr_id),
    };

    seen.pop();
    result
}
