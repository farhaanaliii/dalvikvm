use base64::prelude::*;

use crate::vm::{ArrayData, DalvikObject};
use super::super::common::{to_i8_vec, to_u8_vec};
use super::super::context::NativeContext;

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    match (ctx.class, ctx.method) {
        ("java/util/Base64", "getEncoder") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/Base64$Encoder;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/Base64", "getDecoder") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/Base64$Decoder;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/logging/Logger", "getLogger") => {
            let mut fields = std::collections::HashMap::new();
            fields.insert("name".to_string(), ctx.this());
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/logging/Logger;".to_string(),
                fields,
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/logging/Logger", "log") => {
            let level_id = ctx.arg(1);
            let level_val = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(level_id) {
                fields.get("value").copied().unwrap_or(0)
            } else {
                0
            };
            if level_val >= 900 {
                let name = match ctx.vm.heap.get(ctx.this()) {
                    Some(DalvikObject::Instance { fields, .. }) => fields
                        .get("name")
                        .and_then(|&id| ctx.vm.heap.get_string(id))
                        .unwrap_or("?"),
                    _ => "?",
                };
                let msg_id = ctx.arg(2);
                if let Some(mut msg) = ctx.vm.heap.get_string(msg_id).map(|s| s.to_string()) {
                    for i in 3..ctx.args.len() {
                        let param_id = ctx.arg(i);
                        let placeholder = format!("{{{}}}", i - 3);
                        let rep = if param_id == 0 {
                            "null".to_string()
                        } else if let Some(s) = ctx.vm.heap.get_string(param_id) {
                            s.to_string()
                        } else {
                            crate::native::common::format_arg(ctx.vm, "LL", &[param_id])
                        };
                        msg = msg.replace(&placeholder, &rep);
                    }
                    eprintln!("[{}] {}", name, msg);
                }
            }
            Some(Ok(None))
        }
        ("java/util/logging/Logger", "isLoggable") => Some(Ok(Some(0))),
        ("java/util/logging/Logger", "info")
        | ("java/util/logging/Logger", "warning")
        | ("java/util/logging/Logger", "severe")
        | ("java/util/logging/Logger", "fine")
        | ("java/util/logging/Logger", "finer")
        | ("java/util/logging/Logger", "finest")
        | ("java/util/logging/Logger", "config") => Some(Ok(None)),
        ("java/util/Base64$Encoder", "encodeToString") => {
            let arr_id = ctx.arg(1);
            let b64_str = if let Some(DalvikObject::Array {
                data: ArrayData::Byte(bytes),
                ..
            }) = ctx.vm.heap.get(arr_id)
            {
                let u8_bytes = to_u8_vec(bytes);
                BASE64_STANDARD.encode(&u8_bytes)
            } else {
                String::new()
            };
            let str_id = ctx.vm.heap.alloc_string(&b64_str);
            Some(Ok(Some(str_id as u64)))
        }
        ("java/util/Base64$Encoder", "encode") => {
            let arr_id = ctx.arg(1);
            let encoded_bytes = if let Some(DalvikObject::Array {
                data: ArrayData::Byte(bytes),
                ..
            }) = ctx.vm.heap.get(arr_id)
            {
                let u8_bytes = to_u8_vec(bytes);
                to_i8_vec(BASE64_STANDARD.encode(&u8_bytes).as_bytes())
            } else {
                Vec::new()
            };
            let id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "B".to_string(),
                data: ArrayData::Byte(encoded_bytes),
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/Base64$Decoder", "decode") => {
            let arg_id = ctx.arg(1);
            let raw_bytes = if let Some(s) = ctx.vm.heap.get_string(arg_id) {
                BASE64_STANDARD.decode(s).unwrap_or_default()
            } else if let Some(DalvikObject::Array {
                data: ArrayData::Byte(bytes),
                ..
            }) = ctx.vm.heap.get(arg_id)
            {
                let u8_bytes = to_u8_vec(bytes);
                BASE64_STANDARD.decode(&u8_bytes).unwrap_or_default()
            } else {
                Vec::new()
            };
            let id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "B".to_string(),
                data: ArrayData::Byte(to_i8_vec(&raw_bytes)),
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/StringTokenizer", "<init>") => {
            let this_id = ctx.this();
            let text = ctx
                .args
                .get(1)
                .map(|&id| ctx.vm.heap.get_string(id).unwrap_or("").to_string())
                .unwrap_or_default();
            let delimiters = if ctx.args.len() > 2 {
                ctx.args
                    .get(2)
                    .and_then(|&id| ctx.vm.heap.get_string(id))
                    .unwrap_or(" \t\n\r\x0c")
                    .to_string()
            } else {
                " \t\n\r\x0c".to_string()
            };
            let return_delims = ctx.arg(3) != 0;
            let mut tokens = Vec::new();
            let mut current = String::new();
            for ch in text.chars() {
                if delimiters.contains(ch) {
                    if !current.is_empty() {
                        tokens.push(current.clone());
                        current.clear();
                    }
                    if return_delims {
                        tokens.push(ch.to_string());
                    }
                } else {
                    current.push(ch);
                }
            }
            if !current.is_empty() {
                tokens.push(current);
            }
            let token_ids: Vec<u32> = tokens.iter().map(|t| ctx.vm.heap.alloc_string(t)).collect();
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "[Ljava/lang/String;".to_string(),
                data: ArrayData::Object(token_ids),
            });
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("tokens".to_string(), arr_id);
                fields.insert("pos".to_string(), 0);
            }
            Some(Ok(None))
        }
        ("java/util/StringTokenizer", "hasMoreTokens")
        | ("java/util/StringTokenizer", "hasMoreElements") => {
            let this_id = ctx.this();
            let has_more = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let arr_id = fields.get("tokens").copied().unwrap_or(0);
                if let Some(DalvikObject::Array {
                    data: ArrayData::Object(ids),
                    ..
                }) = ctx.vm.heap.get(arr_id)
                {
                    pos < ids.len()
                } else {
                    false
                }
            } else {
                false
            };
            Some(Ok(Some(if has_more { 1 } else { 0 })))
        }
        ("java/util/StringTokenizer", "nextToken")
        | ("java/util/StringTokenizer", "nextElement") => {
            let this_id = ctx.this();
            let (pos, arr_id) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (
                    fields.get("pos").copied().unwrap_or(0) as usize,
                    fields.get("tokens").copied().unwrap_or(0),
                )
            } else {
                (0, 0)
            };
            let token_id = if let Some(DalvikObject::Array {
                data: ArrayData::Object(ids),
                ..
            }) = ctx.vm.heap.get(arr_id)
            {
                if pos < ids.len() {
                    ids[pos]
                } else {
                    0
                }
            } else {
                0
            };
            if token_id != 0 {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("pos".to_string(), (pos + 1) as u32);
                }
            }
            Some(Ok(Some(token_id as u64)))
        }
        ("java/util/StringTokenizer", "countTokens") => {
            let this_id = ctx.this();
            let count = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let arr_id = fields.get("tokens").copied().unwrap_or(0);
                if let Some(DalvikObject::Array {
                    data: ArrayData::Object(ids),
                    ..
                }) = ctx.vm.heap.get(arr_id)
                {
                    ids.len().saturating_sub(pos)
                } else {
                    0
                }
            } else {
                0
            };
            Some(Ok(Some(count as u64)))
        }
        _ => None,
    }
}
