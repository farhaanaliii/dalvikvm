use sha2::Digest;
use rsa::pkcs1::DecodeRsaPublicKey;
use rsa::pkcs8::DecodePublicKey;
use rsa::traits::PublicKeyParts;

use crate::vm::{ArrayData, DalvikObject, NativeResource};
use super::common::{to_i8_vec, to_u8_vec};
use super::context::NativeContext;

mod digest_state;

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    let clean = crate::native::common::clean_class_name(ctx.class);
    match (clean, ctx.method) {
        ("java/security/KeyFactory", "getInstance") => {
            let algo = ctx.vm.heap.get_string(ctx.arg(0)).unwrap_or("").to_string();
            if !algo.eq_ignore_ascii_case("RSA") {
                return Some(Err(no_such_algorithm(&algo)));
            }

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/security/KeyFactory;"),
                fields: crate::fast_hash::FastHashMap::default().into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("java/security/spec/PKCS8EncodedKeySpec", "<init>") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("keyBytes".to_string(), key_id);
            }

            Some(Ok(None))
        }

        ("java/security/interfaces/RSAPrivateKey", "getAlgorithm") => {
            let id = ctx.vm.heap.alloc_string("RSA");
            Some(Ok(Some(id as u64)))
        }

        ("java/security/interfaces/RSAPrivateKey", "getFormat") => {
            let id = ctx.vm.heap.alloc_string("PKCS#8");
            Some(Ok(Some(id as u64)))
        }

        ("java/security/interfaces/RSAPrivateKey", "getEncoded") => {
            let this_id = ctx.this();
            let key_bytes_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("keyBytes").copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(Ok(Some(key_bytes_id as u64)))
        }

        ("java/security/KeyFactory", "generatePrivate") => {
            let spec_id = ctx.arg(1);
            let key_bytes_id = match ctx.vm.heap.get(spec_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("keyBytes").copied().unwrap_or(0)
                }
                _ => 0,
            };

            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("keyBytes".to_string(), key_bytes_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/security/interfaces/RSAPrivateKey;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("java/security/KeyFactory", "generatePublic") => {
            let spec_id = ctx.arg(1);
            let key_bytes_id = match ctx.vm.heap.get(spec_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields
                        .get("keyBytes")
                        .or_else(|| fields.get("encoded"))
                        .copied()
                        .unwrap_or(0)
                }
                _ => 0,
            };

            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("encoded".to_string(), key_bytes_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/security/interfaces/RSAPublicKey;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("java/security/spec/X509EncodedKeySpec", "<init>") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("keyBytes".to_string(), key_id);
                fields.insert("encoded".to_string(), key_id);
            }

            Some(Ok(None))
        }

        ("java/security/Signature", "getInstance") => {
            let alg_id = ctx.arg(0);
            let algo = ctx.vm.heap.get_string(alg_id).unwrap_or("").to_string();
            if !is_supported_signature_algo(&algo) {
                return Some(Err(no_such_algorithm(&algo)));
            }

            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("algorithm".to_string(), alg_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/security/Signature;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("java/security/Signature", "getAlgorithm") => {
            let this_id = ctx.this();
            let alg_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("algorithm").copied().unwrap_or(0),
                _ => 0,
            };

            Some(Ok(Some(alg_id as u64)))
        }

        ("java/security/Signature", "initSign") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            let buf_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(Vec::new()),
            });

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("privateKey".to_string(), key_id);
                fields.insert("data".to_string(), buf_id);
            }
            Some(Ok(None))
        }

        ("java/security/Signature", "initVerify") => {
            let this_id = ctx.this();
            let arg1 = ctx.arg(1);
            let pubkey_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(arg1) {
                if let Some(&pk) = fields.get("publicKey") {
                    pk
                } else {
                    arg1
                }
            } else {
                arg1
            };

            let buf_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(Vec::new()),
            });
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("publicKey".to_string(), pubkey_id);
                fields.insert("data".to_string(), buf_id);
            }

            Some(Ok(None))
        }

        ("java/security/Signature", "update") => {
            let this_id = ctx.this();
            let data_id = ctx.arg(1);
            let new_bytes: Vec<i8> = match ctx.vm.heap.get(data_id) {
                Some(DalvikObject::Array {
                    data: ArrayData::Byte(b),
                    ..
                }) => {
                    if ctx.args.len() >= 4 {
                        let off = ctx.arg(2) as usize;
                        let len = ctx.arg(3) as usize;
                        let end = (off + len).min(b.len());

                        if off < b.len() {
                            b[off..end].to_vec()
                        } else {
                            Vec::new()
                        }
                    } else {
                        b.clone()
                    }
                }

                Some(DalvikObject::Instance { class_name, fields }) if &**class_name == "Ljava/nio/ByteBuffer;" => {
                    let arr_id = fields.get("_array").copied().unwrap_or(0);
                    let offset = fields.get("_offset").copied().unwrap_or(0) as usize;
                    let position = fields.get("_position").copied().unwrap_or(0) as usize;
                    let limit = fields.get("_limit").copied().unwrap_or(0) as usize;
                    let rem = limit.saturating_sub(position);
                    let bytes = match ctx.vm.heap.get(arr_id) {
                        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                            let start = offset + position;
                            let end = (start + rem).min(b.len());

                            if start < b.len() {
                                b[start..end].to_vec()
                            } else {
                                Vec::new()
                            }
                        }
                        _ => Vec::new(),
                    };

                    if let Some(DalvikObject::Instance { fields: buf_fields, .. }) = ctx.vm.heap.get_mut(data_id) {
                        buf_fields.insert("_position".to_string(), limit as u32);
                    }
                    bytes
                }
                _ => {
                    if ctx.shorty == "VB" || ctx.shorty.starts_with("VB") {
                        vec![data_id as i8]
                    } else {
                        Vec::new()
                    }
                }
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let buf_id = fields.get("data").copied().unwrap_or(0);
                if let Some(DalvikObject::Array {
                    data: ArrayData::Byte(buf),
                    ..
                }) = ctx.vm.heap.get_mut(buf_id)
                {
                    buf.extend(new_bytes);
                }
            }

            Some(Ok(None))
        }

        ("java/security/Signature", "sign") => {
            let this_id = ctx.this();
            let (key_bytes_id, data_buf_id, alg_id) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("privateKey").copied().unwrap_or(0),
                    fields.get("data").copied().unwrap_or(0),
                    fields.get("algorithm").copied().unwrap_or(0),
                ),
                _ => (0, 0, 0),
            };

            let alg = match ctx.vm.heap.get_string(alg_id) {
                Some(a) if is_supported_signature_algo(a) => a.to_string(),
                other => return Some(Err(no_such_algorithm(other.unwrap_or("")))),
            };
            let key_der: Vec<u8> = match ctx.vm.heap.get(key_bytes_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let kb_id = fields.get("keyBytes").copied().unwrap_or(0);
                    match ctx.vm.heap.get(kb_id) {
                        Some(DalvikObject::Array {
                            data: ArrayData::Byte(b),
                            ..
                        }) => b.iter().map(|&x| x as u8).collect(),
                        _ => Vec::new(),
                    }
                }
                _ => Vec::new(),
            };

            let data: Vec<u8> = match ctx.vm.heap.get(data_buf_id) {
                Some(DalvikObject::Array {
                    data: ArrayData::Byte(b),
                    ..
                }) => b.iter().map(|&x| x as u8).collect(),
                _ => Vec::new(),
            };

            let sig_bytes = match crate::crypto::sign_rsa_pkcs1v15(&key_der, &data, &alg) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };
            if ctx.args.len() >= 4 {
                let out_id = ctx.arg(1);
                let off = ctx.arg(2) as usize;
                let len = ctx.arg(3) as usize;

                if let Some(DalvikObject::Array {
                    data: ArrayData::Byte(dst),
                    ..
                }) = ctx.vm.heap.get_mut(out_id)
                {
                    let to_copy = len.min(sig_bytes.len());

                    for i in 0..to_copy {
                        if off + i < dst.len() {
                            dst[off + i] = sig_bytes[i] as i8;
                        }
                    }
                    return Some(Ok(Some(to_copy as u64)));
                }

                return Some(Ok(Some(0)));
            }
            let sig_i8: Vec<i8> = sig_bytes.iter().map(|&b| b as i8).collect();
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(sig_i8),
            });
            Some(Ok(Some(arr_id as u64)))
        }

        ("java/security/Signature", "verify") => {
            let this_id = ctx.this();
            let sig_arr_id = ctx.arg(1);
            let (pubkey_id, data_buf_id, alg_id) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("publicKey").copied().unwrap_or(0),
                    fields.get("data").copied().unwrap_or(0),
                    fields.get("algorithm").copied().unwrap_or(0),
                ),
                _ => (0, 0, 0),
            };

            let alg = match ctx.vm.heap.get_string(alg_id) {
                Some(a) if is_supported_signature_algo(a) => a.to_string(),
                other => return Some(Err(no_such_algorithm(other.unwrap_or("")))),
            };
            let pubkey_der: Vec<u8> = match ctx.vm.heap.get(pubkey_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let enc_id = fields
                        .get("encoded")
                        .or_else(|| fields.get("keyBytes"))
                        .copied()
                        .unwrap_or(0);
                    match ctx.vm.heap.get(enc_id) {
                        Some(DalvikObject::Array {
                            data: ArrayData::Byte(b),
                            ..
                        }) => b.iter().map(|&x| x as u8).collect(),
                        _ => Vec::new(),
                    }
                }

                Some(DalvikObject::Array {
                    data: ArrayData::Byte(b),
                    ..
                }) => b.iter().map(|&x| x as u8).collect(),
                _ => Vec::new(),
            };

            let data: Vec<u8> = match ctx.vm.heap.get(data_buf_id) {
                Some(DalvikObject::Array {
                    data: ArrayData::Byte(b),
                    ..
                }) => b.iter().map(|&x| x as u8).collect(),
                _ => Vec::new(),
            };

            let sig_bytes: Vec<u8> = match ctx.vm.heap.get(sig_arr_id) {
                Some(DalvikObject::Array {
                    data: ArrayData::Byte(b),
                    ..
                }) => b.iter().map(|&x| x as u8).collect(),
                _ => Vec::new(),
            };

            let (off, len) = if ctx.args.len() >= 4 {
                (ctx.arg(2) as usize, ctx.arg(3) as usize)
            } else {
                (0, sig_bytes.len())
            };
            let sig_slice = if off + len <= sig_bytes.len() {
                &sig_bytes[off..off + len]
            } else {
                &sig_bytes[..]
            };

            let verified = match crate::crypto::verify_rsa_pkcs1v15(&pubkey_der, &data, sig_slice, &alg) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            Some(Ok(Some(if verified { 1 } else { 0 })))
        }

        ("java/security/cert/CertificateFactory", "getInstance") => {
            let algo = ctx.vm.heap.get_string(ctx.arg(0)).unwrap_or("").to_string();
            if !algo.eq_ignore_ascii_case("X.509") {
                return Some(Err(format!("java.security.cert.CertificateException: {algo} not found")));
            }

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/security/cert/CertificateFactory;"),
                fields: crate::fast_hash::FastHashMap::default().into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("javax/crypto/EncryptedPrivateKeyInfo", "<init>") => {
            let this_id = ctx.this();
            let bytes_id = ctx.arg(1);
            let bytes = match ctx.vm.heap.get(bytes_id) {
                Some(DalvikObject::Array {
                    data: ArrayData::Byte(b),
                    ..
                }) => b.iter().map(|&x| x as u8).collect::<Vec<u8>>(),
                _ => Vec::new(),
            };

            if bytes.len() >= 4 && bytes[0] == 0x30 {
                let mut idx = 1;
                if bytes[idx] & 0x80 != 0 {
                    let len_bytes = (bytes[idx] & 0x7f) as usize;
                    idx += 1 + len_bytes;
                } else {
                    idx += 1;
                }

                if idx + 3 <= bytes.len()
                    && bytes[idx] == 0x02
                    && bytes[idx + 1] == 0x01
                    && bytes[idx + 2] == 0x00
                {
                    return Some(Err("java.io.IOException: Not an encrypted PKCS#8".to_string()));
                }
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("encoded".to_string(), bytes_id);
            }
            Some(Ok(None))
        }

        ("java/security/cert/CertificateFactory", "generateCertificate") => {
            let in_id = ctx.arg(1);
            let raw = crate::crypto::read_all_stream_bytes(ctx.vm, in_id);
            let info = match crate::crypto::parse_x509_cert(&raw) {
                Some(info) => info,
                None => return Some(Err("java.security.cert.CertificateException: could not parse certificate".to_string())),
            };

            let cert_id = crate::crypto::alloc_x509_certificate(ctx.vm, Some(&info));
            Some(Ok(Some(cert_id as u64)))
        }

        ("java/security/cert/CertificateFactory", "generateCertificates") => {
            let in_id = ctx.arg(1);
            let raw = crate::crypto::read_all_stream_bytes(ctx.vm, in_id);
            let info = match crate::crypto::parse_x509_cert(&raw) {
                Some(info) => info,
                None => return Some(Err("java.security.cert.CertificateException: could not parse certificate".to_string())),
            };

            let cert_id = crate::crypto::alloc_x509_certificate(ctx.vm, Some(&info));
            let list_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                fields: crate::fast_hash::FastHashMap::default().into(),
            });

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(list_id) {
                fields.set_coll_len((1) as usize);
                fields.set_elem(0, cert_id);
            }
            Some(Ok(Some(list_id as u64)))
        }

        ("java/security/cert/Certificate", "getEncoded")
        | ("java/security/cert/X509Certificate", "getEncoded") => {
            let this_id = ctx.this();
            let enc_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("encoded").copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(Ok(Some(enc_id as u64)))
        }

        ("java/security/cert/Certificate", "getType")
        | ("java/security/cert/X509Certificate", "getType") => {
            let s = ctx.vm.heap.alloc_string("X.509");
            Some(Ok(Some(s as u64)))
        }

        ("java/security/cert/Certificate", "getPublicKey")
        | ("java/security/cert/X509Certificate", "getPublicKey") => {
            let this_id = ctx.this();
            let pk_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("publicKey").copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(Ok(Some(pk_id as u64)))
        }

        ("java/security/cert/X509Certificate", "getSubjectDN")
        | ("java/security/cert/X509Certificate", "getSubjectX500Principal") => {
            let this_id = ctx.this();
            let sdn = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("subjectDN").copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(Ok(Some(sdn as u64)))
        }

        ("java/security/cert/X509Certificate", "getIssuerDN")
        | ("java/security/cert/X509Certificate", "getIssuerX500Principal") => {
            let this_id = ctx.this();
            let idn = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("issuerDN").copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(Ok(Some(idn as u64)))
        }

        ("java/security/cert/X509Certificate", "getSigAlgName") => {
            let this_id = ctx.this();
            let alg_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("sigAlgName").copied().unwrap_or(0)
                }
                _ => 0,
            };

            if alg_id != 0 {
                return Some(Ok(Some(alg_id as u64)));
            }

            match cert_info_from_object(ctx.vm, this_id) {
                Some(info) => {
                    let id = ctx.vm.heap.alloc_string(&info.sig_alg_name);
                    Some(Ok(Some(id as u64)))
                }
                None => Some(Err("java.security.cert.CertificateException: could not parse certificate".to_string())),
            }
        }

        ("java/security/cert/X509Certificate", "getSerialNumber") => {
            let this_id = ctx.this();
            let sn = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("serialNumber").copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(Ok(Some(sn as u64)))
        }

        ("java/security/cert/Certificate", "verify")
        | ("java/security/cert/X509Certificate", "verify") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            let info = match cert_info_from_object(ctx.vm, this_id) {
                Some(info) => info,
                None => return Some(Err("java.security.cert.CertificateException: could not parse certificate".to_string())),
            };

            if !is_supported_signature_algo(&info.sig_alg_name) {
                return Some(Err(no_such_algorithm(&info.sig_alg_name)));
            }

            let pubkey_der = extract_key_bytes(&ctx.vm.heap, key_id);
            if pubkey_der.is_empty() {
                return Some(Err("java.security.InvalidKeyException: no public key encoding".to_string()));
            }

            match crate::crypto::verify_rsa_pkcs1v15(&pubkey_der, &info.tbs_der, &info.signature, &info.sig_alg_name) {
                Ok(true) => Some(Ok(None)),
                Ok(false) => Some(Err("java.security.SignatureException: signature does not verify".to_string())),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/security/cert/X509Certificate", "checkValidity") => {
            let this_id = ctx.this();
            let info = match cert_info_from_object(ctx.vm, this_id) {
                Some(info) => info,
                None => return Some(Err("java.security.cert.CertificateException: could not parse certificate".to_string())),
            };

            let (not_before, not_after) = match (info.not_before, info.not_after) {
                (Some(nb), Some(na)) => (nb, na),
                _ => return Some(Err("java.security.cert.CertificateException: no validity period".to_string())),
            };

            let when_ms: i64 = if ctx.args.len() >= 2 && ctx.arg(1) != 0 {
                match ctx.vm.heap.get(ctx.arg(1)) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        let low = fields.get("time_low").copied().unwrap_or(0) as u64;
                        let high = fields.get("time_high").copied().unwrap_or(0) as u64;
                        (low | (high << 32)) as i64
                    }
                    _ => return Some(Err("java.lang.IllegalArgumentException: not a Date".to_string())),
                }
            } else {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0)
            };

            if when_ms < not_before * 1000 {
                return Some(Err("java.security.cert.CertificateNotYetValidException: certificate not yet valid".to_string()));
            }

            if when_ms > not_after * 1000 {
                return Some(Err("java.security.cert.CertificateExpiredException: certificate expired".to_string()));
            }

            Some(Ok(None))
        }

        ("java/security/cert/X509Certificate", "getNotBefore")
        | ("java/security/cert/X509Certificate", "getNotAfter") => {
            let this_id = ctx.this();
            let info = match cert_info_from_object(ctx.vm, this_id) {
                Some(info) => info,
                None => return Some(Err("java.security.cert.CertificateException: could not parse certificate".to_string())),
            };

            let secs = if ctx.method == "getNotBefore" { info.not_before } else { info.not_after };
            let ms = match secs {
                Some(secs) => (secs * 1000) as u64,
                None => return Some(Err("java.security.cert.CertificateException: no validity period".to_string())),
            };

            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("time_low".to_string(), ms as u32);
            fields.insert("time_high".to_string(), (ms >> 32) as u32);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Date;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("javax/security/auth/x500/X500Principal", "<init>") => {
            let this_id = ctx.this();
            let arg = ctx.arg(1);
            if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(arg) {
                let u8_bytes: Vec<u8> = b.iter().map(|&x| x as u8).collect();
                let name = crate::crypto::extract_dn(&u8_bytes).unwrap_or_default();
                let name_id = ctx.vm.heap.alloc_string(&name);

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("encoded".to_string(), arg);
                    fields.insert("name".to_string(), name_id);
                }
            } else if let Some(DalvikObject::String(s)) = ctx.vm.heap.get(arg) {
                let name = s.clone();
                let name_id = ctx.vm.heap.alloc_string(&name);

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("name".to_string(), name_id);
                }
            }
            Some(Ok(None))
        }

        ("javax/security/auth/x500/X500Principal", "getEncoded") => {
            let this_id = ctx.this();
            let enc_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("encoded").copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(Ok(Some(enc_id as u64)))
        }

        ("javax/security/auth/x500/X500Principal", "equals") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if this_id == other_id {
                return Some(Ok(Some(1)));
            }

            let enc_a = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("encoded").copied().unwrap_or(0),
                _ => 0,
            };
            let enc_b = match ctx.vm.heap.get(other_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("encoded").copied().unwrap_or(0),
                _ => 0,
            };

            if enc_a != 0 && enc_b != 0 {
                let bytes_a = match ctx.vm.heap.get(enc_a) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.clone(),
                    _ => Vec::new(),
                };
                let bytes_b = match ctx.vm.heap.get(enc_b) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.clone(),
                    _ => Vec::new(),
                };

                return Some(Ok(Some(if bytes_a == bytes_b { 1 } else { 0 })));
            }
            let name_a = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("name").copied().unwrap_or(0),
                _ => 0,
            };

            let name_b = match ctx.vm.heap.get(other_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("name").copied().unwrap_or(0),
                _ => 0,
            };
            let sa = ctx.vm.heap.get_string(name_a).unwrap_or("");
            let sb = ctx.vm.heap.get_string(name_b).unwrap_or("");
            Some(Ok(Some(if sa == sb { 1 } else { 0 })))
        }

        ("javax/security/auth/x500/X500Principal", "hashCode") => {
            let this_id = ctx.this();
            let enc_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("encoded").copied().unwrap_or(0),
                _ => 0,
            };

            if enc_id != 0 {
                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(enc_id) {
                    let mut h: i32 = 0;
                    for &x in b {
                        h = h.wrapping_mul(31).wrapping_add(x as i32);
                    }

                    return Some(Ok(Some(h as u32 as u64)));
                }
            }
            Some(Ok(Some(this_id as u64)))
        }

        ("java/security/Principal", "getName")
        | ("javax/security/auth/x500/X500Principal", "getName") => {
            let this_id = ctx.this();
            let name_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("name").copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(Ok(Some(name_id as u64)))
        }

        ("java/security/interfaces/RSAPublicKey", "getAlgorithm")
        | ("java/security/PublicKey", "getAlgorithm") => {
            let s = ctx.vm.heap.alloc_string("RSA");
            Some(Ok(Some(s as u64)))
        }

        ("java/security/interfaces/RSAPublicKey", "getFormat")
        | ("java/security/PublicKey", "getFormat") => {
            let s = ctx.vm.heap.alloc_string("X.509");
            Some(Ok(Some(s as u64)))
        }

        ("java/security/interfaces/RSAPublicKey", "getEncoded")
        | ("java/security/PublicKey", "getEncoded") => {
            let this_id = ctx.this();
            let enc_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("encoded").copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(Ok(Some(enc_id as u64)))
        }

        ("java/security/interfaces/RSAPublicKey", "getModulus")
        | ("java/security/interfaces/RSAKey", "getModulus")
        | ("java/security/PublicKey", "getModulus") => {
            let this_id = ctx.this();
            let enc_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    if let Some(&mod_id) = fields.get("modulus") {
                        if mod_id != 0 {
                            return Some(Ok(Some(mod_id as u64)));
                        }
                    }

                    fields.get("encoded").copied().unwrap_or(0)
                }
                _ => 0,
            };
            let enc_bytes = match ctx.vm.heap.get(enc_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                    b.iter().map(|&x| x as u8).collect::<Vec<u8>>()
                }
                _ => Vec::new(),
            };

            if let Ok(key) = rsa::RsaPublicKey::from_public_key_der(&enc_bytes)
                .or_else(|_| rsa::RsaPublicKey::from_pkcs1_der(&enc_bytes))
            {
                let n_bytes = key.n().to_bytes_be();
                let i8_vec: Vec<i8> = n_bytes.into_iter().map(|b| b as i8).collect();
                let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("B"),
                    data: ArrayData::Byte(i8_vec),
                });
                let mut fields = crate::fast_hash::FastHashMap::default();
                fields.insert("bytes".to_string(), arr_id);
                let bi_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/math/BigInteger;"),
                    fields: fields.into(),
                });

                if let Some(DalvikObject::Instance { fields: this_fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    this_fields.insert("modulus".to_string(), bi_id);
                }
                return Some(Ok(Some(bi_id as u64)));
            }
            Some(Ok(Some(0)))
        }

        ("java/security/interfaces/RSAPublicKey", "getPublicExponent")
        | ("java/security/PublicKey", "getPublicExponent") => {
            let this_id = ctx.this();
            let enc_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("encoded").copied().unwrap_or(0)
                }
                _ => 0,
            };

            let enc_bytes = match ctx.vm.heap.get(enc_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                    b.iter().map(|&x| x as u8).collect::<Vec<u8>>()
                }
                _ => Vec::new(),
            };

            if let Ok(key) = rsa::RsaPublicKey::from_public_key_der(&enc_bytes)
                .or_else(|_| rsa::RsaPublicKey::from_pkcs1_der(&enc_bytes))
            {
                let e_bytes = key.e().to_bytes_be();
                let i8_vec: Vec<i8> = e_bytes.into_iter().map(|b| b as i8).collect();
                let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("B"),
                    data: ArrayData::Byte(i8_vec),
                });
                let mut fields = crate::fast_hash::FastHashMap::default();
                fields.insert("bytes".to_string(), arr_id);
                let bi_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/math/BigInteger;"),
                    fields: fields.into(),
                });

                return Some(Ok(Some(bi_id as u64)));
            }
            Some(Ok(Some(0)))
        }

        ("java/security/MessageDigest", "getInstance") => {
            let algo_id = ctx.arg(0);
            let algo = ctx.vm.heap.get_string(algo_id).unwrap_or("").to_string();
            if !is_supported_digest_algo(&algo) {
                return Some(Err(no_such_algorithm(&algo)));
            }

            let id = ctx
                .vm
                .heap
                .alloc(DalvikObject::Native(NativeResource::Hasher(algo, Vec::new())));
            Some(Ok(Some(id as u64)))
        }

        ("java/security/MessageDigest", "clone") => {
            let this_id = ctx.this();
            let cloned = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::Hasher(algo, buffer))) => {
                    DalvikObject::Native(NativeResource::Hasher(algo.clone(), buffer.clone()))
                }
                _ => return Some(Err("java.lang.CloneNotSupportedException".to_string())),
            };

            let id = ctx.vm.heap.alloc(cloned);

            Some(Ok(Some(id as u64)))
        }

        ("java/security/MessageDigest", "update") => {
            let this_id = ctx.this();
            if !matches!(ctx.vm.heap.get(this_id), Some(DalvikObject::Native(NativeResource::Hasher(_, _)))) {
                return Some(Err("java.lang.IllegalStateException: not a MessageDigest".to_string()));
            }

            let arg1 = ctx.arg(1);
            let bytes_to_add: Vec<u8> = match ctx.vm.heap.get(arg1) {
                Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => {
                    if ctx.args.len() >= 4 {
                        let off = ctx.arg(2) as usize;
                        let len = ctx.arg(3) as usize;
                        if off > bytes.len() || len > bytes.len() - off {
                            return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                        }

                        bytes[off..off + len].iter().map(|&x| x as u8).collect()
                    } else {
                        to_u8_vec(bytes)
                    }
                }

                Some(DalvikObject::Instance { class_name, fields }) if &**class_name == "Ljava/nio/ByteBuffer;" => {
                    let arr_id = fields.get("_array").copied().unwrap_or(0);
                    let offset = fields.get("_offset").copied().unwrap_or(0) as usize;
                    let position = fields.get("_position").copied().unwrap_or(0) as usize;
                    let limit = fields.get("_limit").copied().unwrap_or(0) as usize;
                    let rem = limit.saturating_sub(position);
                    let bytes = match ctx.vm.heap.get(arr_id) {
                        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                            let start = offset + position;
                            let end = (start + rem).min(b.len());

                            if start < b.len() {
                                b[start..end].iter().map(|&x| x as u8).collect()
                            } else {
                                Vec::new()
                            }
                        }
                        _ => Vec::new(),
                    };

                    if let Some(DalvikObject::Instance { fields: buf_fields, .. }) = ctx.vm.heap.get_mut(arg1) {
                        buf_fields.insert("_position".to_string(), limit as u32);
                    }
                    bytes
                }
                _ => {
                    if ctx.shorty == "VB" || ctx.shorty.starts_with("VB") {
                        vec![arg1 as u8]
                    } else if arg1 == 0 {
                        return Some(Err("java.lang.NullPointerException".to_string()));
                    } else {
                        return Some(Err("java.lang.IllegalArgumentException: update argument is not a byte array".to_string()));
                    }
                }
            };

            // Stream into the bounded serialized state instead of
            // buffering every byte until digest().
            let result = match ctx.vm.heap.get_mut(this_id) {
                Some(DalvikObject::Native(NativeResource::Hasher(algo, buffer))) => {
                    match digest_state::DigestState::load(algo, buffer) {
                        Ok(mut state) => {
                            state.update(&bytes_to_add);
                            state.store(buffer);
                            Ok(())
                        }
                        Err(e) => Err(e),
                    }
                }
                _ => Err("java.lang.IllegalStateException: not a MessageDigest".to_string()),
            };
            match result {
                Ok(()) => Some(Ok(None)),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/security/MessageDigest", "reset") => {
            let this_id = ctx.this();
            match ctx.vm.heap.get_mut(this_id) {
                Some(DalvikObject::Native(NativeResource::Hasher(_, buffer))) => {
                    buffer.clear();
                    Some(Ok(None))
                }
                _ => Some(Err("java.lang.IllegalStateException: not a MessageDigest".to_string())),
            }
        }

        ("java/security/MessageDigest", "digest") => {
            let this_id = ctx.this();
            let algo = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::Hasher(algo, _))) => algo.clone(),
                _ => return Some(Err("java.lang.IllegalStateException: not a MessageDigest".to_string())),
            };

            // Validate the output slice before consuming any state:
            // too little room is a DigestException, not a truncated
            // digest written over part of the array.
            if ctx.args.len() >= 4 {
                let out_id = ctx.arg(1);
                let off = ctx.arg(2) as usize;
                let len = ctx.arg(3) as usize;
                let dst_len = match ctx.vm.heap.get(out_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) => dst.len(),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                };
                if off > dst_len || len > dst_len - off {
                    return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                }
                if len < digest_length(&algo) {
                    return Some(Err("java.security.DigestException: output buffer too small".to_string()));
                }
            }

            let mut input: Vec<u8> = Vec::new();
            if ctx.args.len() == 2 {
                let arr_id = ctx.arg(1);
                match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => {
                        input = to_u8_vec(bytes);
                    }
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                }
            }

            let result_bytes = match ctx.vm.heap.get_mut(this_id) {
                Some(DalvikObject::Native(NativeResource::Hasher(algo, buffer))) => {
                    let mut state = match digest_state::DigestState::load(algo, buffer) {
                        Ok(state) => state,
                        Err(e) => return Some(Err(e)),
                    };
                    state.update(&input);
                    buffer.clear();
                    state.finalize()
                }
                _ => return Some(Err("java.lang.IllegalStateException: not a MessageDigest".to_string())),
            };

            if ctx.args.len() >= 4 {
                let out_id = ctx.arg(1);
                let off = ctx.arg(2) as usize;
                if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = ctx.vm.heap.get_mut(out_id) {
                    for (i, byte) in result_bytes.iter().enumerate() {
                        dst[off + i] = *byte as i8;
                    }
                    return Some(Ok(Some(result_bytes.len() as u64)));
                }

                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(to_i8_vec(&result_bytes)),
            });
            Some(Ok(Some(arr_id as u64)))
        }

        ("java/security/MessageDigest", "getAlgorithm") => {
            let this_id = ctx.this();
            let algo = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::Hasher(algo, _))) => algo.clone(),
                Some(DalvikObject::Instance { fields, .. }) => fields
                    .get("algorithm")
                    .and_then(|&id| ctx.vm.heap.get_string(id))
                    .unwrap_or("")
                    .to_string(),
                _ => String::new(),
            };

            let id = ctx.vm.heap.alloc_string(&algo);
            Some(Ok(Some(id as u64)))
        }

        ("java/security/MessageDigest", "getDigestLength") => {
            let this_id = ctx.this();
            let len = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::Hasher(algo, _))) => digest_length(algo),
                _ => 0,
            };

            Some(Ok(Some(len as u64)))
        }

        ("java/security/MessageDigest", "isEqual") => {
            let a_id = ctx.arg(0);
            let b_id = ctx.arg(1);
            if a_id != 0 && a_id == b_id {
                return Some(Ok(Some(1)));
            }

            let a_bytes = match ctx.vm.heap.get(a_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => Some(to_u8_vec(b)),
                _ => None,
            };
            let b_bytes = match ctx.vm.heap.get(b_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => Some(to_u8_vec(b)),
                _ => None,
            };

            let result = match (a_bytes, b_bytes) {
                (Some(a), Some(b)) => {
                    if a.len() != b.len() {
                        false
                    } else {
                        let mut diff = 0u8;

                        for i in 0..a.len() {
                            diff |= a[i] ^ b[i];
                        }
                        diff == 0
                    }
                }
                _ => false,
            };

            Some(Ok(Some(if result { 1 } else { 0 })))
        }

        ("java/security/SecureRandom", "getInstance") => {
            let algo = ctx.vm.heap.get_string(ctx.arg(0)).unwrap_or("").to_string();
            if !is_supported_securerandom_algo(&algo) {
                return Some(Err(no_such_algorithm(&algo)));
            }

            let algo_id = ctx.vm.heap.alloc_string(&algo);
            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("algorithm".to_string(), algo_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/security/SecureRandom;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("java/security/SecureRandom", "getInstanceStrong") => {
            let algo_id = ctx.vm.heap.alloc_string("NativePRNG");
            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("algorithm".to_string(), algo_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/security/SecureRandom;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("java/security/SecureRandom", "<init>") => {
            let this_id = ctx.this();
            let algo_id = ctx.vm.heap.alloc_string("SHA1PRNG");
            let seed_bytes = if ctx.sig_has_param("[B") {
                match ctx.vm.heap.get(ctx.arg(1)) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => Some(to_u8_vec(b)),
                    _ => None,
                }
            } else {
                None
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("algorithm".to_string(), algo_id);
            }
            if let Some(seed) = seed_bytes {
                let mut st = sr_load(ctx.vm, this_id);
                sr_engine_set_seed(&mut st, &seed);
                sr_store(ctx.vm, this_id, &st);
            }

            Some(Ok(None))
        }

        ("java/security/SecureRandom", "setSeed") => {
            let this_id = ctx.this();
            if ctx.sig_has_param("[B") {
                let seed = match ctx.vm.heap.get(ctx.arg(1)) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => to_u8_vec(b),
                    _ => Vec::new(),
                };

                let mut st = sr_load(ctx.vm, this_id);
                sr_engine_set_seed(&mut st, &seed);
                sr_store(ctx.vm, this_id, &st);
            } else {
                let seed = ctx.arg_u64(1);
                {
                    let mut bytes = [0u8; 8];
                    let mut l = seed;

                    for i in 0..8 {
                        bytes[i] = (l & 0xff) as u8;
                        l >>= 8;
                    }
                    let mut st = sr_load(ctx.vm, this_id);
                    sr_engine_set_seed(&mut st, &bytes);
                    sr_store(ctx.vm, this_id, &st);
                }
            }

            Some(Ok(None))
        }

        ("java/security/SecureRandom", "nextBytes") => {
            let this_id = ctx.this();
            let arr_id = ctx.arg(1);
            let len = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                _ => 0,
            };

            let bytes = if sr_uses_os_rng(ctx.vm, this_id) {
                match crate::crypto::os_random_bytes(len) {
                    Ok(b) => b,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                let mut st = sr_load(ctx.vm, this_id);
                let bytes = match sr_engine_next_bytes(&mut st, len) {
                    Ok(b) => b,
                    Err(e) => return Some(Err(e)),
                };

                sr_store(ctx.vm, this_id, &st);
                bytes
            };
            if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(arr_id) {
                for (i, &v) in bytes.iter().enumerate() {
                    b[i] = v as i8;
                }
            }

            Some(Ok(None))
        }

        ("java/security/SecureRandom", "nextInt") => {
            let this_id = ctx.this();
            let val = if ctx.sig.unwrap_or("").starts_with("(I)") {
                let bound = ctx.arg_i32(1);
                if bound <= 0 {
                    return Some(Err("java.lang.IllegalArgumentException: bound must be positive".to_string()));
                }

                let mut r = match sr_next_bits(ctx.vm, this_id, 31) {
                    Ok(v) => v as i32,
                    Err(e) => return Some(Err(e)),
                };
                if (bound & (bound - 1)) == 0 {
                    r = ((bound as i64 * r as i64) >> 31) as i32;
                } else {
                    let mut u = r;
                    loop {
                        r = u % bound;

                        if u.wrapping_sub(r).wrapping_add(bound - 1) >= 0 {
                            break;
                        }
                        u = match sr_next_bits(ctx.vm, this_id, 31) {
                            Ok(v) => v as i32,
                            Err(e) => return Some(Err(e)),
                        };
                    }
                }

                r as u32
            } else {
                match sr_next_bits(ctx.vm, this_id, 32) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                }
            };
            Some(Ok(Some(val as u64)))
        }

        ("java/security/SecureRandom", "nextLong") => {
            let this_id = ctx.this();
            let high = match sr_next_bits(ctx.vm, this_id, 32) {
                Ok(v) => v as i32 as i64,
                Err(e) => return Some(Err(e)),
            };
            let low = match sr_next_bits(ctx.vm, this_id, 32) {
                Ok(v) => v as i32 as i64,
                Err(e) => return Some(Err(e)),
            };
            Some(Ok(Some(((high << 32) + low) as u64)))
        }

        ("java/security/SecureRandom", "nextDouble") => {
            let this_id = ctx.this();
            let high = match sr_next_bits(ctx.vm, this_id, 26) {
                Ok(v) => v as u64,
                Err(e) => return Some(Err(e)),
            };
            let low = match sr_next_bits(ctx.vm, this_id, 27) {
                Ok(v) => v as u64,
                Err(e) => return Some(Err(e)),
            };
            let d = ((high << 27) + low) as f64 / ((1u64 << 53) as f64);
            Some(Ok(Some(d.to_bits())))
        }

        ("java/security/SecureRandom", "nextFloat") => {
            let this_id = ctx.this();
            let n = match sr_next_bits(ctx.vm, this_id, 24) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let f = n as f32 / ((1u32 << 24) as f32);
            Some(Ok(Some(f.to_bits() as u64)))
        }

        ("java/security/SecureRandom", "nextBoolean") => {
            let this_id = ctx.this();
            let b = match sr_next_bits(ctx.vm, this_id, 1) {
                Ok(v) => v != 0,
                Err(e) => return Some(Err(e)),
            };
            Some(ctx.ok_bool(b))
        }

        ("java/security/SecureRandom", "getAlgorithm") => {
            let this_id = ctx.this();
            let algo_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("algorithm").copied().unwrap_or(0),
                _ => 0,
            };

            Some(Ok(Some(algo_id as u64)))
        }

        ("java/security/SecureRandom", "generateSeed") => {
            let n = ctx.arg_i32(1).max(0) as usize;
            let out = match crate::crypto::os_random_bytes(n) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(to_i8_vec(&out)),
            });
            Some(Ok(Some(arr_id as u64)))
        }

        ("javax/crypto/Cipher", "getInstance") => {
            let trans_id = ctx.arg(0);
            let trans_str = ctx.vm.heap.get_string(trans_id).unwrap_or("").to_string();
            if let Err(e) = validate_cipher_transformation(&trans_str) {
                return Some(Err(e));
            }

            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("transformation".to_string(), trans_id);
            let buf_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(Vec::new()),
            });
            fields.insert("buffer".to_string(), buf_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljavax/crypto/Cipher;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("javax/crypto/Cipher", "init") => {
            let this_id = ctx.this();
            let opmode = ctx.arg(1);
            let key_id = ctx.arg(2);
            let param_id = if ctx.args.len() > 3 { ctx.arg(3) } else { 0 };

            if opmode != 1 && opmode != 2 {
                return Some(Err(format!("java.security.InvalidParameterException: unsupported opmode {opmode}")));
            }

            let trans_str = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("transformation").and_then(|&id| ctx.vm.heap.get_string(id)).unwrap_or("").to_string()
                }
                _ => String::new(),
            };

            let trans = match validate_cipher_transformation(&trans_str) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };

            let key_bytes = extract_key_bytes(&ctx.vm.heap, key_id);
            if !matches!(key_bytes.len(), 16 | 24 | 32) {
                return Some(Err("java.security.InvalidKeyException: Invalid AES key length".to_string()));
            }

            let iv_bytes = if param_id != 0 {
                extract_iv_bytes(&ctx.vm.heap, param_id)
            } else {
                Vec::new()
            };

            let final_iv = if trans.mode == "CBC" {
                if iv_bytes.is_empty() {
                    if opmode == 2 {
                        return Some(Err("java.security.InvalidAlgorithmParameterException: IV required for CBC decrypt".to_string()));
                    }

                    match crate::crypto::os_random_bytes(16) {
                        Ok(iv) => iv,
                        Err(e) => return Some(Err(e)),
                    }
                } else if iv_bytes.len() != 16 {
                    return Some(Err("java.security.InvalidAlgorithmParameterException: IV must be 16 bytes".to_string()));
                } else {
                    iv_bytes
                }
            } else {
                Vec::new()
            };

            let iv_arr_id = if !final_iv.is_empty() {
                ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("B"),
                    data: ArrayData::Byte(to_i8_vec(&final_iv)),
                })
            } else {
                0
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("opmode".to_string(), opmode);
                fields.insert("key".to_string(), key_id);
                fields.insert("iv".to_string(), iv_arr_id);

                let buf_id = fields.get("buffer").copied().unwrap_or(0);
                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(buf_id) {
                    b.clear();
                }
            }
            Some(Ok(None))
        }

        ("javax/crypto/Cipher", "update") => {
            let this_id = ctx.this();
            let update_args = unpack_update_args(ctx);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let buf_id = fields.get("buffer").copied().unwrap_or(0);
                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(buf_id) {
                    b.extend(to_i8_vec(&update_args.input_bytes));
                }
            }

            if let Some(out_id) = update_args.output_array_id {
                let _ = out_id;
                Some(Ok(Some(0)))
            } else {
                let empty_id = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("B"),
                    data: ArrayData::Byte(Vec::new()),
                });
                Some(Ok(Some(empty_id as u64)))
            }
        }

        ("javax/crypto/Cipher", "doFinal") => {
            let this_id = ctx.this();
            let do_final_args = unpack_do_final_args(ctx);

            let (trans_str, opmode, key_id, iv_id, buf_id) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let t = fields.get("transformation").and_then(|&id| ctx.vm.heap.get_string(id)).unwrap_or("").to_string();
                    let m = fields.get("opmode").copied().unwrap_or(0);
                    let k = fields.get("key").copied().unwrap_or(0);
                    let iv = fields.get("iv").copied().unwrap_or(0);
                    let b = fields.get("buffer").copied().unwrap_or(0);
                    (t, m, k, iv, b)
                }
                _ => (String::new(), 0, 0, 0, 0),
            };

            let trans = match validate_cipher_transformation(&trans_str) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };

            if opmode != 1 && opmode != 2 {
                return Some(Err("java.lang.IllegalStateException: Cipher not initialized".to_string()));
            }

            let mut full_input = match ctx.vm.heap.get_mut(buf_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                    let res = to_u8_vec(b);
                    b.clear();
                    res
                }
                _ => Vec::new(),
            };

            full_input.extend_from_slice(&do_final_args.input_bytes);

            let key_bytes = extract_key_bytes(&ctx.vm.heap, key_id);
            if !matches!(key_bytes.len(), 16 | 24 | 32) {
                return Some(Err("java.security.InvalidKeyException: Invalid AES key length".to_string()));
            }

            let is_padded = !trans.padding.eq_ignore_ascii_case("NoPadding");
            let result = if trans.mode == "CBC" {
                let iv_bytes = extract_iv_bytes(&ctx.vm.heap, iv_id);
                if iv_bytes.len() != 16 {
                    return Some(Err("java.security.InvalidAlgorithmParameterException: IV must be 16 bytes".to_string()));
                }

                let mut iv = [0u8; 16];
                iv.copy_from_slice(&iv_bytes);
                let outcome = if opmode == 1 {
                    aes_encrypt_cbc(&key_bytes, &iv, &full_input, is_padded)
                } else {
                    aes_decrypt_cbc(&key_bytes, &iv, &full_input, is_padded)
                };

                match outcome {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                let outcome = if opmode == 1 {
                    aes_encrypt_ecb(&key_bytes, &full_input, is_padded)
                } else {
                    aes_decrypt_ecb(&key_bytes, &full_input, is_padded)
                };

                match outcome {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                }
            };

            if let Some(out_id) = do_final_args.output_array_id {
                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(out_id) {
                    let out_off = do_final_args.output_offset;
                    for (i, &byte) in result.iter().enumerate() {
                        if out_off + i < b.len() {
                            b[out_off + i] = byte as i8;
                        }
                    }
                }

                Some(Ok(Some(result.len() as u64)))
            } else {
                let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("B"),
                    data: ArrayData::Byte(to_i8_vec(&result)),
                });
                Some(Ok(Some(arr_id as u64)))
            }
        }

        ("javax/crypto/Cipher", "getIV") => {
            let this_id = ctx.this();
            let iv_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("iv").copied().unwrap_or(0),
                _ => 0,
            };

            Some(Ok(Some(iv_id as u64)))
        }

        ("javax/crypto/Cipher", "getBlockSize") => Some(Ok(Some(16))),
        ("javax/crypto/Cipher", "getAlgorithm") => {
            let this_id = ctx.this();
            let trans_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("transformation").copied().unwrap_or(0),
                _ => 0,
            };

            Some(Ok(Some(trans_id as u64)))
        }

        ("javax/crypto/Cipher", "getOutputSize") => {
            let this_id = ctx.this();
            let input_len = ctx.arg_i32(1).max(0) as usize;
            let (buf_len, opmode) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let b_len = fields.get("buffer")
                        .and_then(|&bid| ctx.vm.heap.get(bid))
                        .map(|obj| match obj {
                            DalvikObject::Array { data: ArrayData::Byte(b), .. } => b.len(),
                            _ => 0,
                        })
                        .unwrap_or(0);
                    let mode = fields.get("opmode").copied().unwrap_or(1);
                    (b_len, mode)
                }
                _ => (0, 1),
            };

            let total = input_len + buf_len;
            let out_size = if opmode == 1 {
                ((total / 16) + 1) * 16
            } else {
                total
            };

            Some(Ok(Some(out_size as u64)))
        }

        ("javax/crypto/Cipher", "getProvider") | ("javax/crypto/Cipher", "getParameters") => {
            Some(Ok(Some(0)))
        }

        ("javax/crypto/Mac", "getInstance") => {
            let algo_id = ctx.arg(0);
            let algo = ctx.vm.heap.get_string(algo_id).unwrap_or("").to_string();
            if !is_supported_mac_algo(&algo) {
                return Some(Err(no_such_algorithm(&algo)));
            }

            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("algorithm".to_string(), algo_id);
            let buf_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(Vec::new()),
            });
            fields.insert("buffer".to_string(), buf_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljavax/crypto/Mac;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("javax/crypto/Mac", "init") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            let key_bytes = extract_key_bytes(&ctx.vm.heap, key_id);
            if key_bytes.is_empty() {
                return Some(Err("java.security.InvalidKeyException: Empty key".to_string()));
            }

            let algo = instance_string_field(ctx.vm, this_id, "algorithm");
            let state = match mac_fresh_state(&algo, &key_bytes) {
                Ok(state) => state,
                Err(e) => return Some(Err(e)),
            };

            let buf_id = instance_field(ctx.vm, this_id, "buffer");
            write_byte_array(ctx.vm, buf_id, &state);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("key".to_string(), key_id);
            }
            Some(Ok(None))
        }

        ("javax/crypto/Mac", "update") => {
            let this_id = ctx.this();
            if instance_field(ctx.vm, this_id, "key") == 0 {
                return Some(Err("java.lang.IllegalStateException: Mac not initialized".to_string()));
            }

            let new_bytes: Vec<u8> = if ctx.args.len() >= 4 {
                let arr_id = ctx.arg(1);
                let off = ctx.arg_i32(2).max(0) as usize;
                let len = ctx.arg_i32(3).max(0) as usize;
                get_array_slice(ctx.vm, arr_id, off, Some(len))
            } else if ctx.args.len() == 2 {
                let arg1 = ctx.arg(1);

                if let Some(bytes) = take_byte_buffer_bytes(ctx.vm, arg1) {
                    bytes
                } else if let Some(DalvikObject::Array { .. }) = ctx.vm.heap.get(arg1) {
                    get_array_slice(ctx.vm, arg1, 0, None)
                } else if ctx.shorty == "VB" {
                    vec![arg1 as u8]
                } else {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }
            } else {
                Vec::new()
            };

            let algo = instance_string_field(ctx.vm, this_id, "algorithm");
            let digest_algo = match mac_digest_algo(&algo) {
                Some(algo) => algo,
                None => return Some(Err(no_such_algorithm(&algo))),
            };
            let buf_id = instance_field(ctx.vm, this_id, "buffer");
            let stored = read_byte_array(ctx.vm, buf_id);
            let mut state = match digest_state::DigestState::load(digest_algo, &stored) {
                Ok(state) => state,
                Err(e) => return Some(Err(e)),
            };
            state.update(&new_bytes);
            let mut serialized = Vec::new();
            state.store(&mut serialized);
            write_byte_array(ctx.vm, buf_id, &serialized);

            Some(Ok(None))
        }

        ("javax/crypto/Mac", "doFinal") => {
            let this_id = ctx.this();
            let key_id = instance_field(ctx.vm, this_id, "key");
            if key_id == 0 {
                return Some(Err("java.lang.IllegalStateException: Mac not initialized".to_string()));
            }

            let algo = instance_string_field(ctx.vm, this_id, "algorithm");
            let digest_algo = match mac_digest_algo(&algo) {
                Some(algo) => algo,
                None => return Some(Err(no_such_algorithm(&algo))),
            };
            let buf_id = instance_field(ctx.vm, this_id, "buffer");

            let (extra_bytes, out_spec) = if ctx.args.len() == 2 {
                let arg1 = ctx.arg(1);
                (get_array_slice(ctx.vm, arg1, 0, None), None)
            } else if ctx.args.len() >= 3 {
                let out_id = ctx.arg(1);
                let out_off = ctx.arg_i32(2);
                (Vec::new(), Some((out_id, out_off)))
            } else {
                (Vec::new(), None)
            };

            // A too-small output buffer is a ShortBufferException and
            // must not consume the MAC state; validate before finalizing.
            if let Some((out_id, out_off)) = out_spec {
                if out_off < 0 {
                    return Some(Err("java.lang.IllegalArgumentException: negative output offset".to_string()));
                }
                let dst_len = match ctx.vm.heap.get(out_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                };
                if out_off as usize > dst_len || digest_length(digest_algo) > dst_len - out_off as usize {
                    return Some(Err("javax.crypto.ShortBufferException: output buffer too small".to_string()));
                }
            }

            let key_bytes = extract_key_bytes(&ctx.vm.heap, key_id);
            if key_bytes.is_empty() {
                return Some(Err("java.security.InvalidKeyException: Empty key".to_string()));
            }

            let stored = read_byte_array(ctx.vm, buf_id);
            let mut state = match digest_state::DigestState::load(digest_algo, &stored) {
                Ok(state) => state,
                Err(e) => return Some(Err(e)),
            };
            state.update(&extra_bytes);
            let inner = state.finalize();

            let (_, opad) = match hmac_pads(digest_algo, &key_bytes) {
                Ok(pads) => pads,
                Err(e) => return Some(Err(e)),
            };
            let mut outer = match digest_state::DigestState::fresh(digest_algo) {
                Ok(state) => state,
                Err(e) => return Some(Err(e)),
            };
            outer.update(&opad);
            outer.update(&inner);
            let mac_result = outer.finalize();

            // doFinal resets the Mac to its just-initialized state.
            match mac_fresh_state(&algo, &key_bytes) {
                Ok(fresh) => write_byte_array(ctx.vm, buf_id, &fresh),
                Err(e) => return Some(Err(e)),
            }

            if let Some((out_id, out_off)) = out_spec {
                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(out_id) {
                    for (i, &byte) in mac_result.iter().enumerate() {
                        b[out_off as usize + i] = byte as i8;
                    }
                }

                Some(Ok(None))
            } else {
                let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("B"),
                    data: ArrayData::Byte(to_i8_vec(&mac_result)),
                });
                Some(Ok(Some(arr_id as u64)))
            }
        }

        ("javax/crypto/Mac", "getMacLength") => {
            let this_id = ctx.this();
            let algo = instance_string_field(ctx.vm, this_id, "algorithm");
            match mac_digest_algo(&algo) {
                Some(digest_algo) => Some(Ok(Some(digest_length(digest_algo) as u64))),
                None => Some(Err(no_such_algorithm(&algo))),
            }
        }

        ("javax/crypto/Mac", "getAlgorithm") => {
            let this_id = ctx.this();
            let algo_id = instance_field(ctx.vm, this_id, "algorithm");

            Some(Ok(Some(algo_id as u64)))
        }

        ("javax/crypto/Mac", "reset") => {
            let this_id = ctx.this();
            let key_id = instance_field(ctx.vm, this_id, "key");
            let buf_id = instance_field(ctx.vm, this_id, "buffer");

            if key_id == 0 {
                write_byte_array(ctx.vm, buf_id, &[]);
                return Some(Ok(None));
            }

            let algo = instance_string_field(ctx.vm, this_id, "algorithm");
            let key_bytes = extract_key_bytes(&ctx.vm.heap, key_id);
            match mac_fresh_state(&algo, &key_bytes) {
                Ok(fresh) => {
                    write_byte_array(ctx.vm, buf_id, &fresh);
                    Some(Ok(None))
                }
                Err(e) => Some(Err(e)),
            }
        }

        ("javax/crypto/Mac", "clone") => {
            let this_id = ctx.this();
            let algo_id = instance_field(ctx.vm, this_id, "algorithm");
            let key_id = instance_field(ctx.vm, this_id, "key");
            let buf_id = instance_field(ctx.vm, this_id, "buffer");
            let stored = read_byte_array(ctx.vm, buf_id);

            let cloned_buf = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(to_i8_vec(&stored)),
            });
            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("algorithm".to_string(), algo_id);
            fields.insert("buffer".to_string(), cloned_buf);
            if key_id != 0 {
                fields.insert("key".to_string(), key_id);
            }
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljavax/crypto/Mac;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("javax/crypto/spec/SecretKeySpec", "<init>") => {
            let this_id = ctx.this();
            let (key_bytes, algo_id) = if ctx.args.len() >= 5 {
                let key_id = ctx.arg(1);
                let off = ctx.arg_i32(2).max(0) as usize;
                let len = ctx.arg_i32(3).max(0) as usize;
                let algo = ctx.arg(4);
                (get_array_slice(ctx.vm, key_id, off, Some(len)), algo)
            } else {
                let key_id = ctx.arg(1);
                let algo = ctx.arg(2);
                (get_array_slice(ctx.vm, key_id, 0, None), algo)
            };

            let key_arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(to_i8_vec(&key_bytes)),
            });
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("keyBytes".to_string(), key_arr_id);
                fields.insert("algorithm".to_string(), algo_id);
            }

            Some(Ok(None))
        }

        ("javax/crypto/spec/SecretKeySpec", "getAlgorithm") => {
            let this_id = ctx.this();
            let algo_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("algorithm").copied().unwrap_or(0),
                _ => 0,
            };

            Some(Ok(Some(algo_id as u64)))
        }

        ("javax/crypto/spec/SecretKeySpec", "getFormat") => {
            let s = ctx.vm.heap.alloc_string("RAW");
            Some(Ok(Some(s as u64)))
        }

        ("javax/crypto/spec/SecretKeySpec", "getEncoded") => {
            let this_id = ctx.this();
            let key_bytes = extract_key_bytes(&ctx.vm.heap, this_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(to_i8_vec(&key_bytes)),
            });
            Some(Ok(Some(id as u64)))
        }

        ("javax/crypto/spec/SecretKeySpec", "equals") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if this_id == other_id {
                return Some(Ok(Some(1)));
            }

            let (algo1, key1) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let a = fields.get("algorithm").and_then(|&id| ctx.vm.heap.get_string(id)).unwrap_or("");
                    let k = extract_key_bytes(&ctx.vm.heap, this_id);
                    (a.to_string(), k)
                }
                _ => (String::new(), Vec::new()),
            };

            let (algo2, key2) = match ctx.vm.heap.get(other_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let a = fields.get("algorithm").and_then(|&id| ctx.vm.heap.get_string(id)).unwrap_or("");
                    let k = extract_key_bytes(&ctx.vm.heap, other_id);
                    (a.to_string(), k)
                }
                _ => (String::new(), Vec::new()),
            };

            let eq = algo1.eq_ignore_ascii_case(&algo2) && key1 == key2;
            Some(Ok(Some(if eq { 1 } else { 0 })))
        }

        ("javax/crypto/spec/SecretKeySpec", "hashCode") => {
            let this_id = ctx.this();
            let (algo, key) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let a = fields.get("algorithm").and_then(|&id| ctx.vm.heap.get_string(id)).unwrap_or("");
                    let k = extract_key_bytes(&ctx.vm.heap, this_id);
                    (a.to_ascii_uppercase(), k)
                }
                _ => (String::new(), Vec::new()),
            };

            let mut h = 1u32;
            for &b in algo.as_bytes() {
                h = h.wrapping_mul(31).wrapping_add(b as u32);
            }
            for &b in &key {
                h = h.wrapping_mul(31).wrapping_add(b as u32);
            }

            Some(Ok(Some(h as u64)))
        }

        ("javax/crypto/spec/IvParameterSpec", "<init>") => {
            let this_id = ctx.this();
            let iv_bytes = if ctx.args.len() >= 4 {
                let iv_id = ctx.arg(1);
                let off = ctx.arg_i32(2).max(0) as usize;
                let len = ctx.arg_i32(3).max(0) as usize;
                get_array_slice(ctx.vm, iv_id, off, Some(len))
            } else {
                let iv_id = ctx.arg(1);
                get_array_slice(ctx.vm, iv_id, 0, None)
            };

            let iv_arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(to_i8_vec(&iv_bytes)),
            });
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("iv".to_string(), iv_arr_id);
            }

            Some(Ok(None))
        }

        ("javax/crypto/spec/IvParameterSpec", "getIV") => {
            let this_id = ctx.this();
            let iv_bytes = extract_iv_bytes(&ctx.vm.heap, this_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(to_i8_vec(&iv_bytes)),
            });
            Some(Ok(Some(id as u64)))
        }

        ("javax/crypto/KeyGenerator", "getInstance") => {
            let algo_id = ctx.arg(0);
            let algo = ctx.vm.heap.get_string(algo_id).unwrap_or("").to_string();
            if !is_supported_keygenerator_algo(&algo) {
                return Some(Err(no_such_algorithm(&algo)));
            }

            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("algorithm".to_string(), algo_id);
            fields.insert("keysize".to_string(), 0);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljavax/crypto/KeyGenerator;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("javax/crypto/KeyGenerator", "init") => {
            let this_id = ctx.this();
            let takes_keysize = match ctx.sig {
                Some(sig) => sig.starts_with("(I"),
                None => ctx.args.len() >= 2,
            };

            if takes_keysize && ctx.args.len() >= 2 {
                let keysize = ctx.arg(1);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("keysize".to_string(), keysize);
                }
            }

            Some(Ok(None))
        }

        ("javax/crypto/KeyGenerator", "generateKey") => {
            let this_id = ctx.this();
            let (algo_id, keysize) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let a = fields.get("algorithm").copied().unwrap_or(0);
                    let ks = fields.get("keysize").copied().unwrap_or(0);
                    (a, ks)
                }
                _ => (0, 0),
            };

            let algo = ctx.vm.heap.get_string(algo_id).unwrap_or("").to_string();
            let byte_count = match keygenerator_byte_count(&algo, keysize) {
                Ok(n) => n,
                Err(e) => return Some(Err(e)),
            };

            let key_bytes = match crate::crypto::os_random_bytes(byte_count) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };

            let key_arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(to_i8_vec(&key_bytes)),
            });
            let mut spec_fields = crate::fast_hash::FastHashMap::default();
            spec_fields.insert("keyBytes".to_string(), key_arr_id);
            spec_fields.insert("algorithm".to_string(), algo_id);
            let spec_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljavax/crypto/spec/SecretKeySpec;"),
                fields: spec_fields.into(),
            });
            Some(Ok(Some(spec_id as u64)))
        }

        ("javax/crypto/SecretKeyFactory", "getInstance") => {
            let algo_id = ctx.arg(0);
            let algo = ctx.vm.heap.get_string(algo_id).unwrap_or("").to_string();
            if pbkdf2_hmac_algo(&algo).is_none() {
                return Some(Err(no_such_algorithm(&algo)));
            }

            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("algorithm".to_string(), algo_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljavax/crypto/SecretKeyFactory;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("javax/crypto/SecretKeyFactory", "generateSecret") => {
            let this_id = ctx.this();
            let spec_id = ctx.arg(1);
            let algo_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("algorithm").copied().unwrap_or(0),
                _ => 0,
            };

            let algo = ctx.vm.heap.get_string(algo_id).unwrap_or("").to_string();
            let hmac_algo = match pbkdf2_hmac_algo(&algo) {
                Some(a) => a,
                None => return Some(Err(no_such_algorithm(&algo))),
            };

            let (password_id, salt_id, iterations, key_length) = match ctx.vm.heap.get(spec_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("password").copied().unwrap_or(0),
                    fields.get("salt").copied().unwrap_or(0),
                    fields.get("iterationCount").copied().unwrap_or(0),
                    fields.get("keyLength").copied().unwrap_or(0),
                ),
                _ => (0, 0, 0, 0),
            };

            let password: Vec<u8> = match ctx.vm.heap.get(password_id) {
                Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => c.iter().map(|&ch| ch as u8).collect(),
                _ => return Some(Err("java.security.spec.InvalidKeySpecException: not a PBEKeySpec".to_string())),
            };

            let salt = get_array_slice(ctx.vm, salt_id, 0, None);
            if salt.is_empty() || iterations == 0 {
                return Some(Err("java.security.spec.InvalidKeySpecException: salt and iteration count required".to_string()));
            }

            let key_bits = if key_length == 0 { 256 } else { key_length };
            if key_bits % 8 != 0 || key_bits > 16384 {
                return Some(Err("java.security.spec.InvalidKeySpecException: invalid key length".to_string()));
            }

            let derived = match pbkdf2(hmac_algo, &password, &salt, iterations, (key_bits / 8) as usize) {
                Ok(d) => d,
                Err(e) => return Some(Err(e)),
            };

            let key_arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(to_i8_vec(&derived)),
            });
            let mut spec_fields = crate::fast_hash::FastHashMap::default();
            spec_fields.insert("keyBytes".to_string(), key_arr_id);
            spec_fields.insert("algorithm".to_string(), algo_id);
            let key_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljavax/crypto/spec/SecretKeySpec;"),
                fields: spec_fields.into(),
            });
            Some(Ok(Some(key_id as u64)))
        }

        ("javax/crypto/spec/PBEKeySpec", "<init>") => {
            let this_id = ctx.this();
            let mut fields = crate::fast_hash::FastHashMap::default();
            if ctx.args.len() >= 2 {
                fields.insert("password".to_string(), ctx.arg(1));
            }

            if ctx.args.len() >= 5 {
                fields.insert("salt".to_string(), ctx.arg(2));
                fields.insert("iterationCount".to_string(), ctx.arg(3));
                fields.insert("keyLength".to_string(), ctx.arg(4));
            }
            if let Some(DalvikObject::Instance { fields: f, .. }) = ctx.vm.heap.get_mut(this_id) {
                *f = fields.into();
            }

            Some(Ok(None))
        }

        ("javax/crypto/spec/PBEKeySpec", "getPassword") => {
            let this_id = ctx.this();
            let p_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("password").copied().unwrap_or(0),
                _ => 0,
            };

            Some(Ok(Some(p_id as u64)))
        }

        ("javax/crypto/spec/PBEKeySpec", "getSalt") => {
            let this_id = ctx.this();
            let s_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("salt").copied().unwrap_or(0),
                _ => 0,
            };

            Some(Ok(Some(s_id as u64)))
        }

        ("javax/crypto/spec/PBEKeySpec", "getIterationCount") => {
            let this_id = ctx.this();
            let count = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("iterationCount").copied().unwrap_or(0),
                _ => 0,
            };

            Some(Ok(Some(count as u64)))
        }

        ("javax/crypto/spec/PBEKeySpec", "getKeyLength") => {
            let this_id = ctx.this();
            let len = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("keyLength").copied().unwrap_or(0),
                _ => 0,
            };

            Some(Ok(Some(len as u64)))
        }

        ("javax/crypto/spec/PBEKeySpec", "clearPassword") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let p_id = fields.get("password").copied().unwrap_or(0);
                if let Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) = ctx.vm.heap.get_mut(p_id) {
                    for ch in c.iter_mut() {
                        *ch = 0;
                    }
                }
            }

            Some(Ok(None))
        }

        ("javax/crypto/spec/DESKeySpec", "<init>") | ("javax/crypto/spec/DESedeKeySpec", "<init>") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("keyBytes".to_string(), key_id);
            }

            Some(Ok(None))
        }

        ("javax/crypto/spec/DESKeySpec", "getKey") | ("javax/crypto/spec/DESedeKeySpec", "getKey") => {
            let this_id = ctx.this();
            let key_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("keyBytes").copied().unwrap_or(0),
                _ => 0,
            };

            Some(Ok(Some(key_id as u64)))
        }

        ("java/security/Provider", "<init>") => Some(Ok(None)),
        ("java/security/Provider", "put")
        | ("java/security/Provider", "putAll")
        | ("java/security/Provider", "get")
        | ("java/security/Provider", "getOrDefault")
        | ("java/security/Provider", "containsKey")
        | ("java/security/Provider", "remove")
        | ("java/security/Provider", "size")
        | ("java/security/Provider", "keySet")
        | ("java/security/Provider", "values")
        | ("java/security/Provider", "isEmpty")
        | ("java/security/Provider", "clear") => {
            crate::native::util::invoke(ctx, 0)
        }

        ("java/security/AccessController", "doPrivileged") => {
            let action_id = ctx.arg(0);
            if action_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            match crate::interp::invoke_instance_method(ctx.vm, action_id, "run", &[]) {
                Ok(val) => Some(ctx.ok_val(val)),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/security/Security", "addProvider") | ("java/security/Security", "insertProviderAt") => {
            Some(Ok(Some(1)))
        }

        _ => None,
    }
}

