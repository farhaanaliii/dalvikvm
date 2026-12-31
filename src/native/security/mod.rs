use sha2::Digest;
use rsa::pkcs1::DecodeRsaPublicKey;
use rsa::pkcs8::DecodePublicKey;
use rsa::traits::PublicKeyParts;

use crate::vm::{ArrayData, DalvikObject, NativeResource};
use super::common::{field_u32, to_i8_vec, to_u8_vec};
use super::call::NativeCall;

mod digest_state;

fn default_provider(ctx: &mut NativeCall) -> u32 {
    let existing = ctx.vm.get_static_field("Ljava/security/Security;", "defaultProvider");
    if existing != 0 {
        return existing as u32;
    }
    let name_id = ctx.vm.heap.alloc_string("SUN");
    let info_id = ctx.vm.heap.alloc_string("SUN security provider");
    let version_bits = 17.0f64.to_bits();
    let mut fields = crate::hash::InternalMap::default();
    fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
    fields.insert("info".to_string(), info_id);
    fields.insert("versionLow".to_string(), version_bits as u32);
    fields.insert("versionHigh".to_string(), (version_bits >> 32) as u32);
    let id = ctx.vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/security/Provider;"),
        fields: fields.into(),
    });
    ctx.vm.set_static_field("Ljava/security/Security;", "defaultProvider", id as u64);
    id
}

