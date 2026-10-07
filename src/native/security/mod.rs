use sha2::Digest;

use crate::vm::{ArrayData, DalvikObject, NativeResource};
use super::common::{to_i8_vec, to_u8_vec};
use super::context::NativeContext;

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    match (ctx.class, ctx.method) {
        ("java/security/KeyFactory", "getInstance") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/security/KeyFactory;".to_string(),
                fields: std::collections::HashMap::new(),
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
            let mut fields = std::collections::HashMap::new();
            fields.insert("keyBytes".to_string(), key_bytes_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/security/interfaces/RSAPrivateKey;".to_string(),
                fields,
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/security/Signature", "getInstance") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/security/Signature;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/security/Signature", "initSign") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            let buf_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "B".to_string(),
                data: ArrayData::Byte(Vec::new()),
            });
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("privateKey".to_string(), key_id);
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
                        b.iter().skip(off).take(len).copied().collect()
                    } else {
                        b.clone()
                    }
                }
                _ => Vec::new(),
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
            let (key_bytes_id, data_buf_id) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("privateKey").copied().unwrap_or(0),
                    fields.get("data").copied().unwrap_or(0),
                ),
                _ => (0, 0),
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
            let sig_bytes = match crate::crypto::sign_rsa_pkcs1v15_sha256(&key_der, &data) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };
            let sig_i8: Vec<i8> = sig_bytes.iter().map(|&b| b as i8).collect();
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "B".to_string(),
                data: ArrayData::Byte(sig_i8),
            });
            Some(Ok(Some(arr_id as u64)))
        }
        ("java/security/cert/CertificateFactory", "getInstance") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/security/cert/CertificateFactory;".to_string(),
                fields: std::collections::HashMap::new(),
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
                class_name: "Ljava/util/ArrayList;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(list_id) {
                fields.insert("_size".to_string(), 1);
                fields.insert("elem_0".to_string(), cert_id);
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
        ("java/security/MessageDigest", "getInstance") => {
            let algo_id = ctx.this();
            let algo = ctx.vm.heap.get_string(algo_id).unwrap_or("SHA-256").to_string();
            let id = ctx
                .vm
                .heap
                .alloc(DalvikObject::Native(NativeResource::Hasher(algo, Vec::new())));
            Some(Ok(Some(id as u64)))
        }
        ("java/security/MessageDigest", "update") => {
            let this_id = ctx.this();
            let arr_id = ctx.arg(1);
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
            Some(Ok(None))
        }
        ("java/security/MessageDigest", "digest") => {
            let this_id = ctx.this();
            if ctx.args.len() > 1 {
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

            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "B".to_string(),
                data: ArrayData::Byte(to_i8_vec(&result_bytes)),
            });
            Some(Ok(Some(arr_id as u64)))
        }
        ("java/security/Provider", "<init>") => Some(Ok(None)),
        ("java/security/Security", "addProvider") | ("java/security/Security", "insertProviderAt") => {
            Some(Ok(Some(1)))
        }
        _ => None,
    }
}