fn aes_encrypt_block(key: &[u8], block: &mut [u8; 16]) -> Result<(), String> {
    use aes::cipher::{Array, BlockCipherEncrypt, KeyInit};
    let mut ga = Array::from(*block);
    match key.len() {
        16 => aes::Aes128::new_from_slice(key).map_err(|e| e.to_string())?.encrypt_block(&mut ga),
        24 => aes::Aes192::new_from_slice(key).map_err(|e| e.to_string())?.encrypt_block(&mut ga),
        32 => aes::Aes256::new_from_slice(key).map_err(|e| e.to_string())?.encrypt_block(&mut ga),
        _ => return Err("java.security.InvalidKeyException: Invalid key length".to_string()),
    }
    block.copy_from_slice(&ga);

    Ok(())
}

fn aes_decrypt_block(key: &[u8], block: &mut [u8; 16]) -> Result<(), String> {
    use aes::cipher::{Array, BlockCipherDecrypt, KeyInit};
    let mut ga = Array::from(*block);
    match key.len() {
        16 => aes::Aes128::new_from_slice(key).map_err(|e| e.to_string())?.decrypt_block(&mut ga),
        24 => aes::Aes192::new_from_slice(key).map_err(|e| e.to_string())?.decrypt_block(&mut ga),
        32 => aes::Aes256::new_from_slice(key).map_err(|e| e.to_string())?.decrypt_block(&mut ga),
        _ => return Err("java.security.InvalidKeyException: Invalid key length".to_string()),
    }
    block.copy_from_slice(&ga);

    Ok(())
}

