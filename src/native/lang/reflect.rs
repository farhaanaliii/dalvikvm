use crate::interp::execute_method_inner;
use crate::native::call::NativeCall;
use crate::vm::{ArrayData, DalvikObject, Vm};
use crate::native::common::{clean_class_name, field_u32};

// Structural equality/hash/name for reflect Type graphs, matching
// JDK ParameterizedType/TypeVariable/WildcardType/GenericArrayType
// contracts so equal generic types compare equal as map keys.
fn type_class_name(vm: &Vm, id: u32) -> String {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { class_name, .. }) => class_name.to_string(),
        Some(DalvikObject::Class(_)) => "Ljava/lang/Class;".to_string(),
        _ => String::new(),
    }
}

fn type_array_elems(vm: &Vm, id: u32) -> Vec<u32> {
    match vm.heap.get(id) {
        Some(DalvikObject::Array { data: ArrayData::Object(elems), .. }) => elems.clone(),
        _ => Vec::new(),
    }
}

fn type_equals(vm: &Vm, a: u32, b: u32) -> bool {
    if a == b {
        return true;
    }
    if a == 0 || b == 0 {
        return false;
    }
    let class_a = type_class_name(vm, a);
    if class_a != type_class_name(vm, b) {
        return false;
    }
    match class_a.as_str() {
        "Ljava/lang/reflect/ParameterizedType;" => {
            field_u32(vm, a, "rawType") == field_u32(vm, b, "rawType")
                && type_equals(vm, field_u32(vm, a, "ownerType"), field_u32(vm, b, "ownerType"))
                && type_array_elems(vm, field_u32(vm, a, "actualTypeArguments"))
                    .iter()
                    .zip(type_array_elems(vm, field_u32(vm, b, "actualTypeArguments")).iter())
                    .all(|(&x, &y)| type_equals(vm, x, y))
                && type_array_elems(vm, field_u32(vm, a, "actualTypeArguments")).len()
                    == type_array_elems(vm, field_u32(vm, b, "actualTypeArguments")).len()
        }
        "Ljava/lang/reflect/TypeVariable;" => {
            let name_a = vm.heap.get_string(field_u32(vm, a, crate::vm::FIELD_NAME)).unwrap_or("");
            let name_b = vm.heap.get_string(field_u32(vm, b, crate::vm::FIELD_NAME)).unwrap_or("");
            let decl_a = field_u32(vm, a, "genericDeclaration");
            let decl_b = field_u32(vm, b, "genericDeclaration");
            name_a == name_b && !name_a.is_empty() && (decl_a == 0 || decl_b == 0 || decl_a == decl_b)
        }
        "Ljava/lang/reflect/WildcardType;" => {
            let bounds_eq = |field: &str| {
                let ea = type_array_elems(vm, field_u32(vm, a, field));
                let eb = type_array_elems(vm, field_u32(vm, b, field));
                ea.len() == eb.len() && ea.iter().zip(eb.iter()).all(|(&x, &y)| type_equals(vm, x, y))
            };
            bounds_eq("upperBounds") && bounds_eq("lowerBounds")
        }
        "Ljava/lang/reflect/GenericArrayType;" => {
            type_equals(vm, field_u32(vm, a, "genericComponentType"), field_u32(vm, b, "genericComponentType"))
        }
        _ => false,
    }
}

fn type_hash(vm: &Vm, id: u32) -> u32 {
    if id == 0 {
        return 0;
    }
    match type_class_name(vm, id).as_str() {
        "Ljava/lang/reflect/ParameterizedType;" => {
            let args_hash = type_array_elems(vm, field_u32(vm, id, "actualTypeArguments"))
                .iter()
                .fold(0u32, |acc, &arg| acc ^ type_hash(vm, arg));
            args_hash ^ field_u32(vm, id, "rawType") ^ type_hash(vm, field_u32(vm, id, "ownerType"))
        }
        "Ljava/lang/reflect/TypeVariable;" => {
            vm.heap.get_string(field_u32(vm, id, crate::vm::FIELD_NAME))
                .map(|s| s.bytes().fold(0u32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u32)))
                .unwrap_or(0)
        }
        "Ljava/lang/reflect/WildcardType;" => {
            let bounds_hash = |field: &str| type_array_elems(vm, field_u32(vm, id, field))
                .iter()
                .fold(0u32, |acc, &arg| acc ^ type_hash(vm, arg));
            bounds_hash("upperBounds") ^ bounds_hash("lowerBounds")
        }
        "Ljava/lang/reflect/GenericArrayType;" => type_hash(vm, field_u32(vm, id, "genericComponentType")),
        _ => id,
    }
}

fn type_name_of(vm: &Vm, id: u32) -> String {
    match vm.heap.get(id) {
        Some(DalvikObject::Class(desc)) => {
            let clean = clean_class_name(desc);
            match clean {
                "Z" => "boolean".to_string(),
                "B" => "byte".to_string(),
                "C" => "char".to_string(),
                "S" => "short".to_string(),
                "I" => "int".to_string(),
                "J" => "long".to_string(),
                "F" => "float".to_string(),
                "D" => "double".to_string(),
                "V" => "void".to_string(),
                _ if desc.starts_with('[') => {
                    let dims = desc.bytes().take_while(|&b| b == b'[').count();
                    let elem = clean_class_name(&desc[dims..]);
                    let elem_name = match elem {
                        "Z" => "boolean".to_string(),
                        "B" => "byte".to_string(),
                        "C" => "char".to_string(),
                        "S" => "short".to_string(),
                        "I" => "int".to_string(),
                        "J" => "long".to_string(),
                        "F" => "float".to_string(),
                        "D" => "double".to_string(),
                        _ => elem.replace('/', "."),
                    };
                    format!("{}{}", elem_name, "[]".repeat(dims))
                }
                _ => clean.replace('/', "."),
            }
        }
        Some(DalvikObject::Instance { class_name, fields, .. }) => match &**class_name {
            "Ljava/lang/reflect/ParameterizedType;" => {
                let raw = type_name_of(vm, field_u32(vm, id, "rawType"));
                let args: Vec<String> = type_array_elems(vm, field_u32(vm, id, "actualTypeArguments"))
                    .iter()
                    .map(|&arg| type_name_of(vm, arg))
                    .collect();
                if args.is_empty() {
                    raw
                } else {
                    format!("{}<{}>", raw, args.join(", "))
                }
            }
            "Ljava/lang/reflect/TypeVariable;" => {
                vm.heap.get_string(field_u32(vm, id, crate::vm::FIELD_NAME)).unwrap_or("").to_string()
            }
            "Ljava/lang/reflect/WildcardType;" => {
                let lower = type_array_elems(vm, field_u32(vm, id, "lowerBounds"));
                if let Some(&bound) = lower.first() {
                    return format!("? super {}", type_name_of(vm, bound));
                }
                let upper = type_array_elems(vm, field_u32(vm, id, "upperBounds"));
                match upper.first() {
                    Some(&bound) if type_name_of(vm, bound) != "java.lang.Object" => {
                        format!("? extends {}", type_name_of(vm, bound))
                    }
                    _ => "?".to_string(),
                }
            }
            "Ljava/lang/reflect/GenericArrayType;" => {
                format!("{}[]", type_name_of(vm, field_u32(vm, id, "genericComponentType")))
            }
            _ => {
                let _ = fields;
                clean_class_name(class_name).replace('/', ".")
            }
        },
        _ => "java.lang.Object".to_string(),
    }
}

fn alloc_reflect_array(vm: &mut Vm, elem_type: &str, dims: &[i32]) -> u32 {
    let length = dims[0] as usize;

    if dims.len() == 1 {
        let data = match elem_type {
            "Z" => ArrayData::Boolean(vec![0; length]),
            "B" => ArrayData::Byte(vec![0; length]),
            "C" => ArrayData::Char(vec![0; length]),
            "S" => ArrayData::Short(vec![0; length]),
            "I" => ArrayData::Int(vec![0; length]),
            "J" => ArrayData::Long(vec![0; length]),
            "F" => ArrayData::Float(vec![0.0; length]),
            "D" => ArrayData::Double(vec![0.0; length]),
            _ => ArrayData::Object(vec![0; length]),
        };

        return vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name(elem_type), data });
    }

    let sub_elem_type = format!("{}{}", "[".repeat(dims.len() - 1), elem_type);
    let mut slots = Vec::with_capacity(length);

    for _ in 0..length {
        slots.push(alloc_reflect_array(vm, elem_type, &dims[1..]));
    }

    vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name(&sub_elem_type), data: ArrayData::Object(slots) })
}

