use std::collections::HashMap;

use crate::dex::{AnnotationValue, EncodedAnnotation};
use crate::vm::{ArrayData, DalvikObject, Vm};
use crate::native::common::clean_class_name;

fn normalize_name(s: &str) -> String {
    clean_class_name(s).replace('.', "/")
}

pub fn instantiate_annotation(vm: &mut Vm, ann: &EncodedAnnotation) -> u32 {
    let mut combined_elements = HashMap::new();

    for dex in &vm.dex_files {
        if let Some(def) = dex.find_class(&ann.type_name) {
            for ca in &def.annotations {
                if ca.type_name.contains("AnnotationDefault")
                    && let Some(AnnotationValue::Annotation(def_ann)) = ca.elements.get("value") {
                    for (k, v) in &def_ann.elements {
                        combined_elements.insert(k.clone(), v.clone());
                    }
                }
            }

            break;
        }
    }

    for (k, v) in &ann.elements {
        combined_elements.insert(k.clone(), v.clone());
    }

    let cls_desc = if ann.type_name.starts_with('L') && ann.type_name.ends_with(';') {
        ann.type_name.clone()
    } else {
        format!("L{};", ann.type_name.replace('.', "/"))
    };

    let cls_id = vm.get_or_create_class_object(&cls_desc);

    let mut fields = crate::hash::InternalMap::default();
    fields.insert(crate::vm::FIELD_IS_ANNOTATION.to_string(), 1);
    fields.insert(crate::vm::FIELD_ANN_CLASS.to_string(), cls_id);

    for (k, v) in combined_elements {
        let (low, high) = annotation_value_to_registers(vm, &v);
        fields.insert(k.clone(), low);

        if high != 0 {
            fields.insert(format!("{}_high", k), high);
        }
    }

    let id = vm.alloc_instance(&cls_desc, fields.into());
    vm.heap.set_object_flag(id, 1);

    id
}

fn annotation_value_to_registers(vm: &mut Vm, v: &AnnotationValue) -> (u32, u32) {
    match v {
        AnnotationValue::Byte(b) => (*b as u8 as u32, 0),
        AnnotationValue::Short(s) => (*s as u16 as u32, 0),
        AnnotationValue::Char(c) => (*c as u32, 0),
        AnnotationValue::Int(i) => (*i as u32, 0),
        AnnotationValue::Long(l) => (*l as u32, (*l >> 32) as u32),
        AnnotationValue::Float(f) => (f.to_bits(), 0),
        AnnotationValue::Double(d) => (d.to_bits() as u32, (d.to_bits() >> 32) as u32),
        AnnotationValue::Boolean(b) => (if *b { 1 } else { 0 }, 0),
        AnnotationValue::String(s) => (vm.heap.alloc_string(s), 0),

        AnnotationValue::Type(t) => {
            let desc = if t.starts_with('L') || t.starts_with('[') {
                t.clone()
            } else {
                format!("L{};", t.replace('.', "/"))
            };

            (vm.get_or_create_class_object(&desc), 0)
        }

        AnnotationValue::Enum(cls, name) => {
            let desc = if cls.starts_with('L') {
                cls.clone()
            } else {
                format!("L{};", cls.replace('.', "/"))
            };

            let _ = crate::interp::ensure_class_initialized(vm, &desc);
            let val = vm.get_static_field(&desc, name);
            if val != 0 {
                (val as u32, 0)
            } else {
                let id = vm.heap.alloc_enum(&desc, name, 0);
                vm.attach_layout(id);
                (id, 0)
            }
        }

        AnnotationValue::Field(cls, name) => {
            let desc = if cls.starts_with('L') {
                cls.clone()
            } else {
                format!("L{};", cls.replace('.', "/"))
            };

            let val = vm.get_static_field(&desc, name);
            (val as u32, (val >> 32) as u32)
        }

        AnnotationValue::Annotation(sub) => (instantiate_annotation(vm, sub), 0),

        AnnotationValue::Array(items) => {
            let mut obj_ids = Vec::new();

            for item in items {
                let (low, _) = annotation_value_to_registers(vm, item);
                obj_ids.push(low);
            }

            let arr_id = vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/Object;"),
                data: ArrayData::Object(obj_ids),
            });

            (arr_id, 0)
        }

        AnnotationValue::MethodHandle(id) => {
            let dex_files = vm.dex_files.clone();
            let object = dex_files.iter().find_map(|dex| {
                crate::interp::handle_object_for(vm, dex, crate::ir::MethodHandleId(*id)).ok()
            });
            (object.unwrap_or(0), 0)
        }
        AnnotationValue::MethodType(id) => {
            let dex_files = vm.dex_files.clone();
            let object = dex_files.iter().find_map(|dex| {
                crate::interp::type_object_for(vm, dex, crate::ir::ProtoId(*id)).ok()
            });
            (object.unwrap_or(0), 0)
        }
        AnnotationValue::Null => (0, 0),
    }
}

