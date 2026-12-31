use base64::prelude::*;

use crate::vm::{ArrayData, DalvikObject};

use super::super::common::{field_u32, set_field, to_i8_vec, to_u8_vec};
use super::super::call::NativeCall;

fn codec_flags(ctx: &NativeCall) -> (bool, bool, bool) {
    let this_id = ctx.this();
    match ctx.vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => (
            fields.get(crate::vm::FIELD_URL).copied().unwrap_or(0) != 0,
            fields.get("pad").copied().unwrap_or(1) != 0,
            fields.get("mime").copied().unwrap_or(0) != 0,
        ),
        _ => (false, true, false),
    }
}

fn make_codec(ctx: &mut NativeCall, class_name: &str, url: u32, pad: u32, mime: u32) -> u32 {
    let mut fields = crate::hash::InternalMap::default();
    fields.insert(crate::vm::FIELD_URL.to_string(), url);
    fields.insert("pad".to_string(), pad);
    fields.insert("mime".to_string(), mime);
    ctx.vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name(class_name),
        fields: fields.into(),
    })
}

fn encode_engine(url: bool, pad: bool) -> &'static base64::engine::general_purpose::GeneralPurpose {
    match (url, pad) {
        (true, true) => &BASE64_URL_SAFE,
        (true, false) => &BASE64_URL_SAFE_NO_PAD,
        (false, true) => &BASE64_STANDARD,
        (false, false) => &BASE64_STANDARD_NO_PAD,
    }
}

fn encode_with_flags(ctx: &NativeCall, data: &[u8]) -> String {
    let (url, pad, mime) = codec_flags(ctx);
    let encoded = encode_engine(url, pad).encode(data);
    if !mime {
        return encoded;
    }

    let (line_length, separator) = match ctx.vm.heap.get(ctx.this()) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let length = fields.get("mime_line_length").copied().unwrap_or(76) as usize;
            let separator = fields
                .get("mime_separator")
                .and_then(|&id| ctx.vm.heap.get_string(id))
                .unwrap_or("\r\n")
                .to_string();
            (length, separator)
        }
        _ => (76, "\r\n".to_string()),
    };

    if line_length < 4 || encoded.len() <= line_length {
        return encoded;
    }

    let mut out = String::new();
    let mut i = 0;

    while i < encoded.len() {
        if i > 0 {
            out.push_str(&separator);
        }

        let end = (i + line_length).min(encoded.len());
        out.push_str(&encoded[i..end]);
        i = end;
    }

    out
}

fn decode_with_flags(ctx: &NativeCall, data: &[u8]) -> Result<Vec<u8>, String> {
    let (url, pad, mime) = codec_flags(ctx);
    let result = if mime {
        let filtered: Vec<u8> = data.iter().copied().filter(|b| b.is_ascii_alphanumeric() || *b == b'+' || *b == b'/' || *b == b'=').collect();
        encode_engine(false, true).decode(&filtered)
    } else {
        encode_engine(url, pad).decode(data).or_else(|_| encode_engine(url, !pad).decode(data))
    };

    result.map_err(|e| format!("java.lang.IllegalArgumentException: {}", e))
}

fn make_hex_format(ctx: &mut NativeCall, upper: u32) -> u32 {
    let mut fields = crate::hash::InternalMap::default();
    fields.insert("upper".to_string(), upper);
    ctx.vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/HexFormat;"),
        fields: fields.into(),
    })
}

