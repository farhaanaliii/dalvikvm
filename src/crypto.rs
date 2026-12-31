use base64::prelude::*;
use rsa::pkcs1::{DecodeRsaPrivateKey, DecodeRsaPublicKey};
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey};
use rsa::pkcs1v15::{SigningKey, VerifyingKey};
use rsa::signature::hazmat::{PrehashSigner, PrehashVerifier};
use rsa::signature::{SignatureEncoding, Verifier};
use rsa::traits::PublicKeyParts;
use rsa::{RsaPrivateKey, RsaPublicKey};
use sha2::{Sha256, Sha384, Sha512};

use crate::vm::{ArrayData, DalvikObject, Vm};

pub fn os_random_bytes(n: usize) -> Result<Vec<u8>, String> {
    let mut out = vec![0u8; n];

    #[cfg(unix)]
    {
        use std::io::Read;
        let mut file = std::fs::File::open("/dev/urandom")
            .map_err(|e| format!("java.security.ProviderException: OS RNG unavailable: {e}"))?;
        file.read_exact(&mut out)
            .map_err(|e| format!("java.security.ProviderException: OS RNG read failed: {e}"))?;
    }

    #[cfg(windows)]
    {
        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn SystemFunction036(buffer: *mut u8, length: u32) -> u8;
        }

        for chunk in out.chunks_mut(u32::MAX as usize) {
            // SAFETY: chunk is a valid writable slice and its length fits u32.
            let ok = unsafe { SystemFunction036(chunk.as_mut_ptr(), chunk.len() as u32) };

            if ok == 0 {
                return Err("java.security.ProviderException: OS RNG unavailable".to_string());
            }
        }
    }

    #[cfg(not(any(unix, windows)))]
    {
        return Err("java.security.ProviderException: OS RNG unavailable on this platform".to_string());
    }

    Ok(out)
}

// The rsa crate takes its randomness from a CryptoRngCore; the one
// OS source above is that randomness, so key generation and PKCS#1
// v1.5 encryption padding draw from the same place SecureRandom
// does. Callers probe os_random_bytes first so an unavailable OS
// RNG is a Java exception, never a panic inside fill_bytes.
struct OsRng;

impl rsa::rand_core::RngCore for OsRng {
    fn next_u32(&mut self) -> u32 {
        let mut bytes = [0u8; 4];
        self.fill_bytes(&mut bytes);
        u32::from_le_bytes(bytes)
    }

    fn next_u64(&mut self) -> u64 {
        let mut bytes = [0u8; 8];
        self.fill_bytes(&mut bytes);
        u64::from_le_bytes(bytes)
    }

    fn fill_bytes(&mut self, dest: &mut [u8]) {
        let bytes = os_random_bytes(dest.len()).expect("OS RNG probed by caller");
        dest.copy_from_slice(&bytes);
    }

    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rsa::rand_core::Error> {
        let bytes = os_random_bytes(dest.len())
            .map_err(|e| rsa::rand_core::Error::new(std::io::Error::other(e)))?;
        dest.copy_from_slice(&bytes);
        Ok(())
    }
}

impl rsa::rand_core::CryptoRng for OsRng {}

// Returns (X.509 SubjectPublicKeyInfo, PKCS#8) encodings, the two
// forms Java exposes through getEncoded.
pub fn generate_rsa_keypair(bits: usize) -> Result<(Vec<u8>, Vec<u8>), String> {
    os_random_bytes(1)?;
    let private = RsaPrivateKey::new(&mut OsRng, bits)
        .map_err(|e| format!("java.security.ProviderException: RSA key generation failed: {e}"))?;
    let public_der = RsaPublicKey::from(&private).to_public_key_der()
        .map_err(|e| format!("java.security.ProviderException: RSA public key encoding failed: {e}"))?
        .as_bytes().to_vec();
    let private_der = private.to_pkcs8_der()
        .map_err(|e| format!("java.security.ProviderException: RSA private key encoding failed: {e}"))?
        .as_bytes().to_vec();
    Ok((public_der, private_der))
}

// Canonical re-encoding of an X.509 RSA public key, or None when the
// bytes are not one. KeyFactory stores the canonical form so
// getEncoded round-trips byte for byte like the JDK.
pub fn canonical_rsa_public_der(der: &[u8]) -> Option<Vec<u8>> {
    let key = RsaPublicKey::from_public_key_der(der).ok()?;
    key.to_public_key_der().ok().map(|doc| doc.as_bytes().to_vec())
}

