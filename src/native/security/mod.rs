use sha2::Digest;
use rsa::pkcs1::DecodeRsaPublicKey;
use rsa::pkcs8::DecodePublicKey;
use rsa::traits::PublicKeyParts;

use crate::vm::{ArrayData, DalvikObject, NativeResource};
use super::common::{to_i8_vec, to_u8_vec};
use super::context::NativeContext;

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    let clean = crate::native::common::clean_class_name(ctx.class);
    match (clean, ctx.method) {
        ("java/security/KeyFactory", "getInstance") => {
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
            let alg_id = ctx.arg(1);
            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("algorithm".to_string(), alg_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/security/Signature;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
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

            let alg = ctx.vm.heap.get_string(alg_id).unwrap_or("SHA256withRSA");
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

            let sig_bytes = match crate::crypto::sign_rsa_pkcs1v15(&key_der, &data, alg) {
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

            let alg = ctx.vm.heap.get_string(alg_id).unwrap_or("SHA256withRSA");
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

            let verified = crate::crypto::verify_rsa_pkcs1v15(&pubkey_der, &data, sig_slice, alg).unwrap_or(false);
            Some(Ok(Some(if verified { 1 } else { 0 })))
        }

        ("java/security/cert/CertificateFactory", "getInstance") => {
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
            let cert_id = crate::crypto::alloc_x509_from_stream(ctx.vm, in_id);
            Some(Ok(Some(cert_id as u64)))
        }

        ("java/security/cert/CertificateFactory", "generateCertificates") => {
            let in_id = ctx.arg(1);
            let cert_id = crate::crypto::alloc_x509_from_stream(ctx.vm, in_id);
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

            let id = if alg_id != 0 {
                alg_id
            } else {
                ctx.vm.heap.alloc_string("SHA256withRSA")
            };
            Some(Ok(Some(id as u64)))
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
            let algo_id = ctx.this();
            let algo = ctx.vm.heap.get_string(algo_id).unwrap_or("SHA-256").to_string();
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
            let arg1 = ctx.arg(1);
            let bytes_to_add: Vec<u8> = match ctx.vm.heap.get(arg1) {
                Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => {
                    if ctx.args.len() >= 4 {
                        let off = ctx.arg(2) as usize;
                        let len = ctx.arg(3) as usize;
                        let end = (off + len).min(bytes.len());

                        if off < bytes.len() {
                            bytes[off..end].iter().map(|&x| x as u8).collect()
                        } else {
                            Vec::new()
                        }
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
                    } else {
                        Vec::new()
                    }
                }
            };

            if let Some(DalvikObject::Native(NativeResource::Hasher(_, buffer))) = ctx.vm.heap.get_mut(this_id) {
                buffer.extend_from_slice(&bytes_to_add);
            }
            Some(Ok(None))
        }

        ("java/security/MessageDigest", "digest") => {
            let this_id = ctx.this();
            if ctx.args.len() == 2 {
                let arr_id = ctx.args[1];
                if let Some(DalvikObject::Array {
                    data: ArrayData::Byte(bytes),
                    ..
                }) = ctx.vm.heap.get(arr_id)
                {
                    let u8_bytes = to_u8_vec(bytes);

                    if let Some(DalvikObject::Native(NativeResource::Hasher(_, buffer))) =
                        ctx.vm.heap.get_mut(this_id)
                    {
                        buffer.extend_from_slice(&u8_bytes);
                    }
                }
            }

            let result_bytes = match ctx.vm.heap.get_mut(this_id) {
                Some(DalvikObject::Native(NativeResource::Hasher(algo, buffer))) => {
                    let digest = hash_data(algo, buffer);
                    buffer.clear();
                    digest
                }
                _ => Vec::new(),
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
                    let to_copy = len.min(result_bytes.len());

                    for i in 0..to_copy {
                        if off + i < dst.len() {
                            dst[off + i] = result_bytes[i] as i8;
                        }
                    }
                    return Some(Ok(Some(to_copy as u64)));
                }

                return Some(Ok(Some(0)));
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
            let algo = ctx.vm.heap.get_string(ctx.arg(0)).unwrap_or("SHA1PRNG").to_string();
            let algo_id = ctx.vm.heap.alloc_string(&algo);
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
            let seed_bytes = if ctx.sig.unwrap_or("").contains("[B") {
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
            if ctx.sig.unwrap_or("").contains("[B") {
                let seed = match ctx.vm.heap.get(ctx.arg(1)) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => to_u8_vec(b),
                    _ => Vec::new(),
                };

                let mut st = sr_load(ctx.vm, this_id);
                sr_engine_set_seed(&mut st, &seed);
                sr_store(ctx.vm, this_id, &st);
            } else {
                let seed = ctx.arg_u64(1);
                if seed != 0 {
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

            let mut st = sr_load(ctx.vm, this_id);
            let bytes = sr_engine_next_bytes(&mut st, len);
            sr_store(ctx.vm, this_id, &st);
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

                let mut r = sr_next_bits(ctx.vm, this_id, 31) as i32;
                if (bound & (bound - 1)) == 0 {
                    r = ((bound as i64 * r as i64) >> 31) as i32;
                } else {
                    let mut u = r;
                    loop {
                        r = u % bound;

                        if u.wrapping_sub(r).wrapping_add(bound - 1) >= 0 {
                            break;
                        }
                        u = sr_next_bits(ctx.vm, this_id, 31) as i32;
                    }
                }

                r as u32
            } else {
                sr_next_bits(ctx.vm, this_id, 32)
            };
            Some(Ok(Some(val as u64)))
        }

        ("java/security/SecureRandom", "nextLong") => {
            let this_id = ctx.this();
            let high = sr_next_bits(ctx.vm, this_id, 32) as i32 as i64;
            let low = sr_next_bits(ctx.vm, this_id, 32) as i32 as i64;
            Some(Ok(Some(((high << 32) + low) as u64)))
        }

        ("java/security/SecureRandom", "nextDouble") => {
            let this_id = ctx.this();
            let high = sr_next_bits(ctx.vm, this_id, 26) as u64;
            let low = sr_next_bits(ctx.vm, this_id, 27) as u64;
            let d = ((high << 27) + low) as f64 / ((1u64 << 53) as f64);
            Some(Ok(Some(d.to_bits())))
        }

        ("java/security/SecureRandom", "nextFloat") => {
            let this_id = ctx.this();
            let n = sr_next_bits(ctx.vm, this_id, 24);
            let f = n as f32 / ((1u32 << 24) as f32);
            Some(Ok(Some(f.to_bits() as u64)))
        }

        ("java/security/SecureRandom", "nextBoolean") => {
            let this_id = ctx.this();
            let b = sr_next_bits(ctx.vm, this_id, 1) != 0;
            Some(ctx.ok_bool(b))
        }

        ("java/security/SecureRandom", "getAlgorithm") => {
            let this_id = ctx.this();
            let algo = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields
                    .get("algorithm")
                    .and_then(|&id| ctx.vm.heap.get_string(id))
                    .unwrap_or("SHA1PRNG")
                    .to_string(),
                _ => "SHA1PRNG".to_string(),
            };

            let id = ctx.vm.heap.alloc_string(&algo);
            Some(Ok(Some(id as u64)))
        }

        ("java/security/SecureRandom", "generateSeed") => {
            let n = ctx.arg_i32(1).max(0) as usize;
            let mut out: Vec<u8> = Vec::new();
            let mut counter = 0u32;
            while out.len() < n {
                let mut material = sr_entropy();
                material.extend_from_slice(&counter.to_le_bytes());
                out.extend_from_slice(&hash_data("SHA-256", &material));
                counter += 1;
            }

            out.truncate(n);
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(to_i8_vec(&out)),
            });
            Some(Ok(Some(arr_id as u64)))
        }

        ("javax/crypto/Cipher", "getInstance") => {
            let trans_id = ctx.arg(0);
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

            let trans_str = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("transformation").and_then(|&id| ctx.vm.heap.get_string(id)).unwrap_or("AES").to_string()
                }
                _ => "AES".to_string(),
            };

            let iv_bytes = if param_id != 0 {
                extract_iv_bytes(&ctx.vm.heap, param_id)
            } else {
                Vec::new()
            };

            let final_iv = if iv_bytes.is_empty() && trans_str.to_ascii_uppercase().contains("CBC") {
                let mut now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
                let mut r = Vec::with_capacity(16);
                for _ in 0..16 {
                    now = now.wrapping_mul(6364136223846793005).wrapping_add(1);
                    r.push((now >> 33) as u8);
                }

                r
            } else {
                iv_bytes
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
                if iv_arr_id != 0 {
                    fields.insert("iv".to_string(), iv_arr_id);
                }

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
                    let t = fields.get("transformation").and_then(|&id| ctx.vm.heap.get_string(id)).unwrap_or("AES").to_string();
                    let m = fields.get("opmode").copied().unwrap_or(1);
                    let k = fields.get("key").copied().unwrap_or(0);
                    let iv = fields.get("iv").copied().unwrap_or(0);
                    let b = fields.get("buffer").copied().unwrap_or(0);
                    (t, m, k, iv, b)
                }
                _ => ("AES".to_string(), 1, 0, 0, 0),
            };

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
            let iv_bytes = extract_iv_bytes(&ctx.vm.heap, iv_id);

            let trans = parse_transformation(&trans_str);
            let is_padded = !trans.padding.eq_ignore_ascii_case("NoPadding");

            let result = if trans.algorithm.to_ascii_uppercase().contains("AES") {
                if key_bytes.len() != 16 && key_bytes.len() != 24 && key_bytes.len() != 32 {
                    return Some(Err("java.security.InvalidKeyException: Invalid AES key length".to_string()));
                }

                if opmode == 1 {
                    if trans.mode.eq_ignore_ascii_case("CBC") {
                        let iv = if iv_bytes.len() >= 16 {
                            let mut a = [0u8; 16];
                            a.copy_from_slice(&iv_bytes[..16]);
                            a
                        } else {
                            [0u8; 16]
                        };

                        match aes_encrypt_cbc(&key_bytes, &iv, &full_input, is_padded) {
                            Ok(r) => r,
                            Err(e) => return Some(Err(e)),
                        }
                    } else {
                        match aes_encrypt_ecb(&key_bytes, &full_input, is_padded) {
                            Ok(r) => r,
                            Err(e) => return Some(Err(e)),
                        }
                    }
                } else {
                    if trans.mode.eq_ignore_ascii_case("CBC") {
                        let iv = if iv_bytes.len() >= 16 {
                            let mut a = [0u8; 16];
                            a.copy_from_slice(&iv_bytes[..16]);
                            a
                        } else {
                            [0u8; 16]
                        };

                        match aes_decrypt_cbc(&key_bytes, &iv, &full_input, is_padded) {
                            Ok(r) => r,
                            Err(e) => return Some(Err(e)),
                        }
                    } else {
                        match aes_decrypt_ecb(&key_bytes, &full_input, is_padded) {
                            Ok(r) => r,
                            Err(e) => return Some(Err(e)),
                        }
                    }
                }
            } else {
                full_input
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
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("key".to_string(), key_id);
                let buf_id = fields.get("buffer").copied().unwrap_or(0);

                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(buf_id) {
                    b.clear();
                }
            }
            Some(Ok(None))
        }

        ("javax/crypto/Mac", "update") => {
            let this_id = ctx.this();
            let new_bytes: Vec<u8> = if ctx.args.len() >= 4 {
                let arr_id = ctx.arg(1);
                let off = ctx.arg_i32(2).max(0) as usize;
                let len = ctx.arg_i32(3).max(0) as usize;
                get_array_slice(ctx.vm, arr_id, off, Some(len))
            } else if ctx.args.len() == 2 {
                let arg1 = ctx.arg(1);

                if let Some(DalvikObject::Array { .. }) = ctx.vm.heap.get(arg1) {
                    get_array_slice(ctx.vm, arg1, 0, None)
                } else {
                    vec![arg1 as u8]
                }
            } else {
                Vec::new()
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let buf_id = fields.get("buffer").copied().unwrap_or(0);
                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(buf_id) {
                    b.extend(to_i8_vec(&new_bytes));
                }
            }

            Some(Ok(None))
        }

        ("javax/crypto/Mac", "doFinal") => {
            let this_id = ctx.this();
            let (algo, key_id, buf_id) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let a = fields.get("algorithm").and_then(|&id| ctx.vm.heap.get_string(id)).unwrap_or("HmacSHA256").to_string();
                    let k = fields.get("key").copied().unwrap_or(0);
                    let b = fields.get("buffer").copied().unwrap_or(0);
                    (a, k, b)
                }
                _ => ("HmacSHA256".to_string(), 0, 0),
            };

            let mut full_input = match ctx.vm.heap.get_mut(buf_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                    let res = to_u8_vec(b);
                    b.clear();
                    res
                }
                _ => Vec::new(),
            };

            let (extra_bytes, out_spec) = if ctx.args.len() == 2 {
                let arg1 = ctx.arg(1);
                (get_array_slice(ctx.vm, arg1, 0, None), None)
            } else if ctx.args.len() >= 3 {
                let out_id = ctx.arg(1);
                let out_off = ctx.arg_i32(2).max(0) as usize;
                (Vec::new(), Some((out_id, out_off)))
            } else {
                (Vec::new(), None)
            };

            full_input.extend_from_slice(&extra_bytes);
            let key_bytes = extract_key_bytes(&ctx.vm.heap, key_id);
            let mac_result = compute_hmac(&algo, &key_bytes, &full_input);

            if let Some((out_id, out_off)) = out_spec {
                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(out_id) {
                    for (i, &byte) in mac_result.iter().enumerate() {
                        if out_off + i < b.len() {
                            b[out_off + i] = byte as i8;
                        }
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
            let algo = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("algorithm").and_then(|&id| ctx.vm.heap.get_string(id)).unwrap_or("HmacSHA256").to_string()
                }
                _ => "HmacSHA256".to_string(),
            };

            let len = match algo.to_ascii_uppercase().as_str() {
                s if s.contains("SHA512") || s.contains("SHA-512") => 64,
                s if s.contains("SHA384") || s.contains("SHA-384") => 48,
                s if s.contains("SHA224") || s.contains("SHA-224") => 28,
                s if s.contains("SHA256") || s.contains("SHA-256") => 32,
                s if s.contains("SHA1") || s.contains("SHA-1") || s.contains("SHA") => 20,
                s if s.contains("MD5") => 16,
                _ => 32,
            };

            Some(Ok(Some(len)))
        }

        ("javax/crypto/Mac", "getAlgorithm") => {
            let this_id = ctx.this();
            let algo_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("algorithm").copied().unwrap_or(0),
                _ => 0,
            };

            Some(Ok(Some(algo_id as u64)))
        }

        ("javax/crypto/Mac", "reset") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let buf_id = fields.get("buffer").copied().unwrap_or(0);
                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(buf_id) {
                    b.clear();
                }
            }

            Some(Ok(None))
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
            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("algorithm".to_string(), algo_id);
            fields.insert("keysize".to_string(), 128);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljavax/crypto/KeyGenerator;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("javax/crypto/KeyGenerator", "init") => {
            let this_id = ctx.this();
            if ctx.args.len() >= 2 {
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
                    let ks = fields.get("keysize").copied().unwrap_or(128);
                    (a, ks)
                }
                _ => (0, 128),
            };

            let byte_count = ((keysize as usize) / 8).max(16);
            let mut now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            let mut key_bytes = Vec::with_capacity(byte_count);
            for _ in 0..byte_count {
                now = now.wrapping_mul(6364136223846793005).wrapping_add(1);
                key_bytes.push((now >> 33) as u8);
            }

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
            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("algorithm".to_string(), algo_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljavax/crypto/SecretKeyFactory;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("javax/crypto/SecretKeyFactory", "generateSecret") => {
            let spec_id = ctx.arg(1);
            Some(Ok(Some(spec_id as u64)))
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
    use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
    let ga = GenericArray::from_mut_slice(block);
    match key.len() {
        16 => aes::Aes128::new_from_slice(key).map_err(|e| e.to_string())?.encrypt_block(ga),
        24 => aes::Aes192::new_from_slice(key).map_err(|e| e.to_string())?.encrypt_block(ga),
        32 => aes::Aes256::new_from_slice(key).map_err(|e| e.to_string())?.encrypt_block(ga),
        _ => return Err("java.security.InvalidKeyException: Invalid key length".to_string()),
    }

    Ok(())
}

fn aes_decrypt_block(key: &[u8], block: &mut [u8; 16]) -> Result<(), String> {
    use aes::cipher::{generic_array::GenericArray, BlockDecrypt, KeyInit};
    let ga = GenericArray::from_mut_slice(block);
    match key.len() {
        16 => aes::Aes128::new_from_slice(key).map_err(|e| e.to_string())?.decrypt_block(ga),
        24 => aes::Aes192::new_from_slice(key).map_err(|e| e.to_string())?.decrypt_block(ga),
        32 => aes::Aes256::new_from_slice(key).map_err(|e| e.to_string())?.decrypt_block(ga),
        _ => return Err("java.security.InvalidKeyException: Invalid key length".to_string()),
    }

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

fn sr_entropy() -> Vec<u8> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    let mut material = Vec::new();
    material.extend_from_slice(&now.to_le_bytes());
    material.extend_from_slice(&pid.to_le_bytes());
    material.extend_from_slice(&(now ^ (pid << 64)).to_le_bytes());
    hash_data("SHA-256", &material)[..20].to_vec()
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
            hash_data("SHA-1", &data)
        }
        None => hash_data("SHA-1", seed),
    };

    st.state = Some(new_state);
    st.remainder = Vec::new();
    st.rem_count = 0;
}