// Method.invoke wraps any target exception in
// InvocationTargetException with the original as cause. The live
// caught exception is reused as cause when it matches the error
// text; otherwise the cause is materialized from the error text.
fn wrap_invocation_target(vm: &mut Vm, err: String) -> String {
    let first = err.lines().next().unwrap_or("").trim().to_string();
    let (class_name, message) = match first.split_once(':') {
        Some((c, m)) if c.contains('.') => (c.trim().to_string(), m.trim().to_string()),
        _ if first.contains('.') => (first.clone(), String::new()),
        _ => ("java.lang.RuntimeException".to_string(), first.clone()),
    };
    let cause_desc = format!("L{};", class_name.replace('.', "/"));
    let cause_id = match vm.caught_exception {
        Some(id) if matches!(vm.heap.get(id), Some(DalvikObject::Instance { class_name, .. }) if *class_name == cause_desc.as_str()) => id,
        _ => {
            let mut fields = crate::hash::InternalMap::default();
            if !message.is_empty() {
                let msg_id = vm.heap.alloc_string(&message);
                fields.insert(crate::vm::FIELD_DETAIL_MESSAGE.to_string(), msg_id);
            }
            vm.alloc_instance(&cause_desc, fields.into())
        }
    };
    let mut fields = crate::hash::InternalMap::default();
    fields.insert("cause".to_string(), cause_id);
    fields.insert("target".to_string(), cause_id);
    let wrapper_id = vm.alloc_instance("Ljava/lang/reflect/InvocationTargetException;", fields.into());
    vm.caught_exception = Some(wrapper_id);
    "java.lang.reflect.InvocationTargetException".to_string()
}

pub(crate) fn field_info(vm: &Vm, field_id: u32) -> (String, String, String, u32) {
    match vm.heap.get(field_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let name = fields
                .get(crate::vm::FIELD_NAME)
                .and_then(|&id| vm.heap.get_string(id))
                .unwrap_or("")
                .to_string();
            let dclass_id = fields.get(crate::vm::FIELD_DECLARING_CLASS).copied().unwrap_or(0);
            let dclass = match vm.heap.get(dclass_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };

            let type_id = fields.get("type").copied().unwrap_or(0);
            let type_desc = match vm.heap.get(type_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };

            let mods = fields.get(crate::vm::FIELD_MODIFIERS).copied().unwrap_or(0);
            (name, dclass, type_desc, mods)
        }

        _ => (String::new(), String::new(), String::new(), 0),
    }
}

fn protected_native_access(vm: &Vm, fname: &str, dclass: &str, obj_id: u32) -> bool {
    if !super::is_protected_native_field(fname) {
        return false;
    }

    if obj_id != 0 {
        return match vm.heap.get(obj_id) {
            Some(DalvikObject::Instance { class_name, .. }) => !super::class_defined_in_dex(vm, class_name),
            _ => true,
        };
    }

    !super::class_defined_in_dex(vm, dclass)
}

pub(crate) fn read_field_val(vm: &mut Vm, obj_id: u32, fname: &str, dclass: &str, mods: u32) -> (u32, u32) {
    let is_static = (mods & 0x0008) != 0 || obj_id == 0;
    if is_static {
        let val = vm.get_static_field(dclass, fname);
        (val as u32, (val >> 32) as u32)
    } else {
        vm.attach_layout(obj_id);
        match vm.heap.get(obj_id) {
            Some(DalvikObject::Instance { class_name, fields }) => {
                let mut low = 0;
                let mut high_slot = 0;
                let mut slot_found = false;

                if let Some(layout) = vm.class_field_layouts.get(&**class_name) {
                    let key = format!("{}#{}", dclass, fname);

                    if let Some(&slot) = layout.get(&key) {
                        low = vm.heap.get_slot(obj_id, slot as usize).unwrap_or(0);
                        high_slot = vm.heap.get_slot(obj_id, slot as usize + 1).unwrap_or(0);
                        slot_found = true;
                    }
                }

                if !slot_found && let Some(&v) = fields.get(fname) {
                    low = v;
                }

                let high = if slot_found { high_slot } else { fields.get(&format!("{}_high", fname)).copied().unwrap_or(0) };
                (low, high)
            }

            _ => (0, 0),
        }
    }
}

fn wrapper_prim(vm: &Vm, val_id: u32) -> Option<char> {
    match vm.heap.get(val_id) {
        Some(DalvikObject::Instance { class_name, .. }) => match &**class_name {
            "Ljava/lang/Boolean;" => Some('Z'),
            "Ljava/lang/Byte;" => Some('B'),
            "Ljava/lang/Character;" => Some('C'),
            "Ljava/lang/Short;" => Some('S'),
            "Ljava/lang/Integer;" => Some('I'),
            "Ljava/lang/Long;" => Some('J'),
            "Ljava/lang/Float;" => Some('F'),
            "Ljava/lang/Double;" => Some('D'),
            _ => None,
        },

        _ => None,
    }
}

fn param_descs_of(vm: &Vm, executable_id: u32) -> Vec<String> {
    let arr_id = match vm.heap.get(executable_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_PARAMETER_TYPES).copied().unwrap_or(0),
        _ => 0,
    };

    match vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data: ArrayData::Object(elems), .. }) => elems.iter().map(|&cid| match vm.heap.get(cid) {
            Some(DalvikObject::Class(d)) => d.clone(),
            _ => "Ljava/lang/Object;".to_string(),
        }).collect(),

        _ => Vec::new(),
    }
}

fn return_desc_of(vm: &Vm, method_id: u32) -> String {
    let ret_id = match vm.heap.get(method_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("returnType").copied().unwrap_or(0),
        _ => 0,
    };

    match vm.heap.get(ret_id) {
        Some(DalvikObject::Class(d)) => d.clone(),
        _ => "V".to_string(),
    }
}

fn unbox_args(vm: &Vm, param_descs: &[String], args: &[u32]) -> Result<Vec<u32>, String> {
    if args.len() != param_descs.len() {
        return Err(format!(
            "java.lang.IllegalArgumentException: wrong number of arguments: {} expected but {} given",
            param_descs.len(),
            args.len()
        ));
    }

    let mut out = Vec::with_capacity(args.len());

    for (i, &a) in args.iter().enumerate() {
        let d = match param_descs.get(i) {
            Some(d) => d.as_str(),

            None => {
                out.push(a);
                continue;
            }
        };

        if d.len() != 1 {
            out.push(a);
            continue;
        }

        let target = d.chars().next().unwrap_or('V');
        if a == 0 {
            return Err("java.lang.IllegalArgumentException".to_string());
        }
        let (from, v, vh) = match vm.heap.get(a) {
            Some(DalvikObject::Instance { class_name, fields }) => {
                let from = match &**class_name {
                    "Ljava/lang/Boolean;" => 'Z',
                    "Ljava/lang/Byte;" => 'B',
                    "Ljava/lang/Character;" => 'C',
                    "Ljava/lang/Short;" => 'S',
                    "Ljava/lang/Integer;" => 'I',
                    "Ljava/lang/Long;" => 'J',
                    "Ljava/lang/Float;" => 'F',
                    "Ljava/lang/Double;" => 'D',
                    _ => return Err("java.lang.IllegalArgumentException".to_string()),
                };

                (from, fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0), fields.get(crate::vm::FIELD_VALUE_HIGH).copied().unwrap_or(0))
            }

            _ => return Err("java.lang.IllegalArgumentException".to_string()),
        };

        if !prim_widens_to(from, target) {
            return Err("java.lang.IllegalArgumentException".to_string());
        }
        let long_val: i64 = ((vh as u64) << 32 | v as u64) as i64;

        match target {
            'Z' => out.push(v & 1),
            'B' => out.push(v as i8 as i32 as u32),
            'C' => out.push(v & 0xffff),
            'S' => out.push(v as i16 as i32 as u32),
            'I' => out.push(v),

            'J' => {
                let val: i64 = match from {
                    'B' => v as i8 as i64,
                    'S' => v as i16 as i64,
                    'C' => (v & 0xffff) as i64,
                    'I' => v as i32 as i64,
                    'J' => long_val,
                    _ => return Err("java.lang.IllegalArgumentException".to_string()),
                };

                out.push(val as u32);
                out.push((val >> 32) as u32);
            }

            'F' => {
                let fval: f32 = match from {
                    'B' => v as i8 as f32,
                    'S' => v as i16 as f32,
                    'C' => (v & 0xffff) as f32,
                    'I' => v as i32 as f32,
                    'J' => long_val as f32,
                    'F' => f32::from_bits(v),
                    _ => return Err("java.lang.IllegalArgumentException".to_string()),
                };

                out.push(fval.to_bits());
            }

            'D' => {
                let dval: f64 = match from {
                    'B' => v as i8 as f64,
                    'S' => v as i16 as f64,
                    'C' => (v & 0xffff) as f64,
                    'I' => v as i32 as f64,
                    'J' => long_val as f64,
                    'F' => f32::from_bits(v) as f64,
                    'D' => f64::from_bits(long_val as u64),
                    _ => return Err("java.lang.IllegalArgumentException".to_string()),
                };

                let bits = dval.to_bits();
                out.push(bits as u32);
                out.push((bits >> 32) as u32);
            }

            _ => return Err("java.lang.IllegalArgumentException".to_string()),
        }
    }

    Ok(out)
}