pub fn canonical_rsa_private_der(der: &[u8]) -> Option<Vec<u8>> {
    let key = RsaPrivateKey::from_pkcs8_der(der).ok()?;
    key.to_pkcs8_der().ok().map(|doc| doc.as_bytes().to_vec())
}

// Modulus size in bytes for either key encoding Java hands a Cipher
// (X.509 or PKCS#1 public, PKCS#8 or PKCS#1 private), or None when
// the bytes parse as neither.
pub fn rsa_key_size(key_der: &[u8]) -> Option<usize> {
    if let Ok(key) = RsaPublicKey::from_public_key_der(key_der).or_else(|_| RsaPublicKey::from_pkcs1_der(key_der)) {
        return Some(key.size());
    }
    RsaPrivateKey::from_pkcs8_der(key_der).or_else(|_| RsaPrivateKey::from_pkcs1_der(key_der))
        .ok().map(|key| key.size())
}

pub fn rsa_pkcs1_encrypt(key_der: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    os_random_bytes(1)?;
    // Java accepts a private key for encryption and uses its public
    // half; a public key parses directly.
    let key = RsaPublicKey::from_public_key_der(key_der)
        .or_else(|_| RsaPublicKey::from_pkcs1_der(key_der))
        .or_else(|_| RsaPrivateKey::from_pkcs8_der(key_der).map(|private| RsaPublicKey::from(&private)))
        .or_else(|_| RsaPrivateKey::from_pkcs1_der(key_der).map(|private| RsaPublicKey::from(&private)))
        .map_err(|_| "java.security.InvalidKeyException: failed to parse RSA key".to_string())?;
    if data.len() > key.size().saturating_sub(11) {
        return Err(format!("javax.crypto.IllegalBlockSizeException: Data must not be longer than {} bytes", key.size() - 11));
    }
    key.encrypt(&mut OsRng, rsa::Pkcs1v15Encrypt, data)
        .map_err(|e| format!("javax.crypto.IllegalBlockSizeException: {e}"))
}

pub fn rsa_pkcs1_decrypt(key_der: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    let key = match RsaPrivateKey::from_pkcs8_der(key_der).or_else(|_| RsaPrivateKey::from_pkcs1_der(key_der)) {
        Ok(key) => key,
        Err(_) => {
            // A public key in decrypt mode initializes in Java and
            // fails at doFinal as a padding error, not at init.
            if rsa_key_size(key_der).is_some() {
                return Err("javax.crypto.BadPaddingException: Padding error in verification".to_string());
            }
            return Err("java.security.InvalidKeyException: failed to parse RSA key".to_string());
        }
    };
    if data.len() > key.size() {
        return Err(format!("javax.crypto.IllegalBlockSizeException: Data must not be longer than {} bytes", key.size()));
    }
    key.decrypt(rsa::Pkcs1v15Encrypt, data)
        .map_err(|_| "javax.crypto.BadPaddingException: Padding error in decryption".to_string())
}

fn rsa_signature_alg(alg: &str) -> Result<&'static str, String> {
    match alg.to_ascii_uppercase().replace('-', "").as_str() {
        "SHA1WITHRSA" => Ok("SHA1"),
        "SHA256WITHRSA" => Ok("SHA256"),
        "SHA384WITHRSA" => Ok("SHA384"),
        "SHA512WITHRSA" => Ok("SHA512"),
        _ => Err(format!("java.security.NoSuchAlgorithmException: {alg}")),
    }
}

pub fn verify_rsa_pkcs1v15(pubkey_der: &[u8], data: &[u8], signature: &[u8], alg: &str) -> Result<bool, String> {
    let digest = rsa_signature_alg(alg)?;
    let key = RsaPublicKey::from_public_key_der(pubkey_der)
        .or_else(|_| RsaPublicKey::from_pkcs1_der(pubkey_der))
        .map_err(|e| format!("java.security.InvalidKeyException: failed to parse RSA public key: {e}"))?;

    // A signature whose length is not the modulus size is malformed
    // and throws SignatureException in Java; only a well-formed
    // mismatch returns false. The rsa crate accepts short signatures
    // and would collapse that distinction into false.
    if signature.len() != key.size() {
        return Err("java.security.SignatureException: invalid signature length".to_string());
    }
    let rsa_sig = rsa::pkcs1v15::Signature::try_from(signature)
        .map_err(|e| format!("java.security.SignatureException: invalid signature format: {e}"))?;

    let verified = match digest {
        "SHA1" => VerifyingKey::<sha1::Sha1>::new(key).verify(data, &rsa_sig).is_ok(),
        "SHA384" => VerifyingKey::<Sha384>::new(key).verify(data, &rsa_sig).is_ok(),
        "SHA512" => VerifyingKey::<Sha512>::new(key).verify(data, &rsa_sig).is_ok(),
        _ => VerifyingKey::<Sha256>::new(key).verify(data, &rsa_sig).is_ok(),
    };

    Ok(verified)
}