pub fn invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    let clean = crate::native::common::clean_class_name(ctx.class);
    match (clean, ctx.method) {
        ("java/security/KeyFactory", "getInstance") => {
            let algo = ctx.vm.heap.get_string(ctx.arg(0)).unwrap_or("").to_string();
            if !algo.eq_ignore_ascii_case("RSA") {
                return Some(Err(no_such_algorithm(&algo)));
            }

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/security/KeyFactory;"),
                fields: crate::hash::InternalMap::default().into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("java/security/spec/PKCS8EncodedKeySpec", "<init>") | ("javax/crypto/spec/DESKeySpec", "<init>") | ("javax/crypto/spec/DESedeKeySpec", "<init>") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("keyBytes".to_string(), key_id);
            }

            Some(Ok(None))
        }

        ("java/security/interfaces/RSAPrivateKey", "getAlgorithm")
        | ("java/security/PrivateKey", "getAlgorithm") => {
            let id = ctx.vm.heap.alloc_string("RSA");
            Some(Ok(Some(id as u64)))
        }

        ("java/security/interfaces/RSAPrivateKey", "getFormat")
        | ("java/security/PrivateKey", "getFormat") => {
            let id = ctx.vm.heap.alloc_string("PKCS#8");
            Some(Ok(Some(id as u64)))
        }

        ("java/security/interfaces/RSAPrivateKey", "getEncoded")
        | ("java/security/PrivateKey", "getEncoded") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "keyBytes") as u64)))
        }

        ("java/security/KeyPairGenerator", "getInstance") => {
            let algo = ctx.vm.heap.get_string(ctx.arg(0)).unwrap_or("").to_string();
            if !algo.eq_ignore_ascii_case("RSA") {
                return Some(Err(no_such_algorithm(&algo)));
            }

            let algo_id = ctx.vm.heap.alloc_string("RSA");
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("algorithm".to_string(), algo_id);
            fields.insert("keysize".to_string(), 0);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/security/KeyPairGenerator;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("java/security/KeyPairGenerator", "getAlgorithm") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "algorithm") as u64)))
        }

        ("java/security/KeyPairGenerator", "initialize") => {
            if !ctx.sig.unwrap_or("").starts_with("(I") {
                return Some(Err(format!("java.security.InvalidAlgorithmParameterException: unsupported KeyPairGenerator.initialize parameters {}", ctx.sig.unwrap_or("<unknown signature>"))));
            }
            let keysize = ctx.arg_i32(1);
            if !(512..=16384).contains(&keysize) {
                return Some(Err("java.security.InvalidParameterException: Invalid key sizes".to_string()));
            }
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(ctx.this()) {
                fields.insert("keysize".to_string(), keysize as u32);
            }
            Some(Ok(None))
        }

        ("java/security/KeyPairGenerator", "generateKeyPair")
        | ("java/security/KeyPairGenerator", "genKeyPair") => {
            let keysize = field_u32(ctx.vm, ctx.this(), "keysize");
            let bits = if keysize == 0 { 2048 } else { keysize as usize };
            let (public_der, private_der) = match crate::crypto::generate_rsa_keypair(bits) {
                Ok(pair) => pair,
                Err(e) => return Some(Err(e)),
            };

            let public_arr = alloc_byte_array(ctx.vm, &public_der);
            let mut public_fields = crate::hash::InternalMap::default();
            public_fields.insert(crate::vm::FIELD_ENCODED.to_string(), public_arr);
            public_fields.insert("keyBytes".to_string(), public_arr);
            let public_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/security/interfaces/RSAPublicKey;"),
                fields: public_fields.into(),
            });

            let private_arr = alloc_byte_array(ctx.vm, &private_der);
            let mut private_fields = crate::hash::InternalMap::default();
            private_fields.insert("keyBytes".to_string(), private_arr);
            private_fields.insert(crate::vm::FIELD_ENCODED.to_string(), private_arr);
            let private_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/security/interfaces/RSAPrivateKey;"),
                fields: private_fields.into(),
            });

            let mut pair_fields = crate::hash::InternalMap::default();
            pair_fields.insert("publicKey".to_string(), public_id);
            pair_fields.insert("privateKey".to_string(), private_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/security/KeyPair;"),
                fields: pair_fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("java/security/KeyPair", "<init>") => {
            let this_id = ctx.this();
            let (public_id, private_id) = (ctx.arg(1), ctx.arg(2));
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("publicKey".to_string(), public_id);
                fields.insert("privateKey".to_string(), private_id);
            }
            Some(Ok(None))
        }

        ("java/security/KeyPair", "getPublic") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "publicKey") as u64)))
        }

        ("java/security/KeyPair", "getPrivate") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "privateKey") as u64)))
        }

        ("java/security/KeyFactory", "generatePrivate") => {
            let spec_id = ctx.arg(1);
            let key_bytes_id = match ctx.vm.heap.get(spec_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("keyBytes").copied().unwrap_or(0)
                }
                _ => 0,
            };

            // Malformed key material is an InvalidKeySpecException,
            // never a key object that fails later at first use. The
            // stored form is the canonical PKCS#8 re-encoding, so
            // getEncoded round-trips like the JDK.
            let der = read_byte_array(ctx.vm, key_bytes_id);
            let canonical = match crate::crypto::canonical_rsa_private_der(&der) {
                Some(canonical) => canonical,
                None => return Some(Err("java.security.spec.InvalidKeySpecException: java.security.InvalidKeyException: IOException : null".to_string())),
            };
            let canonical_id = alloc_byte_array(ctx.vm, &canonical);

            let mut fields = crate::hash::InternalMap::default();
            fields.insert("keyBytes".to_string(), canonical_id);
            fields.insert(crate::vm::FIELD_ENCODED.to_string(), canonical_id);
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
                        .or_else(|| fields.get(crate::vm::FIELD_ENCODED))
                        .copied()
                        .unwrap_or(0)
                }
                _ => 0,
            };

            let der = read_byte_array(ctx.vm, key_bytes_id);
            let canonical = match crate::crypto::canonical_rsa_public_der(&der) {
                Some(canonical) => canonical,
                None => return Some(Err("java.security.spec.InvalidKeySpecException: java.security.InvalidKeyException: IOException: null".to_string())),
            };
            let canonical_id = alloc_byte_array(ctx.vm, &canonical);

            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_ENCODED.to_string(), canonical_id);
            fields.insert("keyBytes".to_string(), canonical_id);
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
                fields.insert(crate::vm::FIELD_ENCODED.to_string(), key_id);
            }

            Some(Ok(None))
        }

        ("java/security/Signature", "getInstance") => {
            let alg_id = ctx.arg(0);
            let algo = ctx.vm.heap.get_string(alg_id).unwrap_or("").to_string();
            if signature_digest_algo(&algo).is_none() {
                return Some(Err(no_such_algorithm(&algo)));
            }

            let mut fields = crate::hash::InternalMap::default();
            fields.insert("algorithm".to_string(), alg_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/security/Signature;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("java/security/Signature", "getAlgorithm") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "algorithm") as u64)))
        }

        ("java/security/Signature", "initSign") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            let buf_id = alloc_byte_array(ctx.vm, &[]);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("privateKey".to_string(), key_id);
                fields.remove("publicKey");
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

            let buf_id = alloc_byte_array(ctx.vm, &[]);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("publicKey".to_string(), pubkey_id);
                fields.remove("privateKey");
                fields.insert("data".to_string(), buf_id);
            }

            Some(Ok(None))
        }

        ("java/security/Signature", "update") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, "privateKey") == 0 && field_u32(ctx.vm, this_id, "publicKey") == 0 {
                return Some(Err("java.security.SignatureException: object not initialized for signing or verification".to_string()));
            }

            let data_id = ctx.arg(1);
            let new_bytes: Vec<u8> = if let Some(bytes) = take_byte_buffer_bytes(ctx.vm, data_id) {
                bytes
            } else {
                match ctx.vm.heap.get(data_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                        if ctx.args.len() >= 4 {
                            let off = ctx.arg(2) as usize;
                            let len = ctx.arg(3) as usize;
                            let end = (off + len).min(b.len());

                            if off < b.len() {
                                b[off..end].iter().map(|&x| x as u8).collect()
                            } else {
                                Vec::new()
                            }
                        } else {
                            to_u8_vec(b)
                        }
                    }
                    _ => {
                        if ctx.shorty == "VB" || ctx.shorty.starts_with("VB") {
                            vec![data_id as u8]
                        } else {
                            return Some(Err("java.lang.NullPointerException".to_string()));
                        }
                    }
                }
            };

            let algo = instance_string_field(ctx.vm, this_id, "algorithm");
            let digest_algo = match signature_digest_algo(&algo) {
                Some(algo) => algo,
                None => return Some(Err(no_such_algorithm(&algo))),
            };
            let buf_id = field_u32(ctx.vm, this_id, "data");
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

        ("java/security/Signature", "sign") => {
            let this_id = ctx.this();
            let key_bytes_id = field_u32(ctx.vm, this_id, "privateKey");
            if key_bytes_id == 0 {
                return Some(Err("java.security.SignatureException: object not initialized for signing".to_string()));
            }
            let data_buf_id = field_u32(ctx.vm, this_id, "data");
            let algo = instance_string_field(ctx.vm, this_id, "algorithm");
            let digest_algo = match signature_digest_algo(&algo) {
                Some(algo) => algo,
                None => return Some(Err(no_such_algorithm(&algo))),
            };

            let key_der: Vec<u8> = match ctx.vm.heap.get(key_bytes_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let kb_id = fields.get("keyBytes").copied().unwrap_or(0);
                    read_byte_array(ctx.vm, kb_id)
                }
                _ => Vec::new(),
            };

            let stored = read_byte_array(ctx.vm, data_buf_id);
            let state = match digest_state::DigestState::load(digest_algo, &stored) {
                Ok(state) => state,
                Err(e) => return Some(Err(e)),
            };
            let digest = state.finalize();
            // sign() resets the object to its just-initialized state.
            write_byte_array(ctx.vm, data_buf_id, &[]);

            let sig_bytes = match crate::crypto::sign_rsa_pkcs1v15_digest(&key_der, &digest, &algo) {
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
            let arr_id = alloc_byte_array(ctx.vm, &sig_bytes);
            Some(Ok(Some(arr_id as u64)))
        }

        ("java/security/Signature", "verify") => {
            let this_id = ctx.this();
            let sig_arr_id = ctx.arg(1);
            let pubkey_id = field_u32(ctx.vm, this_id, "publicKey");
            if pubkey_id == 0 {
                return Some(Err("java.security.SignatureException: object not initialized for verification".to_string()));
            }
            let data_buf_id = field_u32(ctx.vm, this_id, "data");
            let algo = instance_string_field(ctx.vm, this_id, "algorithm");
            let digest_algo = match signature_digest_algo(&algo) {
                Some(algo) => algo,
                None => return Some(Err(no_such_algorithm(&algo))),
            };

            let pubkey_der: Vec<u8> = match ctx.vm.heap.get(pubkey_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let enc_id = fields
                        .get(crate::vm::FIELD_ENCODED)
                        .or_else(|| fields.get("keyBytes"))
                        .copied()
                        .unwrap_or(0);
                    read_byte_array(ctx.vm, enc_id)
                }
                Some(DalvikObject::Array { .. }) => read_byte_array(ctx.vm, pubkey_id),
                _ => Vec::new(),
            };

            let sig_bytes = read_byte_array(ctx.vm, sig_arr_id);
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

            let stored = read_byte_array(ctx.vm, data_buf_id);
            let state = match digest_state::DigestState::load(digest_algo, &stored) {
                Ok(state) => state,
                Err(e) => return Some(Err(e)),
            };
            let digest = state.finalize();
            // verify() resets the object to its just-initialized state,
            // whether the signature matched or not.
            write_byte_array(ctx.vm, data_buf_id, &[]);

            let verified = match crate::crypto::verify_rsa_pkcs1v15_digest(&pubkey_der, &digest, sig_slice, &algo) {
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
                fields: crate::hash::InternalMap::default().into(),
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
                fields.insert(crate::vm::FIELD_ENCODED.to_string(), bytes_id);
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
                fields: crate::hash::InternalMap::default().into(),
            });

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(list_id) {
                fields.set_coll_len(1_usize);
                fields.set_elem(0, cert_id);
            }
            Some(Ok(Some(list_id as u64)))
        }

        ("java/security/cert/Certificate", "getEncoded")
        | ("javax/security/auth/x500/X500Principal", "getEncoded")
        | ("java/security/interfaces/RSAPublicKey", "getEncoded")
        | ("java/security/PublicKey", "getEncoded") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_ENCODED) as u64)))
        }

        ("java/security/cert/Certificate", "getType") => {
            let s = ctx.vm.heap.alloc_string("X.509");
            Some(Ok(Some(s as u64)))
        }

        ("java/security/cert/Certificate", "getPublicKey") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "publicKey") as u64)))
        }

        ("java/security/cert/X509Certificate", "getSubjectDN")
        | ("java/security/cert/X509Certificate", "getSubjectX500Principal") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "subjectDN") as u64)))
        }

        ("java/security/cert/X509Certificate", "getIssuerDN")
        | ("java/security/cert/X509Certificate", "getIssuerX500Principal") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "issuerDN") as u64)))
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
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "serialNumber") as u64)))
        }

        ("java/security/cert/X509Certificate", "getSubjectAlternativeNames")
        | ("java/security/cert/X509Certificate", "getIssuerAlternativeNames") => {
            let info = match cert_info_from_object(ctx.vm, ctx.this()) {
                Some(info) => info,
                None => return Some(Err("java.security.cert.CertificateParsingException: could not parse certificate".to_string())),
            };
            let names = if ctx.method == "getSubjectAlternativeNames" {
                &info.subject_alt_names
            } else {
                &info.issuer_alt_names
            };
            let names = match names {
                None => return Some(Ok(Some(0))),
                Some(Err(e)) => return Some(Err(e.clone())),
                Some(Ok(names)) => names.clone(),
            };
            let mut entries = Vec::new();
            for (kind, value) in &names {
                let kind_id = ctx.vm.heap.integer_value_of(*kind as u32);
                let value_id = match value {
                    crate::crypto::AltNameValue::Text(text) => ctx.vm.heap.alloc_string(text),
                    crate::crypto::AltNameValue::Bytes(bytes) => ctx.vm.heap.alloc(DalvikObject::Array {
                        element_type: crate::vm::intern_class_name("B"),
                        data: ArrayData::Byte(bytes.iter().map(|&b| b as i8).collect()),
                    }),
                };
                let entry = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                    fields: crate::hash::InternalMap::default().into(),
                });
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(entry) {
                    fields.set_coll_len(2_usize);
                    fields.set_elem(0, kind_id);
                    fields.set_elem(1, value_id);
                }
                entries.push(entry);
            }
            let list_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                fields: crate::hash::InternalMap::default().into(),
            });
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(list_id) {
                fields.set_coll_len(entries.len());
                for (i, entry) in entries.iter().enumerate() {
                    fields.set_elem(i, *entry);
                }
            }
            Some(Ok(Some(list_id as u64)))
        }

        ("java/security/cert/Certificate", "verify") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            let info = match cert_info_from_object(ctx.vm, this_id) {
                Some(info) => info,
                None => return Some(Err("java.security.cert.CertificateException: could not parse certificate".to_string())),
            };

            if signature_digest_algo(&info.sig_alg_name).is_none() {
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
                        let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                        let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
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

            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
            fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);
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
                let name = match crate::crypto::extract_dn(&u8_bytes) {
                    Some(name) => name,
                    None => return Some(Err("java.lang.IllegalArgumentException: invalid X.500 name encoding".to_string())),
                };
                let name_id = ctx.vm.heap.alloc_string(&name);

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert(crate::vm::FIELD_ENCODED.to_string(), arg);
                    fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
                }
            } else if let Some(DalvikObject::String(s)) = ctx.vm.heap.get(arg) {
                let name = s.clone();
                let name_id = ctx.vm.heap.alloc_string(&name);

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
                }
            }
            Some(Ok(None))
        }

        ("javax/security/auth/x500/X500Principal", crate::vm::METHOD_EQUALS) => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if this_id == other_id {
                return Some(Ok(Some(1)));
            }

            let enc_a = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_ENCODED).copied().unwrap_or(0),
                _ => 0,
            };
            let enc_b = match ctx.vm.heap.get(other_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_ENCODED).copied().unwrap_or(0),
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
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_NAME).copied().unwrap_or(0),
                _ => 0,
            };

            let name_b = match ctx.vm.heap.get(other_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_NAME).copied().unwrap_or(0),
                _ => 0,
            };
            let sa = ctx.vm.heap.get_string(name_a).unwrap_or("");
            let sb = ctx.vm.heap.get_string(name_b).unwrap_or("");
            Some(Ok(Some(if sa == sb { 1 } else { 0 })))
        }

        ("javax/security/auth/x500/X500Principal", crate::vm::METHOD_HASH_CODE) => {
            let this_id = ctx.this();
            let enc_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_ENCODED).copied().unwrap_or(0),
                _ => 0,
            };

            if enc_id != 0
                && let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(enc_id) {
                let mut h: i32 = 0;
                for &x in b {
                    h = h.wrapping_mul(31).wrapping_add(x as i32);
                }

                return Some(Ok(Some(h as u32 as u64)));
            }
            Some(Ok(Some(this_id as u64)))
        }

        ("java/security/Principal", "getName") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_NAME) as u64)))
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

        ("java/security/interfaces/RSAKey", "getModulus")
        | ("java/security/PublicKey", "getModulus") => {
            let this_id = ctx.this();
            let enc_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    if let Some(&mod_id) = fields.get("modulus") && mod_id != 0 {
                        return Some(Ok(Some(mod_id as u64)));
                    }

                    fields.get(crate::vm::FIELD_ENCODED).copied().unwrap_or(0)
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
                let mut fields = crate::hash::InternalMap::default();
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

        ("java/security/PublicKey", "getPublicExponent") => {
            let this_id = ctx.this();
            let enc_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get(crate::vm::FIELD_ENCODED).copied().unwrap_or(0)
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
                let mut fields = crate::hash::InternalMap::default();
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
            if !digest_state::is_supported_digest(&algo) {
                return Some(Err(format!(
                    "java.security.NoSuchAlgorithmException: {algo} MessageDigest not available"
                )));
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
                    let arr_id = fields.get(crate::vm::FIELD_ARRAY).copied().unwrap_or(0);
                    let offset = fields.get(crate::vm::FIELD_OFFSET).copied().unwrap_or(0) as usize;
                    let position = fields.get(crate::vm::FIELD_POSITION).copied().unwrap_or(0) as usize;
                    let limit = fields.get(crate::vm::FIELD_LIMIT).copied().unwrap_or(0) as usize;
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
                        buf_fields.insert(crate::vm::FIELD_POSITION.to_string(), limit as u32);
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
                if len < digest_state::digest_output_len(&algo) {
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
                Some(DalvikObject::Native(NativeResource::Hasher(algo, _))) => digest_state::digest_output_len(algo),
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
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("algorithm".to_string(), algo_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/security/SecureRandom;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("java/security/SecureRandom", "getInstanceStrong") => {
            let algo_id = ctx.vm.heap.alloc_string("NativePRNG");
            let mut fields = crate::hash::InternalMap::default();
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
                    let bytes = seed.to_le_bytes();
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

        ("java/security/SecureRandom", "getAlgorithm") | ("javax/crypto/spec/SecretKeySpec", "getAlgorithm") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "algorithm") as u64)))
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

            let mut fields = crate::hash::InternalMap::default();
            fields.insert("transformation".to_string(), trans_id);
            let buf_id = alloc_byte_array(ctx.vm, &[]);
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

            let trans_str = instance_string_field(ctx.vm, this_id, "transformation");
            let trans = match validate_cipher_transformation(&trans_str) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };

            let key_bytes = extract_key_bytes(&ctx.vm.heap, key_id);
            if trans.algorithm == "RSA" {
                if param_id != 0 {
                    return Some(Err("java.security.InvalidAlgorithmParameterException: RSA takes no parameters".to_string()));
                }
                if crate::crypto::rsa_key_size(&key_bytes).is_none() {
                    return Some(Err("java.security.InvalidKeyException: failed to parse RSA key".to_string()));
                }
                let buf_id = field_u32(ctx.vm, this_id, "buffer");
                write_byte_array(ctx.vm, buf_id, &[]);
                let chain_id = alloc_byte_array(ctx.vm, &[]);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("opmode".to_string(), opmode);
                    fields.insert(crate::vm::FIELD_KEY.to_string(), key_id);
                    fields.insert("iv".to_string(), 0);
                    fields.insert("chain".to_string(), chain_id);
                }
                return Some(Ok(None));
            }
            if !matches!(key_bytes.len(), 16 | 24 | 32) {
                return Some(Err(format!(
                    "java.security.InvalidKeyException: Invalid AES key length: {} bytes",
                    key_bytes.len()
                )));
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
                alloc_byte_array(ctx.vm, &final_iv)
            } else {
                0
            };
            let chain_id = alloc_byte_array(ctx.vm, &final_iv);
            let buf_id = field_u32(ctx.vm, this_id, "buffer");
            write_byte_array(ctx.vm, buf_id, &[]);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("opmode".to_string(), opmode);
                fields.insert(crate::vm::FIELD_KEY.to_string(), key_id);
                fields.insert("iv".to_string(), iv_arr_id);
                fields.insert("chain".to_string(), chain_id);
            }
            Some(Ok(None))
        }

        ("javax/crypto/Cipher", "update") => {
            let this_id = ctx.this();
            let opmode = field_u32(ctx.vm, this_id, "opmode");
            if opmode != 1 && opmode != 2 {
                return Some(Err("java.lang.IllegalStateException: Cipher not initialized".to_string()));
            }

            let trans_str = instance_string_field(ctx.vm, this_id, "transformation");
            let trans = match validate_cipher_transformation(&trans_str) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };
            let key_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_KEY);
            let key_bytes = extract_key_bytes(&ctx.vm.heap, key_id);
            if trans.algorithm == "RSA" {
                // RSA is one block: update buffers and emits nothing,
                // doFinal does the operation. Held bytes cap at one
                // past the modulus size, enough for doFinal to raise
                // the exact IllegalBlockSize error without letting a
                // guest grow host memory through update alone.
                let args = unpack_cipher_args(ctx, false);
                if let Err(e) = check_cipher_output(ctx.vm, &args.output, 0) {
                    return Some(Err(e));
                }
                let buf_id = field_u32(ctx.vm, this_id, "buffer");
                let mut held = read_byte_array(ctx.vm, buf_id);
                held.extend_from_slice(&args.input);
                if let Some(size) = crate::crypto::rsa_key_size(&key_bytes) {
                    held.truncate(size + 1);
                }
                write_byte_array(ctx.vm, buf_id, &held);
                commit_byte_buffer_input(ctx.vm, &args);
                return Some(Ok(Some(write_cipher_output(ctx.vm, &args.output, &[]))));
            }
            let cipher = match AesCipher::new(&key_bytes) {
                Ok(cipher) => cipher,
                Err(e) => return Some(Err(e)),
            };

            let args = unpack_cipher_args(ctx, false);
            let buf_id = field_u32(ctx.vm, this_id, "buffer");
            let held = read_byte_array(ctx.vm, buf_id);
            let total = held.len() + args.input.len();
            let padded = !trans.padding.eq_ignore_ascii_case("NoPadding");
            // Encrypt and NoPadding decrypt emit every full block and
            // hold only a partial block. Padded decrypt also holds the
            // last full block, because only doFinal can tell whether
            // it carries padding. Either way the held state is bounded
            // by 31 bytes no matter how much update() is fed.
            let process_len = if opmode == 2 && padded {
                total.saturating_sub(16) / 16 * 16
            } else {
                total / 16 * 16
            };

            if let Err(e) = check_cipher_output(ctx.vm, &args.output, process_len) {
                return Some(Err(e));
            }

            let mut combined = held;
            combined.extend_from_slice(&args.input);
            let new_held = combined[process_len..].to_vec();
            let mut chain = cipher_chain(ctx.vm, this_id);
            let out = aes_process_blocks(&cipher, &trans.mode, opmode, &mut chain, &combined[..process_len]);

            write_byte_array(ctx.vm, buf_id, &new_held);
            let chain_id = field_u32(ctx.vm, this_id, "chain");
            write_byte_array(ctx.vm, chain_id, &chain);
            commit_byte_buffer_input(ctx.vm, &args);
            Some(Ok(Some(write_cipher_output(ctx.vm, &args.output, &out))))
        }

        ("javax/crypto/Cipher", "doFinal") => {
            let this_id = ctx.this();
            let opmode = field_u32(ctx.vm, this_id, "opmode");
            if opmode != 1 && opmode != 2 {
                return Some(Err("java.lang.IllegalStateException: Cipher not initialized".to_string()));
            }

            let trans_str = instance_string_field(ctx.vm, this_id, "transformation");
            let trans = match validate_cipher_transformation(&trans_str) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };
            let key_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_KEY);
            let key_bytes = extract_key_bytes(&ctx.vm.heap, key_id);
            if trans.algorithm == "RSA" {
                let args = unpack_cipher_args(ctx, true);
                let buf_id = field_u32(ctx.vm, this_id, "buffer");
                let mut combined = read_byte_array(ctx.vm, buf_id);
                combined.extend_from_slice(&args.input);
                let result = if opmode == 1 {
                    crate::crypto::rsa_pkcs1_encrypt(&key_bytes, &combined)
                } else {
                    crate::crypto::rsa_pkcs1_decrypt(&key_bytes, &combined)
                };
                let out = match result {
                    Ok(out) => out,
                    Err(e) => {
                        if e.starts_with("javax.crypto.BadPaddingException") {
                            cipher_reset_state(ctx.vm, this_id);
                        }
                        return Some(Err(e));
                    }
                };
                if let Err(e) = check_cipher_output(ctx.vm, &args.output, out.len()) {
                    return Some(Err(e));
                }
                cipher_reset_state(ctx.vm, this_id);
                commit_byte_buffer_input(ctx.vm, &args);
                return Some(Ok(Some(write_cipher_output(ctx.vm, &args.output, &out))));
            }
            let cipher = match AesCipher::new(&key_bytes) {
                Ok(cipher) => cipher,
                Err(e) => return Some(Err(e)),
            };

            let args = unpack_cipher_args(ctx, true);
            let buf_id = field_u32(ctx.vm, this_id, "buffer");
            let held = read_byte_array(ctx.vm, buf_id);
            let mut combined = held;
            combined.extend_from_slice(&args.input);
            let padded = !trans.padding.eq_ignore_ascii_case("NoPadding");

            if opmode == 2 && padded && combined.is_empty() {
                cipher_reset_state(ctx.vm, this_id);
                return Some(Err("javax.crypto.BadPaddingException: Given final block not properly padded".to_string()));
            }
            if (opmode == 2 || !padded) && !combined.len().is_multiple_of(16) {
                // IllegalBlockSize keeps the held bytes and does not
                // consume the doFinal input, matching the JDK: the
                // caller can top up to a block boundary and retry.
                return Some(Err("javax.crypto.IllegalBlockSizeException: Input length not multiple of 16 bytes".to_string()));
            }

            let input = if opmode == 1 && padded {
                pkcs7_pad(&combined, 16)
            } else {
                combined
            };
            let mut chain = cipher_chain(ctx.vm, this_id);
            let processed = aes_process_blocks(&cipher, &trans.mode, opmode, &mut chain, &input);
            let out = if opmode == 2 && padded {
                match pkcs7_unpad(&processed, 16) {
                    Ok(out) => out,
                    Err(e) => {
                        // BadPadding resets the cipher to its
                        // just-initialized state, as in the JDK.
                        cipher_reset_state(ctx.vm, this_id);
                        return Some(Err(e));
                    }
                }
            } else {
                processed
            };

            if let Err(e) = check_cipher_output(ctx.vm, &args.output, out.len()) {
                return Some(Err(e));
            }

            // doFinal resets to the just-initialized state, original
            // IV included, so the cipher is reusable without init.
            cipher_reset_state(ctx.vm, this_id);
            commit_byte_buffer_input(ctx.vm, &args);
            Some(Ok(Some(write_cipher_output(ctx.vm, &args.output, &out))))
        }

        ("javax/crypto/Cipher", "getIV") => {
            let this_id = ctx.this();
            let iv_id = field_u32(ctx.vm, this_id, "iv");
            if iv_id == 0 {
                return Some(Ok(Some(0)));
            }

            let iv = read_byte_array(ctx.vm, iv_id);
            let copy_id = alloc_byte_array(ctx.vm, &iv);
            Some(Ok(Some(copy_id as u64)))
        }

        ("javax/crypto/Cipher", "getBlockSize") => {
            // RSA reports 0 in the JDK, AES reports its block size.
            let trans_str = instance_string_field(ctx.vm, ctx.this(), "transformation");
            let is_rsa = trans_str.split('/').next().is_some_and(|a| a.eq_ignore_ascii_case("RSA"));
            Some(Ok(Some(if is_rsa { 0 } else { 16 })))
        }
        ("javax/crypto/Cipher", "getAlgorithm") => {
            let this_id = ctx.this();
            let trans_id = field_u32(ctx.vm, this_id, "transformation");

            Some(Ok(Some(trans_id as u64)))
        }

        ("javax/crypto/Cipher", "getOutputSize") => {
            let this_id = ctx.this();
            let opmode = field_u32(ctx.vm, this_id, "opmode");
            if opmode != 1 && opmode != 2 {
                return Some(Err("java.lang.IllegalStateException: Cipher not initialized".to_string()));
            }
            let input_len = ctx.arg_i32(1);
            if input_len < 0 {
                return Some(Err("java.lang.IllegalArgumentException: negative input length".to_string()));
            }

            let trans_str = instance_string_field(ctx.vm, this_id, "transformation");
            let trans = match validate_cipher_transformation(&trans_str) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };
            let buf_id = field_u32(ctx.vm, this_id, "buffer");
            let total = input_len as usize + read_byte_array(ctx.vm, buf_id).len();
            let padded = !trans.padding.eq_ignore_ascii_case("NoPadding");
            let out_size = if trans.algorithm == "RSA" {
                let key_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_KEY);
                let key_bytes = extract_key_bytes(&ctx.vm.heap, key_id);
                crate::crypto::rsa_key_size(&key_bytes).unwrap_or(0)
            } else if opmode == 1 && padded {
                (total / 16 + 1) * 16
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
            if mac_digest_algo(&algo).is_none() {
                return Some(Err(format!(
                    "java.security.NoSuchAlgorithmException: Algorithm {algo} not available"
                )));
            }

            let mut fields = crate::hash::InternalMap::default();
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

            let buf_id = field_u32(ctx.vm, this_id, "buffer");
            write_byte_array(ctx.vm, buf_id, &state);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_KEY.to_string(), key_id);
            }
            Some(Ok(None))
        }

        ("javax/crypto/Mac", "update") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, crate::vm::FIELD_KEY) == 0 {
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
            let buf_id = field_u32(ctx.vm, this_id, "buffer");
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
            let key_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_KEY);
            if key_id == 0 {
                return Some(Err("java.lang.IllegalStateException: Mac not initialized".to_string()));
            }

            let algo = instance_string_field(ctx.vm, this_id, "algorithm");
            let digest_algo = match mac_digest_algo(&algo) {
                Some(algo) => algo,
                None => return Some(Err(no_such_algorithm(&algo))),
            };
            let buf_id = field_u32(ctx.vm, this_id, "buffer");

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
                if out_off as usize > dst_len || digest_state::digest_output_len(digest_algo) > dst_len - out_off as usize {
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
                Some(digest_algo) => Some(Ok(Some(digest_state::digest_output_len(digest_algo) as u64))),
                None => Some(Err(no_such_algorithm(&algo))),
            }
        }

        ("javax/crypto/Mac", "getAlgorithm") | ("javax/crypto/KeyGenerator", "getAlgorithm") => {
            let this_id = ctx.this();
            let algo_id = field_u32(ctx.vm, this_id, "algorithm");

            Some(Ok(Some(algo_id as u64)))
        }

        ("javax/crypto/Mac", "reset") => {
            let this_id = ctx.this();
            let key_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_KEY);
            let buf_id = field_u32(ctx.vm, this_id, "buffer");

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
            let algo_id = field_u32(ctx.vm, this_id, "algorithm");
            let key_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_KEY);
            let buf_id = field_u32(ctx.vm, this_id, "buffer");
            let stored = read_byte_array(ctx.vm, buf_id);

            let cloned_buf = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(to_i8_vec(&stored)),
            });
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("algorithm".to_string(), algo_id);
            fields.insert("buffer".to_string(), cloned_buf);
            if key_id != 0 {
                fields.insert(crate::vm::FIELD_KEY.to_string(), key_id);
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

        ("javax/crypto/spec/SecretKeySpec", crate::vm::METHOD_EQUALS) => {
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

        ("javax/crypto/spec/SecretKeySpec", crate::vm::METHOD_HASH_CODE) => {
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
            let algo = ctx.vm.heap.get_string(ctx.arg(0)).unwrap_or("").to_string();
            let canonical = match keygenerator_canonical_algo(&algo) {
                Some(canonical) => canonical,
                None => return Some(Err(no_such_algorithm(&algo))),
            };
            let algo_id = ctx.vm.heap.alloc_string(canonical);

            let mut fields = crate::hash::InternalMap::default();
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
                // An invalid key size throws at init, not later at
                // generateKey, matching the JDK.
                let algo = instance_string_field(ctx.vm, this_id, "algorithm");
                if let Err(e) = keygenerator_byte_count(&algo, keysize) {
                    return Some(Err(e));
                }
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

            let mut key_bytes = match crate::crypto::os_random_bytes(byte_count) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };

            // DES and DESede keys carry odd parity in the low bit of
            // each byte; a generated key without it is not the key
            // Java would have produced.
            if algo.eq_ignore_ascii_case("DES") || algo.eq_ignore_ascii_case("DESede") {
                for byte in key_bytes.iter_mut() {
                    *byte = (*byte & 0xfe) | if (*byte & 0xfe).count_ones() % 2 == 0 { 1 } else { 0 };
                }
            }

            let key_arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(to_i8_vec(&key_bytes)),
            });
            let mut spec_fields = crate::hash::InternalMap::default();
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

            let mut fields = crate::hash::InternalMap::default();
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

            let (password_id, salt_id, iterations, key_length, cleared) = match ctx.vm.heap.get(spec_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("password").copied().unwrap_or(0),
                    fields.get("salt").copied().unwrap_or(0),
                    fields.get("iterationCount").copied().unwrap_or(0),
                    fields.get("keyLength").copied().unwrap_or(0),
                    fields.get("cleared").copied().unwrap_or(0),
                ),
                _ => (0, 0, 0, 0, 0),
            };
            if cleared != 0 {
                return Some(Err("java.security.spec.InvalidKeySpecException: password has been cleared".to_string()));
            }

            // Password chars are UTF-8 encoded, verified against the
            // JDK for non-ASCII and surrogate-pair passwords; the old
            // low-byte truncation derived a different key for any
            // password outside ASCII.
            let password: Vec<u8> = match ctx.vm.heap.get(password_id) {
                Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => password_utf8(c),
                _ => return Some(Err("java.security.spec.InvalidKeySpecException: not a PBEKeySpec".to_string())),
            };

            let salt = get_array_slice(ctx.vm, salt_id, 0, None);
            if salt.is_empty() || iterations == 0 {
                return Some(Err("java.security.spec.InvalidKeySpecException: salt and iteration count required".to_string()));
            }

            if key_length == 0 {
                return Some(Err("java.security.spec.InvalidKeySpecException: Key length not found".to_string()));
            }
            let key_bits = key_length;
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
            let mut spec_fields = crate::hash::InternalMap::default();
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

            // The spec copies password and salt: later guest mutation
            // of the original arrays, or clearPassword, must not alias
            // them, matching the JDK.
            let password_chars: Vec<u16> = match ctx.vm.heap.get(ctx.arg(1)) {
                Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => c.clone(),
                _ => return Some(Err("java.lang.NullPointerException: password is null".to_string())),
            };
            let password_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("C"),
                data: ArrayData::Char(password_chars),
            });

            let mut fields = crate::hash::InternalMap::default();
            fields.insert("password".to_string(), password_id);
            fields.insert("cleared".to_string(), 0);

            if ctx.args.len() >= 4 {
                let salt = get_array_slice(ctx.vm, ctx.arg(2), 0, None);
                if salt.is_empty() {
                    return Some(Err("java.lang.IllegalArgumentException: the salt parameter must not be empty".to_string()));
                }
                let iterations = ctx.arg_i32(3);
                if iterations <= 0 {
                    return Some(Err("java.lang.IllegalArgumentException: iterationCount must be a positive number".to_string()));
                }

                let salt_id = alloc_byte_array(ctx.vm, &salt);
                fields.insert("salt".to_string(), salt_id);
                fields.insert("iterationCount".to_string(), iterations as u32);
            }
            if ctx.args.len() >= 5 {
                let key_length = ctx.arg_i32(4);
                if key_length <= 0 {
                    return Some(Err("java.lang.IllegalArgumentException: keyLength must be a positive number".to_string()));
                }
                fields.insert("keyLength".to_string(), key_length as u32);
            }

            if let Some(DalvikObject::Instance { fields: f, .. }) = ctx.vm.heap.get_mut(this_id) {
                *f = fields.into();
            }

            Some(Ok(None))
        }

        ("javax/crypto/spec/PBEKeySpec", "getPassword") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, "cleared") != 0 {
                return Some(Err("java.lang.IllegalStateException: password has been cleared".to_string()));
            }

            let p_id = field_u32(ctx.vm, this_id, "password");
            let chars: Vec<u16> = match ctx.vm.heap.get(p_id) {
                Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => c.clone(),
                _ => Vec::new(),
            };
            let copy_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("C"),
                data: ArrayData::Char(chars),
            });

            Some(Ok(Some(copy_id as u64)))
        }

        ("javax/crypto/spec/PBEKeySpec", "getSalt") => {
            let this_id = ctx.this();
            let s_id = field_u32(ctx.vm, this_id, "salt");
            if s_id == 0 {
                return Some(Ok(Some(0)));
            }

            let salt = read_byte_array(ctx.vm, s_id);
            let copy_id = alloc_byte_array(ctx.vm, &salt);
            Some(Ok(Some(copy_id as u64)))
        }

        ("javax/crypto/spec/PBEKeySpec", "getIterationCount") => {
            let this_id = ctx.this();
            let count = field_u32(ctx.vm, this_id, "iterationCount");

            Some(Ok(Some(count as u64)))
        }

        ("javax/crypto/spec/PBEKeySpec", "getKeyLength") => {
            let this_id = ctx.this();
            let len = field_u32(ctx.vm, this_id, "keyLength");

            Some(Ok(Some(len as u64)))
        }

        ("javax/crypto/spec/PBEKeySpec", "clearPassword") => {
            let this_id = ctx.this();
            let p_id = field_u32(ctx.vm, this_id, "password");
            if let Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) = ctx.vm.heap.get_mut(p_id) {
                for ch in c.iter_mut() {
                    *ch = 0;
                }
            }
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("cleared".to_string(), 1);
            }

            Some(Ok(None))
        }

        ("javax/crypto/spec/DESKeySpec", "getKey") | ("javax/crypto/spec/DESedeKeySpec", "getKey") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "keyBytes") as u64)))
        }

        ("java/security/Provider", "<init>") => {
            let this_id = ctx.this();
            let name_id = ctx.arg(1);
            let version_bits = if ctx.args.len() > 3 {
                ctx.arg_u64(2)
            } else {
                0
            };
            let info_id = if ctx.args.len() > 4 {
                ctx.arg(4)
            } else if ctx.args.len() > 2 && ctx.vm.heap.get_string(ctx.arg(2)).is_some() {
                ctx.arg(2)
            } else {
                0
            };
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
                fields.insert("versionLow".to_string(), version_bits as u32);
                fields.insert("versionHigh".to_string(), (version_bits >> 32) as u32);
                fields.insert("info".to_string(), info_id);
            }
            Some(Ok(None))
        }

        ("java/security/Provider", "getName") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_NAME) as u64)))
        }

        ("java/security/Provider", "getInfo") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "info") as u64)))
        }

        ("java/security/Provider", "getVersion") => {
            let this_id = ctx.this();
            let low = field_u32(ctx.vm, this_id, "versionLow") as u64;
            let high = field_u32(ctx.vm, this_id, "versionHigh") as u64;
            Some(Ok(Some(low | (high << 32))))
        }

        ("java/security/Provider", "getVersionStr") => {
            let this_id = ctx.this();
            let low = field_u32(ctx.vm, this_id, "versionLow") as u64;
            let high = field_u32(ctx.vm, this_id, "versionHigh") as u64;
            let version = f64::from_bits(low | (high << 32));
            let id = ctx.vm.heap.alloc_string(&format!("{}", version));
            Some(Ok(Some(id as u64)))
        }

        ("java/security/Security", "getProviders") => {
            let provider_id = default_provider(ctx);
            let id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/security/Provider;"),
                data: ArrayData::Object(vec![provider_id]),
            });
            Some(Ok(Some(id as u64)))
        }

        ("java/security/Security", "getProvider") => {
            let name = ctx.vm.heap.get_string(ctx.arg(0)).unwrap_or("").to_string();
            if name.eq_ignore_ascii_case("SUN") {
                let provider_id = default_provider(ctx);
                Some(Ok(Some(provider_id as u64)))
            } else {
                Some(Ok(Some(0)))
            }
        }
        ("java/security/Provider", crate::vm::METHOD_PUT)
        | ("java/security/Provider", "putAll")
        | ("java/security/Provider", crate::vm::METHOD_GET)
        | ("java/security/Provider", "getOrDefault")
        | ("java/security/Provider", "containsKey")
        | ("java/security/Provider", crate::vm::METHOD_REMOVE)
        | ("java/security/Provider", crate::vm::METHOD_SIZE)
        | ("java/security/Provider", "keySet")
        | ("java/security/Provider", "values")
        | ("java/security/Provider", crate::vm::METHOD_IS_EMPTY)
        | ("java/security/Provider", crate::vm::METHOD_CLEAR) => {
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

// One expanded AES key schedule per Cipher call, not per block: the
// old helpers constructed a fresh cipher (full key expansion) for
// every 16-byte block.
enum AesCipher {
    Aes128(aes::Aes128),
    Aes192(aes::Aes192),
    Aes256(aes::Aes256),
}

impl AesCipher {
    fn new(key: &[u8]) -> Result<Self, String> {
        use aes::cipher::KeyInit;

        match key.len() {
            16 => Ok(Self::Aes128(aes::Aes128::new_from_slice(key).map_err(|e| e.to_string())?)),
            24 => Ok(Self::Aes192(aes::Aes192::new_from_slice(key).map_err(|e| e.to_string())?)),
            32 => Ok(Self::Aes256(aes::Aes256::new_from_slice(key).map_err(|e| e.to_string())?)),
            _ => Err(format!(
                "java.security.InvalidKeyException: Invalid AES key length: {} bytes",
                key.len()
            )),
        }
    }

    fn encrypt_block(&self, block: &mut [u8; 16]) {
        use aes::cipher::{Array, BlockCipherEncrypt};

        let mut ga = Array::from(*block);
        match self {
            Self::Aes128(cipher) => cipher.encrypt_block(&mut ga),
            Self::Aes192(cipher) => cipher.encrypt_block(&mut ga),
            Self::Aes256(cipher) => cipher.encrypt_block(&mut ga),
        }
        block.copy_from_slice(&ga);
    }

    fn decrypt_block(&self, block: &mut [u8; 16]) {
        use aes::cipher::{Array, BlockCipherDecrypt};

        let mut ga = Array::from(*block);
        match self {
            Self::Aes128(cipher) => cipher.decrypt_block(&mut ga),
            Self::Aes192(cipher) => cipher.decrypt_block(&mut ga),
            Self::Aes256(cipher) => cipher.decrypt_block(&mut ga),
        }
        block.copy_from_slice(&ga);
    }
}

// Process whole blocks, advancing the CBC chain. `data` length is a
// multiple of 16; partial-block policy lives in the Cipher arms.
fn aes_process_blocks(cipher: &AesCipher, mode: &str, opmode: u32, chain: &mut [u8; 16], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());

    for chunk in data.as_chunks::<16>().0 {
        let mut block = [0u8; 16];
        block.copy_from_slice(chunk);

        if opmode == 1 {
            if mode == "CBC" {
                for i in 0..16 {
                    block[i] ^= chain[i];
                }
            }
            cipher.encrypt_block(&mut block);
            if mode == "CBC" {
                *chain = block;
            }
        } else {
            let ciphertext = block;
            cipher.decrypt_block(&mut block);
            if mode == "CBC" {
                for i in 0..16 {
                    block[i] ^= chain[i];
                }
                *chain = ciphertext;
            }
        }

        out.extend_from_slice(&block);
    }

    out
}

