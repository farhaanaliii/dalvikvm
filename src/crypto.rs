use base64::prelude::*;
use rsa::pkcs1::{DecodeRsaPrivateKey, DecodeRsaPublicKey};
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey};
use rsa::pkcs1v15::{SigningKey, VerifyingKey};
use rsa::signature::{SignatureEncoding, Signer, Verifier};
use rsa::{RsaPrivateKey, RsaPublicKey};
use sha2::{Sha256, Sha512};

use crate::vm::{ArrayData, DalvikObject, Vm};

pub fn sign_rsa_pkcs1v15(key_der: &[u8], data: &[u8], alg: &str) -> Result<Vec<u8>, String> {
    let key = RsaPrivateKey::from_pkcs8_der(key_der)
        .or_else(|_| RsaPrivateKey::from_pkcs1_der(key_der))
        .map_err(|e| format!("Failed to parse RSA private key: {e}"))?;

    let alg_lower = alg.to_ascii_lowercase();

    if alg_lower.contains("sha1") {
        let signing_key = SigningKey::<sha1::Sha1>::new(key);
        Ok(signing_key.sign(data).to_vec())
    } else if alg_lower.contains("sha512") {
        let signing_key = SigningKey::<Sha512>::new(key);
        Ok(signing_key.sign(data).to_vec())
    } else {
        let signing_key = SigningKey::<Sha256>::new(key);
        Ok(signing_key.sign(data).to_vec())
    }
}

pub fn verify_rsa_pkcs1v15(pubkey_der: &[u8], data: &[u8], signature: &[u8], alg: &str) -> Result<bool, String> {
    let key = RsaPublicKey::from_public_key_der(pubkey_der)
        .or_else(|_| RsaPublicKey::from_pkcs1_der(pubkey_der))
        .map_err(|e| format!("Failed to parse RSA public key: {e}"))?;

    let rsa_sig = rsa::pkcs1v15::Signature::try_from(signature)
        .map_err(|e| format!("Invalid signature format: {e}"))?;

    let alg_lower = alg.to_ascii_lowercase();

    if alg_lower.contains("sha1") {
        let verifying_key = VerifyingKey::<sha1::Sha1>::new(key);
        Ok(verifying_key.verify(data, &rsa_sig).is_ok())
    } else if alg_lower.contains("sha512") {
        let verifying_key = VerifyingKey::<Sha512>::new(key);
        Ok(verifying_key.verify(data, &rsa_sig).is_ok())
    } else {
        let verifying_key = VerifyingKey::<Sha256>::new(key);
        Ok(verifying_key.verify(data, &rsa_sig).is_ok())
    }
}

pub fn sign_rsa_pkcs1v15_sha256(key_der: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    sign_rsa_pkcs1v15(key_der, data, "SHA256withRSA")
}

pub struct X509CertInfo {
    pub raw_der: Vec<u8>,
    pub serial_number: Vec<u8>,
    pub subject_public_key_info: Vec<u8>,
    pub subject_dn: String,
    pub issuer_dn: String,
    pub issuer_der: Vec<u8>,
    pub subject_der: Vec<u8>,
    pub sig_alg_name: String,
}

pub fn read_all_stream_bytes(vm: &Vm, stream_id: u32) -> Vec<u8> {
    let mut current_id = stream_id;
    while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(current_id) {
        if !fields.contains_key("buf") {
            if let Some(&in_id) = fields.get("in") {
                if in_id != 0 && in_id != current_id {
                    current_id = in_id;
                    continue;
                }
            }
        }

        break;
    }

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(current_id) {
        let buf_id = fields.get("buf").copied().unwrap_or(0);
        let count = fields.get("count").copied().unwrap_or(0) as usize;
        let pos = fields.get("pos").copied().unwrap_or(0) as usize;

        if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get(buf_id) {
            let total = count.min(b.len());
            if pos < total {
                return b[pos..total].iter().map(|&x| x as u8).collect();
            }
        }
    }

    Vec::new()
}

