use crate::interp::execute_method;
use crate::native::context::NativeContext;
use crate::vm::{ArrayData, DalvikObject, Vm};
use crate::native::common::clean_class_name;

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

fn field_info(vm: &Vm, field_id: u32) -> (String, String, String, u32) {
    match vm.heap.get(field_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let name = fields
                .get("name")
                .and_then(|&id| vm.heap.get_string(id))
                .unwrap_or("")
                .to_string();
            let dclass_id = fields.get("declaringClass").copied().unwrap_or(0);
            let dclass = match vm.heap.get(dclass_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };

            let type_id = fields.get("type").copied().unwrap_or(0);
            let type_desc = match vm.heap.get(type_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };

            let mods = fields.get("modifiers").copied().unwrap_or(0);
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

fn read_field_val(vm: &mut Vm, obj_id: u32, fname: &str, dclass: &str, mods: u32) -> (u32, u32) {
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

                if !slot_found {
                    if let Some(&v) = fields.get(fname) {
                        low = v;
                    }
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
        Some(DalvikObject::Instance { fields, .. }) => fields.get("parameterTypes").copied().unwrap_or(0),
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

                (from, fields.get("value").copied().unwrap_or(0), fields.get("value_high").copied().unwrap_or(0))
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

    let mut f = crate::fast_hash::FastHashMap::default();
    f.insert("value".to_string(), low);

    if ret_desc == "J" || ret_desc == "D" {
        f.insert("value_high".to_string(), (raw >> 32) as u32);
    }

    let boxed = vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name(&class_name), fields: f.into() });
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
    if ftype.len() == 1 {
        let target = ftype.chars().next().unwrap_or(' ');
        if val_id == 0 {
            return Some(format!("java.lang.IllegalArgumentException: Can not set {} field to null", ftype));
        }

        return match wrapper_prim(vm, val_id) {
            Some(from) if prim_widens_to(from, target) => None,
            _ => Some(format!("java.lang.IllegalArgumentException: Can not set {} field to {}", ftype, value_class_desc(vm, val_id))),
        };
    }

    if (ftype.starts_with('L') || ftype.starts_with('[')) && val_id != 0 {
        if ftype == "Ljava/lang/Object;" {
            return None;
        }
        let mut cur = value_class_desc(vm, val_id);
        if cur == ftype {
            return None;
        }
        if cur == "Ljava/lang/String;" || wrapper_prim(vm, val_id).is_some() {
            let iface_ok = matches!(ftype, "Ljava/lang/CharSequence;" | "Ljava/lang/Comparable;" | "Ljava/io/Serializable;")
                || (ftype == "Ljava/lang/Number;" && matches!(wrapper_prim(vm, val_id), Some('B') | Some('S') | Some('I') | Some('J') | Some('F') | Some('D')));
            if iface_ok {
                return None;
            }

            return Some(format!("java.lang.IllegalArgumentException: Can not set {} field to {}", ftype, cur));
        }

        for _ in 0..32 {
            let mut next = None;

            for dex in &vm.dex_files {
                if let Some(def) = dex.find_class(&cur) {
                    if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff {
                        next = dex.get_type_name(def.superclass_idx).map(|s| s.to_string());
                    }

                    break;
                }
            }

            match next {
                Some(s) if s == ftype => return None,
                Some(s) => cur = s,
                None => return None,
            }
        }
    }

    None
}

fn write_field_val(
    vm: &mut Vm,
    obj_id: u32,
    fname: &str,
    dclass: &str,
    mods: u32,
    low: u32,
    high: u32,
    is_wide: bool,
) {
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
            let slot_class = if dclass.is_empty() { &*cname } else { dclass };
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

fn field_access(ctx: &NativeContext, obj_id: u32) -> Result<(String, String, String, u32), String> {
    let (fname, dclass, type_desc, mods) = field_info(ctx.vm, ctx.this());
    if protected_native_access(ctx.vm, &fname, &dclass, obj_id) {
        return Err(format!("java.lang.IllegalAccessException: field {} is native state", fname));
    }

    Ok((fname, dclass, type_desc, mods))
}

fn field_read(ctx: &mut NativeContext, obj_id: u32) -> Result<(String, u32, u32), String> {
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

    let mut f = crate::fast_hash::FastHashMap::default();
    f.insert("value".to_string(), value);
    if wide {
        f.insert("value_high".to_string(), high);
    }

    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name(class_name), fields: f.into() }) as u64
}

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    let clean = clean_class_name(ctx.class);
    if clean == "java/lang/reflect/Modifier" {
        let m = ctx.arg(0);
        if ctx.method == "toString" {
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
            let comp_type_name = match ctx.vm.heap.get(comp_type_id) {
                Some(DalvikObject::Class(name)) => name.clone(),
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };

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
            if total.map_or(true, |total| total > ctx.vm.effective_max_heap_bytes() / 4) {
                return Some(Err("java.lang.OutOfMemoryError: Java heap space".to_string()));
            }

            ctx.vm.gc_suppress += 1;
            let arr_id = alloc_reflect_array(ctx.vm, &elem_type, &dims);
            ctx.vm.gc_suppress -= 1;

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

        ("java/lang/reflect/Field", "getName") => {
            let this_id = ctx.this();
            let nid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("name").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(nid as u64))
        }

        ("java/lang/reflect/Field", "getType") => {
            let this_id = ctx.this();
            let tid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("type").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(tid as u64))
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
            let this_id = ctx.this();
            let cid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("declaringClass").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(cid as u64))
        }

        ("java/lang/reflect/Field", "getModifiers") => {
            let this_id = ctx.this();
            let m = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("modifiers").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(m as u64))
        }

        ("java/lang/reflect/Field", "setAccessible") => Some(ctx.ok_void()),
        ("java/lang/reflect/Field", "isAccessible") => Some(ctx.ok_val(1)),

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

        ("java/lang/reflect/Field", "get") => {
            let obj_id = ctx.arg(1);
            let (type_desc, low, high) = match field_read(ctx, obj_id) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };

            let boxed = box_field_value(ctx.vm, &type_desc, low, high);
            Some(ctx.ok_val(boxed))
        }

        ("java/lang/reflect/Field", "getInt")
        | ("java/lang/reflect/Field", "getBoolean")
        | ("java/lang/reflect/Field", "getLong")
        | ("java/lang/reflect/Field", "getByte")
        | ("java/lang/reflect/Field", "getChar")
        | ("java/lang/reflect/Field", "getShort")
        | ("java/lang/reflect/Field", "getFloat")
        | ("java/lang/reflect/Field", "getDouble") => {
            let obj_id = ctx.arg(1);
            let (_, low, high) = match field_read(ctx, obj_id) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };

            let val = match ctx.method {
                "getBoolean" => return Some(ctx.ok_bool(low != 0)),
                "getLong" | "getDouble" => (low as u64) | ((high as u64) << 32),
                "getByte" => (low as i8 as u8) as u64,
                "getChar" => low as u16 as u64,
                "getShort" => (low as i16 as u16) as u64,
                "getFloat" => low as u64,
                _ => low as i32 as u32 as u64,
            };

            Some(ctx.ok_val(val))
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
                        (fields.get("value").copied().unwrap_or(0), 0, false)
                    }

                    "Ljava/lang/Long;" | "Ljava/lang/Double;" => {
                        let l = fields.get("value").copied().unwrap_or(0);
                        let h = fields.get("value_high").copied().unwrap_or(0);

                        (l, h, true)
                    }

                    _ => (val_id, 0, false),
                },

                _ => (val_id, 0, false),
            };

            write_field_val(ctx.vm, obj_id, &fname, &dclass, mods, low, high, is_wide);
            Some(ctx.ok_void())
        }

        ("java/lang/reflect/Field", "setInt")
        | ("java/lang/reflect/Field", "setBoolean")
        | ("java/lang/reflect/Field", "setByte")
        | ("java/lang/reflect/Field", "setChar")
        | ("java/lang/reflect/Field", "setShort")
        | ("java/lang/reflect/Field", "setFloat") => {
            let obj_id = ctx.arg(1);
            let val = ctx.arg(2);
            let (fname, dclass, _, mods) = match field_access(ctx, obj_id) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };

            write_field_val(ctx.vm, obj_id, &fname, &dclass, mods, val, 0, false);
            Some(ctx.ok_void())
        }

        ("java/lang/reflect/Field", "setLong") | ("java/lang/reflect/Field", "setDouble") => {
            let obj_id = ctx.arg(1);
            let val = ctx.arg_u64(2);
            let (fname, dclass, _, mods) = match field_access(ctx, obj_id) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };

            write_field_val(
                ctx.vm,
                obj_id,
                &fname,
                &dclass,
                mods,
                val as u32,
                (val >> 32) as u32,
                true,
            );

            Some(ctx.ok_void())
        }

        ("java/lang/reflect/Constructor", "getName") => {
            let this_id = ctx.this();
            let dclass_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("declaringClass").copied().unwrap_or(0)
                }
                _ => 0,
            };

            let name = match ctx.vm.heap.get(dclass_id) {
                Some(DalvikObject::Class(desc)) => clean_class_name(desc).replace('/', "."),
                _ => "java.lang.Object".to_string(),
            };

            let id = ctx.vm.heap.alloc_string(&name);
            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/reflect/Constructor", "getDeclaringClass") => {
            let this_id = ctx.this();
            let cid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("declaringClass").copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(ctx.ok_val(cid as u64))
        }

        ("java/lang/reflect/Constructor", "getModifiers") => {
            let this_id = ctx.this();
            let m = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("modifiers").copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(ctx.ok_val(m as u64))
        }

        ("java/lang/reflect/Constructor", "getParameterTypes") => {
            let this_id = ctx.this();
            let pid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("parameterTypes").copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(ctx.ok_val(pid as u64))
        }

        ("java/lang/reflect/Constructor", "getParameterCount") | ("java/lang/reflect/Method", "getParameterCount") => {
            let this_id = ctx.this();
            let count = param_descs_of(ctx.vm, this_id).len();

            Some(ctx.ok_val(count as u64))
        }

        ("java/lang/reflect/Constructor", "setAccessible") => Some(ctx.ok_void()),
        ("java/lang/reflect/Constructor", "isAccessible") => Some(ctx.ok_val(1)),

        ("java/lang/reflect/Constructor", "newInstance") => {
            let this_id = ctx.this();
            let args_arr_id = ctx.arg(1);
            let declaring_class_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("declaringClass").copied().unwrap_or(0)
                }
                _ => 0,
            };

            let class_desc = match ctx.vm.heap.get(declaring_class_id) {
                Some(DalvikObject::Class(desc)) => desc.clone(),
                _ => "Ljava/lang/Object;".to_string(),
            };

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

            if crate::interp::invoke_instance_method_sig(ctx.vm, new_id, "<init>", &call_args, Some(&sig)).is_err() {
                let mut native_args = Vec::with_capacity(call_args.len() + 1);
                native_args.push(new_id);
                native_args.extend_from_slice(&call_args);

                let _ = crate::native::invoke_native(
                    ctx.vm,
                    &class_desc,
                    "<init>",
                    "V",
                    Some(&sig),
                    false,
                    &native_args,
                );
            }

            Some(ctx.ok_val(new_id as u64))
        }

        ("java/lang/reflect/Method", "getName") => {
            let this_id = ctx.this();
            let nid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("name").copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(ctx.ok_val(nid as u64))
        }

        ("java/lang/reflect/Method", "getDeclaringClass") => {
            let this_id = ctx.this();
            let cid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("declaringClass").copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(ctx.ok_val(cid as u64))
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

        ("java/lang/reflect/Method", "getParameterTypes") => {
            let this_id = ctx.this();
            let pid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("parameterTypes").copied().unwrap_or(0)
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

        ("java/lang/reflect/Method", "getModifiers") => {
            let this_id = ctx.this();
            let m = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("modifiers").copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(ctx.ok_val(m as u64))
        }

        ("java/lang/reflect/Method", "isAccessible") => Some(ctx.ok_val(1)),
        ("java/lang/reflect/Method", "setAccessible") => Some(ctx.ok_void()),

        ("java/lang/reflect/Method", "getAnnotation")
        | ("java/lang/reflect/Method", "getDeclaredAnnotation") => {
            let this_id = ctx.this();
            let ann_class_id = ctx.arg(1);
            let ann_obj = super::annotation::get_method_annotation(ctx.vm, this_id, ann_class_id);

            Some(ctx.ok_val(ann_obj as u64))
        }

        ("java/lang/reflect/Method", "isAnnotationPresent") => {
            let this_id = ctx.this();
            let ann_class_id = ctx.arg(1);
            let ann_obj = super::annotation::get_method_annotation(ctx.vm, this_id, ann_class_id);

            Some(ctx.ok_bool(ann_obj != 0))
        }

        ("java/lang/reflect/Method", "getAnnotations")
        | ("java/lang/reflect/Method", "getDeclaredAnnotations") => {
            let this_id = ctx.this();
            let arr_id = super::annotation::get_method_annotations_array(ctx.vm, this_id);

            Some(ctx.ok_val(arr_id as u64))
        }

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
            if target_obj != 0 {
                let res = match crate::interp::invoke_instance_method_sig(ctx.vm, target_obj, &method_name, &call_args, Some(&sig)) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };

                let boxed = box_result(ctx.vm, &ret_desc, res);
                Some(ctx.ok_val(boxed))
            } else if declaring_class_id != 0 {
                let class_desc = match ctx.vm.heap.get(declaring_class_id) {
                    Some(DalvikObject::Class(desc)) => desc.clone(),
                    _ => String::new(),
                };

                if !class_desc.is_empty() {
                    if let Some((target_dex, enc_method, proto)) =
                        ctx.vm.find_method(&class_desc, &method_name, Some(&sig))
                    {
                        if let Some(code) = enc_method.code.clone() {
                            if let Err(e) = crate::interp::ensure_class_initialized(ctx.vm, &class_desc) {
                                return Some(Err(e));
                            }

                            let res = match execute_method(
                                ctx.vm,
                                &target_dex,
                                &class_desc,
                                &method_name,
                                &proto,
                                &code,
                                &call_args,
                            ) {
                                Ok(v) => v,
                                Err(e) => return Some(Err(e)),
                            };

                            let proto_ret = target_dex.get_type_name(proto.return_type_idx).map(|s| s.to_string()).unwrap_or_else(|| "V".to_string());
                            let boxed = box_result(ctx.vm, &proto_ret, res);

                            return Some(ctx.ok_val(boxed));
                        }
                    }
                }

                Some(ctx.ok_val(0))
            } else {
                Some(ctx.ok_val(0))
            }
        }

        ("java/lang/reflect/Type", "getTypeName")
        | ("java/lang/reflect/ParameterizedType", "getTypeName") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&tn_id) = fields.get("typeName") {
                    return Some(ctx.ok_val(tn_id as u64));
                }
            }

            if let Some(DalvikObject::Class(desc)) = ctx.vm.heap.get(this_id) {
                let name = clean_class_name(desc).replace('/', ".");
                let id = ctx.vm.heap.alloc_string(&name);

                return Some(ctx.ok_val(id as u64));
            }
            let id = ctx.vm.heap.alloc_string("");

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/reflect/ParameterizedType", "getRawType") => {
            let this_id = ctx.this();
            let raw_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("rawType").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(raw_id as u64))
        }

        ("java/lang/reflect/ParameterizedType", "toString") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&tn_id) = fields.get("typeName") {
                    return Some(ctx.ok_val(tn_id as u64));
                }
            }

            let id = ctx.vm.heap.alloc_string("");
            Some(ctx.ok_val(id as u64))
        }

        _ => None,
    }
}