pub fn get_class_annotation(vm: &mut Vm, class_id: u32, ann_class_id: u32) -> u32 {
    let class_desc = match vm.heap.get(class_id) {
        Some(DalvikObject::Class(d)) => d.clone(),
        Some(DalvikObject::Instance { class_name, .. }) => class_name.to_string(),
        _ => return 0,
    };

    let req_ann_desc = match vm.heap.get(ann_class_id) {
        Some(DalvikObject::Class(d)) => d.clone(),
        Some(DalvikObject::Instance { class_name, .. }) => class_name.to_string(),
        _ => return 0,
    };

    let norm_req = normalize_name(&req_ann_desc);

    let mut target_ann = None;

    for dex in &vm.dex_files {
        if let Some(def) = dex.find_class(&class_desc) {
            for ann in &def.annotations {
                if normalize_name(&ann.type_name) == norm_req {
                    target_ann = Some(ann.clone());
                    break;
                }
            }

            break;
        }
    }

    if let Some(ann) = target_ann {
        instantiate_annotation(vm, &ann)
    } else {
        0
    }
}

pub fn get_class_annotations_array(vm: &mut Vm, class_id: u32) -> u32 {
    let class_desc = match vm.heap.get(class_id) {
        Some(DalvikObject::Class(d)) => d.clone(),
        Some(DalvikObject::Instance { class_name, .. }) => class_name.to_string(),
        _ => return 0,
    };

    let mut matching_anns = Vec::new();

    for dex in &vm.dex_files {
        if let Some(def) = dex.find_class(&class_desc) {
            for ann in &def.annotations {
                if !ann.type_name.starts_with("Ldalvik/annotation/") {
                    matching_anns.push(ann.clone());
                }
            }

            break;
        }
    }

    let mut anns = Vec::new();

    for ann in matching_anns {
        anns.push(instantiate_annotation(vm, &ann));
    }

    vm.heap.alloc(DalvikObject::Array {
        element_type: crate::vm::intern_class_name("Ljava/lang/annotation/Annotation;"),
        data: ArrayData::Object(anns),
    })
}

pub fn get_field_annotation(vm: &mut Vm, field_id: u32, ann_class_id: u32) -> u32 {
    let (fname, dclass_desc) = match vm.heap.get(field_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let name_id = fields.get(crate::vm::FIELD_NAME).copied().unwrap_or(0);
            let name = vm.heap.get_string(name_id).unwrap_or("").to_string();
            let dclass_id = fields.get(crate::vm::FIELD_DECLARING_CLASS).copied().unwrap_or(0);
            let dclass = match vm.heap.get(dclass_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };

            (name, dclass)
        }

        _ => return 0,
    };

    let req_ann_desc = match vm.heap.get(ann_class_id) {
        Some(DalvikObject::Class(d)) => d.clone(),
        Some(DalvikObject::Instance { class_name, .. }) => class_name.to_string(),
        _ => return 0,
    };

    let norm_req = normalize_name(&req_ann_desc);

    let mut target_ann = None;

    for dex in &vm.dex_files {
        if let Some(def) = dex.find_class(&dclass_desc) {
            if let Some(list) = def.field_annotations.get(&fname) {
                for ann in list {
                    if normalize_name(&ann.type_name) == norm_req {
                        target_ann = Some(ann.clone());
                        break;
                    }
                }
            }

            break;
        }
    }

    if let Some(ann) = target_ann {
        instantiate_annotation(vm, &ann)
    } else {
        0
    }
}

pub fn get_field_annotations_array(vm: &mut Vm, field_id: u32) -> u32 {
    let (fname, dclass_desc) = match vm.heap.get(field_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let name_id = fields.get(crate::vm::FIELD_NAME).copied().unwrap_or(0);
            let name = vm.heap.get_string(name_id).unwrap_or("").to_string();
            let dclass_id = fields.get(crate::vm::FIELD_DECLARING_CLASS).copied().unwrap_or(0);
            let dclass = match vm.heap.get(dclass_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };

            (name, dclass)
        }

        _ => return 0,
    };

    let mut matching_anns = Vec::new();

    for dex in &vm.dex_files {
        if let Some(def) = dex.find_class(&dclass_desc) {
            if let Some(list) = def.field_annotations.get(&fname) {
                for ann in list {
                    if !ann.type_name.starts_with("Ldalvik/annotation/") {
                        matching_anns.push(ann.clone());
                    }
                }
            }

            break;
        }
    }

    let mut anns = Vec::new();

    for ann in matching_anns {
        anns.push(instantiate_annotation(vm, &ann));
    }

    vm.heap.alloc(DalvikObject::Array {
        element_type: crate::vm::intern_class_name("Ljava/lang/annotation/Annotation;"),
        data: ArrayData::Object(anns),
    })
}