fn box_result(vm: &mut Vm, ret_desc: &str, raw: u64) -> u64 {
    let class_name = match ret_desc {
        "Z" => "Ljava/lang/Boolean;",
        "B" => "Ljava/lang/Byte;",
        "C" => "Ljava/lang/Character;",
        "S" => "Ljava/lang/Short;",
        "I" => "Ljava/lang/Integer;",
        "F" => "Ljava/lang/Float;",
        "J" => "Ljava/lang/Long;",
        "D" => "Ljava/lang/Double;",
        _ => return raw,
    };

    let low = match ret_desc {
        "Z" => (raw as u32) & 1,
        "B" => (raw as u32 as i8 as u8) as u32,
        "S" => (raw as u32 as i16 as u16) as u32,
        "C" => (raw as u32) as u16 as u32,
        _ => raw as u32,
    };

    let mut f = crate::hash::InternalMap::default();
    f.insert(crate::vm::FIELD_VALUE.to_string(), low);

    if ret_desc == "J" || ret_desc == "D" {
        f.insert(crate::vm::FIELD_VALUE_HIGH.to_string(), (raw >> 32) as u32);
    }

    let boxed = vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name(class_name), fields: f.into() });
    boxed as u64
}

fn prim_widens_to(from: char, to: char) -> bool {
    if from == to {
        return true;
    }
    matches!(
        (from, to),
        ('B', 'S') | ('B', 'I') | ('B', 'J') | ('B', 'F') | ('B', 'D')
            | ('S', 'I') | ('S', 'J') | ('S', 'F') | ('S', 'D')
            | ('C', 'I') | ('C', 'J') | ('C', 'F') | ('C', 'D')
            | ('I', 'J') | ('I', 'F') | ('I', 'D')
            | ('J', 'F') | ('J', 'D')
            | ('F', 'D')
    )
}

fn prim_of_desc(desc: &str) -> Option<char> {
    match desc {
        "Z" | "boolean" => Some('Z'),
        "B" | "byte" => Some('B'),
        "C" | "char" => Some('C'),
        "S" | "short" => Some('S'),
        "I" | "int" => Some('I'),
        "J" | "long" => Some('J'),
        "F" | "float" => Some('F'),
        "D" | "double" => Some('D'),
        _ => None,
    }
}

fn prim_convert(from: char, to: char, low: u32, high: u32) -> Option<(u32, u32, bool)> {
    if !prim_widens_to(from, to) {
        return None;
    }

    let long_val: i64 = ((high as u64) << 32 | low as u64) as i64;
    let result = match to {
        'Z' => (low & 1, 0, false),
        'B' => (low as i8 as i32 as u32, 0, false),
        'C' => (low & 0xffff, 0, false),
        'S' => (low as i16 as i32 as u32, 0, false),
        'I' => (match from {
            'B' => low as i8 as i32 as u32,
            'S' => low as i16 as i32 as u32,
            'C' => low & 0xffff,
            _ => low,
        }, 0, false),

        'J' => {
            let val: i64 = match from {
                'B' => low as i8 as i64,
                'S' => low as i16 as i64,
                'C' => (low & 0xffff) as i64,
                'I' => low as i32 as i64,
                'J' => long_val,
                _ => return None,
            };

            (val as u32, (val >> 32) as u32, true)
        }

        'F' => {
            let val: f32 = match from {
                'B' => low as i8 as f32,
                'S' => low as i16 as f32,
                'C' => (low & 0xffff) as f32,
                'I' => low as i32 as f32,
                'J' => long_val as f32,
                'F' => f32::from_bits(low),
                _ => return None,
            };

            (val.to_bits(), 0, false)
        }

        'D' => {
            let val: f64 = match from {
                'B' => low as i8 as f64,
                'S' => low as i16 as f64,
                'C' => (low & 0xffff) as f64,
                'I' => low as i32 as f64,
                'J' => long_val as f64,
                'F' => f32::from_bits(low) as f64,
                'D' => f64::from_bits(long_val as u64),
                _ => return None,
            };

            let bits = val.to_bits();
            (bits as u32, (bits >> 32) as u32, true)
        }

        _ => return None,
    };

    Some(result)
}

fn is_assignable_desc(vm: &Vm, actual: &str, target: &str) -> bool {
    if actual == target || target == "Ljava/lang/Object;" {
        return true;
    }

    if let Some(t_comp) = target.strip_prefix('[') {
        let Some(a_comp) = actual.strip_prefix('[') else {
            return false;
        };

        if prim_of_desc(a_comp).is_some() || prim_of_desc(t_comp).is_some() {
            return a_comp == t_comp;
        }

        return is_assignable_desc(vm, a_comp, t_comp);
    }

    if actual.starts_with('[') {
        return matches!(target, "Ljava/lang/Cloneable;" | "Ljava/io/Serializable;");
    }

    if crate::interp::is_type_compatible(vm, actual, target) {
        return true;
    }

    let target_clean = clean_class_name(target).to_string();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut frontier: Vec<String> = vec![clean_class_name(actual).to_string()];
    let mut reached_object = false;

    while let Some(cur) = frontier.pop() {
        if cur == target_clean {
            return true;
        }

        if !seen.insert(cur.clone()) {
            continue;
        }

        if cur == "java/lang/Object" {
            reached_object = true;
            continue;
        }

        let desc = format!("L{};", cur);
        for dex in &vm.dex_files {
            if let Some(def) = dex.find_class(&desc) {
                if def.superclass_idx != u32::MAX
                    && let Some(super_name) = dex.get_type_name(def.superclass_idx) {
                    frontier.push(clean_class_name(super_name).to_string());
                }

                for &iface_idx in &def.interfaces {
                    if let Some(iface_name) = dex.get_type_name(iface_idx as u32) {
                        frontier.push(clean_class_name(iface_name).to_string());
                    }
                }

                break;
            }
        }

        for parent in crate::native::common::native_parents(&cur) {
            frontier.push(parent.to_string());
        }
    }

    !reached_object
}

fn check_field_receiver(vm: &Vm, dclass: &str, mods: u32, obj_id: u32) -> Option<String> {
    if (mods & 0x0008) != 0 {
        return None;
    }

    if obj_id == 0 {
        return Some("java.lang.NullPointerException".to_string());
    }

    let actual = value_class_desc(vm, obj_id);
    if actual.is_empty() || dclass.is_empty() {
        return Some(format!(
            "java.lang.IllegalArgumentException: Can not set {} field on {}",
            dclass, actual
        ));
    }

    if is_assignable_desc(vm, &actual, dclass) {
        None
    } else {
        Some(format!(
            "java.lang.IllegalArgumentException: Can not set {} field on {}",
            dclass, actual
        ))
    }
}

fn set_accessible_flag(ctx: &mut NativeCall) {
    let this_id = ctx.this();
    let flag = ctx.arg(1);

    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
        fields.insert("accessible".to_string(), flag & 1);
    }
}

fn accessible_flag(ctx: &NativeCall) -> u64 {
    let this_id = ctx.this();

    match ctx.vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("accessible").copied().unwrap_or(0) as u64 & 1,
        _ => 0,
    }
}

fn value_class_desc(vm: &Vm, val_id: u32) -> String {
    match vm.heap.get(val_id) {
        Some(DalvikObject::Instance { class_name, .. }) => class_name.to_string(),
        Some(DalvikObject::String(_)) => "Ljava/lang/String;".to_string(),
        Some(DalvikObject::Class(_)) => "Ljava/lang/Class;".to_string(),
        Some(DalvikObject::Array { element_type, .. }) => format!("[{}", element_type),
        _ => String::new(),
    }
}

