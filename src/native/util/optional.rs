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
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(id)
        && fields.get("present").copied().unwrap_or(0) != 0 {
        let low = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
        let high = fields.get(crate::vm::FIELD_VALUE_HIGH).copied().unwrap_or(0) as u64;
        return Some((low | (high << 32)) as i64);
    }

    None
}

pub(super) fn optional_double_value(vm: &Vm, id: u32) -> Option<f64> {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(id)
        && fields.get("present").copied().unwrap_or(0) != 0 {
        let low = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
        let high = fields.get(crate::vm::FIELD_VALUE_HIGH).copied().unwrap_or(0) as u64;
        return Some(f64::from_bits(low | (high << 32)));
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

            if present != 0 && consumer_id != 0
                && let Err(e) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[val]) {
                return Some(Err(e));
            }

            Some(Ok(None))
        }

        ("java/util/Optional", crate::vm::METHOD_GET) | ("java/util/OptionalInt", "getAsInt") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
                && fields.get("present").copied().unwrap_or(0) != 0 {
                return Some(Ok(Some(fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64)));
            }

            Some(Err("java.util.NoSuchElementException:No value present".to_string()))
        }

        ("java/util/Optional", "orElse") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
                && fields.get("present").copied().unwrap_or(0) != 0 {
                return Some(Ok(Some(fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64)));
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
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
                && fields.get("present").copied().unwrap_or(0) != 0 {
                return Some(Ok(Some(fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64)));
            }

            let res = match invoke_instance_method(ctx.vm, supplier_id, crate::vm::METHOD_GET, &[]) {
                Ok(r) => r,
                Err(e) => return Some(Err(e)),
            };

            Some(Ok(Some(res)))
        }

        ("java/util/Optional", "orElseThrow") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
                && fields.get("present").copied().unwrap_or(0) != 0 {
                return Some(Ok(Some(fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64)));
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

        ("java/util/OptionalInt", "isPresent") | ("java/util/OptionalInt", crate::vm::METHOD_IS_EMPTY) => {
            let this_id = ctx.this();
            let present = field_u32(ctx.vm, this_id, "present");
            Some(Ok(Some(if ctx.method == "isPresent" { present } else { 1 - present } as u64)))
        }

        ("java/util/OptionalInt", "orElse") => {
            let this_id = ctx.this();
            let other = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
                && fields.get("present").copied().unwrap_or(0) != 0 {
                return Some(Ok(Some(fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64)));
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
            if let Some(v) = optional_long_value(ctx.vm, this_id) && consumer_id != 0 {
                let bits = v as u64;
                if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[bits as u32, (bits >> 32) as u32]) {
                    return Some(Err(e));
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
            if let Some(v) = optional_double_value(ctx.vm, this_id) && consumer_id != 0 {
                let bits = v.to_bits();
                if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[bits as u32, (bits >> 32) as u32]) {
                    return Some(Err(e));
                }
            }

            Some(Ok(None))
        }

        ("java/util/Optional", "or") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, "present") != 0 {
                return Some(Ok(Some(this_id as u64)));
            }
            let supplier_id = ctx.arg(1);
            if supplier_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let res = match invoke_instance_method(ctx.vm, supplier_id, crate::vm::METHOD_GET, &[]) {
                Ok(r) => r as u32,
                Err(e) => return Some(Err(e)),
            };
            if res == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            Some(Ok(Some(res as u64)))
        }

        ("java/util/Optional", "ifPresentOrElse") => {
            let this_id = ctx.this();
            let (present, val) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (fields.get("present").copied().unwrap_or(0), fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0))
            } else {
                (0, 0)
            };
            let result = if present != 0 {
                invoke_instance_method(ctx.vm, ctx.arg(1), crate::vm::METHOD_ACCEPT, &[val])
            } else {
                invoke_instance_method(ctx.vm, ctx.arg(2), "run", &[])
            };
            Some(match result {
                Ok(_) => Ok(None),
                Err(e) => Err(e),
            })
        }

        ("java/util/Optional", "stream") => {
            let this_id = ctx.this();
            let elems = if field_u32(ctx.vm, this_id, "present") != 0 {
                vec![field_u32(ctx.vm, this_id, crate::vm::FIELD_VALUE)]
            } else {
                Vec::new()
            };
            Some(Ok(Some(alloc_stream(ctx.vm, elems) as u64)))
        }

        ("java/util/OptionalInt", "stream") | ("java/util/OptionalLong", "stream") | ("java/util/OptionalDouble", "stream") => {
            let kind = match clean {
                "java/util/OptionalInt" => 0,
                "java/util/OptionalLong" => 1,
                _ => 2,
            };
            let this_id = ctx.this();
            let vals = if field_u32(ctx.vm, this_id, "present") != 0 {
                let low = field_u32(ctx.vm, this_id, crate::vm::FIELD_VALUE) as u64;
                let high = field_u32(ctx.vm, this_id, crate::vm::FIELD_VALUE_HIGH) as u64;
                vec![if kind == 0 { low } else { low | (high << 32) }]
            } else {
                Vec::new()
            };
            Some(Ok(Some(alloc_prim(ctx.vm, kind, vals) as u64)))
        }

        ("java/util/OptionalInt", "ifPresent") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, "present") != 0 {
                let val = field_u32(ctx.vm, this_id, crate::vm::FIELD_VALUE);
                if let Err(e) = invoke_instance_method(ctx.vm, ctx.arg(1), crate::vm::METHOD_ACCEPT, &[val]) {
                    return Some(Err(e));
                }
            }
            Some(Ok(None))
        }

        ("java/util/OptionalInt", "orElseGet") | ("java/util/OptionalLong", "orElseGet") | ("java/util/OptionalDouble", "orElseGet") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, "present") != 0 {
                let low = field_u32(ctx.vm, this_id, crate::vm::FIELD_VALUE) as u64;
                let high = field_u32(ctx.vm, this_id, crate::vm::FIELD_VALUE_HIGH) as u64;
                return Some(Ok(Some(if clean == "java/util/OptionalInt" { low } else { low | (high << 32) })));
            }
            let name = match clean {
                "java/util/OptionalInt" => "getAsInt",
                "java/util/OptionalLong" => "getAsLong",
                _ => "getAsDouble",
            };
            match invoke_instance_method(ctx.vm, ctx.arg(1), name, &[]) {
                Ok(r) => Some(Ok(Some(r))),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/OptionalInt", "orElseThrow") | ("java/util/OptionalLong", "orElseThrow") | ("java/util/OptionalDouble", "orElseThrow") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, "present") != 0 {
                let low = field_u32(ctx.vm, this_id, crate::vm::FIELD_VALUE) as u64;
                let high = field_u32(ctx.vm, this_id, crate::vm::FIELD_VALUE_HIGH) as u64;
                return Some(Ok(Some(if clean == "java/util/OptionalInt" { low } else { low | (high << 32) })));
            }
            if ctx.sig.unwrap_or("").contains("Supplier") {
                let res = match invoke_instance_method(ctx.vm, ctx.arg(1), crate::vm::METHOD_GET, &[]) {
                    Ok(r) => r as u32,
                    Err(e) => return Some(Err(e)),
                };
                let exc_class = match ctx.vm.heap.get(res) {
                    Some(DalvikObject::Instance { class_name, .. }) => crate::native::common::clean_class_name(class_name).replace('/', "."),
                    _ => "java.lang.RuntimeException".to_string(),
                };
                return Some(Err(exc_class));
            }
            Some(Err("java.util.NoSuchElementException:No value present".to_string()))
        }

        ("java/util/Optional", crate::vm::METHOD_EQUALS) => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            let other_class = match ctx.vm.heap.get(other_id) {
                Some(DalvikObject::Instance { class_name, .. }) => *class_name,
                _ => "",
            };
            if other_class != "Ljava/util/Optional;" {
                return Some(Ok(Some(0)));
            }
            let this_present = field_u32(ctx.vm, this_id, "present") != 0;
            let other_present = field_u32(ctx.vm, other_id, "present") != 0;
            if this_present != other_present {
                return Some(Ok(Some(0)));
            }
            if !this_present {
                return Some(Ok(Some(1)));
            }
            let a = field_u32(ctx.vm, this_id, crate::vm::FIELD_VALUE);
            let b = field_u32(ctx.vm, other_id, crate::vm::FIELD_VALUE);
            Some(Ok(Some(stream_key_equal(ctx.vm, a, b) as u64)))
        }

        ("java/util/Optional", crate::vm::METHOD_HASH_CODE) => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, "present") == 0 {
                return Some(Ok(Some(0)));
            }
            let val = field_u32(ctx.vm, this_id, crate::vm::FIELD_VALUE);
            Some(Ok(Some(object_hash(ctx.vm, val) as u64)))
        }

        ("java/util/Optional", crate::vm::METHOD_TO_STRING)
        | ("java/util/OptionalInt", crate::vm::METHOD_TO_STRING)
        | ("java/util/OptionalLong", crate::vm::METHOD_TO_STRING)
        | ("java/util/OptionalDouble", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let name = clean.rsplit('/').next().unwrap_or(clean);
            let text = if field_u32(ctx.vm, this_id, "present") == 0 {
                format!("{}.empty", name)
            } else if clean == "java/util/Optional" {
                format!("Optional[{}]", value_to_string(ctx.vm, field_u32(ctx.vm, this_id, crate::vm::FIELD_VALUE)))
            } else {
                let low = field_u32(ctx.vm, this_id, crate::vm::FIELD_VALUE) as u64;
                let high = field_u32(ctx.vm, this_id, crate::vm::FIELD_VALUE_HIGH) as u64;
                let bits = low | (high << 32);
                match clean {
                    "java/util/OptionalInt" => format!("OptionalInt[{}]", low as u32 as i32),
                    "java/util/OptionalLong" => format!("OptionalLong[{}]", bits as i64),
                    _ => format!("OptionalDouble[{}]", f64::from_bits(bits)),
                }
            };
            Some(Ok(Some(ctx.vm.heap.alloc_string(&text) as u64)))
        }

        _ => None,
    }
}