struct Executable {
    name: String,
    declaring: String,
    parameters: Vec<String>,
    return_type: Option<String>,
}

fn executable(vm: &Vm, id: u32, constructor: bool) -> Result<Executable, String> {
    let kind = if constructor { "Constructor" } else { "Method" };
    let fields = match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields,
        _ => return Err(format!("java.lang.NoSuchMethodError: {kind} receiver is not a reflection object")),
    };
    let name = if constructor {
        "<init>".to_string()
    } else {
        fields.get(crate::vm::FIELD_NAME).and_then(|&name_id| vm.heap.get_string(name_id)).filter(|name| !name.is_empty()).map(str::to_string)
            .ok_or_else(|| "java.lang.NoSuchMethodError: Method has no name".to_string())?
    };
    let declaring = fields.get(crate::vm::FIELD_DECLARING_CLASS).and_then(|&class_id| match vm.heap.get(class_id) {
        Some(DalvikObject::Class(desc)) => Some(desc.clone()),
        _ => None,
    }).ok_or_else(|| format!("java.lang.NoSuchMethodError: {kind} {name} has no declaring class"))?;
    let parameter_types = fields.get(crate::vm::FIELD_PARAMETER_TYPES).copied()
        .ok_or_else(|| format!("java.lang.NoSuchMethodError: {kind} {declaring}->{name} has no parameter types"))?;
    let parameters = match vm.heap.get(parameter_types) {
        Some(DalvikObject::Array { data: ArrayData::Object(elems), .. }) => elems.iter().map(|&class_id| match vm.heap.get(class_id) {
            Some(DalvikObject::Class(desc)) => Ok(desc.clone()),
            _ => Err(format!("java.lang.NoSuchMethodError: {kind} {declaring}->{name} parameter type is not a Class")),
        }).collect::<Result<Vec<_>, _>>()?,
        _ => return Err(format!("java.lang.NoSuchMethodError: {kind} {declaring}->{name} parameter types are not an array")),
    };
    let return_type = if constructor {
        None
    } else {
        Some(fields.get("returnType").and_then(|&class_id| match vm.heap.get(class_id) {
            Some(DalvikObject::Class(desc)) => Some(desc.clone()),
            _ => None,
        }).ok_or_else(|| format!("java.lang.NoSuchMethodError: Method {declaring}->{name} has no return type"))?)
    };
    Ok(Executable { name, declaring, parameters, return_type })
}

fn executable_annotations(vm: &Vm, id: u32, constructor: bool) -> Result<(Vec<EncodedAnnotation>, Vec<Vec<EncodedAnnotation>>), String> {
    let exe = executable(vm, id, constructor)?;
    let mut class_in_dex = false;
    let mut declared_constructor = false;
    for dex in &vm.dex_files {
        let Some(def) = dex.find_class(&exe.declaring) else { continue };
        class_in_dex = true;
        for method in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
            let Some((_, name, proto)) = dex.get_method(method.method_idx) else { continue };
            if name == "<init>" {
                declared_constructor = true;
            }
            let parameters: Vec<String> = proto.parameters.iter().map(|&idx| dex.get_type_name(idx as u32).unwrap_or("").to_string()).collect();
            let return_type = dex.get_type_name(proto.return_type_idx).unwrap_or("");
            if name == exe.name && parameters == exe.parameters
                && exe.return_type.as_deref().is_none_or(|want| want == return_type) {
                let annotations = def.method_annotations.get(&method.method_idx).cloned().unwrap_or_default();
                let mut parameter_annotations = def.parameter_annotations.get(&method.method_idx).cloned()
                    .unwrap_or_else(|| vec![Vec::new(); exe.parameters.len()]);
                if parameter_annotations.len() > exe.parameters.len() {
                    return Err(format!(
                        "java.lang.NoSuchMethodError: {}->{}{} has {} parameter annotation lists for {} parameters",
                        exe.declaring, exe.name, exe.parameters.concat(), parameter_annotations.len(), exe.parameters.len()
                    ));
                }
                parameter_annotations.resize_with(exe.parameters.len(), Vec::new);
                return Ok((annotations, parameter_annotations));
            }
        }
        break;
    }
    let signature = format!("({}){}", exe.parameters.concat(), exe.return_type.as_deref().unwrap_or("V"));
    let native = crate::vm::native_method_overloads(&normalize_name(&exe.declaring), &exe.name)
        .is_some_and(|(_, overloads)| overloads.contains(&signature.as_str()));
    if !class_in_dex || native || (constructor && !declared_constructor && exe.parameters.is_empty()) {
        return Ok((Vec::new(), vec![Vec::new(); exe.parameters.len()]));
    }
    Err(format!("java.lang.NoSuchMethodError: {}->{}{} is not declared", exe.declaring, exe.name, signature))
}