// Sign a precomputed digest: Signature.update streams into a bounded
// digest state, so by sign() time only the digest remains, never the
// whole message. The rsa crate builds the same DigestInfo prefix the
// one-shot Signer path builds.
pub fn sign_rsa_pkcs1v15_digest(key_der: &[u8], digest: &[u8], alg: &str) -> Result<Vec<u8>, String> {
    let digest_alg = rsa_signature_alg(alg)?;
    let key = RsaPrivateKey::from_pkcs8_der(key_der)
        .or_else(|_| RsaPrivateKey::from_pkcs1_der(key_der))
        .map_err(|e| format!("java.security.InvalidKeyException: failed to parse RSA private key: {e}"))?;

    let signed = match digest_alg {
        "SHA1" => SigningKey::<sha1::Sha1>::new(key).sign_prehash(digest),
        "SHA384" => SigningKey::<Sha384>::new(key).sign_prehash(digest),
        "SHA512" => SigningKey::<Sha512>::new(key).sign_prehash(digest),
        _ => SigningKey::<Sha256>::new(key).sign_prehash(digest),
    };

    signed.map(|sig| sig.to_vec()).map_err(|e| format!("java.security.SignatureException: {e}"))
}

pub fn verify_rsa_pkcs1v15_digest(pubkey_der: &[u8], digest: &[u8], signature: &[u8], alg: &str) -> Result<bool, String> {
    let digest_alg = rsa_signature_alg(alg)?;
    let key = RsaPublicKey::from_public_key_der(pubkey_der)
        .or_else(|_| RsaPublicKey::from_pkcs1_der(pubkey_der))
        .map_err(|e| format!("java.security.InvalidKeyException: failed to parse RSA public key: {e}"))?;

    // A signature whose length is not the modulus size is malformed
    // and throws SignatureException in Java; only a well-formed
    // mismatch returns false. The rsa crate accepts short signatures
    // and would collapse that distinction into false.
    if signature.len() != key.size() {
        return Err("java.security.SignatureException: invalid signature length".to_string());
    }
    let rsa_sig = rsa::pkcs1v15::Signature::try_from(signature)
        .map_err(|e| format!("java.security.SignatureException: invalid signature format: {e}"))?;

    let verified = match digest_alg {
        "SHA1" => VerifyingKey::<sha1::Sha1>::new(key).verify_prehash(digest, &rsa_sig).is_ok(),
        "SHA384" => VerifyingKey::<Sha384>::new(key).verify_prehash(digest, &rsa_sig).is_ok(),
        "SHA512" => VerifyingKey::<Sha512>::new(key).verify_prehash(digest, &rsa_sig).is_ok(),
        _ => VerifyingKey::<Sha256>::new(key).verify_prehash(digest, &rsa_sig).is_ok(),
    };

    Ok(verified)
}

#[derive(Clone, Debug, PartialEq)]
pub enum AltNameValue {
    Text(String),
    Bytes(Vec<u8>),
}

pub struct X509CertInfo {
    pub subject_alt_names: Option<Result<Vec<(u8, AltNameValue)>, String>>,
    pub issuer_alt_names: Option<Result<Vec<(u8, AltNameValue)>, String>>,
    pub raw_der: Vec<u8>,
    pub serial_number: Vec<u8>,
    pub subject_public_key_info: Vec<u8>,
    pub subject_dn: String,
    pub issuer_dn: String,
    pub issuer_der: Vec<u8>,
    pub subject_der: Vec<u8>,
    pub sig_alg_name: String,
    pub tbs_der: Vec<u8>,
    pub signature: Vec<u8>,
    pub not_before: Option<i64>,
    pub not_after: Option<i64>,
}