pub fn alloc_x509_certificate(vm: &mut Vm, info: Option<&X509CertInfo>) -> u32 {
    let mut fields = crate::fast_hash::FastHashMap::default();
    if let Some(ci) = info {
        let der_i8: Vec<i8> = ci.raw_der.iter().map(|&b| b as i8).collect();
        let der_id = vm.heap.alloc(DalvikObject::Array {
            element_type: crate::vm::intern_class_name("B"),
            data: ArrayData::Byte(der_i8),
        });

        fields.insert("encoded".to_string(), der_id);

        let sub_id = vm.heap.alloc_string(&ci.subject_dn);
        let sub_der_i8: Vec<i8> = ci.subject_der.iter().map(|&b| b as i8).collect();
        let sub_der_id = vm.heap.alloc(DalvikObject::Array {
            element_type: crate::vm::intern_class_name("B"),
            data: ArrayData::Byte(sub_der_i8),
        });

        let sub_principal = vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljavax/security/auth/x500/X500Principal;"),
            fields: {
                let mut f = crate::fast_hash::FastHashMap::default();
                f.insert("name".to_string(), sub_id);
                f.insert("encoded".to_string(), sub_der_id);
                f.into()
            },
        });

        fields.insert("subjectDN".to_string(), sub_principal);

        let iss_id = vm.heap.alloc_string(&ci.issuer_dn);
        let iss_der_i8: Vec<i8> = ci.issuer_der.iter().map(|&b| b as i8).collect();
        let iss_der_id = vm.heap.alloc(DalvikObject::Array {
            element_type: crate::vm::intern_class_name("B"),
            data: ArrayData::Byte(iss_der_i8),
        });

        let iss_principal = vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljavax/security/auth/x500/X500Principal;"),
            fields: {
                let mut f = crate::fast_hash::FastHashMap::default();
                f.insert("name".to_string(), iss_id);
                f.insert("encoded".to_string(), iss_der_id);
                f.into()
            },
        });

        fields.insert("issuerDN".to_string(), iss_principal);

        let spki_i8: Vec<i8> = ci.subject_public_key_info.iter().map(|&b| b as i8).collect();
        let spki_id = vm.heap.alloc(DalvikObject::Array {
            element_type: crate::vm::intern_class_name("B"),
            data: ArrayData::Byte(spki_i8),
        });

        let pubkey_id = vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/security/interfaces/RSAPublicKey;"),
            fields: {
                let mut f = crate::fast_hash::FastHashMap::default();
                f.insert("encoded".to_string(), spki_id);
                f.into()
            },
        });

        fields.insert("publicKey".to_string(), pubkey_id);

        let sig_alg_id = vm.heap.alloc_string(&ci.sig_alg_name);
        fields.insert("sigAlgName".to_string(), sig_alg_id);

        let serial_i8: Vec<i8> = ci.serial_number.iter().map(|&b| b as i8).collect();
        let serial_arr_id = vm.heap.alloc(DalvikObject::Array {
            element_type: crate::vm::intern_class_name("B"),
            data: ArrayData::Byte(serial_i8),
        });

        let serial_obj = vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/math/BigInteger;"),
            fields: {
                let mut f = crate::fast_hash::FastHashMap::default();
                f.insert("bytes".to_string(), serial_arr_id);
                f.into()
            },
        });

        fields.insert("serialNumber".to_string(), serial_obj);
    }

    vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/security/cert/X509Certificate;"),
        fields: fields.into(),
    })
}

pub fn alloc_x509_from_stream(vm: &mut Vm, stream_id: u32) -> u32 {
    let raw = read_all_stream_bytes(vm, stream_id);
    let info = parse_x509_cert(&raw);

    alloc_x509_certificate(vm, info.as_ref())
}

