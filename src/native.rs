use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use base64::prelude::*;
use sha2::Digest as Sha2Digest;

use crate::vm::{ArrayData, DalvikObject, NativeResource, Vm};

pub fn is_native_class(class_name: &str) -> bool {
    let clean = class_name.trim_matches(['L', ';']);
    clean.starts_with("java/")
        || clean.starts_with("javax/")
        || clean.starts_with("sun/")
        || clean.starts_with("com/sun/")
}

pub fn invoke_native(
    vm: &mut Vm,
    class_name: &str,
    method_name: &str,
    shorty: &str,
    _sig: Option<&str>,
    _is_static: bool,
    args: &[u32],
) -> Result<Option<u64>, String> {
    let clean_class = class_name.trim_matches(['L', ';']);

    match (clean_class, method_name) {
        ("java/lang/Object", "<init>") => Ok(None),
        ("java/lang/Object", "hashCode") => {
            let this_id = args.first().copied().unwrap_or(0);
            Ok(Some(this_id as u64))
        }
        ("java/lang/Object", "equals") => {
            let a = args.first().copied().unwrap_or(0);
            let b = args.get(1).copied().unwrap_or(0);
            Ok(Some(if a == b { 1 } else { 0 }))
        }
        ("java/lang/Object", "getClass") => {
            let this_id = args.first().copied().unwrap_or(0);
            let class_str = match vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, .. }) => class_name.clone(),
                Some(DalvikObject::String(_)) => "Ljava/lang/String;".to_string(),
                Some(DalvikObject::Array { element_type, .. }) => format!("[{}", element_type),
                _ => "Ljava/lang/Object;".to_string(),
            };
            let id = vm.heap.alloc(DalvikObject::Class(class_str));
            Ok(Some(id as u64))
        }
        ("java/lang/Object", "toString") => {
            let this_id = args.first().copied().unwrap_or(0);
            let s = format!("java.lang.Object@{:x}", this_id);
            let id = vm.heap.alloc_string(&s);
            Ok(Some(id as u64))
        }
        ("java/lang/Object", "clone") => {
            let this_id = args.first().copied().unwrap_or(0);
            if this_id == 0 {
                return Err("NullPointerException in clone".to_string());
            }
            let cloned = match vm.heap.get(this_id) {
                Some(obj) => obj.clone(),
                None => return Err("NullPointerException in clone".to_string()),
            };
            let new_id = vm.heap.alloc(cloned);
            Ok(Some(new_id as u64))
        }

        ("java/lang/reflect/Array", "newInstance") => {
            let comp_type_id = args.first().copied().unwrap_or(0);
            let length = args.get(1).copied().unwrap_or(0) as usize;
            let comp_type_name = match vm.heap.get(comp_type_id) {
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
            let arr_id = vm.heap.alloc(DalvikObject::Array {
                element_type: elem_type,
                data,
            });
            Ok(Some(arr_id as u64))
        }
        ("java/lang/reflect/Array", "getLength") => {
            let arr_id = args.first().copied().unwrap_or(0);
            let len = match vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data, .. }) => data.len(),
                _ => 0,
            };
            Ok(Some(len as u64))
        }
        ("java/lang/reflect/Array", "get") => {
            let arr_id = args.first().copied().unwrap_or(0);
            let idx = args.get(1).copied().unwrap_or(0) as usize;
            match vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Object(objs), .. }) => {
                    let val = objs.get(idx).copied().unwrap_or(0);
                    Ok(Some(val as u64))
                }
                _ => Ok(Some(0)),
            }
        }
        ("java/lang/reflect/Array", "set") => {
            let arr_id = args.first().copied().unwrap_or(0);
            let idx = args.get(1).copied().unwrap_or(0) as usize;
            let val = args.get(2).copied().unwrap_or(0);
            if let Some(DalvikObject::Array { data: ArrayData::Object(objs), .. }) = vm.heap.get_mut(arr_id) {
                if idx < objs.len() {
                    objs[idx] = val;
                }
            }
            Ok(None)
        }

        ("java/lang/Class", "getName") => {
            let this_id = args.first().copied().unwrap_or(0);
            let name = match vm.heap.get(this_id) {
                Some(DalvikObject::Class(desc)) => {
                    desc.trim_matches(['L', ';']).replace('/', ".")
                }
                _ => "java.lang.Object".to_string(),
            };
            let id = vm.heap.alloc_string(&name);
            Ok(Some(id as u64))
        }
        ("java/lang/Class", "getSimpleName") => {
            let this_id = args.first().copied().unwrap_or(0);
            let name = match vm.heap.get(this_id) {
                Some(DalvikObject::Class(desc)) => {
                    let clean = desc.trim_matches(['L', ';']).replace('/', ".");
                    clean.split('.').last().unwrap_or(&clean).to_string()
                }
                _ => "Object".to_string(),
            };
            let id = vm.heap.alloc_string(&name);
            Ok(Some(id as u64))
        }
        ("java/lang/Class", "getClassLoader") => Ok(Some(0)),
        ("java/lang/Class", "getResourceAsStream") | ("java/lang/ClassLoader", "getResourceAsStream") => {
            let this_id = args.first().copied().unwrap_or(0);
            let name_id = args.get(1).copied().unwrap_or(0);
            let name = vm.heap.get_string(name_id).unwrap_or("").to_string();
            if name.is_empty() {
                return Ok(Some(0));
            }
            let res_path = if name.starts_with('/') {
                name[1..].to_string()
            } else {
                let class_name = if let Some(DalvikObject::Class(c)) = vm.heap.get(this_id) {
                    c.clone()
                } else if let Some(DalvikObject::Instance { class_name, .. }) = vm.heap.get(this_id) {
                    class_name.clone()
                } else {
                    "".to_string()
                };
                let clean = class_name.trim_matches(['L', ';']).replace('.', "/");
                if let Some(idx) = clean.rfind('/') {
                    format!("{}/{}", &clean[..idx], name)
                } else {
                    name.clone()
                }
            };

            let mut found_bytes = None;
            if let Some(cp) = vm.properties.get("java.class.path").cloned() {
                for entry in cp.split([';', ':']).filter(|s| !s.is_empty()) {
                    if let Ok(file) = std::fs::File::open(entry) {
                        let reader = std::io::BufReader::new(file);
                        if let Ok(mut archive) = zip::ZipArchive::new(reader) {
                            let clean_res = res_path.replace('\\', "/");
                            if let Ok(mut zf) = archive.by_name(&clean_res) {
                                use std::io::Read;
                                let mut buf = Vec::new();
                                if zf.read_to_end(&mut buf).is_ok() {
                                    found_bytes = Some(buf);
                                    break;
                                }
                            }
                        }
                    }
                    let disk_path = std::path::Path::new(entry).join(&res_path);
                    if disk_path.exists() {
                        if let Ok(data) = std::fs::read(disk_path) {
                            found_bytes = Some(data);
                            break;
                        }
                    }
                }
            }
            if found_bytes.is_none() {
                let p = std::path::Path::new(&res_path);
                if p.exists() {
                    if let Ok(data) = std::fs::read(p) {
                        found_bytes = Some(data);
                    }
                }
            }

            if let Some(bytes) = found_bytes {
                let len = bytes.len();
                let arr_id = vm.heap.alloc(DalvikObject::Array {
                    element_type: "[B".to_string(),
                    data: ArrayData::Byte(to_i8_vec(&bytes)),
                });
                let mut stream_fields = std::collections::HashMap::new();
                stream_fields.insert("buf".to_string(), arr_id);
                stream_fields.insert("pos".to_string(), 0);
                stream_fields.insert("count".to_string(), len as u32);
                let stream_id = vm.heap.alloc(DalvikObject::Instance {
                    class_name: "Ljava/io/ByteArrayInputStream;".to_string(),
                    fields: stream_fields,
                });
                return Ok(Some(stream_id as u64));
            }
            Ok(Some(0))
        },
        ("java/lang/Class", "desiredAssertionStatus") => Ok(Some(0)),
        ("java/lang/Class", "forName") => {
            let name_id = args.first().copied().unwrap_or(0);
            let name = vm.heap.get_string(name_id).unwrap_or("").to_string();
            let desc = format!("L{};", name.replace('.', "/"));
            let id = vm.heap.alloc(DalvikObject::Class(desc));
            Ok(Some(id as u64))
        }

        ("java/lang/AssertionError", "<init>")
        | ("java/lang/Throwable", "<init>")
        | ("java/lang/Exception", "<init>")
        | ("java/lang/RuntimeException", "<init>")
        | ("java/lang/Error", "<init>")
        | ("java/lang/ExceptionInInitializerError", "<init>") => {
            let this_id = args.first().copied().unwrap_or(0);
            if this_id != 0 {
                vm.record_exception_trace(this_id);
            }
            if args.len() > 1 {
                let arg1 = args[1];
                if vm.heap.get_string(arg1).is_some() {
                    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                        fields.insert("detailMessage".to_string(), arg1);
                    }
                } else if let Some(DalvikObject::Instance { class_name, .. }) = vm.heap.get(arg1) {
                    if class_name.contains("Throwable") || class_name.contains("Exception") || class_name.contains("Error") {
                        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                            fields.insert("cause".to_string(), arg1);
                            fields.insert("exception".to_string(), arg1);
                        }
                    }
                }
            }
            if args.len() > 2 {
                let arg2 = args[2];
                if let Some(DalvikObject::Instance { class_name, .. }) = vm.heap.get(arg2) {
                    if class_name.contains("Throwable") || class_name.contains("Exception") || class_name.contains("Error") {
                        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                            fields.insert("cause".to_string(), arg2);
                            fields.insert("exception".to_string(), arg2);
                        }
                    }
                }
            }
            Ok(None)
        }
        ("java/lang/ExceptionInInitializerError", "getException") => {
            let this_id = args.first().copied().unwrap_or(0);
            let ex_id = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                fields.get("exception").or_else(|| fields.get("cause")).copied().unwrap_or(0)
            } else {
                0
            };
            Ok(Some(ex_id as u64))
        }
        ("java/lang/Throwable", "getMessage") | ("java/lang/Throwable", "getLocalizedMessage") => {
            let this_id = args.first().copied().unwrap_or(0);
            let msg_id = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                fields.get("detailMessage").or_else(|| fields.get("message")).copied().unwrap_or(0)
            } else {
                0
            };
            Ok(Some(msg_id as u64))
        }
        ("java/lang/Throwable", "getCause") => {
            let this_id = args.first().copied().unwrap_or(0);
            let cause_id = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                fields.get("cause").or_else(|| fields.get("exception")).copied().unwrap_or(0)
            } else {
                0
            };
            Ok(Some(cause_id as u64))
        }
        ("java/lang/Throwable", "initCause") => {
            let this_id = args.first().copied().unwrap_or(0);
            let cause_id = args.get(1).copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("cause".to_string(), cause_id);
                fields.insert("exception".to_string(), cause_id);
            }
            Ok(Some(this_id as u64))
        }
        ("java/lang/Throwable", "fillInStackTrace") => {
            let this_id = args.first().copied().unwrap_or(0);
            if this_id != 0 {
                vm.record_exception_trace(this_id);
            }
            Ok(Some(this_id as u64))
        }
        ("java/lang/Throwable", "getStackTrace") => {
            let arr_id = vm.heap.alloc(DalvikObject::Array {
                element_type: "Ljava/lang/StackTraceElement;".to_string(),
                data: ArrayData::Object(Vec::new()),
            });
            Ok(Some(arr_id as u64))
        }
        ("java/lang/Throwable", "printStackTrace") => {
            let this_id = args.first().copied().unwrap_or(0);
            let trace = if this_id != 0 {
                vm.format_exception(this_id)
            } else {
                vm.format_stack_trace()
            };
            if !trace.is_empty() {
                eprintln!("{}", trace);
            }
            Ok(None)
        }

        ("java/lang/Enum", "<init>") => {
            let this_id = args.first().copied().unwrap_or(0);
            let name_id = args.get(1).copied().unwrap_or(0);
            let ord = args.get(2).copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("name".to_string(), name_id);
                fields.insert("ordinal".to_string(), ord);
            }
            Ok(None)
        }
        ("java/lang/Enum", "ordinal") => {
            let this_id = args.first().copied().unwrap_or(0);
            let ord = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                fields.get("ordinal").copied().unwrap_or(0)
            } else {
                0
            };
            Ok(Some(ord as u64))
        }
        ("java/lang/Enum", "name") | ("java/lang/Enum", "toString") => {
            let this_id = args.first().copied().unwrap_or(0);
            let name_id = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                fields.get("name").copied().unwrap_or(0)
            } else {
                0
            };
            if name_id != 0 {
                Ok(Some(name_id as u64))
            } else {
                let id = vm.heap.alloc_string("ENUM");
                Ok(Some(id as u64))
            }
        }
        ("java/lang/Enum", "compareTo") => {
            let a_id = args.first().copied().unwrap_or(0);
            let b_id = args.get(1).copied().unwrap_or(0);
            let a_ord = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(a_id) {
                fields.get("ordinal").copied().unwrap_or(0) as i32
            } else {
                0
            };
            let b_ord = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(b_id) {
                fields.get("ordinal").copied().unwrap_or(0) as i32
            } else {
                0
            };
            Ok(Some((a_ord - b_ord) as u32 as u64))
        }

        ("java/lang/System", "currentTimeMillis") => {
            let ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            Ok(Some(ms))
        }
        ("java/lang/System", "nanoTime") => {
            let ns = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64;
            Ok(Some(ns))
        }
        ("java/lang/System", "identityHashCode") => {
            let obj = args.first().copied().unwrap_or(0);
            Ok(Some(obj as u64))
        }
        ("java/lang/System", "getProperty") => {
            let key_id = args.first().copied().unwrap_or(0);
            let key = vm.heap.get_string(key_id).unwrap_or("").to_string();
            if let Some(val) = vm.properties.get(&key) {
                let id = vm.heap.alloc_string(val);
                Ok(Some(id as u64))
            } else {
                Ok(Some(0))
            }
        }
        ("java/lang/System", "setProperty") => {
            let key_id = args.first().copied().unwrap_or(0);
            let val_id = args.get(1).copied().unwrap_or(0);
            let key = vm.heap.get_string(key_id).unwrap_or("").to_string();
            let val = vm.heap.get_string(val_id).unwrap_or("").to_string();
            vm.properties.insert(key, val);
            Ok(Some(val_id as u64))
        }
        ("java/lang/System", "exit") => {
            use std::io::Write;
            let _ = std::io::stdout().flush();
            let _ = std::io::stderr().flush();
            let code = args.first().copied().unwrap_or(0) as i32;
            if code != 0 {
                eprintln!("[dalvikvm] System.exit({}) called from:", code);
                eprint!("{}", vm.format_stack_trace());
                if let Some(ex_id) = vm.caught_exception {
                    eprintln!("[dalvikvm] Last caught exception:");
                    eprint!("{}", vm.format_exception(ex_id));
                }
            }
            std::process::exit(code);
        }
        ("java/lang/System", "arraycopy") => {
            let src_id = args.first().copied().unwrap_or(0);
            let src_pos = args.get(1).copied().unwrap_or(0) as usize;
            let dst_id = args.get(2).copied().unwrap_or(0);
            let dst_pos = args.get(3).copied().unwrap_or(0) as usize;
            let length = args.get(4).copied().unwrap_or(0) as usize;

            if src_id == 0 || dst_id == 0 {
                return Err("NullPointerException in arraycopy".to_string());
            }

            if length == 0 {
                return Ok(None);
            }

            let src_clone = match vm.heap.get(src_id) {
                Some(DalvikObject::Array { data, .. }) => data.clone(),
                _ => return Err("ArrayStoreException in arraycopy: src is not an array".to_string()),
            };

            match vm.heap.get_mut(dst_id) {
                Some(DalvikObject::Array { data: dst_data, .. }) => match (&src_clone, dst_data) {
                    (ArrayData::Int(s), ArrayData::Int(d)) => {
                        d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                    }
                    (ArrayData::Byte(s), ArrayData::Byte(d)) => {
                        d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                    }
                    (ArrayData::Boolean(s), ArrayData::Boolean(d)) => {
                        d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                    }
                    (ArrayData::Char(s), ArrayData::Char(d)) => {
                        d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                    }
                    (ArrayData::Short(s), ArrayData::Short(d)) => {
                        d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                    }
                    (ArrayData::Long(s), ArrayData::Long(d)) => {
                        d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                    }
                    (ArrayData::Float(s), ArrayData::Float(d)) => {
                        d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                    }
                    (ArrayData::Double(s), ArrayData::Double(d)) => {
                        d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                    }
                    (ArrayData::Object(s), ArrayData::Object(d)) => {
                        d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                    }
                    _ => return Err("ArrayStoreException in arraycopy: incompatible array types".to_string()),
                },
                _ => return Err("ArrayStoreException in arraycopy: dst is not an array".to_string()),
            }
            Ok(None)
        }

        ("java/io/PrintStream", "println") | ("java/io/PrintWriter", "println") => {
            let this_id = args.first().copied().unwrap_or(0);
            let is_err = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                fields.get("is_err").copied().unwrap_or(0) == 1
            } else {
                false
            };
            let text = if args.len() <= 1 {
                "".to_string()
            } else {
                format_arg(vm, shorty, &args[1..])
            };
            if let Some(buf) = &mut vm.stdout_buffer {
                buf.push_str(&text);
                buf.push('\n');
            } else if is_err {
                eprintln!("{}", text);
            } else {
                println!("{}", text);
            }
            Ok(None)
        }
        ("java/io/PrintStream", "print") | ("java/io/PrintWriter", "print") => {
            let this_id = args.first().copied().unwrap_or(0);
            let is_err = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                fields.get("is_err").copied().unwrap_or(0) == 1
            } else {
                false
            };
            let text = if args.len() <= 1 {
                "".to_string()
            } else {
                format_arg(vm, shorty, &args[1..])
            };
            if let Some(buf) = &mut vm.stdout_buffer {
                buf.push_str(&text);
            } else if is_err {
                use std::io::Write;
                eprint!("{}", text);
                let _ = std::io::stderr().flush();
            } else {
                use std::io::Write;
                print!("{}", text);
                let _ = std::io::stdout().flush();
            }
            Ok(None)
        }

        ("java/lang/StringBuilder", "<init>") => {
            let this_id = args.first().copied().unwrap_or(0);
            let init_str = if args.len() > 1 {
                let str_id = args[1];
                vm.heap.get_string(str_id).unwrap_or("").to_string()
            } else {
                String::new()
            };
            let str_id = vm.heap.alloc_string(&init_str);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), str_id);
            }
            Ok(None)
        }
        ("java/lang/StringBuilder", "append") => {
            let this_id = args.first().copied().unwrap_or(0);
            let append_str = format_arg(vm, shorty, &args[1..]);

            let mut current = String::new();
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                if let Some(&str_id) = fields.get("value") {
                    if let Some(s) = vm.heap.get_string(str_id) {
                        current = s.to_string();
                    }
                }
            }
            current.push_str(&append_str);
            let new_str_id = vm.heap.alloc_string(&current);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), new_str_id);
            }
            Ok(Some(this_id as u64))
        }
        ("java/lang/StringBuilder", "toString") => {
            let this_id = args.first().copied().unwrap_or(0);
            let mut result_id = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                if let Some(&str_id) = fields.get("value") {
                    result_id = str_id;
                }
            }
            if result_id == 0 {
                result_id = vm.heap.alloc_string("");
            }
            Ok(Some(result_id as u64))
        }

        ("java/lang/String", "valueOf") => {
            let text = format_arg(vm, shorty, args);
            let id = vm.heap.alloc_string(&text);
            Ok(Some(id as u64))
        }
        ("java/lang/String", "length") => {
            let this_id = args.first().copied().unwrap_or(0);
            let len = vm.heap.get_string(this_id).map(|s| s.len()).unwrap_or(0);
            Ok(Some(len as u64))
        }
        ("java/lang/String", "charAt") => {
            let this_id = args.first().copied().unwrap_or(0);
            let idx = args.get(1).copied().unwrap_or(0) as usize;
            let ch = vm.heap.get_string(this_id)
                .and_then(|s| s.chars().nth(idx))
                .unwrap_or('\0') as u32;
            Ok(Some(ch as u64))
        }
        ("java/lang/String", "equals") => {
            let a_id = args.first().copied().unwrap_or(0);
            let b_id = args.get(1).copied().unwrap_or(0);
            let eq = match (vm.heap.get_string(a_id), vm.heap.get_string(b_id)) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            };
            Ok(Some(if eq { 1 } else { 0 }))
        }
        ("java/lang/String", "hashCode") => {
            let this_id = args.first().copied().unwrap_or(0);
            let h = match vm.heap.get_string(this_id) {
                Some(s) => {
                    let mut hash: i32 = 0;
                    for ch in s.encode_utf16() {
                        hash = hash.wrapping_mul(31).wrapping_add(ch as i32);
                    }
                    hash as u32
                }
                None => 0,
            };
            Ok(Some(h as u64))
        }
        ("java/lang/String", "isEmpty") => {
            let this_id = args.first().copied().unwrap_or(0);
            let empty = vm.heap.get_string(this_id).map(|s| s.is_empty()).unwrap_or(true);
            Ok(Some(if empty { 1 } else { 0 }))
        }
        ("java/lang/String", "startsWith") => {
            let this_id = args.first().copied().unwrap_or(0);
            let prefix_id = args.get(1).copied().unwrap_or(0);
            let matches = match (vm.heap.get_string(this_id), vm.heap.get_string(prefix_id)) {
                (Some(s), Some(pre)) => s.starts_with(pre),
                _ => false,
            };
            Ok(Some(if matches { 1 } else { 0 }))
        }
        ("java/lang/String", "endsWith") => {
            let this_id = args.first().copied().unwrap_or(0);
            let suffix_id = args.get(1).copied().unwrap_or(0);
            let matches = match (vm.heap.get_string(this_id), vm.heap.get_string(suffix_id)) {
                (Some(s), Some(suf)) => s.ends_with(suf),
                _ => false,
            };
            Ok(Some(if matches { 1 } else { 0 }))
        }
        ("java/lang/String", "substring") => {
            let this_id = args.first().copied().unwrap_or(0);
            let start = args.get(1).copied().unwrap_or(0) as usize;
            let end = if args.len() > 2 {
                args[2] as usize
            } else {
                usize::MAX
            };
            let sub = match vm.heap.get_string(this_id) {
                Some(s) => {
                    let chars: Vec<char> = s.chars().collect();
                    let end_clamped = end.min(chars.len());
                    if start <= end_clamped {
                        chars[start..end_clamped].iter().collect()
                    } else {
                        String::new()
                    }
                }
                None => String::new(),
            };
            let id = vm.heap.alloc_string(&sub);
            Ok(Some(id as u64))
        }
        ("java/lang/String", "getBytes") => {
            let this_id = args.first().copied().unwrap_or(0);
            let bytes = to_i8_vec(vm.heap.get_string(this_id).unwrap_or("").as_bytes());
            let arr_id = vm.heap.alloc(DalvikObject::Array {
                element_type: "B".to_string(),
                data: ArrayData::Byte(bytes),
            });
            Ok(Some(arr_id as u64))
        }
        ("java/lang/String", "trim") => {
            let this_id = args.first().copied().unwrap_or(0);
            let trimmed = vm.heap.get_string(this_id).map(|s| s.trim().to_string()).unwrap_or_default();
            let id = vm.heap.alloc_string(&trimmed);
            Ok(Some(id as u64))
        }
        ("java/lang/String", "toLowerCase") => {
            let this_id = args.first().copied().unwrap_or(0);
            let lower = vm.heap.get_string(this_id).map(|s| s.to_lowercase()).unwrap_or_default();
            let id = vm.heap.alloc_string(&lower);
            Ok(Some(id as u64))
        }
        ("java/lang/String", "toUpperCase") => {
            let this_id = args.first().copied().unwrap_or(0);
            let upper = vm.heap.get_string(this_id).map(|s| s.to_uppercase()).unwrap_or_default();
            let id = vm.heap.alloc_string(&upper);
            Ok(Some(id as u64))
        }
        ("java/lang/String", "replace") => {
            let this_id = args.first().copied().unwrap_or(0);
            let from_id = args.get(1).copied().unwrap_or(0);
            let to_id = args.get(2).copied().unwrap_or(0);
            let res = if let Some(s) = vm.heap.get_string(this_id) {
                let from_str = vm.heap.get_string(from_id).map(std::borrow::Cow::Borrowed).unwrap_or_else(|| {
                    std::borrow::Cow::Owned(char::from_u32(from_id).map(|c| c.to_string()).unwrap_or_default())
                });
                let to_str = vm.heap.get_string(to_id).map(std::borrow::Cow::Borrowed).unwrap_or_else(|| {
                    std::borrow::Cow::Owned(char::from_u32(to_id).map(|c| c.to_string()).unwrap_or_default())
                });
                s.replace(from_str.as_ref(), to_str.as_ref())
            } else {
                String::new()
            };
            let id = vm.heap.alloc_string(&res);
            Ok(Some(id as u64))
        }
        ("java/lang/String", "indexOf") => {
            let this_id = args.first().copied().unwrap_or(0);
            let target_id = args.get(1).copied().unwrap_or(0);
            let start_pos = args.get(2).copied().unwrap_or(0) as usize;
            let s = vm.heap.get_string(this_id).unwrap_or("");
            let sub = vm.heap.get_string(target_id).map(std::borrow::Cow::Borrowed).unwrap_or_else(|| {
                std::borrow::Cow::Owned(char::from_u32(target_id).map(|c| c.to_string()).unwrap_or_default())
            });
            let idx = if start_pos <= s.len() {
                s[start_pos..].find(sub.as_ref()).map(|i| (i + start_pos) as i32).unwrap_or(-1)
            } else {
                -1
            };
            Ok(Some(idx as u32 as u64))
        }
        ("java/lang/String", "lastIndexOf") => {
            let this_id = args.first().copied().unwrap_or(0);
            let target_id = args.get(1).copied().unwrap_or(0);
            let s = vm.heap.get_string(this_id).unwrap_or("");
            let sub = vm.heap.get_string(target_id).map(std::borrow::Cow::Borrowed).unwrap_or_else(|| {
                std::borrow::Cow::Owned(char::from_u32(target_id).map(|c| c.to_string()).unwrap_or_default())
            });
            let idx = s.rfind(sub.as_ref()).map(|i| i as i32).unwrap_or(-1);
            Ok(Some(idx as u32 as u64))
        }
        ("java/lang/String", "contains") => {
            let this_id = args.first().copied().unwrap_or(0);
            let target_id = args.get(1).copied().unwrap_or(0);
            let s = vm.heap.get_string(this_id).unwrap_or("");
            let target = vm.heap.get_string(target_id).unwrap_or("");
            Ok(Some(if s.contains(target) { 1 } else { 0 }))
        }
        ("java/lang/String", "equalsIgnoreCase") => {
            let a_id = args.first().copied().unwrap_or(0);
            let b_id = args.get(1).copied().unwrap_or(0);
            let eq = match (vm.heap.get_string(a_id), vm.heap.get_string(b_id)) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                _ => false,
            };
            Ok(Some(if eq { 1 } else { 0 }))
        }
        ("java/lang/String", "compareTo") => {
            let a_id = args.first().copied().unwrap_or(0);
            let b_id = args.get(1).copied().unwrap_or(0);
            let cmp = match (vm.heap.get_string(a_id), vm.heap.get_string(b_id)) {
                (Some(a), Some(b)) => a.cmp(b) as i32,
                _ => 0,
            };
            Ok(Some(cmp as u32 as u64))
        }
        ("java/lang/String", "split") => {
            let this_id = args.first().copied().unwrap_or(0);
            let delim_id = args.get(1).copied().unwrap_or(0);
            let s = vm.heap.get_string(this_id).unwrap_or("").to_string();
            let delim = vm.heap.get_string(delim_id).unwrap_or("");
            let parts: Vec<&str> = if delim.is_empty() {
                vec![&s[..]]
            } else {
                s.split(delim).collect()
            };
            let mut obj_ids = Vec::with_capacity(parts.len());
            for p in parts {
                obj_ids.push(vm.heap.alloc_string(p));
            }
            let arr_id = vm.heap.alloc(DalvikObject::Array {
                element_type: "Ljava/lang/String;".to_string(),
                data: ArrayData::Object(obj_ids),
            });
            Ok(Some(arr_id as u64))
        }
        ("java/lang/String", "toCharArray") => {
            let this_id = args.first().copied().unwrap_or(0);
            let s = vm.heap.get_string(this_id).unwrap_or("");
            let chars: Vec<u16> = s.encode_utf16().collect();
            let arr_id = vm.heap.alloc(DalvikObject::Array {
                element_type: "C".to_string(),
                data: ArrayData::Char(chars),
            });
            Ok(Some(arr_id as u64))
        }

        ("java/lang/Math", "min") => {
            if shorty.starts_with("III") {
                let a = args.first().copied().unwrap_or(0) as i32;
                let b = args.get(1).copied().unwrap_or(0) as i32;
                Ok(Some(a.min(b) as u32 as u64))
            } else {
                let a = (args[0] as u64) | ((args[1] as u64) << 32);
                let b = (args[2] as u64) | ((args[3] as u64) << 32);
                Ok(Some((a as i64).min(b as i64) as u64))
            }
        }
        ("java/lang/Math", "max") => {
            if shorty.starts_with("III") {
                let a = args.first().copied().unwrap_or(0) as i32;
                let b = args.get(1).copied().unwrap_or(0) as i32;
                Ok(Some(a.max(b) as u32 as u64))
            } else {
                let a = (args[0] as u64) | ((args[1] as u64) << 32);
                let b = (args[2] as u64) | ((args[3] as u64) << 32);
                Ok(Some((a as i64).max(b as i64) as u64))
            }
        }
        ("java/lang/Math", "abs") => {
            if shorty.starts_with("II") {
                let a = args.first().copied().unwrap_or(0) as i32;
                Ok(Some(a.abs() as u32 as u64))
            } else {
                let a = (args[0] as u64) | ((args[1] as u64) << 32);
                Ok(Some((a as i64).abs() as u64))
            }
        }
        ("java/lang/Math", "sqrt") => {
            let bits = (args[0] as u64) | ((args[1] as u64) << 32);
            let val = f64::from_bits(bits).sqrt();
            Ok(Some(val.to_bits()))
        }

        ("java/lang/Double", "isNaN") => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = f64::from_bits(low | (high << 32));
            Ok(Some(if val.is_nan() { 1 } else { 0 }))
        }
        ("java/lang/Double", "isInfinite") => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = f64::from_bits(low | (high << 32));
            Ok(Some(if val.is_infinite() { 1 } else { 0 }))
        }
        ("java/lang/Double", "doubleToRawLongBits") | ("java/lang/Double", "doubleToLongBits") => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            Ok(Some(low | (high << 32)))
        }
        ("java/lang/Double", "longBitsToDouble") => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            Ok(Some(low | (high << 32)))
        }
        ("java/lang/Double", "valueOf") => {
            let low = args.first().copied().unwrap_or(0);
            let high = args.get(1).copied().unwrap_or(0);
            let mut fields = std::collections::HashMap::new();
            fields.insert("value".to_string(), low);
            fields.insert("value_high".to_string(), high);
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Double;".to_string(),
                fields,
            });
            Ok(Some(id as u64))
        }
        ("java/lang/Double", "doubleValue") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let low = fields.get("value").copied().unwrap_or(0) as u64;
                let high = fields.get("value_high").copied().unwrap_or(0) as u64;
                return Ok(Some(low | (high << 32)));
            }
            Ok(Some(0))
        }

        ("java/lang/Float", "isNaN") => {
            let bits = args.first().copied().unwrap_or(0);
            let val = f32::from_bits(bits);
            Ok(Some(if val.is_nan() { 1 } else { 0 }))
        }
        ("java/lang/Float", "isInfinite") => {
            let bits = args.first().copied().unwrap_or(0);
            let val = f32::from_bits(bits);
            Ok(Some(if val.is_infinite() { 1 } else { 0 }))
        }
        ("java/lang/Float", "floatToRawIntBits") | ("java/lang/Float", "floatToIntBits") => {
            let bits = args.first().copied().unwrap_or(0);
            Ok(Some(bits as u64))
        }
        ("java/lang/Float", "intBitsToFloat") => {
            let bits = args.first().copied().unwrap_or(0);
            Ok(Some(bits as u64))
        }
        ("java/lang/Float", "valueOf") => {
            let bits = args.first().copied().unwrap_or(0);
            let mut fields = std::collections::HashMap::new();
            fields.insert("value".to_string(), bits);
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Float;".to_string(),
                fields,
            });
            Ok(Some(id as u64))
        }
        ("java/lang/Float", "floatValue") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let bits = fields.get("value").copied().unwrap_or(0);
                return Ok(Some(bits as u64));
            }
            Ok(Some(0))
        }

        ("java/lang/Integer", "valueOf") => {
            let val = args.first().copied().unwrap_or(0);
            let mut fields = std::collections::HashMap::new();
            fields.insert("value".to_string(), val);
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Integer;".to_string(),
                fields,
            });
            Ok(Some(id as u64))
        }
        ("java/lang/Integer", "intValue") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let val = fields.get("value").copied().unwrap_or(0);
                return Ok(Some(val as u64));
            }
            Ok(Some(0))
        }
        ("java/lang/Integer", "parseInt") => {
            let s_id = args.first().copied().unwrap_or(0);
            let radix = args.get(1).copied().unwrap_or(10);
            let s = vm.heap.get_string(s_id).unwrap_or("0");
            let val = i32::from_str_radix(s.trim(), radix).unwrap_or(0);
            Ok(Some(val as u32 as u64))
        }
        ("java/lang/Integer", "toHexString") => {
            let val = args.first().copied().unwrap_or(0);
            let s = format!("{:x}", val);
            let id = vm.heap.alloc_string(&s);
            Ok(Some(id as u64))
        }
        ("java/lang/Integer", "toBinaryString") => {
            let val = args.first().copied().unwrap_or(0);
            let s = format!("{:b}", val);
            let id = vm.heap.alloc_string(&s);
            Ok(Some(id as u64))
        }
        ("java/lang/Integer", "toOctalString") => {
            let val = args.first().copied().unwrap_or(0);
            let s = format!("{:o}", val);
            let id = vm.heap.alloc_string(&s);
            Ok(Some(id as u64))
        }
        ("java/lang/Integer", "numberOfLeadingZeros") => {
            let val = args.first().copied().unwrap_or(0);
            Ok(Some(val.leading_zeros() as u64))
        }
        ("java/lang/Integer", "numberOfTrailingZeros") => {
            let val = args.first().copied().unwrap_or(0);
            Ok(Some(val.trailing_zeros() as u64))
        }
        ("java/lang/Integer", "bitCount") => {
            let val = args.first().copied().unwrap_or(0);
            Ok(Some(val.count_ones() as u64))
        }
        ("java/lang/Integer", "highestOneBit") => {
            let val = args.first().copied().unwrap_or(0);
            let res = if val == 0 { 0 } else { 1u32 << (31 - val.leading_zeros()) };
            Ok(Some(res as u64))
        }
        ("java/lang/Integer", "lowestOneBit") => {
            let val = args.first().copied().unwrap_or(0) as i32;
            let res = (val & -val) as u32;
            Ok(Some(res as u64))
        }
        ("java/lang/Integer", "rotateLeft") => {
            let val = args.first().copied().unwrap_or(0);
            let dist = args.get(1).copied().unwrap_or(0);
            Ok(Some(val.rotate_left(dist) as u64))
        }
        ("java/lang/Integer", "rotateRight") => {
            let val = args.first().copied().unwrap_or(0);
            let dist = args.get(1).copied().unwrap_or(0);
            Ok(Some(val.rotate_right(dist) as u64))
        }
        ("java/lang/Integer", "reverse") => {
            let val = args.first().copied().unwrap_or(0);
            Ok(Some(val.reverse_bits() as u64))
        }
        ("java/lang/Integer", "reverseBytes") => {
            let val = args.first().copied().unwrap_or(0);
            Ok(Some(val.swap_bytes() as u64))
        }
        ("java/lang/Integer", "toString") => {
            let val = args.first().copied().unwrap_or(0) as i32;
            let id = vm.heap.alloc_string(&val.to_string());
            Ok(Some(id as u64))
        }

        ("java/lang/Long", "numberOfLeadingZeros") => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = low | (high << 32);
            Ok(Some(val.leading_zeros() as u64))
        }
        ("java/lang/Long", "numberOfTrailingZeros") => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = low | (high << 32);
            Ok(Some(val.trailing_zeros() as u64))
        }
        ("java/lang/Long", "bitCount") => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = low | (high << 32);
            Ok(Some(val.count_ones() as u64))
        }
        ("java/lang/Long", "highestOneBit") => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = low | (high << 32);
            let res = if val == 0 { 0 } else { 1u64 << (63 - val.leading_zeros()) };
            Ok(Some(res))
        }
        ("java/lang/Long", "lowestOneBit") => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = (low | (high << 32)) as i64;
            let res = (val & -val) as u64;
            Ok(Some(res))
        }
        ("java/lang/Long", "rotateLeft") => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = low | (high << 32);
            let dist = args.get(2).copied().unwrap_or(0);
            Ok(Some(val.rotate_left(dist)))
        }
        ("java/lang/Long", "rotateRight") => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = low | (high << 32);
            let dist = args.get(2).copied().unwrap_or(0);
            Ok(Some(val.rotate_right(dist)))
        }
        ("java/lang/Long", "reverse") => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = low | (high << 32);
            Ok(Some(val.reverse_bits()))
        }
        ("java/lang/Long", "reverseBytes") => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = low | (high << 32);
            Ok(Some(val.swap_bytes()))
        }
        ("java/lang/Long", "toString") => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = (low | (high << 32)) as i64;
            let id = vm.heap.alloc_string(&val.to_string());
            Ok(Some(id as u64))
        }

        ("java/lang/Long", "valueOf") => {
            let low = args.first().copied().unwrap_or(0);
            let high = args.get(1).copied().unwrap_or(0);
            let mut fields = std::collections::HashMap::new();
            fields.insert("value".to_string(), low);
            fields.insert("value_high".to_string(), high);
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Long;".to_string(),
                fields,
            });
            Ok(Some(id as u64))
        }
        ("java/lang/Long", "longValue") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let low = fields.get("value").copied().unwrap_or(0) as u64;
                let high = fields.get("value_high").copied().unwrap_or(0) as u64;
                return Ok(Some(low | (high << 32)));
            }
            Ok(Some(0))
        }
        ("java/lang/Long", "parseLong") => {
            let s_id = args.first().copied().unwrap_or(0);
            let radix = args.get(1).copied().unwrap_or(10);
            let s = vm.heap.get_string(s_id).unwrap_or("0");
            let val = i64::from_str_radix(s.trim(), radix).unwrap_or(0) as u64;
            Ok(Some(val))
        }
        ("java/lang/Long", "toHexString") => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = low | (high << 32);
            let s = format!("{:x}", val);
            let id = vm.heap.alloc_string(&s);
            Ok(Some(id as u64))
        }

        ("java/lang/Boolean", "valueOf") => {
            let val = args.first().copied().unwrap_or(0);
            let mut fields = std::collections::HashMap::new();
            fields.insert("value".to_string(), val);
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Boolean;".to_string(),
                fields,
            });
            Ok(Some(id as u64))
        }
        ("java/lang/Boolean", "booleanValue") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let val = fields.get("value").copied().unwrap_or(0);
                return Ok(Some(val as u64));
            }
            Ok(Some(0))
        }
        ("java/lang/Boolean", "parseBoolean") => {
            let s_id = args.first().copied().unwrap_or(0);
            let s = vm.heap.get_string(s_id).unwrap_or("");
            let val = s.eq_ignore_ascii_case("true");
            Ok(Some(if val { 1 } else { 0 }))
        }

        ("java/security/MessageDigest", "getInstance") => {
            let algo_id = args.first().copied().unwrap_or(0);
            let algo = vm.heap.get_string(algo_id).unwrap_or("SHA-256").to_string();
            let id = vm.heap.alloc(DalvikObject::Native(NativeResource::Hasher(algo, Vec::new())));
            Ok(Some(id as u64))
        }
        ("java/security/MessageDigest", "update") => {
            let this_id = args.first().copied().unwrap_or(0);
            let arr_id = args.get(1).copied().unwrap_or(0);
            if let Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) = vm.heap.get(arr_id) {
                let u8_bytes = to_u8_vec(bytes);
                if let Some(DalvikObject::Native(NativeResource::Hasher(_, buffer))) = vm.heap.get_mut(this_id) {
                    buffer.extend_from_slice(&u8_bytes);
                }
            }
            Ok(None)
        }
        ("java/security/MessageDigest", "digest") => {
            let this_id = args.first().copied().unwrap_or(0);
            if args.len() > 1 {
                let arr_id = args[1];
                if let Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) = vm.heap.get(arr_id) {
                    let u8_bytes = to_u8_vec(bytes);
                    if let Some(DalvikObject::Native(NativeResource::Hasher(_, buffer))) = vm.heap.get_mut(this_id) {
                        buffer.extend_from_slice(&u8_bytes);
                    }
                }
            }

            let result_bytes = match vm.heap.get_mut(this_id) {
                Some(DalvikObject::Native(NativeResource::Hasher(algo, buffer))) => {
                    let digest = match algo.to_ascii_uppercase().as_str() {
                        "SHA-256" | "SHA256" => {
                            let d = sha2::Sha256::digest(&buffer[..]);
                            d.to_vec()
                        }
                        "SHA-1" | "SHA1" | "SHA" => {
                            let d = sha1::Sha1::digest(&buffer[..]);
                            d.to_vec()
                        }
                        "MD5" => {
                            let d = md5::Md5::digest(&buffer[..]);
                            d.to_vec()
                        }
                        _ => {
                            let d = sha2::Sha256::digest(&buffer[..]);
                            d.to_vec()
                        }
                    };
                    buffer.clear();
                    digest
                }
                _ => Vec::new(),
            };

            let arr_id = vm.heap.alloc(DalvikObject::Array {
                element_type: "B".to_string(),
                data: ArrayData::Byte(to_i8_vec(&result_bytes)),
            });
            Ok(Some(arr_id as u64))
        }

        ("java/util/Base64", "getEncoder") => {
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/Base64$Encoder;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            Ok(Some(id as u64))
        }
        ("java/util/Base64", "getDecoder") => {
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/Base64$Decoder;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            Ok(Some(id as u64))
        }
        ("java/util/Base64$Encoder", "encodeToString") => {
            let arr_id = args.get(1).copied().unwrap_or(0);
            let b64_str = if let Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) = vm.heap.get(arr_id) {
                let u8_bytes = to_u8_vec(bytes);
                BASE64_STANDARD.encode(&u8_bytes)
            } else {
                String::new()
            };
            let str_id = vm.heap.alloc_string(&b64_str);
            Ok(Some(str_id as u64))
        }
        ("java/util/Base64$Encoder", "encode") => {
            let arr_id = args.get(1).copied().unwrap_or(0);
            let encoded_bytes = if let Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) = vm.heap.get(arr_id) {
                let u8_bytes = to_u8_vec(bytes);
                to_i8_vec(BASE64_STANDARD.encode(&u8_bytes).as_bytes())
            } else {
                Vec::new()
            };
            let id = vm.heap.alloc(DalvikObject::Array {
                element_type: "B".to_string(),
                data: ArrayData::Byte(encoded_bytes),
            });
            Ok(Some(id as u64))
        }
        ("java/util/Base64$Decoder", "decode") => {
            let arg_id = args.get(1).copied().unwrap_or(0);
            let raw_bytes = if let Some(s) = vm.heap.get_string(arg_id) {
                BASE64_STANDARD.decode(s).unwrap_or_default()
            } else if let Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) = vm.heap.get(arg_id) {
                let u8_bytes = to_u8_vec(bytes);
                BASE64_STANDARD.decode(&u8_bytes).unwrap_or_default()
            } else {
                Vec::new()
            };
            let id = vm.heap.alloc(DalvikObject::Array {
                element_type: "B".to_string(),
                data: ArrayData::Byte(to_i8_vec(&raw_bytes)),
            });
            Ok(Some(id as u64))
        }

        ("java/security/Provider", "<init>") => Ok(None),
        ("java/io/InputStream", "<init>") | ("java/io/ByteArrayInputStream", "<init>") => {
            let this_id = args.first().copied().unwrap_or(0);
            if args.len() > 1 {
                let buf_id = args[1];
                let count = if let Some(DalvikObject::Array { data, .. }) = vm.heap.get(buf_id) {
                    data.len() as u32
                } else {
                    0
                };
                if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                    fields.insert("buf".to_string(), buf_id);
                    fields.insert("pos".to_string(), 0);
                    fields.insert("count".to_string(), count);
                }
            }
            Ok(None)
        }
        (c, "read") if c.ends_with("InputStream") => {
            let this_id = args.first().copied().unwrap_or(0);
            let mut stream_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
                if !fields.contains_key("buf") {
                    if let Some(&in_id) = fields.get("in") {
                        if in_id != 0 && in_id != stream_id {
                            stream_id = in_id;
                            continue;
                        }
                    }
                }
                break;
            }
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
                let buf_id = fields.get("buf").copied().unwrap_or(0);
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let count = fields.get("count").copied().unwrap_or(0) as usize;
                if args.len() == 1 {
                    if let Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) = vm.heap.get(buf_id) {
                        let total = count.min(bytes.len());
                        if pos < total {
                            let b = (bytes[pos] as u8) as u64;
                            if let Some(DalvikObject::Instance { fields: f2, .. }) = vm.heap.get_mut(stream_id) {
                                f2.insert("pos".to_string(), (pos + 1) as u32);
                            }
                            return Ok(Some(b));
                        }
                    }
                    return Ok(Some(0xffffffff));
                } else {
                    let dst_id = args.get(1).copied().unwrap_or(0);
                    let (off, len) = if args.len() >= 4 {
                        (args[2] as usize, args[3] as usize)
                    } else {
                        let dst_len = if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get(dst_id) {
                            b.len()
                        } else { 0 };
                        (0, dst_len)
                    };
                    if len == 0 {
                        return Ok(Some(0));
                    }
                    let src_bytes = if let Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) = vm.heap.get(buf_id) {
                        bytes.clone()
                    } else {
                        Vec::new()
                    };
                    let total = count.min(src_bytes.len());
                    if pos >= total {
                        return Ok(Some(0xffffffff));
                    }
                    let avail = total - pos;
                    let to_read = len.min(avail);
                    let mut actual = 0;
                    if let Some(DalvikObject::Array { data: ArrayData::Byte(dst_bytes), .. }) = vm.heap.get_mut(dst_id) {
                        let dst_end = (off + to_read).min(dst_bytes.len());
                        actual = dst_end.saturating_sub(off);
                        dst_bytes[off..off + actual].copy_from_slice(&src_bytes[pos..pos + actual]);
                    }
                    if actual > 0 {
                        if let Some(DalvikObject::Instance { fields: f2, .. }) = vm.heap.get_mut(stream_id) {
                            f2.insert("pos".to_string(), (pos + actual) as u32);
                        }
                        return Ok(Some(actual as u64));
                    }
                    return Ok(Some(0));
                }
            }
            Ok(Some(0xffffffff))
        }
        (c, "available") if c.ends_with("InputStream") => {
            let this_id = args.first().copied().unwrap_or(0);
            let mut stream_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
                if !fields.contains_key("buf") {
                    if let Some(&in_id) = fields.get("in") {
                        if in_id != 0 && in_id != stream_id {
                            stream_id = in_id;
                            continue;
                        }
                    }
                }
                break;
            }
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let count = fields.get("count").copied().unwrap_or(0) as usize;
                let avail = count.saturating_sub(pos) as u64;
                return Ok(Some(avail));
            }
            Ok(Some(0))
        }
        (c, "skip") if c.ends_with("InputStream") => {
            let this_id = args.first().copied().unwrap_or(0);
            let n = if args.len() > 2 {
                let low = args[1] as u64;
                let high = args[2] as u64;
                (low | (high << 32)) as usize
            } else {
                args.get(1).copied().unwrap_or(0) as usize
            };
            let mut stream_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
                if !fields.contains_key("buf") {
                    if let Some(&in_id) = fields.get("in") {
                        if in_id != 0 && in_id != stream_id {
                            stream_id = in_id;
                            continue;
                        }
                    }
                }
                break;
            }
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let count = fields.get("count").copied().unwrap_or(0) as usize;
                let avail = count.saturating_sub(pos);
                let actual = n.min(avail);
                if let Some(DalvikObject::Instance { fields: f2, .. }) = vm.heap.get_mut(stream_id) {
                    f2.insert("pos".to_string(), (pos + actual) as u32);
                }
                return Ok(Some(actual as u64));
            }
            Ok(Some(0))
        }
        (c, "close") if c.ends_with("InputStream") || c.ends_with("OutputStream") || c.ends_with("Reader") || c.ends_with("Writer") || c == "java/util/zip/ZipFile" => Ok(None),
        ("java/io/FileInputStream", "<init>") => {
            let this_id = args.first().copied().unwrap_or(0);
            let path_str = if args.len() > 1 {
                let arg = args[1];
                vm.heap.get_string(arg).map(|s| s.to_string())
                    .or_else(|| get_file_path(vm, arg))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            if let Ok(bytes) = std::fs::read(&path_str) {
                let len = bytes.len();
                let arr_id = vm.heap.alloc(DalvikObject::Array {
                    element_type: "[B".to_string(),
                    data: ArrayData::Byte(to_i8_vec(&bytes)),
                });
                if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                    fields.insert("buf".to_string(), arr_id);
                    fields.insert("pos".to_string(), 0);
                    fields.insert("count".to_string(), len as u32);
                }
            } else {
                return Err(format!("java.io.FileNotFoundException: {}", path_str));
            }
            Ok(None)
        }
        ("java/io/FileOutputStream", "<init>") => {
            let this_id = args.first().copied().unwrap_or(0);
            let path_str = if args.len() > 1 {
                let arg = args[1];
                vm.heap.get_string(arg).map(|s| s.to_string())
                    .or_else(|| get_file_path(vm, arg))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let append = args.get(2).copied().unwrap_or(0) != 0;
            let path_id = vm.heap.alloc_string(&path_str);
            if let Some(p) = Path::new(&path_str).parent() {
                let _ = std::fs::create_dir_all(p);
            }
            if !append {
                let _ = std::fs::File::create(&path_str);
            }
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("path".to_string(), path_id);
                fields.insert("append".to_string(), if append { 1 } else { 0 });
            }
            Ok(None)
        }
        (c, "<init>") if c.ends_with("BufferedInputStream") || c.ends_with("FilterInputStream") => {
            let this_id = args.first().copied().unwrap_or(0);
            if args.len() > 1 {
                let in_id = args[1];
                if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                    fields.insert("in".to_string(), in_id);
                }
            }
            Ok(None)
        }
        (c, "<init>") if c.ends_with("BufferedOutputStream") || c.ends_with("FilterOutputStream") || c.ends_with("DataOutputStream") => {
            let this_id = args.first().copied().unwrap_or(0);
            if args.len() > 1 {
                let out_id = args[1];
                if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                    fields.insert("out".to_string(), out_id);
                }
            }
            Ok(None)
        }
        (c, "write") if c.ends_with("OutputStream") => {
            let this_id = args.first().copied().unwrap_or(0);
            let mut target_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(target_id) {
                if !fields.contains_key("path") {
                    if let Some(&out_id) = fields.get("out") {
                        if out_id != 0 && out_id != target_id {
                            target_id = out_id;
                            continue;
                        }
                    }
                }
                break;
            }
            let path_str = get_file_path(vm, target_id).unwrap_or_default();
            if !path_str.is_empty() {
                use std::io::Write;
                if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path_str) {
                    if args.len() >= 4 {
                        let arr_id = args[1];
                        let off = args[2] as usize;
                        let len = args[3] as usize;
                        if let Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) = vm.heap.get(arr_id) {
                            let end = (off + len).min(bytes.len());
                            let slice: Vec<u8> = bytes[off..end].iter().map(|&b| b as u8).collect();
                            let _ = file.write_all(&slice);
                        }
                    } else if args.len() == 2 {
                        let arg1 = args[1];
                        if let Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) = vm.heap.get(arg1) {
                            let slice: Vec<u8> = bytes.iter().map(|&b| b as u8).collect();
                            let _ = file.write_all(&slice);
                        } else {
                            let b = arg1 as u8;
                            let _ = file.write_all(&[b]);
                        }
                    }
                }
            }
            Ok(None)
        }
        (c, "flush") if c.ends_with("OutputStream") || c.ends_with("Writer") => {
            use std::io::Write;
            let _ = std::io::stdout().flush();
            let _ = std::io::stderr().flush();
            Ok(None)
        }
        ("java/io/ByteArrayOutputStream", "<init>") => {
            let this_id = args.first().copied().unwrap_or(0);
            let arr_id = vm.heap.alloc(DalvikObject::Array {
                element_type: "[B".to_string(),
                data: ArrayData::Byte(Vec::new()),
            });
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("buf".to_string(), arr_id);
                fields.insert("count".to_string(), 0);
            }
            Ok(None)
        }
        ("java/io/ByteArrayOutputStream", "write") => {
            let this_id = args.first().copied().unwrap_or(0);
            let buf_id = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                fields.get("buf").copied().unwrap_or(0)
            } else { 0 };
            if buf_id != 0 {
                if args.len() >= 4 {
                    let src_id = args[1];
                    let off = args[2] as usize;
                    let len = args[3] as usize;
                    let src_bytes = if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get(src_id) {
                        let end = (off + len).min(b.len());
                        b[off..end].to_vec()
                    } else { Vec::new() };
                    let mut count = None;
                    if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = vm.heap.get_mut(buf_id) {
                        dst.extend_from_slice(&src_bytes);
                        count = Some(dst.len() as u32);
                    }
                    if let Some(c) = count {
                        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                            fields.insert("count".to_string(), c);
                        }
                    }
                } else if args.len() == 2 {
                    let arg1 = args[1];
                    let mut count = None;
                    if let Some(DalvikObject::Array { data: ArrayData::Byte(src), .. }) = vm.heap.get(arg1) {
                        let src_bytes = src.clone();
                        if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = vm.heap.get_mut(buf_id) {
                            dst.extend_from_slice(&src_bytes);
                            count = Some(dst.len() as u32);
                        }
                    } else {
                        let b = arg1 as i8;
                        if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = vm.heap.get_mut(buf_id) {
                            dst.push(b);
                            count = Some(dst.len() as u32);
                        }
                    }
                    if let Some(c) = count {
                        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                            fields.insert("count".to_string(), c);
                        }
                    }
                }
            }
            Ok(None)
        }
        ("java/io/ByteArrayOutputStream", "toByteArray") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let buf_id = fields.get("buf").copied().unwrap_or(0);
                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get(buf_id) {
                    let cloned = b.clone();
                    let new_id = vm.heap.alloc(DalvikObject::Array {
                        element_type: "[B".to_string(),
                        data: ArrayData::Byte(cloned),
                    });
                    return Ok(Some(new_id as u64));
                }
            }
            let empty_id = vm.heap.alloc(DalvikObject::Array {
                element_type: "[B".to_string(),
                data: ArrayData::Byte(Vec::new()),
            });
            Ok(Some(empty_id as u64))
        }
        ("java/io/ByteArrayOutputStream", "size") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let count = fields.get("count").copied().unwrap_or(0);
                return Ok(Some(count as u64));
            }
            Ok(Some(0))
        }
        ("java/io/ByteArrayOutputStream", "reset") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let buf_id = fields.get("buf").copied().unwrap_or(0);
                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get_mut(buf_id) {
                    b.clear();
                }
            }
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("count".to_string(), 0);
            }
            Ok(None)
        }
        ("java/io/BufferedReader", "<init>") => {
            let this_id = args.first().copied().unwrap_or(0);
            let in_id = args.get(1).copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("in".to_string(), in_id);
                fields.insert("pos".to_string(), 0);
            }
            Ok(None)
        }
        ("java/io/BufferedReader", "readLine") => {
            let this_id = args.first().copied().unwrap_or(0);
            let in_id = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                fields.get("in").copied().unwrap_or(0)
            } else { 0 };
            let text = if in_id != 0 {
                if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(in_id) {
                    if let Some(&str_id) = fields.get("str") {
                        vm.heap.get_string(str_id).map(|s| s.to_string())
                    } else if let Some(&buf_id) = fields.get("buf") {
                        if let Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) = vm.heap.get(buf_id) {
                            let u8_bytes: Vec<u8> = bytes.iter().map(|&b| b as u8).collect();
                            Some(String::from_utf8_lossy(&u8_bytes).to_string())
                        } else { None }
                    } else { None }
                } else { None }
            } else { None };

            if let Some(full_text) = text {
                let pos = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                    fields.get("pos").copied().unwrap_or(0) as usize
                } else { 0 };
                if pos >= full_text.len() {
                    return Ok(Some(0));
                }
                let rem = &full_text[pos..];
                let line_len = rem.find('\n').unwrap_or(rem.len());
                let line = rem[..line_len].trim_end_matches('\r').to_string();
                let next_pos = (pos + line_len + 1).min(full_text.len());
                if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                    fields.insert("pos".to_string(), next_pos as u32);
                }
                let line_id = vm.heap.alloc_string(&line);
                return Ok(Some(line_id as u64));
            }
            Ok(Some(0))
        }
        ("java/io/DataInputStream", "readFully") => {
            let this_id = args.first().copied().unwrap_or(0);
            let dst_id = args.get(1).copied().unwrap_or(0);
            let (off, len) = if args.len() >= 4 {
                (args[2] as usize, args[3] as usize)
            } else {
                let dst_len = if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get(dst_id) {
                    b.len()
                } else { 0 };
                (0, dst_len)
            };
            let mut stream_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
                if !fields.contains_key("buf") {
                    if let Some(&in_id) = fields.get("in") {
                        if in_id != 0 && in_id != stream_id {
                            stream_id = in_id;
                            continue;
                        }
                    }
                }
                break;
            }
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
                let buf_id = fields.get("buf").copied().unwrap_or(0);
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let count = fields.get("count").copied().unwrap_or(0) as usize;
                if let Some(DalvikObject::Array { data: ArrayData::Byte(src), .. }) = vm.heap.get(buf_id) {
                    let total = count.min(src.len());
                    if pos + len <= total {
                        let src_slice = src[pos..pos + len].to_vec();
                        if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = vm.heap.get_mut(dst_id) {
                            let end = (off + len).min(dst.len());
                            let actual = end.saturating_sub(off);
                            dst[off..off + actual].copy_from_slice(&src_slice[..actual]);
                        }
                        if let Some(DalvikObject::Instance { fields: f2, .. }) = vm.heap.get_mut(stream_id) {
                            f2.insert("pos".to_string(), (pos + len) as u32);
                        }
                        return Ok(None);
                    }
                }
            }
            return Err("java.io.EOFException".to_string());
        }
        ("java/io/DataInputStream", "readInt") => {
            let this_id = args.first().copied().unwrap_or(0);
            let mut stream_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
                if !fields.contains_key("buf") {
                    if let Some(&in_id) = fields.get("in") {
                        if in_id != 0 && in_id != stream_id {
                            stream_id = in_id;
                            continue;
                        }
                    }
                }
                break;
            }
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
                let buf_id = fields.get("buf").copied().unwrap_or(0);
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let count = fields.get("count").copied().unwrap_or(0) as usize;
                if let Some(DalvikObject::Array { data: ArrayData::Byte(src), .. }) = vm.heap.get(buf_id) {
                    let total = count.min(src.len());
                    if pos + 4 <= total {
                        let b0 = src[pos] as u8 as u32;
                        let b1 = src[pos + 1] as u8 as u32;
                        let b2 = src[pos + 2] as u8 as u32;
                        let b3 = src[pos + 3] as u8 as u32;
                        let val = (b0 << 24) | (b1 << 16) | (b2 << 8) | b3;
                        if let Some(DalvikObject::Instance { fields: f2, .. }) = vm.heap.get_mut(stream_id) {
                            f2.insert("pos".to_string(), (pos + 4) as u32);
                        }
                        return Ok(Some(val as u64));
                    }
                }
            }
            return Err("java.io.EOFException".to_string());
        }
        ("java/io/DataInputStream", "readShort") => {
            let this_id = args.first().copied().unwrap_or(0);
            let mut stream_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
                if !fields.contains_key("buf") {
                    if let Some(&in_id) = fields.get("in") {
                        if in_id != 0 && in_id != stream_id {
                            stream_id = in_id;
                            continue;
                        }
                    }
                }
                break;
            }
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
                let buf_id = fields.get("buf").copied().unwrap_or(0);
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let count = fields.get("count").copied().unwrap_or(0) as usize;
                if let Some(DalvikObject::Array { data: ArrayData::Byte(src), .. }) = vm.heap.get(buf_id) {
                    let total = count.min(src.len());
                    if pos + 2 <= total {
                        let b0 = src[pos] as u8 as i16;
                        let b1 = src[pos + 1] as u8 as i16;
                        let val = ((b0 << 8) | b1) as i32 as u32;
                        if let Some(DalvikObject::Instance { fields: f2, .. }) = vm.heap.get_mut(stream_id) {
                            f2.insert("pos".to_string(), (pos + 2) as u32);
                        }
                        return Ok(Some(val as u64));
                    }
                }
            }
            return Err("java.io.EOFException".to_string());
        }
        ("java/io/DataInputStream", "readByte") => {
            let this_id = args.first().copied().unwrap_or(0);
            let mut stream_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
                if !fields.contains_key("buf") {
                    if let Some(&in_id) = fields.get("in") {
                        if in_id != 0 && in_id != stream_id {
                            stream_id = in_id;
                            continue;
                        }
                    }
                }
                break;
            }
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
                let buf_id = fields.get("buf").copied().unwrap_or(0);
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let count = fields.get("count").copied().unwrap_or(0) as usize;
                if let Some(DalvikObject::Array { data: ArrayData::Byte(src), .. }) = vm.heap.get(buf_id) {
                    let total = count.min(src.len());
                    if pos < total {
                        let b = src[pos] as i32 as u32;
                        if let Some(DalvikObject::Instance { fields: f2, .. }) = vm.heap.get_mut(stream_id) {
                            f2.insert("pos".to_string(), (pos + 1) as u32);
                        }
                        return Ok(Some(b as u64));
                    }
                }
            }
            return Err("java.io.EOFException".to_string());
        }
        ("java/io/DataInputStream", "readUnsignedByte") => {
            let this_id = args.first().copied().unwrap_or(0);
            let mut stream_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
                if !fields.contains_key("buf") {
                    if let Some(&in_id) = fields.get("in") {
                        if in_id != 0 && in_id != stream_id {
                            stream_id = in_id;
                            continue;
                        }
                    }
                }
                break;
            }
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
                let buf_id = fields.get("buf").copied().unwrap_or(0);
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let count = fields.get("count").copied().unwrap_or(0) as usize;
                if let Some(DalvikObject::Array { data: ArrayData::Byte(src), .. }) = vm.heap.get(buf_id) {
                    let total = count.min(src.len());
                    if pos < total {
                        let b = (src[pos] as u8) as u64;
                        if let Some(DalvikObject::Instance { fields: f2, .. }) = vm.heap.get_mut(stream_id) {
                            f2.insert("pos".to_string(), (pos + 1) as u32);
                        }
                        return Ok(Some(b));
                    }
                }
            }
            return Err("java.io.EOFException".to_string());
        }
        ("java/io/DataInputStream", "readUnsignedShort") => {
            let this_id = args.first().copied().unwrap_or(0);
            let mut stream_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
                if !fields.contains_key("buf") {
                    if let Some(&in_id) = fields.get("in") {
                        if in_id != 0 && in_id != stream_id {
                            stream_id = in_id;
                            continue;
                        }
                    }
                }
                break;
            }
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
                let buf_id = fields.get("buf").copied().unwrap_or(0);
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let count = fields.get("count").copied().unwrap_or(0) as usize;
                if let Some(DalvikObject::Array { data: ArrayData::Byte(src), .. }) = vm.heap.get(buf_id) {
                    let total = count.min(src.len());
                    if pos + 2 <= total {
                        let b0 = src[pos] as u8 as u32;
                        let b1 = src[pos + 1] as u8 as u32;
                        let val = (b0 << 8) | b1;
                        if let Some(DalvikObject::Instance { fields: f2, .. }) = vm.heap.get_mut(stream_id) {
                            f2.insert("pos".to_string(), (pos + 2) as u32);
                        }
                        return Ok(Some(val as u64));
                    }
                }
            }
            return Err("java.io.EOFException".to_string());
        }
        ("java/util/zip/ZipFile", "<init>") => {
            let this_id = args.first().copied().unwrap_or(0);
            let path_str = if args.len() > 1 {
                let arg = args[1];
                vm.heap.get_string(arg).map(|s| s.to_string())
                    .or_else(|| get_file_path(vm, arg))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let path_id = vm.heap.alloc_string(&path_str);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("path".to_string(), path_id);
            }
            Ok(None)
        }
        ("java/util/zip/ZipFile", "getEntry") => {
            let this_id = args.first().copied().unwrap_or(0);
            let name_id = args.get(1).copied().unwrap_or(0);
            let name = vm.heap.get_string(name_id).unwrap_or("").to_string();
            let clean_name = name.replace('\\', "/");
            let path_str = get_file_path(vm, this_id).unwrap_or_default();
            if let Ok(file) = std::fs::File::open(&path_str) {
                let reader = std::io::BufReader::new(file);
                if let Ok(mut archive) = zip::ZipArchive::new(reader) {
                    if let Ok(zf) = archive.by_name(&clean_name) {
                        let is_dir = zf.is_dir();
                        let size = zf.size();
                        let mut f = std::collections::HashMap::new();
                        f.insert("name".to_string(), name_id);
                        f.insert("is_dir".to_string(), if is_dir { 1 } else { 0 });
                        f.insert("size_low".to_string(), size as u32);
                        f.insert("size_high".to_string(), (size >> 32) as u32);
                        if let Some(path_id) = get_file_path_id(vm, this_id) {
                            f.insert("path".to_string(), path_id);
                        }
                        let entry_id = vm.heap.alloc(DalvikObject::Instance {
                            class_name: "Ljava/util/zip/ZipEntry;".to_string(),
                            fields: f,
                        });
                        return Ok(Some(entry_id as u64));
                    }
                }
            }
            Ok(Some(0))
        }
        ("java/util/zip/ZipFile", "getInputStream") => {
            let this_id = args.first().copied().unwrap_or(0);
            let entry_id = args.get(1).copied().unwrap_or(0);
            let entry_name = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(entry_id) {
                fields.get("name").and_then(|&nid| vm.heap.get_string(nid)).unwrap_or("").to_string()
            } else {
                String::new()
            };
            let clean_name = entry_name.replace('\\', "/");
            let path_str = get_file_path(vm, this_id)
                .or_else(|| get_file_path(vm, entry_id))
                .unwrap_or_default();
            if let Ok(file) = std::fs::File::open(&path_str) {
                let reader = std::io::BufReader::new(file);
                if let Ok(mut archive) = zip::ZipArchive::new(reader) {
                    if let Ok(mut zf) = archive.by_name(&clean_name) {
                        use std::io::Read;
                        let mut bytes = Vec::new();
                        if zf.read_to_end(&mut bytes).is_ok() {
                            let len = bytes.len();
                            let arr_id = vm.heap.alloc(DalvikObject::Array {
                                element_type: "[B".to_string(),
                                data: ArrayData::Byte(to_i8_vec(&bytes)),
                            });
                            let mut stream_fields = std::collections::HashMap::new();
                            stream_fields.insert("buf".to_string(), arr_id);
                            stream_fields.insert("pos".to_string(), 0);
                            stream_fields.insert("count".to_string(), len as u32);
                            let stream_id = vm.heap.alloc(DalvikObject::Instance {
                                class_name: "Ljava/io/ByteArrayInputStream;".to_string(),
                                fields: stream_fields,
                            });
                            return Ok(Some(stream_id as u64));
                        }
                    }
                }
            }
            Ok(Some(0))
        }
        ("java/util/zip/ZipFile", "entries") => {
            let this_id = args.first().copied().unwrap_or(0);
            let path_str = get_file_path(vm, this_id).unwrap_or_default();
            let mut entry_ids = Vec::new();
            if let Ok(file) = std::fs::File::open(&path_str) {
                let reader = std::io::BufReader::new(file);
                if let Ok(archive) = zip::ZipArchive::new(reader) {
                    entry_ids.reserve(archive.len());
                    let path_id = get_file_path_id(vm, this_id).unwrap_or(0);
                    for name in archive.file_names() {
                        let is_dir = name.ends_with('/');
                        let name_id = vm.heap.alloc_string(name);
                        let mut f = std::collections::HashMap::with_capacity(3);
                        f.insert("name".to_string(), name_id);
                        f.insert("is_dir".to_string(), if is_dir { 1 } else { 0 });
                        f.insert("path".to_string(), path_id);
                        let entry_id = vm.heap.alloc(DalvikObject::Instance {
                            class_name: "Ljava/util/zip/ZipEntry;".to_string(),
                            fields: f,
                        });
                        entry_ids.push(entry_id);
                    }
                }
            }
            let arr_id = vm.heap.alloc(DalvikObject::Array {
                element_type: "Ljava/util/zip/ZipEntry;".to_string(),
                data: ArrayData::Object(entry_ids),
            });
            let mut enum_fields = std::collections::HashMap::new();
            enum_fields.insert("elements".to_string(), arr_id);
            enum_fields.insert("cursor".to_string(), 0);
            let enum_id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/zip/ZipFile$ZipFileEnumeration;".to_string(),
                fields: enum_fields,
            });
            Ok(Some(enum_id as u64))
        }
        ("java/util/zip/ZipFile", "size") => {
            let this_id = args.first().copied().unwrap_or(0);
            let path_str = get_file_path(vm, this_id).unwrap_or_default();
            if let Ok(file) = std::fs::File::open(&path_str) {
                let reader = std::io::BufReader::new(file);
                if let Ok(archive) = zip::ZipArchive::new(reader) {
                    return Ok(Some(archive.len() as u64));
                }
            }
            Ok(Some(0))
        }
        ("java/util/zip/ZipFile", "getName") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let path_id = fields.get("path").copied().unwrap_or(0);
                return Ok(Some(path_id as u64));
            }
            Ok(Some(0))
        }
        ("java/util/zip/ZipFile", "close") => Ok(None),
        ("java/util/zip/ZipEntry", "<init>") => {
            let this_id = args.first().copied().unwrap_or(0);
            let name_id = args.get(1).copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("name".to_string(), name_id);
            }
            Ok(None)
        }
        ("java/util/zip/ZipEntry", "getName") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let name_id = fields.get("name").copied().unwrap_or(0);
                return Ok(Some(name_id as u64));
            }
            Ok(Some(0))
        }
        ("java/util/zip/ZipEntry", "isDirectory") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let is_dir = fields.get("is_dir").copied().unwrap_or(0);
                return Ok(Some(is_dir as u64));
            }
            Ok(Some(0))
        }
        ("java/util/zip/ZipEntry", "getSize") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                if let Some(&low) = fields.get("size_low") {
                    let high = fields.get("size_high").copied().unwrap_or(0) as u64;
                    return Ok(Some((low as u64) | (high << 32)));
                }
            }
            Ok(Some(0xffffffffffffffff))
        }
        ("java/util/zip/ZipEntry", "getTime") => Ok(Some(0)),
        ("java/util/zip/ZipEntry", "setTime") => Ok(None),
        (c, "hasMoreElements") if c.ends_with("Enumeration") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let arr_id = fields.get("elements").copied().unwrap_or(0);
                let cursor = fields.get("cursor").copied().unwrap_or(0) as usize;
                if let Some(DalvikObject::Array { data: ArrayData::Object(elems), .. }) = vm.heap.get(arr_id) {
                    return Ok(Some(if cursor < elems.len() { 1 } else { 0 }));
                }
            }
            Ok(Some(0))
        }
        (c, "nextElement") if c.ends_with("Enumeration") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let arr_id = fields.get("elements").copied().unwrap_or(0);
                let cursor = fields.get("cursor").copied().unwrap_or(0) as usize;
                if let Some(DalvikObject::Array { data: ArrayData::Object(elems), .. }) = vm.heap.get(arr_id) {
                    if cursor < elems.len() {
                        let elem = elems[cursor];
                        if let Some(DalvikObject::Instance { fields: f2, .. }) = vm.heap.get_mut(this_id) {
                            f2.insert("cursor".to_string(), (cursor + 1) as u32);
                        }
                        return Ok(Some(elem as u64));
                    }
                }
            }
            Ok(Some(0))
        }
        ("java/io/Reader", "<init>") => Ok(None),
        ("java/io/Writer", "<init>") => Ok(None),
        ("java/io/InputStreamReader", "<init>") => {
            let in_id = args.get(1).copied().unwrap_or(0);
            if in_id == 0 {
                return Err("java.lang.NullPointerException".to_string());
            }
            Ok(None)
        }

        ("java/security/Provider", "put")
        | ("java/util/Properties", "put")
        | ("java/util/Hashtable", "put")
        | ("java/util/Map", "put")
        | ("java/util/HashMap", "put")
        | ("java/util/LinkedHashMap", "put")
        | ("java/util/TreeMap", "put") => {
            let this_id = args.first().copied().unwrap_or(0);
            let key_id = args.get(1).copied().unwrap_or(0);
            let val_id = args.get(2).copied().unwrap_or(0);
            let key_str = vm.heap.get_string(key_id).map(|s| s.to_string()).unwrap_or_else(|| format!("key_{}", key_id));
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert(key_str, val_id);
                return Ok(Some(val_id as u64));
            }
            Ok(Some(val_id as u64))
        }
        ("java/security/Provider", "get")
        | ("java/util/Properties", "get")
        | ("java/util/Hashtable", "get")
        | ("java/util/Map", "get")
        | ("java/util/HashMap", "get")
        | ("java/util/LinkedHashMap", "get")
        | ("java/util/TreeMap", "get") => {
            let this_id = args.first().copied().unwrap_or(0);
            let key_id = args.get(1).copied().unwrap_or(0);
            let key_str = vm.heap.get_string(key_id).map(|s| s.to_string()).unwrap_or_else(|| format!("key_{}", key_id));
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let val = fields.get(&key_str).copied().unwrap_or(0);
                return Ok(Some(val as u64));
            }
            Ok(Some(0))
        }
        ("java/security/Provider", "containsKey")
        | ("java/util/Properties", "containsKey")
        | ("java/util/Hashtable", "containsKey")
        | ("java/util/Map", "containsKey")
        | ("java/util/HashMap", "containsKey")
        | ("java/util/LinkedHashMap", "containsKey")
        | ("java/util/TreeMap", "containsKey") => {
            let this_id = args.first().copied().unwrap_or(0);
            let key_id = args.get(1).copied().unwrap_or(0);
            let key_str = vm.heap.get_string(key_id).map(|s| s.to_string()).unwrap_or_else(|| format!("key_{}", key_id));
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                return Ok(Some(if fields.contains_key(&key_str) { 1 } else { 0 }));
            }
            Ok(Some(0))
        }
        ("java/security/Provider", "remove")
        | ("java/util/Properties", "remove")
        | ("java/util/Hashtable", "remove")
        | ("java/util/Map", "remove")
        | ("java/util/HashMap", "remove")
        | ("java/util/LinkedHashMap", "remove")
        | ("java/util/TreeMap", "remove") => {
            let this_id = args.first().copied().unwrap_or(0);
            let key_id = args.get(1).copied().unwrap_or(0);
            let key_str = vm.heap.get_string(key_id).map(|s| s.to_string()).unwrap_or_else(|| format!("key_{}", key_id));
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                let prev = fields.remove(&key_str).unwrap_or(0);
                return Ok(Some(prev as u64));
            }
            Ok(Some(0))
        }
        ("java/security/Provider", "size")
        | ("java/util/Properties", "size")
        | ("java/util/Hashtable", "size")
        | ("java/util/Map", "size")
        | ("java/util/HashMap", "size")
        | ("java/util/LinkedHashMap", "size")
        | ("java/util/TreeMap", "size") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                return Ok(Some(fields.len() as u64));
            }
            Ok(Some(0))
        }
        ("java/security/Provider", "isEmpty")
        | ("java/util/Properties", "isEmpty")
        | ("java/util/Hashtable", "isEmpty")
        | ("java/util/Map", "isEmpty")
        | ("java/util/HashMap", "isEmpty")
        | ("java/util/LinkedHashMap", "isEmpty")
        | ("java/util/TreeMap", "isEmpty") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                return Ok(Some(if fields.is_empty() { 1 } else { 0 }));
            }
            Ok(Some(1))
        }
        ("java/security/Provider", "clear")
        | ("java/util/Properties", "clear")
        | ("java/util/Hashtable", "clear")
        | ("java/util/Map", "clear")
        | ("java/util/HashMap", "clear")
        | ("java/util/LinkedHashMap", "clear")
        | ("java/util/TreeMap", "clear") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.clear();
            }
            Ok(None)
        }

        ("java/util/List", "add")
        | ("java/util/ArrayList", "add")
        | ("java/util/Vector", "add")
        | ("java/util/Set", "add")
        | ("java/util/HashSet", "add")
        | ("java/util/Collection", "add") => {
            let this_id = args.first().copied().unwrap_or(0);
            let item_id = args.get(1).copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                fields.insert(format!("elem_{}", size), item_id);
                fields.insert("_size".to_string(), size + 1);
            }
            Ok(Some(1))
        }
        ("java/util/List", "addAll")
        | ("java/util/ArrayList", "addAll")
        | ("java/util/Vector", "addAll")
        | ("java/util/Set", "addAll")
        | ("java/util/HashSet", "addAll")
        | ("java/util/Collection", "addAll") => {
            let this_id = args.first().copied().unwrap_or(0);
            let coll_id = args.get(1).copied().unwrap_or(0);
            let mut items_to_add = Vec::new();
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(coll_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                for i in 0..size {
                    if let Some(&val) = fields.get(&format!("elem_{}", i)) {
                        items_to_add.push(val);
                    }
                }
            } else if let Some(DalvikObject::Array { data: ArrayData::Object(obj_ids), .. }) = vm.heap.get(coll_id) {
                items_to_add.extend(obj_ids.iter().copied());
            }
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                let mut size = fields.get("_size").copied().unwrap_or(0);
                for val in items_to_add {
                    fields.insert(format!("elem_{}", size), val);
                    size += 1;
                }
                fields.insert("_size".to_string(), size);
            }
            Ok(Some(1))
        }
        ("java/util/List", "get")
        | ("java/util/ArrayList", "get")
        | ("java/util/Vector", "get") => {
            let this_id = args.first().copied().unwrap_or(0);
            let idx = args.get(1).copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let val = fields.get(&format!("elem_{}", idx)).copied().unwrap_or(0);
                return Ok(Some(val as u64));
            }
            Ok(Some(0))
        }
        ("java/util/List", "contains")
        | ("java/util/ArrayList", "contains")
        | ("java/util/Vector", "contains")
        | ("java/util/Set", "contains")
        | ("java/util/HashSet", "contains")
        | ("java/util/Collection", "contains") => {
            let this_id = args.first().copied().unwrap_or(0);
            let target_id = args.get(1).copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                for i in 0..size {
                    if let Some(&val) = fields.get(&format!("elem_{}", i)) {
                        if objects_equal(vm, val, target_id) {
                            return Ok(Some(1));
                        }
                    }
                }
            }
            Ok(Some(0))
        }
        ("java/util/List", "size")
        | ("java/util/ArrayList", "size")
        | ("java/util/Vector", "size")
        | ("java/util/Set", "size")
        | ("java/util/HashSet", "size")
        | ("java/util/Collection", "size") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                return Ok(Some(size as u64));
            }
            Ok(Some(0))
        }
        ("java/util/List", "isEmpty")
        | ("java/util/ArrayList", "isEmpty")
        | ("java/util/Vector", "isEmpty")
        | ("java/util/Set", "isEmpty")
        | ("java/util/HashSet", "isEmpty")
        | ("java/util/Collection", "isEmpty") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                return Ok(Some(if size == 0 { 1 } else { 0 }));
            }
            Ok(Some(1))
        }
        ("java/util/List", "clear")
        | ("java/util/ArrayList", "clear")
        | ("java/util/Vector", "clear")
        | ("java/util/Set", "clear")
        | ("java/util/HashSet", "clear")
        | ("java/util/Collection", "clear") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.clear();
            }
            Ok(None)
        }
        ("java/util/List", "toArray")
        | ("java/util/ArrayList", "toArray")
        | ("java/util/Collection", "toArray") => {
            let this_id = args.first().copied().unwrap_or(0);
            let mut items = Vec::new();
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                for i in 0..size {
                    let val = fields.get(&format!("elem_{}", i)).copied().unwrap_or(0);
                    items.push(val);
                }
            }
            let arr_id = vm.heap.alloc(DalvikObject::Array {
                element_type: "Ljava/lang/Object;".to_string(),
                data: ArrayData::Object(items),
            });
            Ok(Some(arr_id as u64))
        }

        ("java/util/List", "iterator")
        | ("java/util/ArrayList", "iterator")
        | ("java/util/Set", "iterator")
        | ("java/util/HashSet", "iterator")
        | ("java/util/Collection", "iterator") => {
            let this_id = args.first().copied().unwrap_or(0);
            let mut iter_fields = std::collections::HashMap::new();
            iter_fields.insert("target".to_string(), this_id);
            iter_fields.insert("cursor".to_string(), 0);
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/Iterator;".to_string(),
                fields: iter_fields,
            });
            Ok(Some(id as u64))
        }
        ("java/util/Iterator", "hasNext") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let target_id = fields.get("target").copied().unwrap_or(0);
                let cursor = fields.get("cursor").copied().unwrap_or(0);
                if let Some(DalvikObject::Instance { fields: target_fields, .. }) = vm.heap.get(target_id) {
                    let size = target_fields.get("_size").copied().unwrap_or(0);
                    return Ok(Some(if cursor < size { 1 } else { 0 }));
                }
            }
            Ok(Some(0))
        }
        ("java/util/Iterator", "next") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                let target_id = fields.get("target").copied().unwrap_or(0);
                let cursor = fields.get("cursor").copied().unwrap_or(0);
                fields.insert("cursor".to_string(), cursor + 1);
                if let Some(DalvikObject::Instance { fields: target_fields, .. }) = vm.heap.get(target_id) {
                    let val = target_fields.get(&format!("elem_{}", cursor)).copied().unwrap_or(0);
                    return Ok(Some(val as u64));
                }
            }
            Ok(Some(0))
        }

        ("java/util/Collections", "emptyList") => {
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/ArrayList;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            Ok(Some(id as u64))
        }
        ("java/util/Collections", "emptySet") => {
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/HashSet;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            Ok(Some(id as u64))
        }
        ("java/util/Collections", "emptyMap") => {
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/HashMap;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            Ok(Some(id as u64))
        }
        ("java/util/Collections", "singletonList") => {
            let item_id = args.first().copied().unwrap_or(0);
            let mut fields = std::collections::HashMap::new();
            fields.insert("elem_0".to_string(), item_id);
            fields.insert("_size".to_string(), 1);
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/ArrayList;".to_string(),
                fields,
            });
            Ok(Some(id as u64))
        }
        ("java/util/Collections", "singleton") => {
            let item_id = args.first().copied().unwrap_or(0);
            let mut fields = std::collections::HashMap::new();
            fields.insert("elem_0".to_string(), item_id);
            fields.insert("_size".to_string(), 1);
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/HashSet;".to_string(),
                fields,
            });
            Ok(Some(id as u64))
        }
        ("java/util/Collections", "unmodifiableList")
        | ("java/util/Collections", "unmodifiableCollection")
        | ("java/util/Collections", "unmodifiableSet")
        | ("java/util/Collections", "unmodifiableMap") => {
            let arg_id = args.first().copied().unwrap_or(0);
            Ok(Some(arg_id as u64))
        }
        ("java/util/Collections", "sort") => Ok(None),

        ("java/util/Arrays", "asList") => {
            let arr_id = args.first().copied().unwrap_or(0);
            let mut fields = std::collections::HashMap::new();
            if let Some(DalvikObject::Array { data: ArrayData::Object(obj_ids), .. }) = vm.heap.get(arr_id) {
                let ids = obj_ids.clone();
                for (i, val) in ids.into_iter().enumerate() {
                    fields.insert(format!("elem_{}", i), val);
                }
                fields.insert("_size".to_string(), obj_ids.len() as u32);
            }
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/ArrayList;".to_string(),
                fields,
            });
            Ok(Some(id as u64))
        }
        ("java/util/Arrays", "equals") => {
            let a_id = args.first().copied().unwrap_or(0);
            let b_id = args.get(1).copied().unwrap_or(0);
            if a_id == b_id {
                return Ok(Some(1));
            }
            let eq = match (vm.heap.get(a_id), vm.heap.get(b_id)) {
                (Some(DalvikObject::Array { data: d1, .. }), Some(DalvikObject::Array { data: d2, .. })) => {
                    match (d1, d2) {
                        (ArrayData::Byte(b1), ArrayData::Byte(b2)) => b1 == b2,
                        (ArrayData::Int(i1), ArrayData::Int(i2)) => i1 == i2,
                        (ArrayData::Object(o1), ArrayData::Object(o2)) => o1 == o2,
                        _ => false,
                    }
                }
                _ => false,
            };
            Ok(Some(if eq { 1 } else { 0 }))
        }
        ("java/util/Arrays", "copyOf") => {
            let src_id = args.first().copied().unwrap_or(0);
            let new_len = args.get(1).copied().unwrap_or(0) as usize;
            let new_arr = match vm.heap.get(src_id) {
                Some(DalvikObject::Array { element_type, data }) => {
                    let elem_type = element_type.clone();
                    let new_data = match data {
                        ArrayData::Byte(v) => {
                            let mut n = v.clone();
                            n.resize(new_len, 0);
                            ArrayData::Byte(n)
                        }
                        ArrayData::Int(v) => {
                            let mut n = v.clone();
                            n.resize(new_len, 0);
                            ArrayData::Int(n)
                        }
                        ArrayData::Object(v) => {
                            let mut n = v.clone();
                            n.resize(new_len, 0);
                            ArrayData::Object(n)
                        }
                        other => other.clone(),
                    };
                    Some(DalvikObject::Array { element_type: elem_type, data: new_data })
                }
                _ => None,
            };
            if let Some(arr) = new_arr {
                let id = vm.heap.alloc(arr);
                Ok(Some(id as u64))
            } else {
                Ok(Some(0))
            }
        }
        ("java/util/Arrays", "fill") => {
            let arr_id = args.first().copied().unwrap_or(0);
            let val = args.get(1).copied().unwrap_or(0);
            if let Some(DalvikObject::Array { data, .. }) = vm.heap.get_mut(arr_id) {
                match data {
                    ArrayData::Byte(b) => b.fill(val as i8),
                    ArrayData::Int(i) => i.fill(val as i32),
                    ArrayData::Object(o) => o.fill(val),
                    _ => {}
                }
            }
            Ok(None)
        }
        ("java/util/Arrays", "sort") => Ok(None),

        ("java/security/Security", "addProvider") | ("java/security/Security", "insertProviderAt") => {
            Ok(Some(1))
        }

        ("java/io/File", "<init>") => {
            let this_id = args.first().copied().unwrap_or(0);
            let path_str = if args.len() > 2 {
                let p1 = vm.heap.get_string(args[1]).map(|s| s.to_string())
                    .or_else(|| get_file_path(vm, args[1]))
                    .unwrap_or_default();
                let p2 = vm.heap.get_string(args[2]).unwrap_or("");
                if p1.is_empty() {
                    p2.to_string()
                } else {
                    format!("{}/{}", p1, p2)
                }
            } else if args.len() > 1 {
                vm.heap.get_string(args[1]).map(|s| s.to_string())
                    .or_else(|| get_file_path(vm, args[1]))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let path_id = vm.heap.alloc_string(&path_str);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("path".to_string(), path_id);
            }
            Ok(None)
        }
        ("java/io/File", "exists") => {
            let this_id = args.first().copied().unwrap_or(0);
            let exists = get_file_path(vm, this_id).map(|p| Path::new(&p).exists()).unwrap_or(false);
            Ok(Some(if exists { 1 } else { 0 }))
        }
        ("java/io/File", "canRead") => {
            let this_id = args.first().copied().unwrap_or(0);
            let can = get_file_path(vm, this_id).map(|p| Path::new(&p).exists()).unwrap_or(false);
            Ok(Some(if can { 1 } else { 0 }))
        }
        ("java/io/File", "canWrite") => {
            let _this_id = args.first().copied().unwrap_or(0);
            Ok(Some(1))
        }
        ("java/io/File", "isFile") => {
            let this_id = args.first().copied().unwrap_or(0);
            let is_file = get_file_path(vm, this_id).map(|p| Path::new(&p).is_file()).unwrap_or(false);
            Ok(Some(if is_file { 1 } else { 0 }))
        }
        ("java/io/File", "isDirectory") => {
            let this_id = args.first().copied().unwrap_or(0);
            let is_dir = get_file_path(vm, this_id).map(|p| Path::new(&p).is_dir()).unwrap_or(false);
            Ok(Some(if is_dir { 1 } else { 0 }))
        }
        ("java/io/File", "length") => {
            let this_id = args.first().copied().unwrap_or(0);
            let len = get_file_path(vm, this_id)
                .and_then(|p| std::fs::metadata(&p).ok())
                .map(|m| m.len())
                .unwrap_or(0);
            Ok(Some(len))
        }
        ("java/io/File", "lastModified") => {
            let this_id = args.first().copied().unwrap_or(0);
            let time = get_file_path(vm, this_id)
                .and_then(|p| std::fs::metadata(&p).ok())
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            Ok(Some(time))
        }
        ("java/io/File", "getAbsolutePath") | ("java/io/File", "getPath") => {
            let this_id = args.first().copied().unwrap_or(0);
            let path = get_file_path(vm, this_id).unwrap_or_default();
            let id = vm.heap.alloc_string(&path);
            Ok(Some(id as u64))
        }
        ("java/io/File", "getCanonicalPath") | ("java/io/File", "getCanonicalFile") => {
            let this_id = args.first().copied().unwrap_or(0);
            let path = get_file_path(vm, this_id).unwrap_or_default();
            let canonical = std::fs::canonicalize(&path)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or(path);
            let clean = canonical.strip_prefix(r"\\?\").unwrap_or(&canonical).to_string();
            let id = vm.heap.alloc_string(&clean);
            if method_name == "getCanonicalFile" {
                let mut f = std::collections::HashMap::new();
                f.insert("path".to_string(), id);
                let f_id = vm.heap.alloc(DalvikObject::Instance {
                    class_name: "Ljava/io/File;".to_string(),
                    fields: f,
                });
                Ok(Some(f_id as u64))
            } else {
                Ok(Some(id as u64))
            }
        }
        ("java/io/File", "getParent") => {
            let this_id = args.first().copied().unwrap_or(0);
            let path = get_file_path(vm, this_id).unwrap_or_default();
            let parent = Path::new(&path).parent().and_then(|p| p.to_str()).unwrap_or("");
            if parent.is_empty() {
                Ok(Some(0))
            } else {
                let id = vm.heap.alloc_string(parent);
                Ok(Some(id as u64))
            }
        }
        ("java/io/File", "getParentFile") => {
            let this_id = args.first().copied().unwrap_or(0);
            let path = get_file_path(vm, this_id).unwrap_or_default();
            let parent = Path::new(&path).parent().and_then(|p| p.to_str()).unwrap_or("");
            if parent.is_empty() {
                Ok(Some(0))
            } else {
                let id = vm.heap.alloc_string(parent);
                let mut f = std::collections::HashMap::new();
                f.insert("path".to_string(), id);
                let f_id = vm.heap.alloc(DalvikObject::Instance {
                    class_name: "Ljava/io/File;".to_string(),
                    fields: f,
                });
                Ok(Some(f_id as u64))
            }
        }
        ("java/io/File", "mkdir") | ("java/io/File", "mkdirs") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(p) = get_file_path(vm, this_id) {
                let ok = std::fs::create_dir_all(&p).is_ok();
                Ok(Some(if ok { 1 } else { 0 }))
            } else {
                Ok(Some(0))
            }
        }
        ("java/io/File", "getName") => {
            let this_id = args.first().copied().unwrap_or(0);
            let path = get_file_path(vm, this_id).unwrap_or_default();
            let name = Path::new(&path).file_name().and_then(|n| n.to_str()).unwrap_or("");
            let id = vm.heap.alloc_string(name);
            Ok(Some(id as u64))
        }
        ("java/io/File", "list") => {
            let this_id = args.first().copied().unwrap_or(0);
            let path = get_file_path(vm, this_id).unwrap_or_default();
            if let Ok(entries) = std::fs::read_dir(&path) {
                let mut name_ids = Vec::new();
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    name_ids.push(vm.heap.alloc_string(&name));
                }
                let arr_id = vm.heap.alloc(DalvikObject::Array {
                    element_type: "Ljava/lang/String;".to_string(),
                    data: ArrayData::Object(name_ids),
                });
                return Ok(Some(arr_id as u64));
            }
            Ok(Some(0))
        }
        ("java/io/File", "listFiles") => {
            let this_id = args.first().copied().unwrap_or(0);
            let path = get_file_path(vm, this_id).unwrap_or_default();
            if let Ok(entries) = std::fs::read_dir(&path) {
                let mut file_ids = Vec::new();
                for entry in entries.flatten() {
                    let p = entry.path().to_string_lossy().to_string();
                    let pid = vm.heap.alloc_string(&p);
                    let mut f = std::collections::HashMap::new();
                    f.insert("path".to_string(), pid);
                    let fid = vm.heap.alloc(DalvikObject::Instance {
                        class_name: "Ljava/io/File;".to_string(),
                        fields: f,
                    });
                    file_ids.push(fid);
                }
                let arr_id = vm.heap.alloc(DalvikObject::Array {
                    element_type: "Ljava/io/File;".to_string(),
                    data: ArrayData::Object(file_ids),
                });
                return Ok(Some(arr_id as u64));
            }
            Ok(Some(0))
        }
        ("java/io/File", "createNewFile") => {
            let this_id = args.first().copied().unwrap_or(0);
            let path = get_file_path(vm, this_id).unwrap_or_default();
            let ok = std::fs::File::create(&path).is_ok();
            Ok(Some(if ok { 1 } else { 0 }))
        }
        ("java/io/File", "delete") => {
            let this_id = args.first().copied().unwrap_or(0);
            let path = get_file_path(vm, this_id).unwrap_or_default();
            let ok = std::fs::remove_file(&path).or_else(|_| std::fs::remove_dir_all(&path)).is_ok();
            Ok(Some(if ok { 1 } else { 0 }))
        }
        ("java/io/File", "toURI") => {
            let this_id = args.first().copied().unwrap_or(0);
            let path = get_file_path(vm, this_id).unwrap_or_default();
            let uri_str = format!("file:///{}", path.replace('\\', "/").trim_start_matches('/'));
            let uri_str_id = vm.heap.alloc_string(&uri_str);
            let mut f = std::collections::HashMap::new();
            f.insert("string".to_string(), uri_str_id);
            let uri_id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/net/URI;".to_string(),
                fields: f,
            });
            Ok(Some(uri_id as u64))
        }
        ("java/net/URI", "toString") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let sid = fields.get("string").copied().unwrap_or(0);
                return Ok(Some(sid as u64));
            }
            Ok(Some(0))
        }
        ("java/net/URI", "getPath") => {
            let this_id = args.first().copied().unwrap_or(0);
            let path_str = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let sid = fields.get("string").copied().unwrap_or(0);
                vm.heap.get_string(sid).map(|s| s.strip_prefix("file://").unwrap_or(s).to_string())
            } else {
                None
            };
            if let Some(p) = path_str {
                let pid = vm.heap.alloc_string(&p);
                return Ok(Some(pid as u64));
            }
            Ok(Some(0))
        }

        ("java/nio/file/Paths", "get") => {
            let first_id = args.first().copied().unwrap_or(0);
            let mut path_str = vm.heap.get_string(first_id).unwrap_or("").to_string();
            if args.len() > 1 {
                let more_id = args[1];
                if let Some(DalvikObject::Array { data: ArrayData::Object(parts), .. }) = vm.heap.get(more_id) {
                    for &p_id in parts {
                        if let Some(part) = vm.heap.get_string(p_id) {
                            if !path_str.is_empty() && !path_str.ends_with('/') && !path_str.ends_with('\\') {
                                path_str.push('/');
                            }
                            path_str.push_str(part);
                        }
                    }
                }
            }
            let path_id = vm.heap.alloc_string(&path_str);
            let mut fields = std::collections::HashMap::new();
            fields.insert("path".to_string(), path_id);
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/nio/file/Path;".to_string(),
                fields,
            });
            Ok(Some(id as u64))
        }
        ("java/nio/file/Path", "toString") => {
            let this_id = args.first().copied().unwrap_or(0);
            let p = get_file_path(vm, this_id).unwrap_or_default();
            let id = vm.heap.alloc_string(&p);
            Ok(Some(id as u64))
        }
        ("java/nio/file/Path", "toFile") => {
            let this_id = args.first().copied().unwrap_or(0);
            let p = get_file_path(vm, this_id).unwrap_or_default();
            let path_id = vm.heap.alloc_string(&p);
            let mut fields = std::collections::HashMap::new();
            fields.insert("path".to_string(), path_id);
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/io/File;".to_string(),
                fields,
            });
            Ok(Some(id as u64))
        }
        ("java/nio/file/Path", "toAbsolutePath") => {
            let this_id = args.first().copied().unwrap_or(0);
            Ok(Some(this_id as u64))
        }
        ("java/nio/file/Path", "getFileName") => {
            let this_id = args.first().copied().unwrap_or(0);
            let p = get_file_path(vm, this_id).unwrap_or_default();
            let fname = Path::new(&p).file_name().and_then(|n| n.to_str()).unwrap_or("");
            let path_id = vm.heap.alloc_string(fname);
            let mut fields = std::collections::HashMap::new();
            fields.insert("path".to_string(), path_id);
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/nio/file/Path;".to_string(),
                fields,
            });
            Ok(Some(id as u64))
        }
        ("java/nio/file/Path", "getParent") => {
            let this_id = args.first().copied().unwrap_or(0);
            let p = get_file_path(vm, this_id).unwrap_or_default();
            if let Some(parent) = Path::new(&p).parent().and_then(|n| n.to_str()) {
                let path_id = vm.heap.alloc_string(parent);
                let mut fields = std::collections::HashMap::new();
                fields.insert("path".to_string(), path_id);
                let id = vm.heap.alloc(DalvikObject::Instance {
                    class_name: "Ljava/nio/file/Path;".to_string(),
                    fields,
                });
                Ok(Some(id as u64))
            } else {
                Ok(Some(0))
            }
        }
        ("java/nio/file/Files", "exists") => {
            let path_id = args.first().copied().unwrap_or(0);
            let p = get_file_path(vm, path_id).unwrap_or_default();
            let exists = Path::new(&p).exists();
            Ok(Some(if exists { 1 } else { 0 }))
        }
        ("java/nio/file/Files", "isRegularFile") => {
            let path_id = args.first().copied().unwrap_or(0);
            let p = get_file_path(vm, path_id).unwrap_or_default();
            let is_file = Path::new(&p).is_file();
            Ok(Some(if is_file { 1 } else { 0 }))
        }
        ("java/nio/file/Files", "isDirectory") => {
            let path_id = args.first().copied().unwrap_or(0);
            let p = get_file_path(vm, path_id).unwrap_or_default();
            let is_dir = Path::new(&p).is_dir();
            Ok(Some(if is_dir { 1 } else { 0 }))
        }
        ("java/nio/file/Files", "size") => {
            let path_id = args.first().copied().unwrap_or(0);
            let p = get_file_path(vm, path_id).unwrap_or_default();
            let len = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            Ok(Some(len))
        }
        ("java/nio/file/Files", "readAllBytes") => {
            let path_id = args.first().copied().unwrap_or(0);
            let p = get_file_path(vm, path_id).unwrap_or_default();
            let bytes = std::fs::read(&p).unwrap_or_default();
            let arr_id = vm.heap.alloc(DalvikObject::Array {
                element_type: "B".to_string(),
                data: ArrayData::Byte(to_i8_vec(&bytes)),
            });
            Ok(Some(arr_id as u64))
        }

        ("java/nio/file/FileSystemException", "<init>")
        | ("java/nio/file/NoSuchFileException", "<init>") => {
            let this_id = args.first().copied().unwrap_or(0);
            let file_id = args.get(1).copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("file".to_string(), file_id);
            }
            Ok(None)
        }
        ("java/nio/file/FileSystemException", "getFile")
        | ("java/nio/file/NoSuchFileException", "getFile") => {
            let this_id = args.first().copied().unwrap_or(0);
            let file_id = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                fields.get("file").copied().unwrap_or(0)
            } else {
                0
            };
            Ok(Some(file_id as u64))
        }

        ("java/lang/Runtime", "getRuntime") => {
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Runtime;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            Ok(Some(id as u64))
        }
        ("java/lang/Runtime", "availableProcessors") => {
            let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) as u64;
            Ok(Some(cores))
        }
        ("java/lang/Runtime", "maxMemory") | ("java/lang/Runtime", "totalMemory") => {
            Ok(Some(vm.max_heap_bytes as u64))
        }
        ("java/lang/Runtime", "freeMemory") => {
            Ok(Some((vm.max_heap_bytes / 2) as u64))
        }
        ("java/lang/Runtime", "gc") => Ok(None),

        ("java/lang/Thread", "currentThread") => {
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Thread;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            Ok(Some(id as u64))
        }
        ("java/lang/Thread", "getName") => {
            let id = vm.heap.alloc_string("main");
            Ok(Some(id as u64))
        }
        ("java/lang/Thread", "getContextClassLoader") => {
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/ClassLoader;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            Ok(Some(id as u64))
        }
        ("java/lang/Thread", "setContextClassLoader") => Ok(None),

        ("java/io/PrintWriter", "<init>") => {
            let this_id = args.first().copied().unwrap_or(0);
            let out_id = args.get(1).copied().unwrap_or(0);
            let is_err = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(out_id) {
                fields.get("is_err").copied().unwrap_or(0)
            } else {
                0
            };
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("out".to_string(), out_id);
                fields.insert("is_err".to_string(), is_err);
            }
            Ok(None)
        }
        ("java/io/PrintWriter", "write") => {
            let this_id = args.first().copied().unwrap_or(0);
            let is_err = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                fields.get("is_err").copied().unwrap_or(0) == 1
            } else {
                false
            };
            let text = if args.len() > 1 {
                let arg_id = args[1];
                if let Some(s) = vm.heap.get_string(arg_id) {
                    s.to_string()
                } else if let Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) = vm.heap.get(arg_id) {
                    let off = args.get(2).copied().unwrap_or(0) as usize;
                    let len = args.get(3).copied().unwrap_or(chars.len() as u32) as usize;
                    let end = (off + len).min(chars.len());
                    chars[off..end].iter().filter_map(|&c| char::from_u32(c as u32)).collect()
                } else if shorty == "VI" {
                    char::from_u32(arg_id).unwrap_or('?').to_string()
                } else {
                    format_arg(vm, shorty, &args[1..])
                }
            } else {
                "".to_string()
            };
            if let Some(buf) = &mut vm.stdout_buffer {
                buf.push_str(&text);
            } else if is_err {
                use std::io::Write;
                eprint!("{}", text);
                let _ = std::io::stderr().flush();
            } else {
                use std::io::Write;
                print!("{}", text);
                let _ = std::io::stdout().flush();
            }
            Ok(None)
        }
        ("java/io/PrintWriter", "format") | ("java/io/PrintWriter", "printf") => {
            let this_id = args.first().copied().unwrap_or(0);
            if args.len() > 1 {
                let fmt_id = args[1];
                if let Some(fmt) = vm.heap.get_string(fmt_id) {
                    if let Some(buf) = &mut vm.stdout_buffer {
                        buf.push_str(fmt);
                    } else {
                        print!("{}", fmt);
                    }
                }
            }
            Ok(Some(this_id as u64))
        }
        ("java/io/PrintWriter", "flush") | ("java/io/PrintWriter", "close")
        | ("java/io/PrintStream", "flush") | ("java/io/PrintStream", "close") => {
            use std::io::Write;
            let _ = std::io::stdout().flush();
            let _ = std::io::stderr().flush();
            Ok(None)
        }
        ("java/io/PrintWriter", "checkError") => Ok(Some(0)),

        ("java/io/StringWriter", "<init>") => {
            let this_id = args.first().copied().unwrap_or(0);
            let s_id = vm.heap.alloc_string("");
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("buf".to_string(), s_id);
            }
            Ok(None)
        }
        ("java/io/StringWriter", "write") => {
            let this_id = args.first().copied().unwrap_or(0);
            let text = if args.len() > 1 {
                if let Some(s) = vm.heap.get_string(args[1]) {
                    s.to_string()
                } else {
                    format_arg(vm, shorty, &args[1..])
                }
            } else {
                "".to_string()
            };
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                if let Some(&buf_id) = fields.get("buf") {
                    let mut prev = vm.heap.get_string(buf_id).unwrap_or("").to_string();
                    prev.push_str(&text);
                    let new_id = vm.heap.alloc_string(&prev);
                    if let Some(DalvikObject::Instance { fields: f2, .. }) = vm.heap.get_mut(this_id) {
                        f2.insert("buf".to_string(), new_id);
                    }
                }
            }
            Ok(None)
        }
        ("java/io/StringWriter", "toString") => {
            let this_id = args.first().copied().unwrap_or(0);
            let mut res_id = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                if let Some(&buf_id) = fields.get("buf") {
                    res_id = buf_id;
                }
            }
            if res_id == 0 {
                res_id = vm.heap.alloc_string("");
            }
            Ok(Some(res_id as u64))
        }
        ("java/io/StringWriter", "getBuffer") => {
            let this_id = args.first().copied().unwrap_or(0);
            Ok(Some(this_id as u64))
        }
        ("java/io/StringWriter", "flush") | ("java/io/StringWriter", "close") => Ok(None),

        ("java/io/BufferedWriter", "<init>") => Ok(None),
        ("java/io/BufferedWriter", "write") => {
            let text = if args.len() > 1 {
                if let Some(s) = vm.heap.get_string(args[1]) {
                    s.to_string()
                } else {
                    format_arg(vm, shorty, &args[1..])
                }
            } else {
                "".to_string()
            };
            if let Some(buf) = &mut vm.stdout_buffer {
                buf.push_str(&text);
            } else {
                print!("{}", text);
            }
            Ok(None)
        }
        ("java/io/BufferedWriter", "newLine") => {
            if let Some(buf) = &mut vm.stdout_buffer {
                buf.push('\n');
            } else {
                println!();
            }
            Ok(None)
        }
        ("java/io/BufferedWriter", "flush") | ("java/io/BufferedWriter", "close") => Ok(None),

        ("java/io/StringReader", "<init>") => {
            let this_id = args.first().copied().unwrap_or(0);
            let str_id = args.get(1).copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("str".to_string(), str_id);
                fields.insert("pos".to_string(), 0);
            }
            Ok(None)
        }
        ("java/io/StringReader", "read") => {
            let this_id = args.first().copied().unwrap_or(0);
            let state = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let str_id = fields.get("str").copied().unwrap_or(0);
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                vm.heap.get_string(str_id).map(|s| (s.as_bytes().to_vec(), pos))
            } else {
                None
            };

            if let Some((str_bytes, pos)) = state {
                if args.len() == 1 {
                    if pos < str_bytes.len() {
                        let ch = str_bytes[pos] as u64;
                        if let Some(DalvikObject::Instance { fields: f2, .. }) = vm.heap.get_mut(this_id) {
                            f2.insert("pos".to_string(), (pos + 1) as u32);
                        }
                        return Ok(Some(ch));
                    }
                } else {
                    let dst_id = args.get(1).copied().unwrap_or(0);
                    let off = args.get(2).copied().unwrap_or(0) as usize;
                    let len = args.get(3).copied().unwrap_or(0) as usize;
                    if len == 0 {
                        return Ok(Some(0));
                    }
                    if pos >= str_bytes.len() {
                        return Ok(Some(0xffffffff));
                    }
                    let avail = str_bytes.len() - pos;
                    let to_read = len.min(avail);
                    let mut actual = 0;
                    if let Some(DalvikObject::Array { data: ArrayData::Char(dst_chars), .. }) = vm.heap.get_mut(dst_id) {
                        let end = (off + to_read).min(dst_chars.len());
                        actual = end.saturating_sub(off);
                        for (i, &b) in str_bytes[pos..pos + actual].iter().enumerate() {
                            dst_chars[off + i] = b as u16;
                        }
                    }
                    if actual > 0 {
                        if let Some(DalvikObject::Instance { fields: f2, .. }) = vm.heap.get_mut(this_id) {
                            f2.insert("pos".to_string(), (pos + actual) as u32);
                        }
                        return Ok(Some(actual as u64));
                    }
                }
            }
            Ok(Some(0xffffffff))
        }
        ("java/io/StringReader", "close") => Ok(None),

        ("java/nio/charset/Charset", "defaultCharset") => {
            let cs_name = vm.properties.get("file.encoding").map(|s| s.as_str()).unwrap_or("UTF-8");
            let name_id = vm.heap.alloc_string(cs_name);
            let mut f = std::collections::HashMap::new();
            f.insert("name".to_string(), name_id);
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/nio/charset/Charset;".to_string(),
                fields: f,
            });
            Ok(Some(id as u64))
        }
        ("java/nio/charset/Charset", "forName") => {
            let name_id = args.first().copied().unwrap_or(0);
            let mut f = std::collections::HashMap::new();
            f.insert("name".to_string(), name_id);
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/nio/charset/Charset;".to_string(),
                fields: f,
            });
            Ok(Some(id as u64))
        }
        ("java/nio/charset/Charset", "name") => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                let name_id = fields.get("name").copied().unwrap_or(0);
                return Ok(Some(name_id as u64));
            }
            Ok(Some(0))
        }

        ("java/util/Locale", "<init>") => {
            let this_id = args.first().copied().unwrap_or(0);
            let lang_id = args.get(1).copied().unwrap_or(0);
            let country_id = args.get(2).copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("language".to_string(), lang_id);
                fields.insert("country".to_string(), country_id);
            }
            Ok(None)
        }
        ("java/util/Locale", "getDefault") => {
            let lang_id = vm.heap.alloc_string("en");
            let country_id = vm.heap.alloc_string("US");
            let mut f = std::collections::HashMap::new();
            f.insert("language".to_string(), lang_id);
            f.insert("country".to_string(), country_id);
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/Locale;".to_string(),
                fields: f,
            });
            Ok(Some(id as u64))
        }
        ("java/util/Locale", "getLanguage") => {
            let id = vm.heap.alloc_string("en");
            Ok(Some(id as u64))
        }
        ("java/util/Locale", "getCountry") => {
            let id = vm.heap.alloc_string("US");
            Ok(Some(id as u64))
        }
        ("java/util/Locale", "toString") => {
            let id = vm.heap.alloc_string("en_US");
            Ok(Some(id as u64))
        }

        ("java/util/ResourceBundle", "getBundle") => {
            let bundle_name_id = args.first().copied().unwrap_or(0);
            let bundle_name = vm.heap.get_string(bundle_name_id).unwrap_or("").to_string();
            let rel_path = format!("{}.properties", bundle_name.replace('.', "/"));
            let mut prop_fields = std::collections::HashMap::new();

            if let Some(cp) = vm.properties.get("java.class.path").cloned() {
                for entry in cp.split([';', ':']).filter(|s| !s.is_empty()) {
                    if let Ok(file) = std::fs::File::open(entry) {
                        if let Ok(mut archive) = zip::ZipArchive::new(file) {
                            if let Ok(mut zf) = archive.by_name(&rel_path) {
                                use std::io::Read;
                                let mut text = String::new();
                                if zf.read_to_string(&mut text).is_ok() {
                                    let mut full_line = String::new();
                                    for raw_line in text.lines() {
                                        let trimmed = raw_line.trim_start();
                                        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
                                            continue;
                                        }
                                        let clean_trimmed = if let Some(stripped) = trimmed.strip_prefix('\\') {
                                            stripped.trim_start()
                                        } else {
                                            trimmed
                                        };
                                        if let Some(rest) = clean_trimmed.strip_suffix('\\') {
                                            full_line.push_str(rest.trim_end());
                                            full_line.push('\n');
                                            continue;
                                        }
                                        full_line.push_str(clean_trimmed);
                                        if let Some((k, v)) = full_line.split_once('=') {
                                            let v_unescaped = v.trim().replace("\\n", "\n").replace("\\t", "\t");
                                            let v_id = vm.heap.alloc_string(&v_unescaped);
                                            prop_fields.insert(k.trim().to_string(), v_id);
                                        }
                                        full_line.clear();
                                    }
                                }
                            }
                        }
                    }
                }
            }

            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/ResourceBundle;".to_string(),
                fields: prop_fields,
            });
            Ok(Some(id as u64))
        }
        ("java/util/ResourceBundle", "getString") | ("java/util/ResourceBundle", "getObject") => {
            let this_id = args.first().copied().unwrap_or(0);
            let key_id = args.get(1).copied().unwrap_or(0);
            let key = vm.heap.get_string(key_id).unwrap_or("").to_string();
            let mut val_id = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                if let Some(&id) = fields.get(&key) {
                    val_id = id;
                }
            }
            if val_id == 0 {
                val_id = vm.heap.alloc_string(&key);
            }
            Ok(Some(val_id as u64))
        }

        ("java/lang/Class", "getComponentType") => {
            let this_id = args.first().copied().unwrap_or(0);
            let comp_type = match vm.heap.get(this_id) {
                Some(DalvikObject::Class(desc)) if desc.starts_with('[') => {
                    desc[1..].to_string()
                }
                _ => "".to_string(),
            };
            if comp_type.is_empty() {
                Ok(Some(0))
            } else {
                let id = vm.heap.alloc(DalvikObject::Class(comp_type));
                Ok(Some(id as u64))
            }
        }
        ("java/lang/Class", "isArray") => {
            let this_id = args.first().copied().unwrap_or(0);
            let is_arr = match vm.heap.get(this_id) {
                Some(DalvikObject::Class(desc)) => desc.starts_with('['),
                _ => false,
            };
            Ok(Some(if is_arr { 1 } else { 0 }))
        }
        ("java/lang/Class", "isInstance") | ("java/lang/Class", "isAssignableFrom") => {
            Ok(Some(1))
        }

        ("java/lang/ClassLoader", "getSystemClassLoader") => {
            let id = vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/ClassLoader;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            Ok(Some(id as u64))
        }
        ("java/lang/ClassLoader", "loadClass") => {
            let name_id = args.get(1).copied().unwrap_or(0);
            let name = vm.heap.get_string(name_id).unwrap_or("").to_string();
            let desc = format!("L{};", name.replace('.', "/"));
            let id = vm.heap.alloc(DalvikObject::Class(desc));
            Ok(Some(id as u64))
        }

        ("java/lang/System", "getenv") => {
            if args.len() > 1 {
                let name_id = args.first().copied().unwrap_or(0);
                let name = vm.heap.get_string(name_id).unwrap_or("");
                if let Ok(val) = std::env::var(name) {
                    let id = vm.heap.alloc_string(&val);
                    return Ok(Some(id as u64));
                }
            }
            Ok(Some(0))
        }
        ("java/text/MessageFormat", "<init>") => Ok(None),
        ("java/text/MessageFormat", "applyPattern") => Ok(None),
        ("java/text/MessageFormat", "format") => {
            let pattern_id = args.first().copied().unwrap_or(0);
            let args_arr_id = args.get(1).copied().unwrap_or(0);
            let mut pattern = vm.heap.get_string(pattern_id).unwrap_or("").to_string();
            if let Some(DalvikObject::Array { data: ArrayData::Object(obj_ids), .. }) = vm.heap.get(args_arr_id) {
                let ids = obj_ids.clone();
                for (idx, &obj_id) in ids.iter().enumerate() {
                    let placeholder = format!("{{{}}}", idx);
                    let rep = if obj_id == 0 {
                        "null".to_string()
                    } else if let Some(s) = vm.heap.get_string(obj_id) {
                        s.to_string()
                    } else {
                        format_arg(vm, "LL", &[obj_id])
                    };
                    pattern = pattern.replace(&placeholder, &rep);
                }
            }
            let id = vm.heap.alloc_string(&pattern);
            Ok(Some(id as u64))
        }

        (_, "<init>") => Ok(None),
        (_, "hashCode") => {
            let this_id = args.first().copied().unwrap_or(0);
            Ok(Some(this_id as u64))
        }
        (_, "equals") => {
            let a = args.first().copied().unwrap_or(0);
            let b = args.get(1).copied().unwrap_or(0);
            Ok(Some(if a == b { 1 } else { 0 }))
        }
        (_, "toString") => {
            let this_id = args.first().copied().unwrap_or(0);
            let s = format!("{}@{:x}", clean_class.replace('/', "."), this_id);
            let id = vm.heap.alloc_string(&s);
            Ok(Some(id as u64))
        }
        (_, "getClass") => {
            let this_id = args.first().copied().unwrap_or(0);
            let class_str = match vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, .. }) => class_name.clone(),
                Some(DalvikObject::String(_)) => "Ljava/lang/String;".to_string(),
                Some(DalvikObject::Array { element_type, .. }) => format!("[{}", element_type),
                _ => format!("L{};", clean_class),
            };
            let id = vm.heap.alloc(DalvikObject::Class(class_str));
            Ok(Some(id as u64))
        }

        _ => {
            if vm.verbose.jni {
                eprintln!("[native] unhandled method: {}.{} shorty={}", clean_class, method_name, shorty);
            }
            let ret = shorty.chars().next().unwrap_or('V');
            if ret == 'V' {
                Ok(None)
            } else {
                Ok(Some(0))
            }
        }
    }
}