fn pkcs7_pad(data: &[u8], block_size: usize) -> Vec<u8> {
    let pad_len = block_size - (data.len() % block_size);
    let mut out = Vec::with_capacity(data.len() + pad_len);
    out.extend_from_slice(data);
    out.resize(data.len() + pad_len, pad_len as u8);
    out
}

fn pkcs7_unpad(data: &[u8], block_size: usize) -> Result<Vec<u8>, String> {
    if data.is_empty() || !data.len().is_multiple_of(block_size) {
        return Err("javax.crypto.IllegalBlockSizeException: Input length not multiple of block size".to_string());
    }

    // One message and no early exit on the first bad pad byte: the
    // old split messages and early return were a padding oracle the
    // exception type alone does not need to provide.
    let pad_len = *data.last().unwrap() as usize;
    let mut diff = 0u8;
    if pad_len == 0 || pad_len > block_size || pad_len > data.len() {
        diff = 1;
    } else {
        for &byte in &data[data.len() - pad_len..] {
            diff |= byte ^ pad_len as u8;
        }
    }

    if diff != 0 {
        return Err("javax.crypto.BadPaddingException: Given final block not properly padded. Such issues can arise if a bad key is used during decryption.".to_string());
    }
    Ok(data[..data.len() - pad_len].to_vec())
}