fn pkcs7_pad(data: &[u8], block_size: usize) -> Vec<u8> {
    let pad_len = block_size - (data.len() % block_size);
    let mut out = Vec::with_capacity(data.len() + pad_len);
    out.extend_from_slice(data);
    out.resize(data.len() + pad_len, pad_len as u8);
    out
}

fn pkcs7_unpad(data: &[u8], block_size: usize) -> Result<Vec<u8>, String> {
    if data.is_empty() || data.len() % block_size != 0 {
        return Err("javax.crypto.IllegalBlockSizeException: Input length not multiple of block size".to_string());
    }
    let pad_len = *data.last().unwrap() as usize;
    if pad_len == 0 || pad_len > block_size || pad_len > data.len() {
        return Err("javax.crypto.BadPaddingException: Invalid padding".to_string());
    }

    for &b in &data[data.len() - pad_len..] {
        if b as usize != pad_len {
            return Err("javax.crypto.BadPaddingException: Invalid padding bytes".to_string());
        }
    }
    Ok(data[..data.len() - pad_len].to_vec())
}

fn aes_encrypt_ecb(key: &[u8], data: &[u8], pad: bool) -> Result<Vec<u8>, String> {
    let input = if pad {
        pkcs7_pad(data, 16)
    } else {
        if data.len() % 16 != 0 {
            return Err("javax.crypto.IllegalBlockSizeException: Input length not multiple of 16 bytes".to_string());
        }

        data.to_vec()
    };
    let mut out = Vec::with_capacity(input.len());
    for chunk in input.chunks_exact(16) {
        let mut b = [0u8; 16];
        b.copy_from_slice(chunk);
        aes_encrypt_block(key, &mut b)?;
        out.extend_from_slice(&b);
    }

    Ok(out)
}