fn sr_engine_next_bytes(st: &mut SrState, n: usize) -> Vec<u8> {
    if st.state.is_none() {
        let entropy = sr_entropy();
        st.state = Some(hash_data("SHA-1", &entropy));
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
        let output = hash_data("SHA-1", &cur_state);
        let mut new_state = cur_state;
        sr_update_state(&mut new_state, &output);
        st.state = Some(new_state);
        let todo = (n - result.len()).min(20);
        result.extend_from_slice(&output[..todo]);
        st.remainder = output;
        st.rem_count = todo % 20;
    }

    result
}

fn sr_next_bits(vm: &mut crate::vm::Vm, id: u32, bits: u32) -> u32 {
    let num_bytes = ((bits + 7) / 8) as usize;
    let mut st = sr_load(vm, id);
    let bytes = sr_engine_next_bytes(&mut st, num_bytes);
    sr_store(vm, id, &st);
    let mut next: u64 = 0;

    for &b in &bytes {
        next = (next << 8) | b as u64;
    }
    let excess = num_bytes * 8 - bits as usize;
    if excess > 0 {
        (next >> excess) as u32
    } else {
        next as u32
    }
}

fn hash_data(algo: &str, data: &[u8]) -> Vec<u8> {
    match algo.to_ascii_uppercase().as_str() {
        "SHA-256" | "SHA256" => sha2::Sha256::digest(data).to_vec(),
        "SHA-1" | "SHA1" | "SHA" => sha1::Sha1::digest(data).to_vec(),
        "MD5" => md5::Md5::digest(data).to_vec(),
        "SHA-512" | "SHA512" => sha2::Sha512::digest(data).to_vec(),
        "SHA-384" | "SHA384" => sha2::Sha384::digest(data).to_vec(),
        "SHA-224" | "SHA224" => sha2::Sha224::digest(data).to_vec(),
        _ => sha2::Sha256::digest(data).to_vec(),
    }
}