pub fn invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match (ctx.class, ctx.method) {
        ("java/util/HexFormat", "of") => {
            let id = make_hex_format(ctx, 0);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/HexFormat", "withUpperCase") => {
            let id = make_hex_format(ctx, 1);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/HexFormat", "withLowerCase") => {
            let id = make_hex_format(ctx, 0);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/HexFormat", "isUpperCase") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "upper") as u64)))
        }

        ("java/util/HexFormat", "formatHex") => {
            let arr_id = ctx.arg(1);
            let bytes = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => to_u8_vec(bytes),
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };
            let (from, to) = if ctx.args.len() >= 4 {
                (ctx.arg_i32(2), ctx.arg_i32(3))
            } else {
                (0, bytes.len() as i32)
            };
            if from < 0 || to < from || to as usize > bytes.len() {
                return Some(Err(format!("java.lang.IndexOutOfBoundsException: Range [{from}, {to}) out of bounds for length {}", bytes.len())));
            }

            let digits: &[u8; 16] = if field_u32(ctx.vm, ctx.this(), "upper") != 0 {
                b"0123456789ABCDEF"
            } else {
                b"0123456789abcdef"
            };
            let mut out = String::with_capacity((to - from) as usize * 2);
            for &byte in &bytes[from as usize..to as usize] {
                out.push(digits[(byte >> 4) as usize] as char);
                out.push(digits[(byte & 0x0f) as usize] as char);
            }

            let id = ctx.vm.heap.alloc_string(&out);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/HexFormat", "parseHex") => {
            let text = match ctx.vm.heap.get_string(ctx.arg(1)) {
                Some(text) => text.to_string(),
                None => return Some(Err("java.lang.NullPointerException".to_string())),
            };
            let chars: Vec<char> = text.chars().collect();
            if !chars.len().is_multiple_of(2) {
                return Some(Err(format!("java.lang.IllegalArgumentException: string length not even: {}", chars.len())));
            }

            let mut out = Vec::with_capacity(chars.len() / 2);
            for pair in chars.as_chunks::<2>().0 {
                let mut byte = 0u8;
                for &ch in pair {
                    let digit = match ch.to_digit(16) {
                        Some(digit) => digit as u8,
                        None => return Some(Err(format!("java.lang.NumberFormatException: not a hexadecimal digit: \"{ch}\" = {}", ch as u32))),
                    };
                    byte = (byte << 4) | digit;
                }
                out.push(byte as i8);
            }

            let id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(out),
            });
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Base64", "getEncoder") => {
            let id = make_codec(ctx, "Ljava/util/Base64$Encoder;", 0, 1, 0);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Base64", "getDecoder") => {
            let id = make_codec(ctx, "Ljava/util/Base64$Decoder;", 0, 1, 0);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Base64", "getUrlEncoder") => {
            let id = make_codec(ctx, "Ljava/util/Base64$Encoder;", 1, 1, 0);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Base64", "getUrlDecoder") => {
            let id = make_codec(ctx, "Ljava/util/Base64$Decoder;", 1, 1, 0);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Base64", "getMimeEncoder") => {
            if ctx.sig.unwrap_or("").contains("I[B") {
                let line_length = ctx.arg_i32(0);
                let separator_id = ctx.arg(1);
                let separator = match ctx.vm.heap.get(separator_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => to_u8_vec(bytes),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                };

                if separator.iter().any(|b| b.is_ascii_alphanumeric() || *b == b'+' || *b == b'/') {
                    return Some(Err("java.lang.IllegalArgumentException: Illegal base64 line separator".to_string()));
                }

                let id = make_codec(ctx, "Ljava/util/Base64$Encoder;", 0, 1, 1);
                let separator_string = String::from_utf8_lossy(&separator).to_string();
                let separator_string_id = ctx.vm.heap.alloc_string(&separator_string);
                // JDK rounds the line length down to a multiple of 4.
                let effective = if line_length <= 0 { 0 } else { line_length - (line_length % 4) };
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(id) {
                    fields.insert("mime_line_length".to_string(), effective as u32);
                    fields.insert("mime_separator".to_string(), separator_string_id);
                }

                return Some(Ok(Some(id as u64)));
            }

            let id = make_codec(ctx, "Ljava/util/Base64$Encoder;", 0, 1, 1);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Base64", "getMimeDecoder") => {
            let id = make_codec(ctx, "Ljava/util/Base64$Decoder;", 0, 1, 1);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Base64$Encoder", "withoutPadding") => {
            let (url, _, mime) = codec_flags(ctx);
            let id = make_codec(ctx, "Ljava/util/Base64$Encoder;", url as u32, 0, mime as u32);

            Some(Ok(Some(id as u64)))
        }

        ("java/util/logging/Logger", "getLogger") => {
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_NAME.to_string(), ctx.this());
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/logging/Logger;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/logging/Logger", "log") => {
            let level_id = ctx.arg(1);
            let level_val = field_u32(ctx.vm, level_id, crate::vm::FIELD_VALUE);

            if level_val >= 900 {
                let name = match ctx.vm.heap.get(ctx.this()) {
                    Some(DalvikObject::Instance { fields, .. }) => fields
                        .get(crate::vm::FIELD_NAME)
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

        ("java/util/logging/Logger", "setUseParentHandlers") => {
            set_field(ctx.vm, ctx.this(), "useParentHandlers", ctx.arg(1));
            Some(Ok(None))
        }
        ("java/util/logging/Logger", "getUseParentHandlers") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "useParentHandlers") as u64)))
        }
        ("java/util/logging/Logger", "addHandler") => {
            if ctx.arg(1) == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let count = field_u32(ctx.vm, ctx.this(), "handlerCount");
            set_field(ctx.vm, ctx.this(), &format!("handler{count}"), ctx.arg(1));
            set_field(ctx.vm, ctx.this(), "handlerCount", count + 1);
            Some(Ok(None))
        }
        ("java/util/logging/Logger", "removeHandler") => {
            let count = field_u32(ctx.vm, ctx.this(), "handlerCount");
            let mut kept = 0u32;
            for i in 0..count {
                let handler = field_u32(ctx.vm, ctx.this(), &format!("handler{i}"));
                if handler != ctx.arg(1) {
                    set_field(ctx.vm, ctx.this(), &format!("handler{kept}"), handler);
                    kept += 1;
                }
            }
            set_field(ctx.vm, ctx.this(), "handlerCount", kept);
            Some(Ok(None))
        }
        ("java/util/logging/Logger", "getHandlers") => {
            let count = field_u32(ctx.vm, ctx.this(), "handlerCount");
            let ids: Vec<u32> = (0..count).map(|i| field_u32(ctx.vm, ctx.this(), &format!("handler{i}"))).collect();
            let id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/util/logging/Handler;"),
                data: ArrayData::Object(ids),
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/logging/Logger", "setLevel") => {
            set_field(ctx.vm, ctx.this(), "level", ctx.arg(1));
            Some(Ok(None))
        }
        ("java/util/logging/Logger", "getLevel") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "level") as u64)))
        }
        ("java/util/logging/Logger", "getName") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_NAME) as u64)))
        }
        ("java/util/logging/Logger", "setFilter") => {
            set_field(ctx.vm, ctx.this(), "filter", ctx.arg(1));
            Some(Ok(None))
        }
        ("java/util/logging/Logger", "getFilter") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "filter") as u64)))
        }
        ("java/util/logging/Logger", "getParent") => Some(Ok(Some(0))),
        ("java/util/logging/Logger", "setParent") => Some(Ok(None)),
        ("java/util/logging/Handler", "<init>") => Some(Ok(None)),
        ("java/util/logging/Handler", "setLevel") => {
            set_field(ctx.vm, ctx.this(), "level", ctx.arg(1));
            Some(Ok(None))
        }
        ("java/util/logging/Handler", "getLevel") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "level") as u64)))
        }
        ("java/util/logging/Handler", "setFormatter") => {
            set_field(ctx.vm, ctx.this(), "formatter", ctx.arg(1));
            Some(Ok(None))
        }
        ("java/util/logging/Handler", "getFormatter") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "formatter") as u64)))
        }
        ("java/util/logging/Handler", "setFilter") => {
            set_field(ctx.vm, ctx.this(), "filter", ctx.arg(1));
            Some(Ok(None))
        }
        ("java/util/logging/Handler", "getFilter") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "filter") as u64)))
        }
        ("java/util/logging/Handler", "isLoggable") => Some(Ok(Some(1))),
        ("java/util/logging/Handler", "flush") | ("java/util/logging/Handler", "close") => Some(Ok(None)),
        ("java/util/Base64$Encoder", "encodeToString") => {
            let arr_id = ctx.arg(1);
            if arr_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let b64_str = if let Some(DalvikObject::Array {
                data: ArrayData::Byte(bytes),
                ..
            }) = ctx.vm.heap.get(arr_id)
            {
                let u8_bytes = to_u8_vec(bytes);
                encode_with_flags(ctx, &u8_bytes)
            } else {
                String::new()
            };

            let str_id = ctx.vm.heap.alloc_string(&b64_str);

            Some(Ok(Some(str_id as u64)))
        }

        ("java/util/Base64$Encoder", "encode") => {
            let arr_id = ctx.arg(1);
            if arr_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            if ctx.sig.unwrap_or("").contains("[B[B") {
                let dest_id = ctx.arg(2);
                if dest_id == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }

                let encoded = match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => {
                        encode_with_flags(ctx, &to_u8_vec(bytes)).into_bytes()
                    }
                    _ => Vec::new(),
                };

                match ctx.vm.heap.get_mut(dest_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(dest), .. }) => {
                        if dest.len() < encoded.len() {
                            return Some(Err("java.lang.IllegalArgumentException: Output byte array is too small for encoding all input bytes".to_string()));
                        }

                        for (slot, byte) in dest.iter_mut().zip(encoded.iter()) {
                            *slot = *byte as i8;
                        }
                    }
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                }

                return Some(Ok(Some(encoded.len() as u64)));
            }
            let encoded_bytes = if let Some(DalvikObject::Array {
                data: ArrayData::Byte(bytes),
                ..
            }) = ctx.vm.heap.get(arr_id)
            {
                let u8_bytes = to_u8_vec(bytes);
                to_i8_vec(encode_with_flags(ctx, &u8_bytes).as_bytes())
            } else {
                Vec::new()
            };

            let id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(encoded_bytes),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/Base64$Decoder", "decode") => {
            let arg_id = ctx.arg(1);
            let raw_bytes = if let Some(s) = ctx.vm.heap.get_string(arg_id).map(|s| s.to_string()) {
                match decode_with_flags(ctx, s.as_bytes()) {
                    Ok(b) => b,
                    Err(e) => return Some(Err(e)),
                }
            } else if let Some(DalvikObject::Array {
                data: ArrayData::Byte(bytes),
                ..
            }) = ctx.vm.heap.get(arg_id)
            {
                let u8_bytes = to_u8_vec(bytes);
                match decode_with_flags(ctx, &u8_bytes) {
                    Ok(b) => b,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                return Some(Err("java.lang.NullPointerException".to_string()));
            };

            let id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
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
                element_type: crate::vm::intern_class_name("Ljava/lang/String;"),
                data: ArrayData::Object(token_ids),
            });

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("tokens".to_string(), arr_id);
                fields.insert(crate::vm::FIELD_POS.to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/util/StringTokenizer", "hasMoreTokens")
        | ("java/util/StringTokenizer", "hasMoreElements") => {
            let this_id = ctx.this();
            let has_more = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let pos = fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize;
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
                    fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize,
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
                set_field(ctx.vm, this_id, crate::vm::FIELD_POS, (pos + 1) as u32);
            }

            Some(Ok(Some(token_id as u64)))
        }

        ("java/util/StringTokenizer", "countTokens") => {
            let this_id = ctx.this();
            let count = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let pos = fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize;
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