fn aes_decrypt_ecb(key: &[u8], data: &[u8], pad: bool) -> Result<Vec<u8>, String> {
    if data.len() % 16 != 0 {
        return Err("javax.crypto.IllegalBlockSizeException: Input length not multiple of 16 bytes".to_string());
    }
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks_exact(16) {
        let mut b = [0u8; 16];
        b.copy_from_slice(chunk);
        aes_decrypt_block(key, &mut b)?;
        out.extend_from_slice(&b);
    }

    if pad {
        pkcs7_unpad(&out, 16)
    } else {
        Ok(out)
    }
}

fn aes_encrypt_cbc(key: &[u8], iv: &[u8; 16], data: &[u8], pad: bool) -> Result<Vec<u8>, String> {
    let input = if pad {
        pkcs7_pad(data, 16)
    } else {
        if data.len() % 16 != 0 {
            return Err("javax.crypto.IllegalBlockSizeException: Input length not multiple of 16 bytes".to_string());
        }

        data.to_vec()
    };
    let mut out = Vec::with_capacity(input.len());
    let mut prev = *iv;
    for chunk in input.chunks_exact(16) {
        let mut b = [0u8; 16];

        for i in 0..16 {
            b[i] = chunk[i] ^ prev[i];
        }
        aes_encrypt_block(key, &mut b)?;
        prev = b;
        out.extend_from_slice(&b);
    }

    Ok(out)
}