fn cipher_chain(vm: &crate::vm::Vm, this_id: u32) -> [u8; 16] {
    let chain_id = field_u32(vm, this_id, "chain");
    let stored = if chain_id != 0 {
        read_byte_array(vm, chain_id)
    } else {
        read_byte_array(vm, field_u32(vm, this_id, "iv"))
    };

    let mut chain = [0u8; 16];
    if stored.len() == 16 {
        chain.copy_from_slice(&stored);
    }
    chain
}

fn cipher_reset_state(vm: &mut crate::vm::Vm, this_id: u32) {
    let buf_id = field_u32(vm, this_id, "buffer");
    write_byte_array(vm, buf_id, &[]);

    let iv = read_byte_array(vm, field_u32(vm, this_id, "iv"));
    let chain_id = field_u32(vm, this_id, "chain");
    if chain_id != 0 {
        write_byte_array(vm, chain_id, &iv);
    } else {
        let new_chain = alloc_byte_array(vm, &iv);
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
            fields.insert("chain".to_string(), new_chain);
        }
    }
}

enum CipherOutput {
    NewArray,
    IntoArray(u32, i32),
    IntoBuffer(u32),
}

struct CipherArgs {
    input: Vec<u8>,
    input_buffer: Option<(u32, u32)>,
    output: CipherOutput,
}

