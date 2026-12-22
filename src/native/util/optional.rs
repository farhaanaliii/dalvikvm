use super::*;
pub(super) fn make_optional(vm: &mut Vm, val: Option<u32>) -> u32 {
    let mut fields = crate::hash::InternalMap::default();
    if let Some(v) = val {
        fields.insert("present".to_string(), 1);
        fields.insert(crate::vm::FIELD_VALUE.to_string(), v);
    }
    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/util/Optional;"), fields: fields.into() })
}
pub(super) fn make_optional_int(vm: &mut Vm, val: Option<i32>) -> u32 {
    let mut fields = crate::hash::InternalMap::default();
    if let Some(v) = val {
        fields.insert("present".to_string(), 1);
        fields.insert(crate::vm::FIELD_VALUE.to_string(), v as u32);
    }
    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/util/OptionalInt;"), fields: fields.into() })
}
pub(super) fn make_optional_long(vm: &mut Vm, val: Option<i64>) -> u32 {
    let mut fields = crate::hash::InternalMap::default();
    if let Some(v) = val {
        fields.insert("present".to_string(), 1);
        fields.insert(crate::vm::FIELD_VALUE.to_string(), v as u32);
        fields.insert(crate::vm::FIELD_VALUE_HIGH.to_string(), (v >> 32) as u32);
    }

    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/util/OptionalLong;"), fields: fields.into() })
}

pub(super) fn make_optional_double(vm: &mut Vm, val: Option<f64>) -> u32 {
    let mut fields = crate::hash::InternalMap::default();
    if let Some(v) = val {
        let bits = v.to_bits();
        fields.insert("present".to_string(), 1);
        fields.insert(crate::vm::FIELD_VALUE.to_string(), bits as u32);
        fields.insert(crate::vm::FIELD_VALUE_HIGH.to_string(), (bits >> 32) as u32);
    }

    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/util/OptionalDouble;"), fields: fields.into() })
}

pub(super) fn optional_long_value(vm: &Vm, id: u32) -> Option<i64> {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(id) {
        if fields.get("present").copied().unwrap_or(0) != 0 {
            let low = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
            let high = fields.get(crate::vm::FIELD_VALUE_HIGH).copied().unwrap_or(0) as u64;
            return Some((low | (high << 32)) as i64);
        }
    }

    None
}

pub(super) fn optional_double_value(vm: &Vm, id: u32) -> Option<f64> {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(id) {
        if fields.get("present").copied().unwrap_or(0) != 0 {
            let low = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
            let high = fields.get(crate::vm::FIELD_VALUE_HIGH).copied().unwrap_or(0) as u64;
            return Some(f64::from_bits(low | (high << 32)));
        }
    }

    None
}