fn aes_decrypt_cbc(key: &[u8], iv: &[u8; 16], data: &[u8], pad: bool) -> Result<Vec<u8>, String> {
    if data.len() % 16 != 0 {
        return Err("javax.crypto.IllegalBlockSizeException: Input length not multiple of 16 bytes".to_string());
    }
    let mut out = Vec::with_capacity(data.len());
    let mut prev = *iv;

    for chunk in data.chunks_exact(16) {
        let mut c = [0u8; 16];
        c.copy_from_slice(chunk);
        let mut p = c;
        aes_decrypt_block(key, &mut p)?;
        let mut b = [0u8; 16];

        for i in 0..16 {
            b[i] = p[i] ^ prev[i];
        }
        prev = c;
        out.extend_from_slice(&b);
    }

    if pad {
        pkcs7_unpad(&out, 16)
    } else {
        Ok(out)
    }
}

fn digest_length(algo: &str) -> usize {
    match algo.to_ascii_uppercase().as_str() {
        "MD5" => 16,
        "SHA-1" | "SHA1" | "SHA" => 20,
        "SHA-224" | "SHA224" => 28,
        "SHA-256" | "SHA256" => 32,
        "SHA-384" | "SHA384" => 48,
        "SHA-512" | "SHA512" => 64,
        _ => 0,
    }
}