// Cipher.update/doFinal overloads, including the ByteBuffer pair
// forms. ByteBuffer input is only peeked here; its position advances
// in commit_byte_buffer_input after the call has succeeded, so a
// ShortBufferException or IllegalBlockSizeException does not consume
// the caller's input.
fn unpack_cipher_args(ctx: &NativeCall, is_final: bool) -> CipherArgs {
    if ctx.args.len() == 3
        && let Some((input, limit)) = peek_byte_buffer_bytes(ctx.vm, ctx.arg(1)) {
        return CipherArgs { input, input_buffer: Some((ctx.arg(1), limit)), output: CipherOutput::IntoBuffer(ctx.arg(2)) };
    }

    let slice = |off_arg: usize, len_arg: usize| {
        let off = ctx.arg_i32(off_arg).max(0) as usize;
        let len = ctx.arg_i32(len_arg).max(0) as usize;
        get_array_slice(ctx.vm, ctx.arg(1), off, Some(len))
    };

    let (input, output) = match (is_final, ctx.args.len()) {
        (false, 2) => (get_array_slice(ctx.vm, ctx.arg(1), 0, None), CipherOutput::NewArray),
        (false, 4) => (slice(2, 3), CipherOutput::NewArray),
        (false, 5) => (slice(2, 3), CipherOutput::IntoArray(ctx.arg(4), 0)),
        (false, _) => (slice(2, 3), CipherOutput::IntoArray(ctx.arg(4), ctx.arg_i32(5))),
        (true, 1) => (Vec::new(), CipherOutput::NewArray),
        (true, 2) => (get_array_slice(ctx.vm, ctx.arg(1), 0, None), CipherOutput::NewArray),
        (true, 3) => (Vec::new(), CipherOutput::IntoArray(ctx.arg(1), ctx.arg_i32(2))),
        (true, 4) => (slice(2, 3), CipherOutput::NewArray),
        (true, 5) => (slice(2, 3), CipherOutput::IntoArray(ctx.arg(4), 0)),
        (true, _) => (slice(2, 3), CipherOutput::IntoArray(ctx.arg(4), ctx.arg_i32(5))),
    };

    CipherArgs { input, input_buffer: None, output }
}