fn get_file_path(vm: &Vm, this_id: u32) -> Option<String> {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        if let Some(&path_id) = fields.get("path") {
            return vm.heap.get_string(path_id).map(|s| s.to_string());
        }
    }
    None
}

fn get_file_path_id(vm: &Vm, this_id: u32) -> Option<u32> {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        if let Some(&path_id) = fields.get("path") {
            return Some(path_id);
        }
    }
    None
}

fn format_arg(vm: &Vm, shorty: &str, args: &[u32]) -> String {
    let param_type = shorty.chars().nth(1).unwrap_or('L');
    match param_type {
        'Z' => if args.first().copied().unwrap_or(0) != 0 { "true".to_string() } else { "false".to_string() },
        'B' | 'S' | 'I' => (args.first().copied().unwrap_or(0) as i32).to_string(),
        'J' => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = (low | (high << 32)) as i64;
            val.to_string()
        }
        'F' => {
            let bits = args.first().copied().unwrap_or(0);
            f32::from_bits(bits).to_string()
        }
        'D' => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = f64::from_bits(low | (high << 32));
            val.to_string()
        }
        'C' => {
            let code = args.first().copied().unwrap_or(0);
            char::from_u32(code).unwrap_or('?').to_string()
        }
        'L' => {
            let id = args.first().copied().unwrap_or(0);
            if id == 0 {
                "null".to_string()
            } else {
                match vm.heap.get(id) {
                    Some(DalvikObject::String(s)) => s.clone(),
                    Some(DalvikObject::Instance { class_name, .. }) => format!("{}@{:x}", class_name, id),
                    Some(DalvikObject::Array { element_type, data }) => format!("[{}@{:x} (len={})", element_type, id, data.len()),
                    Some(DalvikObject::Class(name)) => format!("class {}", name),
                    Some(DalvikObject::Native(NativeResource::Hasher(algo, _))) => format!("MessageDigest<{}>@{:x}", algo, id),
                    Some(DalvikObject::Native(NativeResource::Buffer(b))) => format!("NativeBuffer(len={})@{:x}", b.len(), id),
                    None => "null".to_string(),
                }
            }
        }
        _ => "".to_string(),
    }
}

fn to_i8_vec(u: &[u8]) -> Vec<i8> {
    u.iter().map(|&b| b as i8).collect()
}

fn to_u8_vec(i: &[i8]) -> Vec<u8> {
    i.iter().map(|&b| b as u8).collect()
}

pub fn objects_equal(vm: &Vm, a: u32, b: u32) -> bool {
    if a == b {
        return true;
    }
    if a == 0 || b == 0 {
        return false;
    }
    match (vm.heap.get(a), vm.heap.get(b)) {
        (Some(DalvikObject::String(s1)), Some(DalvikObject::String(s2))) => s1 == s2,
        (Some(DalvikObject::Instance { fields: f1, .. }), Some(DalvikObject::Instance { fields: f2, .. })) => {
            if let (Some(&v1), Some(&v2)) = (f1.get("value"), f2.get("value")) {
                v1 == v2
            } else {
                false
            }
        }
        _ => false,
    }
}