#[cold]
#[inline(never)]
pub(super) fn optional_invoke(clean: &str, ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match (clean, ctx.method) {
        ("java/util/Optional", "empty") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Optional;"),
                fields: crate::hash::InternalMap::default().into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/Optional", "of") | ("java/util/Optional", "ofNullable") => {
            let val_id = ctx.arg(0);
            if ctx.method == "of" && val_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let is_present = if val_id == 0 { 0 } else { 1 };
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("present".to_string(), is_present);
            fields.insert(crate::vm::FIELD_VALUE.to_string(), val_id);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Optional;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/Optional", "isPresent")
        | ("java/util/Optional", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/OptionalLong", "isPresent")
        | ("java/util/OptionalLong", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/OptionalDouble", "isPresent")
        | ("java/util/OptionalDouble", crate::vm::METHOD_IS_EMPTY) => {
            let this_id = ctx.this();
            let present = field_u32(ctx.vm, this_id, "present");

            let result = if ctx.method == "isPresent" {
                present
            } else {
                1 - present
            };

            Some(Ok(Some(result as u64)))
        }

        ("java/util/Optional", "ifPresent") => {
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);
            let (present, val) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (fields.get("present").copied().unwrap_or(0), fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0))
            } else {
                (0, 0)
            };

            if present != 0 && consumer_id != 0 {
                if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[val]) {
                    return Some(Err(e));
                }
            }

            Some(Ok(None))
        }

        ("java/util/Optional", crate::vm::METHOD_GET) | ("java/util/OptionalInt", "getAsInt") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                return Some(Ok(Some(fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64)));
            }

            Some(Ok(Some(0)))
        }

        ("java/util/Optional", "orElse") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if fields.get("present").copied().unwrap_or(0) != 0 {
                    return Some(Ok(Some(fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64)));
                }
            }

            Some(Ok(Some(other_id as u64)))
        }

        ("java/util/Optional", "map") => {
            let this_id = ctx.this();
            let func_id = ctx.arg(1);
            let (present, val) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (fields.get("present").copied().unwrap_or(0), fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0))
            } else {
                (0, 0)
            };

            if present == 0 {
                let id = make_optional(ctx.vm, None);
                return Some(Ok(Some(id as u64)));
            }

            let res = match invoke_instance_method(ctx.vm, func_id, "apply", &[val]) {
                Ok(r) => r as u32,
                Err(e) => return Some(Err(e)),
            };

            let id = make_optional(ctx.vm, if res == 0 { None } else { Some(res) });
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Optional", "filter") => {
            let this_id = ctx.this();
            let pred_id = ctx.arg(1);
            let (present, val) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (fields.get("present").copied().unwrap_or(0), fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0))
            } else {
                (0, 0)
            };

            if present == 0 {
                let id = make_optional(ctx.vm, None);
                return Some(Ok(Some(id as u64)));
            }

            let res = match invoke_instance_method(ctx.vm, pred_id, "test", &[val]) {
                Ok(r) => r,
                Err(e) => return Some(Err(e)),
            };

            let id = make_optional(ctx.vm, if res != 0 { Some(val) } else { None });
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Optional", "flatMap") => {
            let this_id = ctx.this();
            let func_id = ctx.arg(1);
            let (present, val) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (fields.get("present").copied().unwrap_or(0), fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0))
            } else {
                (0, 0)
            };

            if present == 0 {
                let id = make_optional(ctx.vm, None);
                return Some(Ok(Some(id as u64)));
            }

            let res = match invoke_instance_method(ctx.vm, func_id, "apply", &[val]) {
                Ok(r) => r as u32,
                Err(e) => return Some(Err(e)),
            };

            if res == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            Some(Ok(Some(res as u64)))
        }

        ("java/util/Optional", "orElseGet") => {
            let this_id = ctx.this();
            let supplier_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if fields.get("present").copied().unwrap_or(0) != 0 {
                    return Some(Ok(Some(fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64)));
                }
            }

            let res = match invoke_instance_method(ctx.vm, supplier_id, crate::vm::METHOD_GET, &[]) {
                Ok(r) => r,
                Err(e) => return Some(Err(e)),
            };

            Some(Ok(Some(res)))
        }

        ("java/util/Optional", "orElseThrow") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if fields.get("present").copied().unwrap_or(0) != 0 {
                    return Some(Ok(Some(fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64)));
                }
            }

            if ctx.sig.unwrap_or("").contains("Supplier") {
                let supplier_id = ctx.arg(1);
                let res = match invoke_instance_method(ctx.vm, supplier_id, crate::vm::METHOD_GET, &[]) {
                    Ok(r) => r as u32,
                    Err(e) => return Some(Err(e)),
                };

                let exc_class = match ctx.vm.heap.get(res) {
                    Some(DalvikObject::Instance { class_name, .. }) => crate::native::common::clean_class_name(class_name).replace('/', "."),
                    _ => "java.lang.RuntimeException".to_string(),
                };

                return Some(Err(exc_class));
            }

            Some(Err("java.util.NoSuchElementException".to_string()))
        }

        ("java/util/OptionalInt", "empty") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/OptionalInt;"),
                fields: crate::hash::InternalMap::default().into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/OptionalInt", "of") => {
            let val = ctx.this();
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("present".to_string(), 1);
            fields.insert(crate::vm::FIELD_VALUE.to_string(), val);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/OptionalInt;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/OptionalInt", "isPresent") => {
            let this_id = ctx.this();
            let present = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("present").copied().unwrap_or(0)
            } else { 0 };
            Some(Ok(Some(present as u64)))
        }

        ("java/util/OptionalInt", "orElse") => {
            let this_id = ctx.this();
            let other = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if fields.get("present").copied().unwrap_or(0) != 0 {
                    return Some(Ok(Some(fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64)));
                }
            }

            Some(Ok(Some(other as u64)))
        }

        ("java/util/OptionalLong", "empty") => {
            let id = make_optional_long(ctx.vm, None);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/OptionalLong", "of") => {
            let id = make_optional_long(ctx.vm, Some(ctx.arg_u64(0) as i64));
            Some(Ok(Some(id as u64)))
        }

        ("java/util/OptionalLong", "getAsLong") => {
            let this_id = ctx.this();
            match optional_long_value(ctx.vm, this_id) {
                Some(v) => Some(Ok(Some(v as u64))),
                None => Some(Err("java.util.NoSuchElementException".to_string())),
            }
        }

        ("java/util/OptionalLong", "orElse") => {
            let this_id = ctx.this();
            match optional_long_value(ctx.vm, this_id) {
                Some(v) => Some(Ok(Some(v as u64))),
                None => Some(Ok(Some(ctx.arg_u64(1)))),
            }
        }

        ("java/util/OptionalLong", "ifPresent") => {
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);
            if let Some(v) = optional_long_value(ctx.vm, this_id) {
                if consumer_id != 0 {
                    let bits = v as u64;
                    if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[bits as u32, (bits >> 32) as u32]) {
                        return Some(Err(e));
                    }
                }
            }

            Some(Ok(None))
        }

        ("java/util/OptionalDouble", "empty") => {
            let id = make_optional_double(ctx.vm, None);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/OptionalDouble", "of") => {
            let id = make_optional_double(ctx.vm, Some(f64::from_bits(ctx.arg_u64(0))));
            Some(Ok(Some(id as u64)))
        }

        ("java/util/OptionalDouble", "getAsDouble") => {
            let this_id = ctx.this();
            match optional_double_value(ctx.vm, this_id) {
                Some(v) => Some(Ok(Some(v.to_bits()))),
                None => Some(Err("java.util.NoSuchElementException".to_string())),
            }
        }

        ("java/util/OptionalDouble", "orElse") => {
            let this_id = ctx.this();
            match optional_double_value(ctx.vm, this_id) {
                Some(v) => Some(Ok(Some(v.to_bits()))),
                None => Some(Ok(Some(ctx.arg_u64(1)))),
            }
        }

        ("java/util/OptionalDouble", "ifPresent") => {
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);
            if let Some(v) = optional_double_value(ctx.vm, this_id) {
                if consumer_id != 0 {
                    let bits = v.to_bits();
                    if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[bits as u32, (bits >> 32) as u32]) {
                        return Some(Err(e));
                    }
                }
            }

            Some(Ok(None))
        }

        _ => None,
    }
}