fn commit_byte_buffer_input(vm: &mut crate::vm::Vm, args: &CipherArgs) {
    if let Some((buffer_id, limit)) = args.input_buffer
        && let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(buffer_id) {
        fields.insert(crate::vm::FIELD_POSITION.to_string(), limit);
    }
}

fn check_cipher_output(vm: &crate::vm::Vm, output: &CipherOutput, needed: usize) -> Result<(), String> {
    match output {
        CipherOutput::NewArray => Ok(()),
        CipherOutput::IntoArray(out_id, offset) => {
            if *offset < 0 {
                return Err("java.lang.IllegalArgumentException: negative output offset".to_string());
            }
            let dst_len = match vm.heap.get(*out_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                _ => return Err("java.lang.NullPointerException".to_string()),
            };
            if *offset as usize > dst_len || needed > dst_len - *offset as usize {
                return Err("javax.crypto.ShortBufferException: output buffer too small".to_string());
            }
            Ok(())
        }
        CipherOutput::IntoBuffer(buffer_id) => {
            let remaining = match vm.heap.get(*buffer_id) {
                Some(DalvikObject::Instance { class_name, fields }) if &**class_name == "Ljava/nio/ByteBuffer;" => {
                    let position = fields.get(crate::vm::FIELD_POSITION).copied().unwrap_or(0) as usize;
                    let limit = fields.get(crate::vm::FIELD_LIMIT).copied().unwrap_or(0) as usize;
                    limit.saturating_sub(position)
                }
                _ => return Err("java.lang.NullPointerException".to_string()),
            };
            if needed > remaining {
                return Err("javax.crypto.ShortBufferException: output buffer too small".to_string());
            }
            Ok(())
        }
    }
}

