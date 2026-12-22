use super::*;
pub(super) fn read_all_stream_bytes(vm: &Vm, in_id: u32) -> Vec<u8> {
    let mut target_id = in_id;
    while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(target_id) {
        if !fields.contains_key(crate::vm::FIELD_BUF) && !fields.contains_key(crate::vm::FIELD_PATH) {
            if let Some(&nested) = fields.get(crate::vm::FIELD_IN) {
                if nested != 0 && nested != target_id {
                    target_id = nested;
                    continue;
                }
            }
        }
        break;
    }
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(target_id) {
        if let Some(&buf_id) = fields.get(crate::vm::FIELD_BUF) {
            let pos = fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize;
            let count = fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize;
            if let Some(DalvikObject::Array {
                data: ArrayData::Byte(b),
                ..
            }) = vm.heap.get(buf_id)
            {
                let end = count.min(b.len());
                let start = pos.min(end);
                return b[start..end].iter().map(|&x| x as u8).collect();
            }
        }
    }
    let path = get_file_path(vm, target_id).unwrap_or_default();
    if !path.is_empty() {
        if let Ok(file) = std::fs::File::open(&path) {
            use std::io::Read;
            let mut bytes = Vec::new();
            if file.take(512 * 1024 * 1024 + 1).read_to_end(&mut bytes).is_ok()
                && bytes.len() <= 512 * 1024 * 1024
            {
                return bytes;
            }
        }
    }

    Vec::new()
}

pub(super) fn write_to_stream(vm: &mut Vm, out_id: u32, data: &[u8]) {
    let mut target_id = out_id;
    while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(target_id) {
        if !fields.contains_key(crate::vm::FIELD_BUF) && !fields.contains_key(crate::vm::FIELD_PATH) {
            if let Some(&nested) = fields.get(crate::vm::FIELD_OUT) {
                if nested != 0 && nested != target_id {
                    target_id = nested;
                    continue;
                }
            }
        }

        break;
    }

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(target_id) {
        if let Some(&buf_id) = fields.get(crate::vm::FIELD_BUF) {
            let count = fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize;
            if let Some(DalvikObject::Array {
                data: ArrayData::Byte(buf),
                ..
            }) = vm.heap.get_mut(buf_id)
            {
                let required = count + data.len();
                if required > buf.len() {
                    let new_cap = (buf.len() * 2).max(required).max(32);
                    buf.resize(new_cap, 0);
                }

                for (i, &b) in data.iter().enumerate() {
                    buf[count + i] = b as i8;
                }
            }

            set_field(vm, target_id, crate::vm::FIELD_COUNT, (count + data.len()) as u32);

            return;
        }
    }

    let path = get_file_path(vm, target_id).unwrap_or_default();
    if !path.is_empty() {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = f.write_all(data);
        }
    }
}

pub(super) fn parse_manifest(bytes: &[u8]) -> (Vec<(String, String)>, Vec<(String, Vec<(String, String)>)>) {
    let s = String::from_utf8_lossy(bytes);
    let mut lines: Vec<String> = Vec::new();
    for raw_line in s.lines() {
        let trimmed_end = raw_line.trim_end_matches('\r');
        if trimmed_end.starts_with(' ') {
            if let Some(last) = lines.last_mut() {
                last.push_str(&trimmed_end[1..]);
                continue;
            }
        }

        lines.push(trimmed_end.to_string());
    }

    let mut main_attrs = Vec::new();
    let mut entries = Vec::new();
    let mut current_entry: Option<(String, Vec<(String, String)>)> = None;
    let mut in_main = true;

    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if in_main {
                in_main = false;
            } else if let Some(e) = current_entry.take() {
                entries.push(e);
            }

            continue;
        }

        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim().to_string();
            let v = v.trim_start().to_string();
            if in_main {
                main_attrs.push((k, v));
            } else if k.eq_ignore_ascii_case("Name") {
                if let Some(e) = current_entry.take() {
                    entries.push(e);
                }

                current_entry = Some((v, Vec::new()));
            } else if let Some((_, ref mut attrs)) = current_entry {
                attrs.push((k, v));
            }
        }
    }

    if let Some(e) = current_entry.take() {
        entries.push(e);
    }

    (main_attrs, entries)
}