fn validate_field_set(vm: &Vm, ftype: &str, val_id: u32) -> Option<String> {
    if let Some(target) = prim_of_desc(ftype) {
        if val_id == 0 {
            return Some(format!("java.lang.IllegalArgumentException: Can not set {} field to null", ftype));
        }

        return match wrapper_prim(vm, val_id) {
            Some(from) if prim_widens_to(from, target) => None,
            _ => Some(format!("java.lang.IllegalArgumentException: Can not set {} field to {}", ftype, value_class_desc(vm, val_id))),
        };
    }

    if (ftype.starts_with('L') || ftype.starts_with('[')) && val_id != 0 {
        let cur = value_class_desc(vm, val_id);
        if cur.is_empty() || !is_assignable_desc(vm, &cur, ftype) {
            return Some(format!("java.lang.IllegalArgumentException: Can not set {} field to {}", ftype, cur));
        }
    }

    None
}

pub(crate) struct FieldWrite<'a> {
    pub(crate) obj_id: u32,
    pub(crate) fname: &'a str,
    pub(crate) dclass: &'a str,
    pub(crate) mods: u32,
    pub(crate) low: u32,
    pub(crate) high: u32,
    pub(crate) is_wide: bool,
}

pub(crate) fn write_field_val(vm: &mut Vm, write: FieldWrite<'_>) {
    let FieldWrite { obj_id, fname, dclass, mods, low, high, is_wide } = write;
    let is_static = (mods & 0x0008) != 0 || obj_id == 0;
    if is_static {
        let val = (low as u64) | ((high as u64) << 32);
        vm.set_static_field(dclass, fname, val);
    } else {
        vm.attach_layout(obj_id);
        let class_name = match vm.heap.get(obj_id) {
            Some(DalvikObject::Instance { class_name, .. }) => Some(*class_name),
            _ => None,
        };

        let mut slot_found = false;
        if let Some(cname) = class_name {
            let slot_class = if dclass.is_empty() { cname } else { dclass };
            if let Some(slot) = vm.get_or_compute_field_slot(slot_class, fname) {
                vm.heap.set_slot(obj_id, slot as usize, low);
                if is_wide {
                    vm.heap.set_slot(obj_id, slot as usize + 1, high);
                }

                slot_found = true;
            }
        }

        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(obj_id) {
            fields.remove_extra(fname);
            fields.remove_extra(&format!("{}_high", fname));

            if !slot_found {
                fields.insert(fname.to_string(), low);
                if is_wide {
                    fields.insert(format!("{}_high", fname), high);
                }
            }
        }
    }
}

// Modifier bits in Modifier.toString order, with the isX method that
// tests each bit. One table drives both, so masks cannot drift
// between the predicate arms and toString.
const MODIFIERS: &[(&str, u32, &str)] = &[
    ("isPublic", 0x0001, "public"),
    ("isProtected", 0x0004, "protected"),
    ("isPrivate", 0x0002, "private"),
    ("isAbstract", 0x0400, "abstract"),
    ("isStatic", 0x0008, "static"),
    ("isFinal", 0x0010, "final"),
    ("isTransient", 0x0080, "transient"),
    ("isVolatile", 0x0040, "volatile"),
    ("isSynchronized", 0x0020, "synchronized"),
    ("isNative", 0x0100, "native"),
    ("isStrict", 0x0800, "strictfp"),
    ("isInterface", 0x0200, "interface"),
];

fn field_access(ctx: &NativeCall, obj_id: u32) -> Result<(String, String, String, u32), String> {
    let (fname, dclass, type_desc, mods) = field_info(ctx.vm, ctx.this());
    if protected_native_access(ctx.vm, &fname, &dclass, obj_id) {
        return Err(format!("java.lang.IllegalAccessException: field {} is native state", fname));
    }

    if let Some(err) = check_field_receiver(ctx.vm, &dclass, mods, obj_id) {
        return Err(err);
    }

    Ok((fname, dclass, type_desc, mods))
}

fn field_read(ctx: &mut NativeCall, obj_id: u32) -> Result<(String, u32, u32), String> {
    let (fname, dclass, type_desc, mods) = field_access(ctx, obj_id)?;
    let (low, high) = read_field_val(ctx.vm, obj_id, &fname, &dclass, mods);

    Ok((type_desc, low, high))
}

// Box a primitive field value for Field.get. Unlike box_result this
// keeps the stored boolean word as-is, matching the previous arms.
fn box_field_value(vm: &mut Vm, type_desc: &str, low: u32, high: u32) -> u64 {
    let (class_name, value, wide) = match type_desc {
        "Z" | "boolean" => ("Ljava/lang/Boolean;", low, false),
        "B" | "byte" => ("Ljava/lang/Byte;", (low as i8 as u8) as u32, false),
        "S" | "short" => ("Ljava/lang/Short;", (low as i16 as u16) as u32, false),
        "C" | "char" => ("Ljava/lang/Character;", (low as u16) as u32, false),
        "I" | "int" => ("Ljava/lang/Integer;", low, false),
        "J" | "long" => ("Ljava/lang/Long;", low, true),
        "F" | "float" => ("Ljava/lang/Float;", low, false),
        "D" | "double" => ("Ljava/lang/Double;", low, true),
        _ => return low as u64,
    };

    let mut f = crate::hash::InternalMap::default();
    f.insert(crate::vm::FIELD_VALUE.to_string(), value);
    if wide {
        f.insert(crate::vm::FIELD_VALUE_HIGH.to_string(), high);
    }

    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name(class_name), fields: f.into() }) as u64
}