struct SrState {
    state: Option<Vec<u8>>,
    remainder: Vec<u8>,
    rem_count: usize,
}

fn sr_load(vm: &crate::vm::Vm, id: u32) -> SrState {
    let mut out = SrState {
        state: None,
        remainder: Vec::new(),
        rem_count: 0,
    };

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(id) {
        if let Some(&state_id) = fields.get("sr_state") {
            if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get(state_id) {
                out.state = Some(to_u8_vec(b));
            }
        }

        if let Some(&rem_id) = fields.get("sr_rem") {
            if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get(rem_id) {
                out.remainder = to_u8_vec(b);
            }
        }
        out.rem_count = fields.get("sr_rem_count").copied().unwrap_or(0) as usize;
    }

    out
}

fn sr_store(vm: &mut crate::vm::Vm, id: u32, st: &SrState) {
    let state_id = match &st.state {
        Some(bytes) => vm.heap.alloc(DalvikObject::Array {
            element_type: crate::vm::intern_class_name("B"),
            data: ArrayData::Byte(to_i8_vec(bytes)),
        }),
        None => 0,
    };

    let rem_id = if st.remainder.is_empty() {
        0
    } else {
        vm.heap.alloc(DalvikObject::Array {
            element_type: crate::vm::intern_class_name("B"),
            data: ArrayData::Byte(to_i8_vec(&st.remainder)),
        })
    };

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id) {
        fields.insert("sr_state".to_string(), state_id);
        fields.insert("sr_rem".to_string(), rem_id);
        fields.insert("sr_rem_count".to_string(), st.rem_count as u32);
    }
}