pub fn parse_x509_cert(input: &[u8]) -> Option<X509CertInfo> {
    let der_bytes = if let Some(start) = input
        .windows(27)
        .position(|w| w == b"-----BEGIN CERTIFICATE-----")
    {
        let after_start = &input[start + 27..];
        let end = after_start
            .windows(25)
            .position(|w| w == b"-----END CERTIFICATE-----")
            .unwrap_or(after_start.len());

        let b64_clean: Vec<u8> = after_start[..end]
            .iter()
            .copied()
            .filter(|&b| !b.is_ascii_whitespace())
            .collect();

        BASE64_STANDARD.decode(&b64_clean).ok()?
    } else {
        input.to_vec()
    };

    if der_bytes.is_empty() || der_bytes[0] != 0x30 {
        return None;
    }

    let mut off = 1;
    let _cert_len = parse_der_len(&der_bytes, &mut off)?;
    if off >= der_bytes.len() || der_bytes[off] != 0x30 {
        return None;
    }

    let _tbs_start = off;
    off += 1;

    let tbs_len = parse_der_len(&der_bytes, &mut off)?;
    let tbs_end = off + tbs_len;

    if tbs_end > der_bytes.len() {
        return None;
    }

    if off < tbs_end && der_bytes[off] == 0xa0 {
        off += 1;
        let vlen = parse_der_len(&der_bytes, &mut off)?;
        off += vlen;
    }

    let mut serial_number = Vec::new();
    if off < tbs_end && der_bytes[off] == 0x02 {
        off += 1;
        let slen = parse_der_len(&der_bytes, &mut off)?;
        if off + slen <= der_bytes.len() {
            serial_number = der_bytes[off..off + slen].to_vec();
        }

        off += slen;
    }

    let sig_alg_name = "SHA256withRSA".to_string();
    if off < tbs_end && der_bytes[off] == 0x30 {
        off += 1;
        let alen = parse_der_len(&der_bytes, &mut off)?;
        off += alen;
    }

    let mut issuer_dn = "CN=Android Debug,O=Android,C=US".to_string();
    let mut issuer_der = Vec::new();
    if off < tbs_end && der_bytes[off] == 0x30 {
        let iss_start = off;
        off += 1;
        let ilen = parse_der_len(&der_bytes, &mut off)?;
        off += ilen;

        let iss_slice = &der_bytes[iss_start..off];
        issuer_der = iss_slice.to_vec();

        if let Some(dn) = extract_dn(iss_slice) {
            issuer_dn = dn;
        }
    }

    if off < tbs_end && der_bytes[off] == 0x30 {
        off += 1;
        let vlen = parse_der_len(&der_bytes, &mut off)?;
        off += vlen;
    }

    let mut subject_dn = issuer_dn.clone();
    let mut subject_der = issuer_der.clone();
    if off < tbs_end && der_bytes[off] == 0x30 {
        let sub_start = off;
        off += 1;
        let slen = parse_der_len(&der_bytes, &mut off)?;
        off += slen;

        let sub_slice = &der_bytes[sub_start..off];
        subject_der = sub_slice.to_vec();

        if let Some(dn) = extract_dn(sub_slice) {
            subject_dn = dn;
        }
    }

    let mut spki = Vec::new();
    if off < tbs_end && der_bytes[off] == 0x30 {
        let spki_start = off;
        off += 1;
        let splen = parse_der_len(&der_bytes, &mut off)?;
        off += splen;
        spki = der_bytes[spki_start..off].to_vec();
    }

    Some(X509CertInfo {
        raw_der: der_bytes,
        serial_number,
        subject_public_key_info: spki,
        subject_dn,
        issuer_dn,
        issuer_der,
        subject_der,
        sig_alg_name,
    })
}

fn parse_der_len(bytes: &[u8], offset: &mut usize) -> Option<usize> {
    if *offset >= bytes.len() {
        return None;
    }

    let b = bytes[*offset];
    *offset += 1;

    if b < 0x80 {
        Some(b as usize)
    } else {
        let count = (b & 0x7f) as usize;
        if count == 0 || count > 4 || *offset + count > bytes.len() {
            return None;
        }

        let mut len = 0usize;

        for _ in 0..count {
            len = (len << 8) | (bytes[*offset] as usize);
            *offset += 1;
        }

        Some(len)
    }
}

pub fn extract_dn(bytes: &[u8]) -> Option<String> {
    let mut parts = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x13 || bytes[i] == 0x0c {
            let mut off = i + 1;
            if let Some(len) = parse_der_len(bytes, &mut off) {
                if off + len <= bytes.len() {
                    if let Ok(s) = std::str::from_utf8(&bytes[off..off + len]) {
                        parts.push(s.to_string());
                    }

                    i = off + len;

                    continue;
                }
            }
        }

        i += 1;
    }

    if parts.is_empty() {
        None
    } else {
        Some(parts.join(", "))
    }
}