fn annotations_array(vm: &mut Vm, annotations: &[EncodedAnnotation]) -> u32 {
    let anns = annotations.iter()
        .filter(|ann| !ann.type_name.starts_with("Ldalvik/annotation/"))
        .map(|ann| instantiate_annotation(vm, ann))
        .collect();
    vm.heap.alloc(DalvikObject::Array {
        element_type: crate::vm::intern_class_name("Ljava/lang/annotation/Annotation;"),
        data: ArrayData::Object(anns),
    })
}

pub fn get_executable_annotation(vm: &mut Vm, id: u32, ann_class_id: u32, constructor: bool) -> Result<u32, String> {
    let req_ann_desc = match vm.heap.get(ann_class_id) {
        Some(DalvikObject::Class(desc)) => desc.clone(),
        Some(DalvikObject::Instance { class_name, .. }) => class_name.to_string(),
        _ => return Err("java.lang.NullPointerException: annotation class is null".to_string()),
    };
    let (annotations, _) = executable_annotations(vm, id, constructor)?;
    let norm_req = normalize_name(&req_ann_desc);
    Ok(annotations.iter().find(|ann| normalize_name(&ann.type_name) == norm_req)
        .map(|ann| instantiate_annotation(vm, ann)).unwrap_or(0))
}

pub fn get_executable_annotations_array(vm: &mut Vm, id: u32, constructor: bool) -> Result<u32, String> {
    let (annotations, _) = executable_annotations(vm, id, constructor)?;
    Ok(annotations_array(vm, &annotations))
}

pub fn get_parameter_annotations_array(vm: &mut Vm, id: u32, constructor: bool) -> Result<u32, String> {
    let (_, parameter_annotations) = executable_annotations(vm, id, constructor)?;
    let inner = parameter_annotations.iter().map(|list| annotations_array(vm, list)).collect();
    Ok(vm.heap.alloc(DalvikObject::Array {
        element_type: crate::vm::intern_class_name("[Ljava/lang/annotation/Annotation;"),
        data: ArrayData::Object(inner),
    }))
}

pub fn sig_to_type_name(sig: &str) -> String {
    let mut res = String::new();
    let bytes = sig.as_bytes();
    let mut i = 0;
    let mut in_type_args = 0;

    while i < bytes.len() {
        let ch = bytes[i];
        if ch == b'L' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != b'<' && bytes[j] != b';' && bytes[j] != b',' && bytes[j] != b'>' {
                j += 1;
            }
            if let Ok(part) = std::str::from_utf8(&bytes[i + 1..j]) {
                res.push_str(&part.replace('/', "."));
            }

            i = j;
        } else if ch == b'<' {
            in_type_args += 1;
            res.push('<');
            i += 1;
        } else if ch == b'>' {
            in_type_args -= 1;
            res.push('>');
            i += 1;

            if i < bytes.len() && bytes[i] == b';' {
                i += 1;
            }
        } else if ch == b';' {
            i += 1;
            if in_type_args > 0 && i < bytes.len() && bytes[i] != b'>' {
                res.push_str(", ");
            }
        } else {
            res.push(ch as char);
            i += 1;
        }
    }

    res
}

pub fn get_field_signature(def: &crate::dex::ClassDef, fname: &str) -> Option<String> {
    if let Some(list) = def.field_annotations.get(fname) {
        for ann in list {
            if ann.type_name == "Ldalvik/annotation/Signature;"
                && let Some(AnnotationValue::Array(items)) = ann.elements.get("value") {
                let mut s = String::new();

                for item in items {
                    if let AnnotationValue::String(part) = item {
                        s.push_str(part);
                    }
                }

                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
    }

    None
}