pub fn read_all_stream_bytes(vm: &Vm, stream_id: u32) -> Vec<u8> {
    let mut current_id = stream_id;
    while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(current_id) {
        if !fields.contains_key(crate::vm::FIELD_BUF)
            && let Some(&in_id) = fields.get(crate::vm::FIELD_IN)
            && in_id != 0 && in_id != current_id {
            current_id = in_id;
            continue;
        }

        break;
    }

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(current_id) {
        let buf_id = fields.get(crate::vm::FIELD_BUF).copied().unwrap_or(0);
        let count = fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize;
        let pos = fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize;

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
    let mut fields = crate::hash::InternalMap::default();
    if let Some(ci) = info {
        let der_i8: Vec<i8> = ci.raw_der.iter().map(|&b| b as i8).collect();
        let der_id = vm.heap.alloc(DalvikObject::Array {
            element_type: crate::vm::intern_class_name("B"),
            data: ArrayData::Byte(der_i8),
        });

        fields.insert(crate::vm::FIELD_ENCODED.to_string(), der_id);

        let sub_id = vm.heap.alloc_string(&ci.subject_dn);
        let sub_der_i8: Vec<i8> = ci.subject_der.iter().map(|&b| b as i8).collect();
        let sub_der_id = vm.heap.alloc(DalvikObject::Array {
            element_type: crate::vm::intern_class_name("B"),
            data: ArrayData::Byte(sub_der_i8),
        });

        let sub_principal = vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljavax/security/auth/x500/X500Principal;"),
            fields: {
                let mut f = crate::hash::InternalMap::default();
                f.insert(crate::vm::FIELD_NAME.to_string(), sub_id);
                f.insert(crate::vm::FIELD_ENCODED.to_string(), sub_der_id);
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
                let mut f = crate::hash::InternalMap::default();
                f.insert(crate::vm::FIELD_NAME.to_string(), iss_id);
                f.insert(crate::vm::FIELD_ENCODED.to_string(), iss_der_id);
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
                let mut f = crate::hash::InternalMap::default();
                f.insert(crate::vm::FIELD_ENCODED.to_string(), spki_id);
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
                let mut f = crate::hash::InternalMap::default();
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

fn der_element(bytes: &[u8], off: usize, limit: usize) -> Option<(u8, usize, usize)> {
    if off >= limit || limit > bytes.len() {
        return None;
    }

    let tag = bytes[off];
    let mut pos = off + 1;
    let len = parse_der_len(bytes, &mut pos)?;
    let end = pos.checked_add(len)?;

    if end > limit {
        return None;
    }

    Some((tag, pos, end))
}

fn decode_oid(bytes: &[u8]) -> Option<String> {
    let first = *bytes.first()?;
    let (arc0, arc1) = if first < 80 { (first / 40, first % 40) } else { (2, first - 80) };
    let mut parts = vec![arc0.to_string(), arc1.to_string()];
    let mut value: u64 = 0;
    let mut pending = false;

    for &b in &bytes[1..] {
        value = value.checked_mul(128)?.checked_add((b & 0x7f) as u64)?;
        pending = b & 0x80 != 0;

        if !pending {
            parts.push(value.to_string());
            value = 0;
        }
    }

    if pending {
        return None;
    }

    Some(parts.join("."))
}

fn sig_alg_name_for_oid(oid: &str) -> String {
    match oid {
        "1.2.840.113549.1.1.4" => "MD5withRSA".to_string(),
        "1.2.840.113549.1.1.5" => "SHA1withRSA".to_string(),
        "1.2.840.113549.1.1.11" => "SHA256withRSA".to_string(),
        "1.2.840.113549.1.1.12" => "SHA384withRSA".to_string(),
        "1.2.840.113549.1.1.13" => "SHA512withRSA".to_string(),
        "1.2.840.10045.4.3.2" => "SHA256withECDSA".to_string(),
        "1.2.840.10045.4.3.3" => "SHA384withECDSA".to_string(),
        "1.2.840.10045.4.3.4" => "SHA512withECDSA".to_string(),
        other => format!("OID.{other}"),
    }
}

fn parse_der_time(tag: u8, bytes: &[u8]) -> Option<i64> {
    let text = std::str::from_utf8(bytes).ok()?;
    let (year, rest) = match tag {
        0x17 if text.len() >= 11 => {
            let yy: i64 = text[..2].parse().ok()?;
            (if yy < 50 { 2000 + yy } else { 1900 + yy }, &text[2..])
        }
        0x18 if text.len() >= 13 => (text[..4].parse::<i64>().ok()?, &text[4..]),
        _ => return None,
    };

    if rest.len() < 9 {
        return None;
    }

    let month: i64 = rest[0..2].parse().ok()?;
    let day: i64 = rest[2..4].parse().ok()?;
    let hour: i64 = rest[4..6].parse().ok()?;
    let minute: i64 = rest[6..8].parse().ok()?;
    let second: i64 = rest[8..10].parse().ok()?;
    let zone = &rest[10..];

    let offset_secs: i64 = if zone == "Z" || zone.is_empty() {
        0
    } else if zone.len() == 5 && (zone.starts_with('+') || zone.starts_with('-')) {
        let zh: i64 = zone[1..3].parse().ok()?;
        let zm: i64 = zone[3..5].parse().ok()?;
        let total = zh * 3600 + zm * 60;

        if zone.starts_with('-') { -total } else { total }
    } else {
        return None;
    };

    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }

    let adjusted_year = if month <= 2 { year - 1 } else { year };
    let era = if adjusted_year >= 0 { adjusted_year } else { adjusted_year - 399 } / 400;
    let year_of_era = adjusted_year - era * 400;
    let month_prime = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146097 + day_of_era - 719468;

    Some(days * 86400 + hour * 3600 + minute * 60 + second - offset_secs)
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

    let (cert_tag, cert_content, cert_end) = der_element(&der_bytes, 0, der_bytes.len())?;
    if cert_tag != 0x30 {
        return None;
    }

    let (tbs_tag, tbs_content, tbs_end) = der_element(&der_bytes, cert_content, cert_end)?;
    if tbs_tag != 0x30 {
        return None;
    }

    let tbs_der = der_bytes[cert_content..tbs_end].to_vec();
    let (alg_tag, alg_content, alg_end) = der_element(&der_bytes, tbs_end, cert_end)?;
    if alg_tag != 0x30 {
        return None;
    }

    let (oid_tag, oid_content, oid_end) = der_element(&der_bytes, alg_content, alg_end)?;
    if oid_tag != 0x06 {
        return None;
    }

    let oid = decode_oid(&der_bytes[oid_content..oid_end])?;
    let sig_alg_name = sig_alg_name_for_oid(&oid);
    let (sig_tag, sig_content, sig_end) = der_element(&der_bytes, alg_end, cert_end)?;
    if sig_tag != 0x03 || sig_content >= sig_end || der_bytes[sig_content] != 0 {
        return None;
    }

    let signature = der_bytes[sig_content + 1..sig_end].to_vec();
    let mut off = tbs_content;

    if off < tbs_end && der_bytes[off] == 0xa0 {
        let (_, _, end) = der_element(&der_bytes, off, tbs_end)?;
        off = end;
    }

    let mut serial_number = Vec::new();
    if off < tbs_end && der_bytes[off] == 0x02 {
        let (_, content, end) = der_element(&der_bytes, off, tbs_end)?;
        serial_number = der_bytes[content..end].to_vec();
        off = end;
    }

    if off < tbs_end && der_bytes[off] == 0x30 {
        let (_, _, end) = der_element(&der_bytes, off, tbs_end)?;
        off = end;
    }

    let mut issuer_dn = String::new();
    let mut issuer_der = Vec::new();
    if off < tbs_end && der_bytes[off] == 0x30 {
        let (_, _, end) = der_element(&der_bytes, off, tbs_end)?;
        issuer_der = der_bytes[off..end].to_vec();

        if let Some(dn) = extract_dn(&issuer_der) {
            issuer_dn = dn;
        }
        off = end;
    }

    let mut not_before = None;
    let mut not_after = None;
    if off < tbs_end && der_bytes[off] == 0x30 {
        let (_, content, end) = der_element(&der_bytes, off, tbs_end)?;
        let (tag1, content1, end1) = der_element(&der_bytes, content, end)?;
        not_before = parse_der_time(tag1, &der_bytes[content1..end1]);
        let (tag2, content2, end2) = der_element(&der_bytes, end1, end)?;
        not_after = parse_der_time(tag2, &der_bytes[content2..end2]);
        off = end;
    }

    let mut subject_dn = issuer_dn.clone();
    let mut subject_der = issuer_der.clone();
    if off < tbs_end && der_bytes[off] == 0x30 {
        let (_, _, end) = der_element(&der_bytes, off, tbs_end)?;
        subject_der = der_bytes[off..end].to_vec();

        if let Some(dn) = extract_dn(&subject_der) {
            subject_dn = dn;
        }
        off = end;
    }

    let mut spki = Vec::new();
    if off < tbs_end && der_bytes[off] == 0x30 {
        let (_, _, end) = der_element(&der_bytes, off, tbs_end)?;
        spki = der_bytes[off..end].to_vec();
        off = end;
    }

    let (subject_alt_names, issuer_alt_names) = parse_alt_name_extensions(&der_bytes, off, tbs_end);

    Some(X509CertInfo {
        subject_alt_names,
        issuer_alt_names,
        raw_der: der_bytes,
        serial_number,
        subject_public_key_info: spki,
        subject_dn,
        issuer_dn,
        issuer_der,
        subject_der,
        sig_alg_name,
        tbs_der,
        signature,
        not_before,
        not_after,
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

fn decode_directory_string(tag: u8, bytes: &[u8]) -> Option<String> {
    match tag {
        0x0c => String::from_utf8(bytes.to_vec()).ok(),
        0x13 | 0x16 | 0x1a | 0x14 | 0x15 | 0x19 | 0x1b => {
            Some(bytes.iter().map(|&b| b as char).collect())
        }
        0x1e => {
            if bytes.len() % 2 != 0 {
                return None;
            }
            let units: Vec<u16> = bytes.as_chunks::<2>().0.iter()
                .map(|pair| u16::from_be_bytes(*pair)).collect();
            String::from_utf16(&units).ok()
        }
        0x1c => {
            if bytes.len() % 4 != 0 {
                return None;
            }
            bytes.as_chunks::<4>().0.iter()
                .map(|quad| char::from_u32(u32::from_be_bytes(*quad))).collect()
        }
        _ => None,
    }
}

// X.501 Name: SEQUENCE OF SET OF SEQUENCE { OID, value }. Returns
// RDNs in DER order, each a list of (oid, value) pairs.
fn parse_dn_rdns(bytes: &[u8]) -> Option<Vec<Vec<(String, String)>>> {
    let (tag, content, next) = der_element(bytes, 0, bytes.len())?;
    if tag != 0x30 || next != bytes.len() {
        return None;
    }
    let mut rdns = Vec::new();
    let mut off = content;
    while off < next {
        let (set_tag, set_content, set_next) = der_element(bytes, off, next)?;
        if set_tag != 0x31 || set_content == set_next {
            return None;
        }
        let mut inner = set_content;
        let mut rdn = Vec::new();
        while inner < set_next {
            let (seq_tag, seq_content, seq_next) = der_element(bytes, inner, set_next)?;
            if seq_tag != 0x30 {
                return None;
            }
            let (oid_tag, oid_content, oid_next) = der_element(bytes, seq_content, seq_next)?;
            if oid_tag != 0x06 {
                return None;
            }
            let oid = decode_oid(&bytes[oid_content..oid_next])?;
            let (value_tag, value_content, value_next) = der_element(bytes, oid_next, seq_next)?;
            if value_next != seq_next {
                return None;
            }
            let value = decode_directory_string(value_tag, &bytes[value_content..value_next])?;
            rdn.push((oid, value));
            inner = seq_next;
        }
        rdns.push(rdn);
        off = set_next;
    }
    Some(rdns)
}

fn dn_oid_name(oid: &str) -> String {
    match oid {
        "2.5.4.3" => "CN".to_string(),
        "2.5.4.6" => "C".to_string(),
        "2.5.4.7" => "L".to_string(),
        "2.5.4.8" => "ST".to_string(),
        "2.5.4.10" => "O".to_string(),
        "2.5.4.11" => "OU".to_string(),
        "2.5.4.5" => "SERIALNUMBER".to_string(),
        "1.2.840.113549.1.9.1" => "EMAILADDRESS".to_string(),
        other => format!("OID.{other}"),
    }
}

// RFC 1779 escaping, as JDK X500Principal.getName: a value holding
// separators must not read back as extra RDNs, or a crafted O value
// could inject a fake CN into hostname checks that parse the DN.
fn escape_dn_value(value: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = value.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        match c {
            ',' | '+' | '"' | '\\' | '<' | '>' | ';' | '=' => {
                out.push('\\');
                out.push(c);
            }
            '#' if i == 0 => out.push_str("\\#"),
            ' ' if i == 0 || i + 1 == chars.len() => out.push_str("\\ "),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\{:02X}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

pub fn extract_dn(bytes: &[u8]) -> Option<String> {
    // RFC 1779 order is most specific first: RDNs reverse DER order.
    let rdns = parse_dn_rdns(bytes)?;
    let parts: Vec<String> = rdns.iter().rev().map(|rdn| {
        rdn.iter()
            .map(|(oid, value)| format!("{}={}", dn_oid_name(oid), escape_dn_value(value)))
            .collect::<Vec<_>>().join("+")
    }).collect();
    Some(parts.join(","))
}

fn parse_general_names(bytes: &[u8]) -> Result<Vec<(u8, AltNameValue)>, String> {
    let bad = || "java.security.cert.CertificateParsingException: malformed alternative names".to_string();
    let (tag, content, next) = der_element(bytes, 0, bytes.len()).ok_or_else(bad)?;
    if tag != 0x30 || next != bytes.len() {
        return Err(bad());
    }
    let mut names = Vec::new();
    let mut off = content;
    while off < next {
        let (name_tag, name_content, name_next) = der_element(bytes, off, next).ok_or_else(bad)?;
        let kind = name_tag & 0x1f;
        if name_tag & 0xc0 != 0x80 || kind > 8 {
            return Err(bad());
        }
        let raw = &bytes[name_content..name_next];
        let value = match kind {
            1 | 2 | 6 => AltNameValue::Text(
                String::from_utf8(raw.to_vec()).map_err(|_| bad())?,
            ),
            4 => AltNameValue::Text(extract_dn(raw).ok_or_else(bad)?),
            7 => {
                let ip: std::net::IpAddr = match raw.len() {
                    4 => std::net::Ipv4Addr::new(raw[0], raw[1], raw[2], raw[3]).into(),
                    16 => {
                        let mut octets = [0u8; 16];
                        octets.copy_from_slice(raw);
                        std::net::Ipv6Addr::from(octets).into()
                    }
                    _ => return Err(bad()),
                };
                AltNameValue::Text(ip.to_string())
            }
            8 => AltNameValue::Text(decode_oid(raw).ok_or_else(bad)?),
            _ => AltNameValue::Bytes(raw.to_vec()),
        };
        names.push((kind, value));
        off = name_next;
    }
    Ok(names)
}

type AltNames = Option<Result<Vec<(u8, AltNameValue)>, String>>;

// Walk the optional TBS tail ([1]/[2] unique ids, [3] extensions)
// and pull subject/issuer alternative name extensions (2.5.29.17/18).
fn parse_alt_name_extensions(der: &[u8], mut off: usize, tbs_end: usize) -> (AltNames, AltNames) {
    let mut subject: AltNames = None;
    let mut issuer: AltNames = None;
    while off < tbs_end {
        let Some((tag, content, next)) = der_element(der, off, tbs_end) else { break };
        if tag == 0xa3 {
            if let Some((seq_tag, seq_content, seq_next)) = der_element(der, content, next)
                && seq_tag == 0x30 && seq_next == next {
                let mut ext_off = seq_content;
                while ext_off < seq_next {
                    let Some((ext_tag, ext_content, ext_next)) =
                        der_element(der, ext_off, seq_next) else { break };
                    if ext_tag == 0x30
                        && let Some((oid_tag, oid_content, oid_next)) =
                            der_element(der, ext_content, ext_next)
                        && oid_tag == 0x06
                        && let Some(oid) = decode_oid(&der[oid_content..oid_next])
                        && (oid == "2.5.29.17" || oid == "2.5.29.18") {
                        let mut value_off = oid_next;
                        if value_off < ext_next && der[value_off] == 0x01 {
                            if let Some((_, _, bool_next)) =
                                der_element(der, value_off, ext_next) {
                                value_off = bool_next;
                            }
                        }
                        let parsed = match der_element(der, value_off, ext_next) {
                            Some((0x04, value_content, value_next)) if value_next == ext_next => {
                                parse_general_names(&der[value_content..value_next])
                            }
                            _ => Err("java.security.cert.CertificateParsingException: malformed alternative names".to_string()),
                        };
                        if oid == "2.5.29.17" {
                            subject = Some(parsed);
                        } else {
                            issuer = Some(parsed);
                        }
                    }
                    ext_off = ext_next;
                }
            }
        }
        off = next;
    }
    (subject, issuer)
}

fn hostname_pattern_matches(pattern: &str, host: &str) -> bool {
    let pattern = pattern.trim_end_matches('.').to_ascii_lowercase();
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if pattern.is_empty() || host.is_empty() {
        return false;
    }
    if let Some(suffix) = pattern.strip_prefix("*.") {
        if suffix.is_empty() || suffix.contains('*') {
            return false;
        }
        return match host.split_once('.') {
            Some((label, rest)) => !label.is_empty() && rest == suffix,
            None => false,
        };
    }
    if pattern.contains('*') {
        return false;
    }
    pattern == host
}

// HTTPS hostname verification against one certificate: IP hosts
// match iPAddress SANs only; DNS hosts match dNSName SANs, with CN
// fallback only when the certificate carries no SAN extension.
pub fn verify_hostname(info: &X509CertInfo, host: &str) -> bool {
    let host = host.trim().trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match &info.subject_alt_names {
            Some(Ok(names)) => names.iter().any(|(kind, value)| {
                *kind == 7 && matches!(value, AltNameValue::Text(text)
                    if text.parse::<std::net::IpAddr>() == Ok(ip))
            }),
            _ => false,
        };
    }
    match &info.subject_alt_names {
        Some(Ok(names)) => names.iter().any(|(kind, value)| {
            *kind == 2 && matches!(value, AltNameValue::Text(text)
                if hostname_pattern_matches(text, host))
        }),
        Some(Err(_)) => false,
        None => match parse_dn_rdns(&info.subject_der) {
            Some(rdns) => rdns.iter().flatten().any(|(oid, value)| {
                oid == "2.5.4.3" && hostname_pattern_matches(value, host)
            }),
            None => false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dn_der(rdns: &[(&[u8], u8, &[u8])]) -> Vec<u8> {
        let mut body = Vec::new();
        for (oid, tag, value) in rdns {
            let mut seq = vec![0x06, oid.len() as u8];
            seq.extend_from_slice(oid);
            seq.push(*tag);
            seq.push(value.len() as u8);
            seq.extend_from_slice(value);
            body.push(0x31);
            body.push((seq.len() + 2) as u8);
            body.push(0x30);
            body.push(seq.len() as u8);
            body.extend_from_slice(&seq);
        }
        let mut out = vec![0x30, body.len() as u8];
        out.extend_from_slice(&body);
        out
    }

    #[test]
    fn dn_escapes_separators_and_reverses_rdns() {
        let der = dn_der(&[
            (&[0x55, 0x04, 0x0a], 0x0c, b"evil, CN=localhost"),
            (&[0x55, 0x04, 0x03], 0x0c, b"real.example"),
        ]);
        assert_eq!(
            extract_dn(&der).as_deref(),
            Some("CN=real.example,O=evil\\, CN\\=localhost"),
        );
    }

    #[test]
    fn dn_hostile_inputs_do_not_panic() {
        // Empty OID, truncated OID arc, odd BMPString, unknown tag.
        assert_eq!(extract_dn(&dn_der(&[(&[], 0x0c, b"x")])), None);
        assert_eq!(extract_dn(&dn_der(&[(&[0x55, 0x84], 0x0c, b"x")])), None);
        assert_eq!(extract_dn(&dn_der(&[(&[0x55, 0x04, 0x03], 0x1e, b"\x00a\x00")])), None);
        assert_eq!(extract_dn(&dn_der(&[(&[0x55, 0x04, 0x03], 0x02, b"\x01")])), None);
        assert_eq!(extract_dn(&[0x30, 0x00]).as_deref(), Some(""));
        assert_eq!(extract_dn(&[]), None);
        assert_eq!(decode_oid(&[0x88, 0x37]).as_deref(), Some("2.56.55"));
    }

    #[test]
    fn hostname_san_and_cn_rules() {
        let mut info = X509CertInfo {
            subject_alt_names: Some(Ok(vec![
                (2, AltNameValue::Text("*.example.com".to_string())),
                (7, AltNameValue::Text("127.0.0.1".to_string())),
            ])),
            issuer_alt_names: None,
            raw_der: Vec::new(),
            serial_number: Vec::new(),
            subject_public_key_info: Vec::new(),
            subject_dn: "CN=localhost".to_string(),
            issuer_dn: String::new(),
            issuer_der: Vec::new(),
            subject_der: dn_der(&[(&[0x55, 0x04, 0x03], 0x0c, b"localhost")]),
            sig_alg_name: String::new(),
            tbs_der: Vec::new(),
            signature: Vec::new(),
            not_before: None,
            not_after: None,
        };
        assert!(verify_hostname(&info, "a.example.com"));
        assert!(!verify_hostname(&info, "example.com"));
        assert!(!verify_hostname(&info, "a.b.example.com"));
        assert!(verify_hostname(&info, "127.0.0.1"));
        assert!(!verify_hostname(&info, "127.0.0.2"));
        // SAN present: CN must not rescue a wrong host.
        assert!(!verify_hostname(&info, "localhost"));
        info.subject_alt_names = None;
        assert!(verify_hostname(&info, "localhost"));
        assert!(!verify_hostname(&info, "127.0.0.1"));
    }
}