fn sr_uses_os_rng(vm: &crate::vm::Vm, id: u32) -> bool {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let algo = fields
                .get("algorithm")
                .and_then(|&aid| vm.heap.get_string(aid))
                .unwrap_or("SHA1PRNG");
            !algo.eq_ignore_ascii_case("SHA1PRNG")
        }
        _ => false,
    }
}

fn sr_update_state(state: &mut [u8], output: &[u8]) {
    let mut last: i32 = 1;
    let mut zf = false;
    for i in 0..state.len() {
        let v = state[i] as i8 as i32 + output[i] as i8 as i32 + last;
        let t = v as u8;
        zf |= state[i] != t;
        state[i] = t;
        last = v >> 8;
    }

    if !zf {
        state[0] = state[0].wrapping_add(1);
    }
}

fn sr_engine_set_seed(st: &mut SrState, seed: &[u8]) {
    let new_state = match &st.state {
        Some(cur) => {
            let mut data = cur.clone();
            data.extend_from_slice(seed);
            sha1::Sha1::digest(&data).to_vec()
        }
        None => sha1::Sha1::digest(seed).to_vec(),
    };

    st.state = Some(new_state);
    st.remainder = Vec::new();
    st.rem_count = 0;
}

fn sr_engine_next_bytes(st: &mut SrState, n: usize) -> Result<Vec<u8>, String> {
    if st.state.is_none() {
        let entropy = crate::crypto::os_random_bytes(20)?;
        st.state = Some(sha1::Sha1::digest(&entropy).to_vec());
    }
    let mut result: Vec<u8> = Vec::with_capacity(n);
    let r = st.rem_count;

    if r > 0 && st.remainder.len() >= r {
        let todo = n.min(20usize.saturating_sub(r)).min(st.remainder.len() - r);
        result.extend_from_slice(&st.remainder[r..r + todo]);
        st.rem_count += todo;
    }
    while result.len() < n {
        let cur_state = st.state.clone().unwrap_or_default();
        let output = sha1::Sha1::digest(&cur_state).to_vec();
        let mut new_state = cur_state;
        sr_update_state(&mut new_state, &output);
        st.state = Some(new_state);
        let todo = (n - result.len()).min(20);
        result.extend_from_slice(&output[..todo]);
        st.remainder = output;
        st.rem_count = todo % 20;
    }

    Ok(result)
}

fn sr_next_bits(vm: &mut crate::vm::Vm, id: u32, bits: u32) -> Result<u32, String> {
    let num_bytes = ((bits + 7) / 8) as usize;
    let bytes = if sr_uses_os_rng(vm, id) {
        crate::crypto::os_random_bytes(num_bytes)?
    } else {
        let mut st = sr_load(vm, id);
        let bytes = sr_engine_next_bytes(&mut st, num_bytes)?;
        sr_store(vm, id, &st);
        bytes
    };
    let mut next: u64 = 0;

    for &b in &bytes {
        next = (next << 8) | b as u64;
    }
    let excess = num_bytes * 8 - bits as usize;
    if excess > 0 {
        Ok((next >> excess) as u32)
    } else {
        Ok(next as u32)
    }
}

fn no_such_algorithm(algo: &str) -> String {
    format!("java.security.NoSuchAlgorithmException: {algo} not available")
}

fn is_supported_digest_algo(algo: &str) -> bool {
    matches!(
        algo.to_ascii_uppercase().as_str(),
        "MD5" | "SHA-1" | "SHA1" | "SHA" | "SHA-224" | "SHA224" | "SHA-256" | "SHA256" | "SHA-384" | "SHA384" | "SHA-512" | "SHA512"
    )
}

fn is_supported_mac_algo(algo: &str) -> bool {
    matches!(
        algo.to_ascii_uppercase().replace('-', "").as_str(),
        "HMACMD5" | "HMACSHA1" | "HMACSHA224" | "HMACSHA256" | "HMACSHA384" | "HMACSHA512"
    )
}

fn is_supported_signature_algo(algo: &str) -> bool {
    matches!(
        algo.to_ascii_uppercase().replace('-', "").as_str(),
        "SHA1WITHRSA" | "SHA256WITHRSA" | "SHA384WITHRSA" | "SHA512WITHRSA"
    )
}

fn is_supported_securerandom_algo(algo: &str) -> bool {
    matches!(
        algo.to_ascii_uppercase().as_str(),
        "SHA1PRNG" | "NATIVEPRNG" | "NATIVEPRNGBLOCKING" | "NATIVEPRNGNONBLOCKING" | "DRBG" | "WINDOWS-PRNG"
    )
}

fn is_supported_keygenerator_algo(algo: &str) -> bool {
    is_supported_mac_algo(algo)
        || matches!(
            algo.to_ascii_uppercase().as_str(),
            "AES" | "DES" | "DESEDE" | "ARCFOUR" | "CHACHA20" | "BLOWFISH"
        )
}

fn keygenerator_byte_count(algo: &str, keysize: u32) -> Result<usize, String> {
    let upper = algo.to_ascii_uppercase();
    let default_bits = match upper.as_str() {
        "AES" => 128,
        "DES" => 56,
        "DESEDE" => 168,
        "ARCFOUR" => 128,
        "CHACHA20" => 256,
        "BLOWFISH" => 128,
        _ if is_supported_mac_algo(algo) => 256,
        _ => return Err(no_such_algorithm(algo)),
    };

    let bits = if keysize == 0 { default_bits } else { keysize };
    let valid = match upper.as_str() {
        "AES" => matches!(bits, 128 | 192 | 256),
        "DES" => bits == 56,
        "DESEDE" => matches!(bits, 112 | 168),
        "CHACHA20" => bits == 256,
        _ => bits % 8 == 0 && (8..=16384).contains(&bits),
    };

    if !valid {
        return Err(format!("java.security.InvalidParameterException: invalid key size {bits} for {algo}"));
    }

    let encoded_bytes = match upper.as_str() {
        "DES" => 8,
        "DESEDE" if bits == 112 => 16,
        "DESEDE" => 24,
        _ => (bits / 8) as usize,
    };

    Ok(encoded_bytes)
}

fn pbkdf2_hmac_algo(algo: &str) -> Option<&'static str> {
    match algo.to_ascii_uppercase().as_str() {
        "PBKDF2WITHHMACSHA1" => Some("HmacSHA1"),
        "PBKDF2WITHHMACSHA224" => Some("HmacSHA224"),
        "PBKDF2WITHHMACSHA256" => Some("HmacSHA256"),
        "PBKDF2WITHHMACSHA384" => Some("HmacSHA384"),
        "PBKDF2WITHHMACSHA512" => Some("HmacSHA512"),
        _ => None,
    }
}

fn pbkdf2(hmac_algo: &str, password: &[u8], salt: &[u8], iterations: u32, dk_len: usize) -> Result<Vec<u8>, String> {
    let mut derived = Vec::with_capacity(dk_len);
    let mut block_index = 1u32;

    while derived.len() < dk_len {
        let mut first_input = salt.to_vec();
        first_input.extend_from_slice(&block_index.to_be_bytes());
        let mut u = compute_hmac(hmac_algo, password, &first_input)?;
        let mut block = u.clone();

        for _ in 1..iterations {
            u = compute_hmac(hmac_algo, password, &u)?;

            for (dst, src) in block.iter_mut().zip(u.iter()) {
                *dst ^= src;
            }
        }

        derived.extend_from_slice(&block);
        block_index += 1;
    }

    derived.truncate(dk_len);
    Ok(derived)
}