// Capacity was validated by check_cipher_output before any state was
// committed, so writing here cannot fail part-way.
fn write_cipher_output(vm: &mut crate::vm::Vm, output: &CipherOutput, bytes: &[u8]) -> u64 {
    match output {
        CipherOutput::NewArray => alloc_byte_array(vm, bytes) as u64,
        CipherOutput::IntoArray(out_id, offset) => {
            if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = vm.heap.get_mut(*out_id) {
                for (i, &byte) in bytes.iter().enumerate() {
                    dst[*offset as usize + i] = byte as i8;
                }
            }
            bytes.len() as u64
        }
        CipherOutput::IntoBuffer(buffer_id) => {
            let (arr_id, offset, position) = match vm.heap.get(*buffer_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get(crate::vm::FIELD_ARRAY).copied().unwrap_or(0),
                    fields.get(crate::vm::FIELD_OFFSET).copied().unwrap_or(0) as usize,
                    fields.get(crate::vm::FIELD_POSITION).copied().unwrap_or(0) as usize,
                ),
                _ => (0, 0, 0),
            };

            if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = vm.heap.get_mut(arr_id) {
                for (i, &byte) in bytes.iter().enumerate() {
                    dst[offset + position + i] = byte as i8;
                }
            }
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(*buffer_id) {
                fields.insert(crate::vm::FIELD_POSITION.to_string(), (position + bytes.len()) as u32);
            }
            bytes.len() as u64
        }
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
        if let Some(&state_id) = fields.get("sr_state")
            && let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get(state_id) {
            out.state = Some(to_u8_vec(b));
        }

        if let Some(&rem_id) = fields.get("sr_rem")
            && let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get(rem_id) {
            out.remainder = to_u8_vec(b);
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
    let num_bytes = bits.div_ceil(8) as usize;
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




fn signature_digest_algo(algo: &str) -> Option<&'static str> {
    match algo.to_ascii_uppercase().replace('-', "").as_str() {
        "SHA1WITHRSA" => Some("SHA-1"),
        "SHA256WITHRSA" => Some("SHA-256"),
        "SHA384WITHRSA" => Some("SHA-384"),
        "SHA512WITHRSA" => Some("SHA-512"),
        _ => None,
    }
}

fn is_supported_securerandom_algo(algo: &str) -> bool {
    matches!(
        algo.to_ascii_uppercase().as_str(),
        "SHA1PRNG" | "NATIVEPRNG" | "NATIVEPRNGBLOCKING" | "NATIVEPRNGNONBLOCKING" | "DRBG" | "WINDOWS-PRNG"
    )
}

// KeyGenerator deliberately generates for more algorithms than Cipher
// can use: generation is real OS-random key material with correct
// lengths and DES parity, and the encoded key is usable outside this
// VM, while Cipher itself is AES-only and Mac is HMAC-only. That gap
// is documented in COMPATIBILITY.md rather than narrowing generation
// to fail where Java and Android both succeed.
fn keygenerator_canonical_algo(algo: &str) -> Option<&'static str> {
    match algo.to_ascii_uppercase().replace('-', "").as_str() {
        "AES" => Some("AES"),
        "DES" => Some("DES"),
        "DESEDE" => Some("DESede"),
        "ARCFOUR" => Some("ARCFOUR"),
        "CHACHA20" => Some("ChaCha20"),
        "BLOWFISH" => Some("Blowfish"),
        "HMACMD5" => Some("HmacMD5"),
        "HMACSHA1" => Some("HmacSHA1"),
        "HMACSHA224" => Some("HmacSHA224"),
        "HMACSHA256" => Some("HmacSHA256"),
        "HMACSHA384" => Some("HmacSHA384"),
        "HMACSHA512" => Some("HmacSHA512"),
        _ => None,
    }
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
        _ if mac_digest_algo(algo).is_some() => 256,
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
        if upper == "AES" {
            return Err(
                "java.security.InvalidParameterException: Wrong keysize: must be equal to 128, 192 or 256"
                    .to_string(),
            );
        }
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

fn password_utf8(chars: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0;

    while i < chars.len() {
        let unit = chars[i];
        if (0xd800..0xdc00).contains(&unit) && i + 1 < chars.len() && (0xdc00..0xe000).contains(&chars[i + 1]) {
            let code = 0x10000 + (((unit as u32 - 0xd800) << 10) | (chars[i + 1] as u32 - 0xdc00));
            let mut buf = [0u8; 4];
            out.extend_from_slice(char::from_u32(code).unwrap().encode_utf8(&mut buf).as_bytes());
            i += 2;
        } else if (0xd800..0xe000).contains(&unit) {
            // Unpaired surrogate: Java UTF-8 encoding substitutes '?'.
            out.push(b'?');
            i += 1;
        } else {
            let mut buf = [0u8; 4];
            out.extend_from_slice(char::from_u32(unit as u32).unwrap().encode_utf8(&mut buf).as_bytes());
            i += 1;
        }
    }

    out
}

fn pbkdf2(hmac_algo: &str, password: &[u8], salt: &[u8], iterations: u32, dk_len: usize) -> Result<Vec<u8>, String> {
    let digest_algo = mac_digest_algo(hmac_algo).ok_or_else(|| no_such_algorithm(hmac_algo))?;

    // Precompute the HMAC pad states once: at modern iteration counts
    // re-keying HMAC from scratch every iteration, including hashing
    // a long password again, is the dominant cost.
    let (ipad, opad) = hmac_pads(digest_algo, password)?;
    let mut inner_base = digest_state::DigestState::fresh(digest_algo)?;
    inner_base.update(&ipad);
    let mut outer_base = digest_state::DigestState::fresh(digest_algo)?;
    outer_base.update(&opad);

    let hmac = |data: &[u8]| {
        let mut inner = inner_base.clone();
        inner.update(data);
        let inner_digest = inner.finalize();

        let mut outer = outer_base.clone();
        outer.update(&inner_digest);
        outer.finalize()
    };

    let mut derived = Vec::with_capacity(dk_len);
    let mut block_index = 1u32;

    while derived.len() < dk_len {
        let mut first_input = salt.to_vec();
        first_input.extend_from_slice(&block_index.to_be_bytes());
        let mut u = hmac(&first_input);
        let mut block = u.clone();

        for _ in 1..iterations {
            u = hmac(&u);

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
        Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_ENCODED).copied().unwrap_or(0),
        _ => 0,
    };

    let der = match vm.heap.get(enc_id) {
        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => to_u8_vec(b),
        _ => return None,
    };

    crate::crypto::parse_x509_cert(&der)
}

fn instance_string_field(vm: &crate::vm::Vm, id: u32, name: &str) -> String {
    let value_id = field_u32(vm, id, name);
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
// peek does not advance, for callers that must validate before
// consuming the caller's input.
fn peek_byte_buffer_bytes(vm: &crate::vm::Vm, id: u32) -> Option<(Vec<u8>, u32)> {
    let (arr_id, offset, position, limit) = match vm.heap.get(id) {
        Some(DalvikObject::Instance { class_name, fields }) if &**class_name == "Ljava/nio/ByteBuffer;" => (
            fields.get(crate::vm::FIELD_ARRAY).copied().unwrap_or(0),
            fields.get(crate::vm::FIELD_OFFSET).copied().unwrap_or(0) as usize,
            fields.get(crate::vm::FIELD_POSITION).copied().unwrap_or(0) as usize,
            fields.get(crate::vm::FIELD_LIMIT).copied().unwrap_or(0) as usize,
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

    Some((bytes, limit as u32))
}

fn take_byte_buffer_bytes(vm: &mut crate::vm::Vm, id: u32) -> Option<Vec<u8>> {
    let (bytes, limit) = peek_byte_buffer_bytes(vm, id)?;

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id) {
        fields.insert(crate::vm::FIELD_POSITION.to_string(), limit);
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

struct Transformation {
    algorithm: String,
    mode: String,
    padding: String,
}

fn validate_cipher_transformation(t: &str) -> Result<Transformation, String> {
    // The JDK names the whole transformation in this message, not
    // just the unsupported part.
    let no_provider = || {
        format!("java.security.NoSuchAlgorithmException: Cannot find any provider supporting {t}")
    };
    let parts: Vec<&str> = t.split('/').collect();
    if parts.len() > 3 || parts.iter().any(|part| part.is_empty()) {
        return Err(no_provider());
    }

    let algorithm = parts[0].to_ascii_uppercase();
    if algorithm != "AES" && algorithm != "RSA" {
        return Err(no_provider());
    }

    let mode = parts.get(1).copied().unwrap_or("ECB").to_ascii_uppercase();
    let mode_ok = if algorithm == "RSA" {
        mode == "ECB"
    } else {
        mode == "ECB" || mode == "CBC"
    };
    if !mode_ok {
        return Err(no_provider());
    }

    let default_padding = if algorithm == "RSA" { "PKCS1Padding" } else { "PKCS5Padding" };
    let padding = parts.get(2).copied().unwrap_or(default_padding).to_string();
    let padding_ok = if algorithm == "RSA" {
        padding.eq_ignore_ascii_case("PKCS1Padding")
    } else {
        padding.eq_ignore_ascii_case("PKCS5Padding")
            || padding.eq_ignore_ascii_case("PKCS7Padding")
            || padding.eq_ignore_ascii_case("NoPadding")
    };
    if !padding_ok {
        return Err(format!("javax.crypto.NoSuchPaddingException: {padding}"));
    }

    Ok(Transformation { algorithm, mode, padding })
}

fn extract_key_bytes(heap: &crate::vm::Heap, key_id: u32) -> Vec<u8> {
    if let Some(obj) = heap.get(key_id) {
        match obj {
            DalvikObject::Array { data: ArrayData::Byte(b), .. } => {
                b.iter().map(|&x| x as u8).collect()
            }
            DalvikObject::Instance { fields, .. } => {
                let bytes_id = fields.get("keyBytes")
                    .or_else(|| fields.get(crate::vm::FIELD_ENCODED))
                    .or_else(|| fields.get(crate::vm::FIELD_KEY))
                    .copied()
                    .unwrap_or(0);
                if bytes_id != 0
                    && let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = heap.get(bytes_id) {
                    return b.iter().map(|&x| x as u8).collect();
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

                if iv_id != 0
                    && let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = heap.get(iv_id) {
                    return b.iter().map(|&x| x as u8).collect();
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