pub fn invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    let clean = clean_class_name(ctx.class);
    if clean == "java/lang/reflect/Modifier" {
        let m = ctx.arg(0);
        if ctx.method == crate::vm::METHOD_TO_STRING {
            let parts: Vec<&str> = MODIFIERS.iter().filter(|(_, mask, _)| m & mask != 0).map(|(_, _, name)| *name).collect();
            let id = ctx.vm.heap.alloc_string(&parts.join(" "));
            return Some(ctx.ok_val(id as u64));
        }

        if let Some((_, mask, _)) = MODIFIERS.iter().find(|(method, _, _)| *method == ctx.method) {
            return Some(ctx.ok_bool(m & mask != 0));
        }
    }

    match (clean, ctx.method) {
        ("java/lang/reflect/Array", "newInstance") => {
            let comp_type_id = ctx.arg(0);
            if comp_type_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let comp_type_name = match ctx.vm.heap.get(comp_type_id) {
                Some(DalvikObject::Class(name)) => name.clone(),
                _ => return Some(Err("java.lang.IllegalArgumentException: component type is not a class".to_string())),
            };

            if comp_type_name == "V" || comp_type_name == "void" {
                return Some(Err("java.lang.IllegalArgumentException: component type is void".to_string()));
            }

            let elem_type = match comp_type_name.as_str() {
                "boolean" => "Z".to_string(),
                "byte" => "B".to_string(),
                "char" => "C".to_string(),
                "short" => "S".to_string(),
                "int" => "I".to_string(),
                "long" => "J".to_string(),
                "float" => "F".to_string(),
                "double" => "D".to_string(),
                _ if comp_type_name.starts_with('[') || comp_type_name.starts_with('L') || comp_type_name.len() == 1 => comp_type_name,
                _ => format!("L{};", comp_type_name),
            };

            let multi_dim = ctx.sig.map(|sig| sig.contains("[I")).unwrap_or(false);
            let dims: Vec<i32> = if multi_dim {
                match ctx.vm.heap.get(ctx.arg(1)) {
                    Some(DalvikObject::Array { data: ArrayData::Int(dims), .. }) => dims.clone(),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                }
            } else {
                vec![ctx.arg(1) as i32]
            };

            if dims.is_empty() {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }

            if let Some(negative) = dims.iter().find(|dim| **dim < 0) {
                return Some(Err(format!("java.lang.NegativeArraySizeException: {}", negative)));
            }

            let total: Option<usize> = dims.iter().try_fold(1usize, |acc, dim| acc.checked_mul(*dim as usize));
            if total.is_none_or(|total| total > ctx.vm.effective_max_heap_bytes() / 4) {
                return Some(Err("java.lang.OutOfMemoryError: Java heap space".to_string()));
            }

            ctx.vm.gc_suppress += 1;
            let arr_id = alloc_reflect_array(ctx.vm, &elem_type, &dims);
            ctx.vm.gc_suppress -= 1;

            Some(ctx.ok_val(arr_id as u64))
        }

        ("java/lang/reflect/Array", "getLength") => {
            let arr_id = ctx.arg(0);
            if arr_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data, .. }) => Some(ctx.ok_val(data.len() as u64)),
                _ => Some(Err("java.lang.IllegalArgumentException: argument is not an array".to_string())),
            }
        }

        ("java/lang/reflect/Array", crate::vm::METHOD_GET) => {
            let arr_id = ctx.arg(0);
            let idx = ctx.arg(1) as i32;
            if arr_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let (desc, raw) = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data, .. }) => {
                    if idx < 0 || idx as usize >= data.len() {
                        return Some(Err(format!("java.lang.ArrayIndexOutOfBoundsException: Index {} out of bounds for length {}", idx, data.len())));
                    }

                    let idx = idx as usize;
                    match data {
                        ArrayData::Boolean(v) => ("Z", v[idx] as u64),
                        ArrayData::Byte(v) => ("B", v[idx] as u8 as u64),
                        ArrayData::Char(v) => ("C", v[idx] as u64),
                        ArrayData::Short(v) => ("S", v[idx] as u16 as u64),
                        ArrayData::Int(v) => ("I", v[idx] as u32 as u64),
                        ArrayData::Long(v) => ("J", v[idx] as u64),
                        ArrayData::Float(v) => ("F", v[idx].to_bits() as u64),
                        ArrayData::Double(v) => ("D", v[idx].to_bits()),
                        ArrayData::Object(v) => ("L", v[idx] as u64),
                    }
                }

                _ => return Some(Err("java.lang.IllegalArgumentException: argument is not an array".to_string())),
            };

            if desc == "L" {
                Some(ctx.ok_val(raw))
            } else {
                let boxed = box_result(ctx.vm, desc, raw);
                Some(ctx.ok_val(boxed))
            }
        }

        ("java/lang/reflect/Array", "set") => {
            let arr_id = ctx.arg(0);
            let idx = ctx.arg(1) as i32;
            let val = ctx.arg(2);
            if arr_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let (elem_type, len) = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { element_type, data }) => {
                    let raw = element_type.to_string();
                    let normalized = if raw.starts_with('L') || raw.starts_with('[') || prim_of_desc(&raw).is_some() {
                        raw
                    } else {
                        format!("L{};", raw)
                    };

                    (normalized, data.len())
                }
                _ => return Some(Err("java.lang.IllegalArgumentException: argument is not an array".to_string())),
            };

            if idx < 0 || idx as usize >= len {
                return Some(Err(format!("java.lang.ArrayIndexOutOfBoundsException: Index {} out of bounds for length {}", idx, len)));
            }

            if let Some(err) = validate_field_set(ctx.vm, &elem_type, val) {
                return Some(Err(err));
            }

            let idx = idx as usize;
            let prim_val = match prim_of_desc(&elem_type) {
                Some(target) => {
                    let from = wrapper_prim(ctx.vm, val).unwrap_or(target);
                    let (low, high) = match ctx.vm.heap.get(val) {
                        Some(DalvikObject::Instance { fields, .. }) => (
                            fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0),
                            fields.get(crate::vm::FIELD_VALUE_HIGH).copied().unwrap_or(0),
                        ),

                        _ => (0, 0),
                    };

                    match prim_convert(from, target, low, high) {
                        Some((l, h, _)) => (l as u64) | ((h as u64) << 32),
                        None => return Some(Err("java.lang.IllegalArgumentException: argument type mismatch".to_string())),
                    }
                }

                None => val as u64,
            };

            if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get_mut(arr_id) {
                match data {
                    ArrayData::Boolean(v) => v[idx] = (prim_val as u32 & 1) as u8,
                    ArrayData::Byte(v) => v[idx] = prim_val as u32 as i8,
                    ArrayData::Char(v) => v[idx] = prim_val as u16,
                    ArrayData::Short(v) => v[idx] = prim_val as u32 as i16,
                    ArrayData::Int(v) => v[idx] = prim_val as u32 as i32,
                    ArrayData::Long(v) => v[idx] = prim_val as i64,
                    ArrayData::Float(v) => v[idx] = f32::from_bits(prim_val as u32),
                    ArrayData::Double(v) => v[idx] = f64::from_bits(prim_val),
                    ArrayData::Object(v) => v[idx] = val,
                }
            }

            Some(ctx.ok_void())
        }

        ("java/lang/reflect/Field", "getName") => {
            Some(ctx.ok_val(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_NAME) as u64))
        }

        ("java/lang/reflect/Field", "getType") => {
            Some(ctx.ok_val(field_u32(ctx.vm, ctx.this(), "type") as u64))
        }

        ("java/lang/reflect/Field", "getGenericType") => {
            let this_id = ctx.this();
            let gtid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("genericType").copied().or_else(|| fields.get("type").copied()).unwrap_or(0)
                }
                _ => 0,
            };

            Some(ctx.ok_val(gtid as u64))
        }

        ("java/lang/reflect/Field", "getDeclaringClass") => {
            Some(ctx.ok_val(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_DECLARING_CLASS) as u64))
        }

        ("java/lang/reflect/Field", "getModifiers") => {
            Some(ctx.ok_val(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_MODIFIERS) as u64))
        }

        ("java/lang/reflect/Field", "isSynthetic")
        | ("java/lang/reflect/Constructor", "isSynthetic")
        | ("java/lang/reflect/Method", "isSynthetic") => {
            Some(ctx.ok_bool(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_MODIFIERS) & 0x1000 != 0))
        }

        ("java/lang/reflect/Field", "isEnumConstant") => {
            Some(ctx.ok_bool(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_MODIFIERS) & 0x4000 != 0))
        }

        ("java/lang/reflect/Field", "setAccessible") | ("java/lang/reflect/Constructor", "setAccessible") | ("java/lang/reflect/Method", "setAccessible") => {
            set_accessible_flag(ctx);
            Some(ctx.ok_void())
        }

        ("java/lang/reflect/Field", "isAccessible") | ("java/lang/reflect/Constructor", "isAccessible") | ("java/lang/reflect/Method", "isAccessible") => Some(ctx.ok_val(accessible_flag(ctx))),

        ("java/lang/reflect/AccessibleObject", "setAccessible") => {
            // Static overload: setAccessible(AccessibleObject[], boolean).
            // Instance overloads resolve to the declaring member class.
            let elems = match ctx.vm.heap.get(ctx.arg(0)) {
                Some(DalvikObject::Array { data: ArrayData::Object(elems), .. }) => elems.clone(),
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };
            let flag = ctx.arg(1) & 1;
            for id in elems {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(id) {
                    fields.insert("accessible".to_string(), flag);
                }
            }
            Some(ctx.ok_void())
        }

        ("java/lang/reflect/Field", "trySetAccessible")
        | ("java/lang/reflect/Constructor", "trySetAccessible")
        | ("java/lang/reflect/Method", "trySetAccessible")
        | ("java/lang/reflect/AccessibleObject", "trySetAccessible") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("accessible".to_string(), 1);
            }
            Some(ctx.ok_bool(true))
        }

        ("java/lang/reflect/Field", "canAccess")
        | ("java/lang/reflect/Constructor", "canAccess")
        | ("java/lang/reflect/Method", "canAccess")
        | ("java/lang/reflect/AccessibleObject", "canAccess") => {
            let modifiers = field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_MODIFIERS);
            if modifiers & 0x0008 == 0 && ctx.arg(1) == 0 {
                return Some(Err("java.lang.IllegalArgumentException: null object".to_string()));
            }
            let accessible = accessible_flag(ctx) != 0 || modifiers & 0x0001 != 0;
            Some(ctx.ok_bool(accessible))
        }

        ("java/lang/reflect/Field", "getAnnotation")
        | ("java/lang/reflect/Field", "getDeclaredAnnotation") => {
            let this_id = ctx.this();
            let ann_class_id = ctx.arg(1);
            let ann_obj = super::annotation::get_field_annotation(ctx.vm, this_id, ann_class_id);

            Some(ctx.ok_val(ann_obj as u64))
        }

        ("java/lang/reflect/Field", "isAnnotationPresent") => {
            let this_id = ctx.this();
            let ann_class_id = ctx.arg(1);
            let ann_obj = super::annotation::get_field_annotation(ctx.vm, this_id, ann_class_id);

            Some(ctx.ok_bool(ann_obj != 0))
        }

        ("java/lang/reflect/Field", "getAnnotations")
        | ("java/lang/reflect/Field", "getDeclaredAnnotations") => {
            let this_id = ctx.this();
            let arr_id = super::annotation::get_field_annotations_array(ctx.vm, this_id);

            Some(ctx.ok_val(arr_id as u64))
        }

        ("java/lang/reflect/Field", crate::vm::METHOD_GET) => {
            let obj_id = ctx.arg(1);
            let (type_desc, low, high) = match field_read(ctx, obj_id) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };

            let boxed = box_field_value(ctx.vm, &type_desc, low, high);
            Some(ctx.ok_val(boxed))
        }

        ("java/lang/reflect/Field", "getBoolean")
        | ("java/lang/reflect/Field", "getByte")
        | ("java/lang/reflect/Field", "getChar")
        | ("java/lang/reflect/Field", "getShort")
        | ("java/lang/reflect/Field", "getInt")
        | ("java/lang/reflect/Field", "getLong")
        | ("java/lang/reflect/Field", "getFloat")
        | ("java/lang/reflect/Field", "getDouble") => {
            let obj_id = ctx.arg(1);
            let (type_desc, low, high) = match field_read(ctx, obj_id) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };

            let target = match ctx.method {
                "getBoolean" => 'Z',
                "getByte" => 'B',
                "getChar" => 'C',
                "getShort" => 'S',
                "getInt" => 'I',
                "getLong" => 'J',
                "getFloat" => 'F',
                _ => 'D',
            };

            let from = match prim_of_desc(&type_desc) {
                Some(f) => f,
                None => return Some(Err(format!(
                    "java.lang.IllegalArgumentException: Can not get {} field as {}",
                    type_desc, target
                ))),
            };

            match prim_convert(from, target, low, high) {
                Some((l, h, _)) => {
                    let l = match target {
                        'B' => l & 0xff,
                        'S' => l & 0xffff,
                        _ => l,
                    };

                    Some(ctx.ok_val((l as u64) | ((h as u64) << 32)))
                }
                None => Some(Err(format!(
                    "java.lang.IllegalArgumentException: Can not get {} field as {}",
                    type_desc, target
                ))),
            }
        }

        ("java/lang/reflect/Field", "set") => {
            let obj_id = ctx.arg(1);
            let val_id = ctx.arg(2);
            let (fname, dclass, ftype, mods) = match field_access(ctx, obj_id) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };

            if let Some(err) = validate_field_set(ctx.vm, &ftype, val_id) {
                return Some(Err(err));
            }
            let (low, high, is_wide) = match ctx.vm.heap.get(val_id) {
                Some(DalvikObject::Instance { class_name, fields }) => match &**class_name {
                    "Ljava/lang/Boolean;"
                    | "Ljava/lang/Byte;"
                    | "Ljava/lang/Short;"
                    | "Ljava/lang/Character;"
                    | "Ljava/lang/Integer;"
                    | "Ljava/lang/Float;" => {
                        (fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0), 0, false)
                    }

                    "Ljava/lang/Long;" | "Ljava/lang/Double;" => {
                        let l = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0);
                        let h = fields.get(crate::vm::FIELD_VALUE_HIGH).copied().unwrap_or(0);

                        (l, h, true)
                    }

                    _ => (val_id, 0, false),
                },

                _ => (val_id, 0, false),
            };

            let (low, high, is_wide) = match (prim_of_desc(&ftype), wrapper_prim(ctx.vm, val_id)) {
                (Some(target), Some(from)) => match prim_convert(from, target, low, high) {
                    Some(converted) => converted,
                    None => return Some(Err(format!(
                        "java.lang.IllegalArgumentException: Can not set {} field to {}",
                        ftype,
                        value_class_desc(ctx.vm, val_id)
                    ))),
                },

                _ => (low, high, is_wide),
            };

            write_field_val(ctx.vm, FieldWrite { obj_id, fname: &fname, dclass: &dclass, mods, low, high, is_wide });
            Some(ctx.ok_void())
        }

        ("java/lang/reflect/Field", "setBoolean")
        | ("java/lang/reflect/Field", "setByte")
        | ("java/lang/reflect/Field", "setChar")
        | ("java/lang/reflect/Field", "setShort")
        | ("java/lang/reflect/Field", "setInt")
        | ("java/lang/reflect/Field", "setLong")
        | ("java/lang/reflect/Field", "setFloat")
        | ("java/lang/reflect/Field", "setDouble") => {
            let obj_id = ctx.arg(1);
            let (fname, dclass, type_desc, mods) = match field_access(ctx, obj_id) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };

            let from = match ctx.method {
                "setBoolean" => 'Z',
                "setByte" => 'B',
                "setChar" => 'C',
                "setShort" => 'S',
                "setInt" => 'I',
                "setLong" => 'J',
                "setFloat" => 'F',
                _ => 'D',
            };

            let target = match prim_of_desc(&type_desc) {
                Some(t) => t,
                None => return Some(Err(format!(
                    "java.lang.IllegalArgumentException: Can not set {} field to {}",
                    type_desc, from
                ))),
            };

            let raw = ctx.arg_u64(2);
            match prim_convert(from, target, raw as u32, (raw >> 32) as u32) {
                Some((low, high, is_wide)) => {
                    write_field_val(ctx.vm, FieldWrite { obj_id, fname: &fname, dclass: &dclass, mods, low, high, is_wide });
                    Some(ctx.ok_void())
                }

                None => Some(Err(format!(
                    "java.lang.IllegalArgumentException: Can not set {} field to {}",
                    type_desc, from
                ))),
            }
        }

        ("java/lang/reflect/Constructor", "getName") => {
            let this_id = ctx.this();
            let dclass_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get(crate::vm::FIELD_DECLARING_CLASS).copied().unwrap_or(0)
                }
                _ => 0,
            };

            let name = match ctx.vm.heap.get(dclass_id) {
                Some(DalvikObject::Class(desc)) => clean_class_name(desc).replace('/', "."),
                _ => return Some(Err("java.lang.NoSuchMethodError: constructor has no declaring class".to_string())),
            };

            let id = ctx.vm.heap.alloc_string(&name);
            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/reflect/Constructor", "getDeclaringClass") | ("java/lang/reflect/Method", "getDeclaringClass") => {
            Some(ctx.ok_val(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_DECLARING_CLASS) as u64))
        }

        ("java/lang/reflect/Constructor", "getModifiers") | ("java/lang/reflect/Method", "getModifiers") => {
            Some(ctx.ok_val(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_MODIFIERS) as u64))
        }

        ("java/lang/reflect/Constructor", "getParameterTypes") => {
            Some(ctx.ok_val(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_PARAMETER_TYPES) as u64))
        }

        ("java/lang/reflect/Constructor", "getParameterCount") | ("java/lang/reflect/Method", "getParameterCount") => {
            let this_id = ctx.this();
            let count = param_descs_of(ctx.vm, this_id).len();

            Some(ctx.ok_val(count as u64))
        }

        ("java/lang/reflect/Constructor", "newInstance") => {
            let this_id = ctx.this();
            let args_arr_id = ctx.arg(1);
            let declaring_class_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get(crate::vm::FIELD_DECLARING_CLASS).copied().unwrap_or(0)
                }
                _ => 0,
            };

            let class_desc = match ctx.vm.heap.get(declaring_class_id) {
                Some(DalvikObject::Class(desc)) => desc.clone(),
                _ => return Some(Err("java.lang.NoSuchMethodError: constructor has no declaring class".to_string())),
            };

            for dex in &ctx.vm.dex_files {
                if let Some(def) = dex.find_class(&class_desc) {
                    if (def.access_flags & 0x0600) != 0 {
                        return Some(Err(format!(
                            "java.lang.InstantiationException: {}",
                            clean_class_name(&class_desc).replace('/', ".")
                        )));
                    }

                    break;
                }
            }

            let raw_args: Vec<u32> = match ctx.vm.heap.get(args_arr_id) {
                Some(DalvikObject::Array {
                    data: ArrayData::Object(elems),
                    ..
                }) => elems.clone(),

                _ => Vec::new(),
            };

            let param_descs = param_descs_of(ctx.vm, this_id);
            let call_args = match unbox_args(ctx.vm, &param_descs, &raw_args) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };

            let sig = format!("({})V", param_descs.concat());
            let new_id = ctx.vm.alloc_instance(&class_desc, crate::vm::InstanceFields::default());

            if let Err(dex_err) = crate::interp::invoke_instance_method_sig(ctx.vm, new_id, "<init>", &call_args, Some(&sig)) {
                let mut native_args = Vec::with_capacity(call_args.len() + 1);
                native_args.push(new_id);
                native_args.extend_from_slice(&call_args);

                match crate::native::invoke_native(
                    ctx.vm,
                    &class_desc,
                    "<init>",
                    "V",
                    Some(&sig),
                    false,
                    &native_args,
                ) {
                    Ok(Some(_)) => {}
                    Err(native_err) => return Some(Err(native_err)),
                    Ok(None) => {
                        let not_found = dex_err.contains("NoSuchMethod")
                            || dex_err.contains("not found")
                            || dex_err.contains("No method");
                        let implicit_default = param_descs.is_empty()
                            && ctx.vm.find_method(&class_desc, "<init>", Some(&sig)).is_none();

                        if super::class_defined_in_dex(ctx.vm, &class_desc)
                            && !(not_found && implicit_default)
                        {
                            return Some(Err(dex_err));
                        }
                    }
                }
            }

            Some(ctx.ok_val(new_id as u64))
        }

        ("java/lang/reflect/Method", "getName") => {
            Some(ctx.ok_val(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_NAME) as u64))
        }

        ("java/lang/reflect/Method", "getReturnType") => {
            let this_id = ctx.this();
            let rid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("returnType").copied().unwrap_or(0)
                }
                _ => 0,
            };

            if rid != 0 {
                Some(ctx.ok_val(rid as u64))
            } else {
                let void_id = ctx.vm.get_or_create_class_object("V");
                Some(ctx.ok_val(void_id as u64))
            }
        }

        ("java/lang/reflect/Method", "getGenericReturnType") => {
            let this_id = ctx.this();
            let gid = field_u32(ctx.vm, this_id, "genericReturnType");
            if gid != 0 {
                return Some(ctx.ok_val(gid as u64));
            }
            let rid = field_u32(ctx.vm, this_id, "returnType");
            if rid != 0 {
                Some(ctx.ok_val(rid as u64))
            } else {
                let void_id = ctx.vm.get_or_create_class_object("V");
                Some(ctx.ok_val(void_id as u64))
            }
        }

        ("java/lang/reflect/Method", "getGenericParameterTypes")
        | ("java/lang/reflect/Constructor", "getGenericParameterTypes") => {
            let this_id = ctx.this();
            let gid = field_u32(ctx.vm, this_id, "genericParameterTypes");
            if gid != 0 {
                return Some(ctx.ok_val(gid as u64));
            }
            let pid = field_u32(ctx.vm, this_id, crate::vm::FIELD_PARAMETER_TYPES);
            if pid != 0 {
                Some(ctx.ok_val(pid as u64))
            } else {
                let empty = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("Ljava/lang/reflect/Type;"),
                    data: ArrayData::Object(Vec::new()),
                });
                Some(ctx.ok_val(empty as u64))
            }
        }

        ("java/lang/reflect/Method", "getGenericExceptionTypes")
        | ("java/lang/reflect/Constructor", "getGenericExceptionTypes")
        | ("java/lang/reflect/Method", "getExceptionTypes")
        | ("java/lang/reflect/Constructor", "getExceptionTypes") => {
            let empty = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/Class;"),
                data: ArrayData::Object(Vec::new()),
            });
            Some(ctx.ok_val(empty as u64))
        }

        ("java/lang/reflect/Method", "getTypeParameters")
        | ("java/lang/reflect/Constructor", "getTypeParameters") => {
            let tid = field_u32(ctx.vm, ctx.this(), "typeParameters");
            if tid != 0 {
                return Some(ctx.ok_val(tid as u64));
            }
            let empty = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/reflect/TypeVariable;"),
                data: ArrayData::Object(Vec::new()),
            });
            Some(ctx.ok_val(empty as u64))
        }

        ("java/lang/reflect/Method", "isVarArgs")
        | ("java/lang/reflect/Constructor", "isVarArgs") => {
            Some(ctx.ok_bool(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_MODIFIERS) & 0x0080 != 0))
        }

        ("java/lang/reflect/Method", "isBridge") => {
            Some(ctx.ok_bool(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_MODIFIERS) & 0x0040 != 0))
        }

        ("java/lang/reflect/Method", "getParameterTypes") => {
            let this_id = ctx.this();
            let pid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get(crate::vm::FIELD_PARAMETER_TYPES).copied().unwrap_or(0)
                }
                _ => 0,
            };

            if pid != 0 {
                Some(ctx.ok_val(pid as u64))
            } else {
                let empty = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("Ljava/lang/Class;"),
                    data: ArrayData::Object(Vec::new()),
                });
                Some(ctx.ok_val(empty as u64))
            }
        }

        ("java/lang/reflect/Method", "getAnnotation")
        | ("java/lang/reflect/Method", "getDeclaredAnnotation")
        | ("java/lang/reflect/Constructor", "getAnnotation")
        | ("java/lang/reflect/Constructor", "getDeclaredAnnotation") => {
            let constructor = ctx.class == "java/lang/reflect/Constructor";
            match super::annotation::get_executable_annotation(ctx.vm, ctx.this(), ctx.arg(1), constructor) {
                Ok(ann_obj) => Some(ctx.ok_val(ann_obj as u64)),
                Err(err) => Some(Err(err)),
            }
        }

        ("java/lang/reflect/Method", "isAnnotationPresent")
        | ("java/lang/reflect/Constructor", "isAnnotationPresent") => {
            let constructor = ctx.class == "java/lang/reflect/Constructor";
            match super::annotation::get_executable_annotation(ctx.vm, ctx.this(), ctx.arg(1), constructor) {
                Ok(ann_obj) => Some(ctx.ok_bool(ann_obj != 0)),
                Err(err) => Some(Err(err)),
            }
        }

        ("java/lang/reflect/Method", "getAnnotations")
        | ("java/lang/reflect/Method", "getDeclaredAnnotations")
        | ("java/lang/reflect/Constructor", "getAnnotations")
        | ("java/lang/reflect/Constructor", "getDeclaredAnnotations") => {
            let constructor = ctx.class == "java/lang/reflect/Constructor";
            match super::annotation::get_executable_annotations_array(ctx.vm, ctx.this(), constructor) {
                Ok(arr_id) => Some(ctx.ok_val(arr_id as u64)),
                Err(err) => Some(Err(err)),
            }
        }

        ("java/lang/reflect/Method", "getParameterAnnotations")
        | ("java/lang/reflect/Constructor", "getParameterAnnotations") => {
            let constructor = ctx.class == "java/lang/reflect/Constructor";
            match super::annotation::get_parameter_annotations_array(ctx.vm, ctx.this(), constructor) {
                Ok(arr_id) => Some(ctx.ok_val(arr_id as u64)),
                Err(err) => Some(Err(err)),
            }
        }

        ("java/lang/reflect/Method", "invoke") => {
            let this_id = ctx.arg(0);
            let target_obj = ctx.arg(1);
            let args_arr_id = ctx.arg(2);

            let (method_name, declaring_class_id, method_mods) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let mname = fields
                        .get(crate::vm::FIELD_NAME)
                        .and_then(|&id| ctx.vm.heap.get_string(id))
                        .unwrap_or("")
                        .to_string();
                    let dclass = fields.get(crate::vm::FIELD_DECLARING_CLASS).copied().unwrap_or(0);
                    let mods = fields.get(crate::vm::FIELD_MODIFIERS).copied().unwrap_or(0);

                    (mname, dclass, mods)
                }

                _ => (String::new(), 0, 0),
            };

            if method_name.is_empty() {
                return Some(Err("java.lang.NoSuchMethodError: method has no name".to_string()));
            }
            let raw_args: Vec<u32> = match ctx.vm.heap.get(args_arr_id) {
                Some(DalvikObject::Array {
                    data: ArrayData::Object(elems),
                    ..
                }) => elems.clone(),

                _ => Vec::new(),
            };

            let param_descs = param_descs_of(ctx.vm, this_id);
            let ret_desc = return_desc_of(ctx.vm, this_id);
            let call_args = match unbox_args(ctx.vm, &param_descs, &raw_args) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };

            let sig = format!("({}){}", param_descs.concat(), ret_desc);
            // JDK ignores the target object for a static method.
            if target_obj != 0 && (method_mods & 0x0008) == 0 {
                let res = match crate::interp::invoke_instance_method_sig(ctx.vm, target_obj, &method_name, &call_args, Some(&sig)) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(wrap_invocation_target(ctx.vm, e))),
                };

                let boxed = box_result(ctx.vm, &ret_desc, res);
                Some(ctx.ok_val(boxed))
            } else {
                let class_desc = match ctx.vm.heap.get(declaring_class_id) {
                    Some(DalvikObject::Class(desc)) => desc.clone(),
                    _ => String::new(),
                };

                if class_desc.is_empty() {
                    return Some(Err("java.lang.NoSuchMethodError: method has no declaring class".to_string()));
                }

                if let Some((target_dex, enc_method, proto)) =
                    ctx.vm.find_method(&class_desc, &method_name, Some(&sig))
                {
                    if (enc_method.access_flags & 0x0008) == 0 {
                        return Some(Err("java.lang.NullPointerException".to_string()));
                    }

                    if let Some(code) = enc_method.code.clone() {
                        if let Err(e) = crate::interp::ensure_class_initialized_vm_error(ctx.vm, &class_desc) {
                            return Some(Err(e.into_message()));
                        }

                        let res = match execute_method_inner(
                            ctx.vm,
                            &target_dex,
                            &class_desc,
                            &method_name,
                            &proto,
                            &code,
                            &call_args,
                        ) {
                            Ok(v) => v,
                            Err(e) => return Some(Err(wrap_invocation_target(ctx.vm, e.into_message()))),
                        };

                        let proto_ret = target_dex.get_type_name(proto.return_type_idx).map(|s| s.to_string()).unwrap_or_else(|| "V".to_string());
                        let boxed = box_result(ctx.vm, &proto_ret, res);

                        return Some(ctx.ok_val(boxed));
                    }
                }

                let shorty: String = std::iter::once(ret_desc.chars().next().unwrap_or('V'))
                    .chain(param_descs.iter().map(|d| d.chars().next().unwrap_or('L')))
                    .collect();

                match crate::native::invoke_native(
                    ctx.vm,
                    &class_desc,
                    &method_name,
                    &shorty,
                    Some(&sig),
                    true,
                    &call_args,
                ) {
                    Ok(Some(res)) => {
                        let boxed = box_result(ctx.vm, &ret_desc, res);
                        Some(ctx.ok_val(boxed))
                    }

                    Err(e) => Some(Err(wrap_invocation_target(ctx.vm, e))),

                    Ok(None) => {
                        if ret_desc == "V" {
                            Some(ctx.ok_val(0))
                        } else if (method_mods & 0x0008) != 0 {
                            Some(Err(format!(
                                "java.lang.NoSuchMethodError: {}.{}{}",
                                clean_class_name(&class_desc).replace('/', "."),
                                method_name,
                                sig
                            )))
                        } else {
                            Some(Err("java.lang.NullPointerException".to_string()))
                        }
                    }
                }
            }
        }

        ("java/lang/reflect/Type", "getTypeName") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
                && let Some(&tn_id) = fields.get("typeName") {
                return Some(ctx.ok_val(tn_id as u64));
            }

            if let Some(DalvikObject::Class(desc)) = ctx.vm.heap.get(this_id) {
                let name = clean_class_name(desc).replace('/', ".");
                let id = ctx.vm.heap.alloc_string(&name);

                return Some(ctx.ok_val(id as u64));
            }
            let id = ctx.vm.heap.alloc_string("");

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/reflect/RecordComponent", "getName")
        | ("java/lang/reflect/RecordComponent", "getType")
        | ("java/lang/reflect/RecordComponent", "getGenericType")
        | ("java/lang/reflect/RecordComponent", "getAccessor")
        | ("java/lang/reflect/RecordComponent", "getDeclaringRecord") => {
            let field = match ctx.method {
                "getName" => crate::vm::FIELD_NAME,
                "getType" => "type",
                "getGenericType" => "genericType",
                "getAccessor" => "accessor",
                _ => crate::vm::FIELD_DECLARING_CLASS,
            };
            Some(ctx.ok_val(field_u32(ctx.vm, ctx.this(), field) as u64))
        }

        ("java/lang/reflect/ParameterizedType", "getRawType") => {
            Some(ctx.ok_val(field_u32(ctx.vm, ctx.this(), "rawType") as u64))
        }

        ("java/lang/reflect/ParameterizedType", "getOwnerType") => {
            Some(ctx.ok_val(field_u32(ctx.vm, ctx.this(), "ownerType") as u64))
        }

        ("java/lang/reflect/ParameterizedType", "getActualTypeArguments") => {
            let elems = type_array_elems(ctx.vm, field_u32(ctx.vm, ctx.this(), "actualTypeArguments"));
            let id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/reflect/Type;"),
                data: ArrayData::Object(elems),
            });
            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/reflect/TypeVariable", "getName") => {
            Some(ctx.ok_val(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_NAME) as u64))
        }

        ("java/lang/reflect/TypeVariable", "getBounds") => {
            let elems = type_array_elems(ctx.vm, field_u32(ctx.vm, ctx.this(), "bounds"));
            let id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/reflect/Type;"),
                data: ArrayData::Object(elems),
            });
            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/reflect/TypeVariable", "getGenericDeclaration") => {
            Some(ctx.ok_val(field_u32(ctx.vm, ctx.this(), "genericDeclaration") as u64))
        }

        ("java/lang/reflect/WildcardType", "getUpperBounds")
        | ("java/lang/reflect/WildcardType", "getLowerBounds") => {
            let field = if ctx.method == "getUpperBounds" { "upperBounds" } else { "lowerBounds" };
            let elems = type_array_elems(ctx.vm, field_u32(ctx.vm, ctx.this(), field));
            let id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/reflect/Type;"),
                data: ArrayData::Object(elems),
            });
            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/reflect/GenericArrayType", "getGenericComponentType") => {
            Some(ctx.ok_val(field_u32(ctx.vm, ctx.this(), "genericComponentType") as u64))
        }

        ("java/lang/reflect/ParameterizedType", crate::vm::METHOD_EQUALS)
        | ("java/lang/reflect/TypeVariable", crate::vm::METHOD_EQUALS)
        | ("java/lang/reflect/WildcardType", crate::vm::METHOD_EQUALS)
        | ("java/lang/reflect/GenericArrayType", crate::vm::METHOD_EQUALS) => {
            Some(ctx.ok_bool(type_equals(ctx.vm, ctx.this(), ctx.arg(1))))
        }

        ("java/lang/reflect/ParameterizedType", crate::vm::METHOD_HASH_CODE)
        | ("java/lang/reflect/TypeVariable", crate::vm::METHOD_HASH_CODE)
        | ("java/lang/reflect/WildcardType", crate::vm::METHOD_HASH_CODE)
        | ("java/lang/reflect/GenericArrayType", crate::vm::METHOD_HASH_CODE) => {
            Some(ctx.ok_val(type_hash(ctx.vm, ctx.this()) as u64))
        }

        ("java/lang/reflect/ParameterizedType", crate::vm::METHOD_TO_STRING)
        | ("java/lang/reflect/TypeVariable", crate::vm::METHOD_TO_STRING)
        | ("java/lang/reflect/WildcardType", crate::vm::METHOD_TO_STRING)
        | ("java/lang/reflect/GenericArrayType", crate::vm::METHOD_TO_STRING)
        | ("java/lang/reflect/ParameterizedType", "getTypeName")
        | ("java/lang/reflect/TypeVariable", "getTypeName")
        | ("java/lang/reflect/WildcardType", "getTypeName")
        | ("java/lang/reflect/GenericArrayType", "getTypeName") => {
            let name = type_name_of(ctx.vm, ctx.this());
            let id = ctx.vm.heap.alloc_string(&name);
            Some(ctx.ok_val(id as u64))
        }

        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prim_convert_widens_and_rejects_narrowing() {
        assert_eq!(prim_convert('B', 'J', (-5i32) as u32, 0), Some(((-5i64) as u32, u32::MAX, true)));
        assert_eq!(prim_convert('I', 'D', 3, 0).map(|(l, h, w)| (((h as u64) << 32 | l as u64), w)), Some((3.0f64.to_bits(), true)));
        assert_eq!(prim_convert('J', 'I', 1, 0), None);
        assert_eq!(prim_convert('D', 'F', 0, 0), None);
        assert_eq!(prim_convert('Z', 'I', 1, 0), None);
        assert_eq!(prim_of_desc("boolean"), Some('Z'));
        assert_eq!(prim_of_desc("Ljava/lang/String;"), None);
    }

    #[test]
    fn assignable_desc_rejects_unrelated_native_types() {
        let vm = Vm::new();
        assert!(is_assignable_desc(&vm, "Ljava/lang/String;", "Ljava/lang/CharSequence;"));
        assert!(is_assignable_desc(&vm, "Ljava/lang/Integer;", "Ljava/lang/Number;"));
        assert!(!is_assignable_desc(&vm, "Ljava/lang/String;", "Ljava/lang/Integer;"));
        assert!(!is_assignable_desc(&vm, "[Ljava/lang/String;", "[Ljava/lang/Integer;"));
        assert!(is_assignable_desc(&vm, "[Ljava/lang/String;", "[Ljava/lang/Object;"));
        assert!(!is_assignable_desc(&vm, "[I", "[J"));
    }

    #[test]
    fn unbox_args_rejects_wrong_count() {
        let vm = Vm::new();
        let params = vec!["I".to_string()];
        assert!(unbox_args(&vm, &params, &[]).is_err());
        assert!(unbox_args(&vm, &params, &[0, 0]).is_err());
    }
}
