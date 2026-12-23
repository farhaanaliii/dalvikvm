use super::*;

// Bundle properties from a zip entry, capped the same way the other zip
// entry paths are capped: read at most cap + 1 bytes so a deflate bomb
// entry is refused instead of expanding without bound.
fn read_capped_bundle_text(reader: impl std::io::Read, cap: u64) -> Option<String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    if reader.take(cap + 1).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > cap {
        return None;
    }

    String::from_utf8(bytes).ok()
}

#[cold]
#[inline(never)]
pub(super) fn locale_invoke(clean: &str, ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match (clean, ctx.method) {
        ("java/util/Locale", "<init>") => {
            let this_id = ctx.this();
            let lang_id = ctx.arg(1);
            let country_id = ctx.arg(2);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("language".to_string(), lang_id);
                fields.insert("country".to_string(), country_id);
            }
            Some(Ok(None))
        }
        ("java/util/Locale", "getDefault") => {
            let lang_id = ctx.vm.heap.alloc_string("en");
            let country_id = ctx.vm.heap.alloc_string("US");
            let mut f = crate::hash::InternalMap::default();
            f.insert("language".to_string(), lang_id);
            f.insert("country".to_string(), country_id);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Locale;"),
                fields: f.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/Locale", "getLanguage") => {
            let id = ctx.vm.heap.alloc_string("en");
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Locale", "getCountry") => {
            let id = ctx.vm.heap.alloc_string("US");
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Locale", crate::vm::METHOD_TO_STRING) => {
            let id = ctx.vm.heap.alloc_string("en_US");
            Some(Ok(Some(id as u64)))
        }

        ("java/util/ResourceBundle", "getBundle") => {
            let bundle_name_id = ctx.this();
            let bundle_name = ctx
                .vm
                .heap
                .get_string(bundle_name_id)
                .unwrap_or("")
                .to_string();
            let rel_path = format!("{}.properties", bundle_name.replace('.', "/"));
            let mut prop_fields = crate::hash::InternalMap::default();

            if let Some(cp) = ctx.vm.properties.get("java.class.path").cloned() {
                for entry in crate::vm::split_paths(&cp) {
                    let disk_path = std::path::Path::new(entry).join(&rel_path);
                    if let Ok(text) = std::fs::read_to_string(&disk_path) {
                        parse_bundle_properties(ctx.vm, &text, &mut prop_fields);
                        continue;
                    }
                    if let Ok(file) = std::fs::File::open(entry) {
                        if let Ok(mut archive) = ::zip::ZipArchive::new(file) {
                            if let Ok(zf) = archive.by_name(&rel_path) {
                                if let Some(text) = read_capped_bundle_text(zf, crate::vm::MAX_ZIP_ENTRY_BYTES) {
                                    parse_bundle_properties(ctx.vm, &text, &mut prop_fields);
                                }
                            }
                        }
                    }
                }
            }

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ResourceBundle;"),
                fields: prop_fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/ResourceBundle", "getString") | ("java/util/ResourceBundle", "getObject") => Some(resource_bundle_get_object(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/util/ResourceBundle", "getKeys") => {
            let this_id = ctx.this();
            let mut keys: Vec<&'static str> = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.keys().collect(),
                _ => Vec::new(),
            };

            keys.sort();
            let key_ids: Vec<u32> = keys.iter().map(|k| ctx.vm.heap.alloc_string(k)).collect();
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/String;"),
                data: ArrayData::Object(key_ids),
            });

            let mut enum_fields = crate::hash::InternalMap::default();
            enum_fields.insert("elements".to_string(), arr_id);
            match enum_fields.get_mut(crate::vm::FIELD_CURSOR) { Some(v) => *v = 0, None => { enum_fields.insert(crate::vm::FIELD_CURSOR.to_string(), 0); } }
            let enum_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ResourceBundle$KeyEnumeration;"),
                fields: enum_fields.into(),
            });

            Some(Ok(Some(enum_id as u64)))
        }

        ("java/util/ResourceBundle$KeyEnumeration", "hasMoreElements") => Some(key_enumeration_has_more(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/util/ResourceBundle$KeyEnumeration", "nextElement") => Some(key_enumeration_next(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        _ => None,
    }
}

#[cold]
#[inline(never)]
pub(super) fn jar_invoke(clean: &str, ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match (clean, ctx.method) {
        ("java/util/jar/Attributes", "<init>") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.set_coll_len(0_usize);
            }

            if other_id != 0 {
                for (k, v) in ctx.vm.heap.map_entries(other_id) {
                    let k = attributes_name_key(ctx.vm, k);
                    ctx.vm.map_put(this_id, k, v);
                }
            }

            Some(Ok(None))
        }

        ("java/util/jar/Attributes", "clone") => {
            let this_id = ctx.this();
            let new_fields = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.clone()
            } else {
                crate::vm::InstanceFields::default()
            };

            let new_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/jar/Attributes;"),
                fields: new_fields,
            });

            Some(Ok(Some(new_id as u64)))
        }

        ("java/util/jar/Attributes$Name", "<init>") => {
            let this_id = ctx.this();
            let name_id = ctx.arg(1);
            set_field(ctx.vm, this_id, crate::vm::FIELD_NAME, name_id);

            Some(Ok(None))
        }

        ("java/util/jar/Attributes$Name", crate::vm::METHOD_EQUALS) => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            let name_of = |vm: &Vm, id: u32| match vm.heap.get(id) {
                Some(DalvikObject::Instance { class_name, fields }) if clean_class_name(class_name) == "java/util/jar/Attributes$Name" => {
                    fields.get(crate::vm::FIELD_NAME).and_then(|&name_id| vm.heap.get_string(name_id)).map(|name| name.to_string())
                }
                _ => None,
            };

            let equal = match (name_of(ctx.vm, this_id), name_of(ctx.vm, other_id)) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(&b),
                _ => false,
            };

            Some(ctx.ok_bool(equal))
        }

        ("java/util/jar/Attributes$Name", crate::vm::METHOD_HASH_CODE) => {
            let this_id = ctx.this();
            Some(ctx.ok_val(crate::native::common::object_hash(ctx.vm, this_id) as u64))
        }

        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::read_capped_bundle_text;

    #[test]
    fn bundle_entry_cap_fires_and_legit_bundle_loads() {
        let legit = "greeting=hello\nfarewell=bye\n";
        assert_eq!(read_capped_bundle_text(legit.as_bytes(), 1024).as_deref(), Some(legit));
        assert_eq!(read_capped_bundle_text(legit.as_bytes(), legit.len() as u64).as_deref(), Some(legit));

        // Expanded entry over the cap is refused, not materialized.
        let bomb = vec![b'x'; 4096];
        assert_eq!(read_capped_bundle_text(&bomb[..], 1024), None);
        assert_eq!(read_capped_bundle_text(&[0xff, 0xfe][..], 1024), None);
    }
}