fn cert_info_from_object(vm: &crate::vm::Vm, cert_id: u32) -> Option<crate::crypto::X509CertInfo> {
    let enc_id = match vm.heap.get(cert_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("encoded").copied().unwrap_or(0),
        _ => 0,
    };

    let der = match vm.heap.get(enc_id) {
        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => to_u8_vec(b),
        _ => return None,
    };

    crate::crypto::parse_x509_cert(&der)
}

fn instance_field(vm: &crate::vm::Vm, id: u32, name: &str) -> u32 {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(name).copied().unwrap_or(0),
        _ => 0,
    }
}

fn instance_string_field(vm: &crate::vm::Vm, id: u32, name: &str) -> String {
    let value_id = instance_field(vm, id, name);
    vm.heap.get_string(value_id).unwrap_or("").to_string()
}

fn read_byte_array(vm: &crate::vm::Vm, id: u32) -> Vec<u8> {
    match vm.heap.get(id) {
        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => to_u8_vec(b),
        _ => Vec::new(),
    }
}

fn write_byte_array(vm: &mut crate::vm::Vm, id: u32, bytes: &[u8]) {
    if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get_mut(id) {
        *b = to_i8_vec(bytes);
    }
}

fn alloc_byte_array(vm: &mut crate::vm::Vm, bytes: &[u8]) -> u32 {
    vm.heap.alloc(DalvikObject::Array {
        element_type: crate::vm::intern_class_name("B"),
        data: ArrayData::Byte(to_i8_vec(bytes)),
    })
}

// ByteBuffer argument: remaining bytes, position advanced to limit, the
// same contract MessageDigest.update(ByteBuffer) already implements.
fn take_byte_buffer_bytes(vm: &mut crate::vm::Vm, id: u32) -> Option<Vec<u8>> {
    let (arr_id, offset, position, limit) = match vm.heap.get(id) {
        Some(DalvikObject::Instance { class_name, fields }) if &**class_name == "Ljava/nio/ByteBuffer;" => (
            fields.get("_array").copied().unwrap_or(0),
            fields.get("_offset").copied().unwrap_or(0) as usize,
            fields.get("_position").copied().unwrap_or(0) as usize,
            fields.get("_limit").copied().unwrap_or(0) as usize,
        ),
        _ => return None,
    };

    let bytes = match vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
            let start = offset + position;
            let end = (start + limit.saturating_sub(position)).min(b.len());

            if start < b.len() {
                b[start..end].iter().map(|&x| x as u8).collect()
            } else {
                Vec::new()
            }
        }
        _ => Vec::new(),
    };

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id) {
        fields.insert("_position".to_string(), limit as u32);
    }

    Some(bytes)
}

fn mac_digest_algo(algo: &str) -> Option<&'static str> {
    match algo.to_ascii_uppercase().replace('-', "").as_str() {
        "HMACMD5" => Some("MD5"),
        "HMACSHA1" => Some("SHA-1"),
        "HMACSHA224" => Some("SHA-224"),
        "HMACSHA256" => Some("SHA-256"),
        "HMACSHA384" => Some("SHA-384"),
        "HMACSHA512" => Some("SHA-512"),
        _ => None,
    }
}

// HMAC pads for a digest algorithm. A key longer than the block size is
// hashed first, per RFC 2104; the hmac crate one-shot path used by
// PBKDF2 does the same, and the two must agree.
fn hmac_pads(digest_algo: &str, key: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
    let block_size = digest_state::DigestState::fresh(digest_algo)?.block_size();
    let mut key_block = if key.len() > block_size {
        let mut state = digest_state::DigestState::fresh(digest_algo)?;
        state.update(key);
        state.finalize()
    } else {
        key.to_vec()
    };
    key_block.resize(block_size, 0);

    let ipad = key_block.iter().map(|&b| b ^ 0x36).collect();
    let opad = key_block.iter().map(|&b| b ^ 0x5c).collect();
    Ok((ipad, opad))
}

// Serialized inner-hash state of a just-initialized Mac: the bounded
// DigestState after absorbing the ipad block. Storing this in the Mac
// buffer field replaces buffering every update() byte until doFinal.
fn mac_fresh_state(algo: &str, key: &[u8]) -> Result<Vec<u8>, String> {
    let digest_algo = mac_digest_algo(algo).ok_or_else(|| no_such_algorithm(algo))?;
    let (ipad, _) = hmac_pads(digest_algo, key)?;
    let mut state = digest_state::DigestState::fresh(digest_algo)?;
    state.update(&ipad);

    let mut serialized = Vec::new();
    state.store(&mut serialized);
    Ok(serialized)
}

fn compute_hmac(algo: &str, key: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    use hmac::{Hmac, Mac};

    macro_rules! hmac_with {
        ($digest:ty) => {{
            let mut mac = Hmac::<$digest>::new_from_slice(key)
                .map_err(|_| "java.security.InvalidKeyException: invalid HMAC key".to_string())?;
            mac.update(data);
            mac.finalize().into_bytes().to_vec()
        }};
    }

    let result = match algo.to_ascii_uppercase().replace('-', "").as_str() {
        "HMACSHA512" => hmac_with!(sha2::Sha512),
        "HMACSHA384" => hmac_with!(sha2::Sha384),
        "HMACSHA224" => hmac_with!(sha2::Sha224),
        "HMACSHA256" => hmac_with!(sha2::Sha256),
        "HMACSHA1" => hmac_with!(sha1::Sha1),
        "HMACMD5" => hmac_with!(md5::Md5),
        _ => return Err(no_such_algorithm(algo)),
    };

    Ok(result)
}

struct Transformation {
    mode: String,
    padding: String,
}

fn validate_cipher_transformation(t: &str) -> Result<Transformation, String> {
    let parts: Vec<&str> = t.split('/').collect();
    if parts.len() > 3 || parts.iter().any(|part| part.is_empty()) {
        return Err(no_such_algorithm(t));
    }

    let algorithm = parts[0];
    if !algorithm.eq_ignore_ascii_case("AES") {
        return Err(no_such_algorithm(t));
    }

    let mode = parts.get(1).copied().unwrap_or("ECB").to_ascii_uppercase();
    if mode != "ECB" && mode != "CBC" {
        return Err(no_such_algorithm(t));
    }

    let padding = parts.get(2).copied().unwrap_or("PKCS5Padding").to_string();
    if !padding.eq_ignore_ascii_case("PKCS5Padding")
        && !padding.eq_ignore_ascii_case("PKCS7Padding")
        && !padding.eq_ignore_ascii_case("NoPadding")
    {
        return Err(format!("javax.crypto.NoSuchPaddingException: {padding}"));
    }

    Ok(Transformation { mode, padding })
}

fn extract_key_bytes(heap: &crate::vm::Heap, key_id: u32) -> Vec<u8> {
    if let Some(obj) = heap.get(key_id) {
        match obj {
            DalvikObject::Array { data: ArrayData::Byte(b), .. } => {
                b.iter().map(|&x| x as u8).collect()
            }
            DalvikObject::Instance { fields, .. } => {
                let bytes_id = fields.get("keyBytes")
                    .or_else(|| fields.get("encoded"))
                    .or_else(|| fields.get("key"))
                    .copied()
                    .unwrap_or(0);
                if bytes_id != 0 {
                    if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = heap.get(bytes_id) {
                        return b.iter().map(|&x| x as u8).collect();
                    }
                }

                Vec::new()
            }
            _ => Vec::new(),
        }
    } else {
        Vec::new()
    }
}

fn extract_iv_bytes(heap: &crate::vm::Heap, iv_spec_id: u32) -> Vec<u8> {
    if let Some(obj) = heap.get(iv_spec_id) {
        match obj {
            DalvikObject::Array { data: ArrayData::Byte(b), .. } => {
                b.iter().map(|&x| x as u8).collect()
            }
            DalvikObject::Instance { fields, .. } => {
                let iv_id = fields.get("iv").copied().unwrap_or(0);

                if iv_id != 0 {
                    if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = heap.get(iv_id) {
                        return b.iter().map(|&x| x as u8).collect();
                    }
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    } else {
        Vec::new()
    }
}

fn get_array_slice(vm: &crate::vm::Vm, arr_id: u32, off: usize, len: Option<usize>) -> Vec<u8> {
    if arr_id == 0 {
        return Vec::new();
    }
    match vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
            let total = b.len();

            if off >= total {
                Vec::new()
            } else {
                let count = len.unwrap_or(total - off).min(total - off);
                b[off..off + count].iter().map(|&x| x as u8).collect()
            }
        }
        _ => Vec::new(),
    }
}

struct UpdateArgs {
    input_bytes: Vec<u8>,
    output_array_id: Option<u32>,
}

fn unpack_update_args(ctx: &NativeContext) -> UpdateArgs {
    let (input_bytes, output_array_id) = match ctx.args.len() {
        1 => (Vec::new(), None),
        2 => {
            let in_id = ctx.arg(1);
            (get_array_slice(ctx.vm, in_id, 0, None), None)
        }
        3 => {
            let in_id = ctx.arg(1);
            (get_array_slice(ctx.vm, in_id, 0, None), None)
        }
        4 => {
            let in_id = ctx.arg(1);
            let in_off = ctx.arg_i32(2).max(0) as usize;
            let in_len = ctx.arg_i32(3).max(0) as usize;
            (get_array_slice(ctx.vm, in_id, in_off, Some(in_len)), None)
        }

        5 => {
            let in_id = ctx.arg(1);
            let in_off = ctx.arg_i32(2).max(0) as usize;
            let in_len = ctx.arg_i32(3).max(0) as usize;
            let out_id = ctx.arg(4);
            (get_array_slice(ctx.vm, in_id, in_off, Some(in_len)), Some(out_id))
        }
        _ => {
            let in_id = ctx.arg(1);
            let in_off = ctx.arg_i32(2).max(0) as usize;
            let in_len = ctx.arg_i32(3).max(0) as usize;
            let out_id = ctx.arg(4);
            (get_array_slice(ctx.vm, in_id, in_off, Some(in_len)), Some(out_id))
        }
    };

    UpdateArgs {
        input_bytes,
        output_array_id,
    }
}

struct DoFinalArgs {
    input_bytes: Vec<u8>,
    output_array_id: Option<u32>,
    output_offset: usize,
}

fn unpack_do_final_args(ctx: &NativeContext) -> DoFinalArgs {
    let (input_bytes, output_array_id, output_offset) = match ctx.args.len() {
        1 => (Vec::new(), None, 0),
        2 => {
            let in_id = ctx.arg(1);
            (get_array_slice(ctx.vm, in_id, 0, None), None, 0)
        }
        3 => {
            let out_id = ctx.arg(1);
            let out_off = ctx.arg_i32(2).max(0) as usize;
            (Vec::new(), Some(out_id), out_off)
        }
        4 => {
            let in_id = ctx.arg(1);
            let in_off = ctx.arg_i32(2).max(0) as usize;
            let in_len = ctx.arg_i32(3).max(0) as usize;
            (get_array_slice(ctx.vm, in_id, in_off, Some(in_len)), None, 0)
        }

        5 => {
            let in_id = ctx.arg(1);
            let in_off = ctx.arg_i32(2).max(0) as usize;
            let in_len = ctx.arg_i32(3).max(0) as usize;
            let out_id = ctx.arg(4);
            (get_array_slice(ctx.vm, in_id, in_off, Some(in_len)), Some(out_id), 0)
        }
        _ => {
            let in_id = ctx.arg(1);
            let in_off = ctx.arg_i32(2).max(0) as usize;
            let in_len = ctx.arg_i32(3).max(0) as usize;
            let out_id = ctx.arg(4);
            let out_off = ctx.arg_i32(5).max(0) as usize;
            (get_array_slice(ctx.vm, in_id, in_off, Some(in_len)), Some(out_id), out_off)
        }
    };

    DoFinalArgs {
        input_bytes,
        output_array_id,
        output_offset,
    }
}