fn compute_hmac(algo: &str, key: &[u8], data: &[u8]) -> Vec<u8> {
    use hmac::{Hmac, Mac};
    let algo_upper = algo.to_ascii_uppercase();
    if algo_upper.contains("SHA512") || algo_upper.contains("SHA-512") {
        let mut mac = Hmac::<sha2::Sha512>::new_from_slice(key).unwrap_or_else(|_| Hmac::<sha2::Sha512>::new_from_slice(&[0]).unwrap());
        mac.update(data);
        mac.finalize().into_bytes().to_vec()
    } else if algo_upper.contains("SHA384") || algo_upper.contains("SHA-384") {
        let mut mac = Hmac::<sha2::Sha384>::new_from_slice(key).unwrap_or_else(|_| Hmac::<sha2::Sha384>::new_from_slice(&[0]).unwrap());
        mac.update(data);
        mac.finalize().into_bytes().to_vec()
    } else if algo_upper.contains("SHA224") || algo_upper.contains("SHA-224") {
        let mut mac = Hmac::<sha2::Sha224>::new_from_slice(key).unwrap_or_else(|_| Hmac::<sha2::Sha224>::new_from_slice(&[0]).unwrap());
        mac.update(data);
        mac.finalize().into_bytes().to_vec()
    } else if algo_upper.contains("SHA1") || algo_upper.contains("SHA-1") || algo_upper == "HMACSHA" {
        let mut mac = Hmac::<sha1::Sha1>::new_from_slice(key).unwrap_or_else(|_| Hmac::<sha1::Sha1>::new_from_slice(&[0]).unwrap());
        mac.update(data);
        mac.finalize().into_bytes().to_vec()
    } else if algo_upper.contains("MD5") {
        let mut mac = Hmac::<md5::Md5>::new_from_slice(key).unwrap_or_else(|_| Hmac::<md5::Md5>::new_from_slice(&[0]).unwrap());
        mac.update(data);
        mac.finalize().into_bytes().to_vec()
    } else {
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key).unwrap_or_else(|_| Hmac::<sha2::Sha256>::new_from_slice(&[0]).unwrap());
        mac.update(data);
        mac.finalize().into_bytes().to_vec()
    }
}

struct Transformation {
    algorithm: String,
    mode: String,
    padding: String,
}

fn parse_transformation(t: &str) -> Transformation {
    let parts: Vec<&str> = t.split('/').collect();
    let algorithm = parts.first().copied().unwrap_or("AES").to_string();
    let mode = parts.get(1).copied().unwrap_or("ECB").to_string();
    let padding = parts.get(2).copied().unwrap_or("PKCS5Padding").to_string();
    Transformation {
        algorithm,
        mode,
        padding,
    }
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