pub(super) fn write_manifest_line(out: &mut Vec<u8>, line: &str) {
    let bytes = line.as_bytes();
    if bytes.len() <= 72 {
        out.extend_from_slice(bytes);
        out.extend_from_slice(b"\r\n");
    } else {
        out.extend_from_slice(&bytes[..72]);
        out.extend_from_slice(b"\r\n");
        let mut rem = &bytes[72..];

        while rem.len() > 71 {
            out.push(b' ');
            out.extend_from_slice(&rem[..71]);
            out.extend_from_slice(b"\r\n");
            rem = &rem[71..];
        }

        if !rem.is_empty() {
            out.push(b' ');
            out.extend_from_slice(rem);
            out.extend_from_slice(b"\r\n");
        }
    }
}

#[cold]
#[inline(never)]
pub(super) fn manifest_invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match ctx.method {
    "<init>" => {
        let this_id = ctx.this();
        let in_stream = ctx.arg(1);
        let attr_id = ctx.vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/jar/Attributes;"),
            fields: {
                let mut f = crate::vm::InstanceFields::default();
                f.set_coll_len(0);
                f
            },
        });

        let entries_id = ctx.vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/HashMap;"),
            fields: {
                let mut f = crate::vm::InstanceFields::default();
                f.set_coll_len(0);
                f
            },
        });

        if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
            fields.insert("mainAttributes".to_string(), attr_id);
            fields.insert("entries".to_string(), entries_id);
        }

        if in_stream != 0 {
            let bytes = read_all_stream_bytes(ctx.vm, in_stream);
            if !bytes.is_empty() {
                let (main_attrs, entries) = parse_manifest(&bytes);
                let mut main_ids = Vec::new();
                for (k, v) in main_attrs {
                    let kid = ctx.vm.heap.alloc_string(&k);
                    let kid = attributes_name_key(ctx.vm, kid);
                    let vid = ctx.vm.heap.alloc_string(&v);
                    main_ids.push((kid, vid));
                }

                let main_len = main_ids.len() as u32;
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(attr_id) {
                    for (i, (kid, vid)) in main_ids.into_iter().enumerate() {
                        fields.set_key((i) as usize, kid);
                        fields.set_val((i) as usize, vid);
                    }

                    fields.set_coll_len((main_len) as usize);
                }

                let mut entry_objs = Vec::new();
                for (entry_name, entry_attrs) in entries {
                    let name_id = ctx.vm.heap.alloc_string(&entry_name);
                    let mut sub_ids = Vec::new();
                    for (k, v) in entry_attrs {
                        let kid = ctx.vm.heap.alloc_string(&k);
                        let kid = attributes_name_key(ctx.vm, kid);
                        let vid = ctx.vm.heap.alloc_string(&v);
                        sub_ids.push((kid, vid));
                    }

                    let mut f = crate::vm::InstanceFields::default();
                    f.set_coll_len((sub_ids.len() as u32) as usize);
                    for (i, (kid, vid)) in sub_ids.into_iter().enumerate() {
                        f.set_key((i) as usize, kid);
                        f.set_val((i) as usize, vid);
                    }

                    let sub_attr_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                        class_name: crate::vm::intern_class_name("Ljava/util/jar/Attributes;"),
                        fields: f,
                    });

                    entry_objs.push((name_id, sub_attr_id));
                }

                let entry_len = entry_objs.len() as u32;
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(entries_id) {
                    for (i, (name_id, sub_attr_id)) in entry_objs.into_iter().enumerate() {
                        fields.set_key((i) as usize, name_id);
                        fields.set_val((i) as usize, sub_attr_id);
                    }

                    fields.set_coll_len((entry_len) as usize);
                }
            }
        }

        Some(Ok(None))
    }

    "getMainAttributes" => {
        let this_id = ctx.this();
        let attr_id = field_u32(ctx.vm, this_id, "mainAttributes");

        Some(Ok(Some(attr_id as u64)))
    }

    "getEntries" => {
        let this_id = ctx.this();
        let entries_id = field_u32(ctx.vm, this_id, "entries");

        Some(Ok(Some(entries_id as u64)))
    }

    crate::vm::METHOD_CLEAR => {
        let this_id = ctx.this();
        if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
            let main_attrs = fields.get("mainAttributes").copied().unwrap_or(0);
            let entries = fields.get("entries").copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(main_attrs) {
                fields.clear();
                fields.set_coll_len((0) as usize);
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(entries) {
                fields.clear();
                fields.set_coll_len((0) as usize);
            }
        }

        Some(Ok(None))
    }

    "clone" => {
        let this_id = ctx.this();
        let (main_attrs, entries) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
            (
                fields.get("mainAttributes").copied().unwrap_or(0),
                fields.get("entries").copied().unwrap_or(0),
            )
        } else {
            (0, 0)
        };

        let new_main = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(main_attrs) {
            ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/jar/Attributes;"),
                fields: fields.clone(),
            })
        } else {
            0
        };

        let new_entries = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(entries) {
            ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/HashMap;"),
                fields: fields.clone(),
            })
        } else {
            0
        };

        let new_id = ctx.vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/jar/Manifest;"),
            fields: {
                let mut f = crate::hash::InternalMap::default();
                f.insert("mainAttributes".to_string(), new_main);
                f.insert("entries".to_string(), new_entries);
                f.into()
            },
        });

        Some(Ok(Some(new_id as u64)))
    }

    "write" => {
        let this_id = ctx.this();
        let out_id = ctx.arg(1);
        let (main_attrs, entries) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
            (
                fields.get("mainAttributes").copied().unwrap_or(0),
                fields.get("entries").copied().unwrap_or(0),
            )
        } else {
            (0, 0)
        };

        let mut out_bytes = Vec::new();
        if main_attrs != 0 {
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(main_attrs) {
                let size = fields.coll_len() as u32;
                let mut main_list = Vec::new();
                for i in 0..size {
                    let k_id = fields.key_ref((i) as usize).copied().unwrap_or(0);
                    let v_id = fields.val_ref((i) as usize).copied().unwrap_or(0);
                    let k = crate::native::common::string_arg(ctx.vm, k_id);
                    let v = crate::native::common::string_arg(ctx.vm, v_id);

                    if !k.is_empty() {
                        main_list.push((k, v));
                    }
                }

                if let Some(pos) = main_list.iter().position(|(k, _)| k.eq_ignore_ascii_case("Manifest-Version")) {
                    let (k, v) = main_list.remove(pos);
                    write_manifest_line(&mut out_bytes, &format!("{}: {}", k, v));
                }

                for (k, v) in main_list {
                    write_manifest_line(&mut out_bytes, &format!("{}: {}", k, v));
                }
            }
        }

        out_bytes.extend_from_slice(b"\r\n");
        if entries != 0 {
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(entries) {
                let size = fields.coll_len() as u32;
                for i in 0..size {
                    let name_id = fields.key_ref((i) as usize).copied().unwrap_or(0);
                    let entry_attr_id = fields.val_ref((i) as usize).copied().unwrap_or(0);
                    let name = crate::native::common::string_arg(ctx.vm, name_id);

                    if !name.is_empty() {
                        write_manifest_line(&mut out_bytes, &format!("Name: {}", name));
                        if let Some(DalvikObject::Instance { fields: ef, .. }) = ctx.vm.heap.get(entry_attr_id) {
                            let esize = ef.coll_len() as u32;
                            for j in 0..esize {
                                let ek_id = ef.key_ref((j) as usize).copied().unwrap_or(0);
                                let ev_id = ef.val_ref((j) as usize).copied().unwrap_or(0);
                                let ek = crate::native::common::string_arg(ctx.vm, ek_id);
                                let ev = crate::native::common::string_arg(ctx.vm, ev_id);

                                if !ek.is_empty() {
                                    write_manifest_line(&mut out_bytes, &format!("{}: {}", ek, ev));
                                }
                            }
                        }

                        out_bytes.extend_from_slice(b"\r\n");
                    }
                }
            }
        }

        write_to_stream(ctx.vm, out_id, &out_bytes);
        Some(Ok(None))
    }

        _ => None,
    }
}
