//! Проверенные реализации RustCrypto и привязка ключа учётной записью Windows (DPAPI).
/// Случайные байты от операционной системы.
pub fn random(n: usize) -> Result<Vec<u8>, String> {
    let mut bytes = vec![0u8; n];
    random_fill(&mut bytes)?;
    Ok(bytes)
}

pub fn random_array<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    random_fill(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
thread_local! {
    pub(crate) static RANDOM_UNAVAILABLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn random_fill(bytes: &mut [u8]) -> Result<(), String> {
    #[cfg(test)]
    if RANDOM_UNAVAILABLE.get() {
        return Err("системный генератор случайных чисел недоступен".into());
    }
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        extern "system" {
            fn BCryptGenRandom(alg: *mut core::ffi::c_void, buf: *mut u8, len: u32, flags: u32) -> i32;
        }
        let len = u32::try_from(bytes.len()).map_err(|_| "слишком большой запрос к генератору")?;
        if unsafe { BCryptGenRandom(core::ptr::null_mut(), bytes.as_mut_ptr(), len, 2) } != 0 {
            return Err("системный генератор случайных чисел недоступен".into());
        }
    }
    #[cfg(not(windows))]
    {
        use std::io::Read;
        std::fs::File::open("/dev/urandom").and_then(|mut file| file.read_exact(bytes))
            .map_err(|e| format!("системный генератор случайных чисел недоступен: {}", e))?;
    }
    Ok(())
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(data).into()
}

// Backward compatibility only: PVX1 and old (v2) password-protected key files.
pub fn pbkdf2(password: &[u8], salt: &[u8], iter: u32) -> [u8; 32] {
    pbkdf2::pbkdf2_hmac_array::<sha2::Sha256, 32>(password, salt, iter)
}

pub fn normalize_code(code: &str) -> String {
    code.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_uppercase).collect()
}

// The PVP1 envelope used this exact derivation. New packages never call it.
pub fn legacy_pack_key(code: &str, salt: &[u8]) -> [u8; 32] {
    let norm = zeroize::Zeroizing::new(normalize_code(code));
    let mut k = sha256(&[salt, norm.as_bytes()].concat());
    for _ in 0..20_000 {
        use sha2::Digest;
        k = sha2::Sha256::new().chain_update(k).chain_update(salt).finalize().into();
    }
    k
}

// This profile is part of the on-disk format: never change its parameters in place.
pub fn argon_key(password: &[u8], salt: &[u8]) -> Result<[u8; 32], String> {
    use argon2::{Algorithm, Argon2, Params, Version};
    if salt.len() != 16 { return Err("недопустимая соль ключа".into()); }
    let params = Params::new(19_456, 2, 1, Some(32)).map_err(|_| "параметры Argon2id")?;
    let mut out = [0; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password, salt, &mut out)
        .map_err(|_| "не удалось получить ключ Argon2id")?;
    Ok(out)
}

pub fn seal(v2: bool, key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], plain: &[u8]) -> Result<Vec<u8>, String> {
    if v2 {
        use aes_gcm::aead::{Aead, KeyInit, Payload};
        aes_gcm::Aes256Gcm::new(key.into()).encrypt(nonce.into(), Payload { msg: plain, aad }).ok()
    } else {
        use chacha20poly1305::aead::{Aead, KeyInit, Payload};
        chacha20poly1305::ChaCha20Poly1305::new(key.into()).encrypt(nonce.into(), Payload { msg: plain, aad }).ok()
    }.ok_or_else(|| "не удалось запечатать данные".into())
}

pub fn open(v2: bool, key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    if v2 {
        use aes_gcm::aead::{Aead, KeyInit, Payload};
        aes_gcm::Aes256Gcm::new(key.into()).decrypt(nonce.into(), Payload { msg: sealed, aad }).ok()
    } else {
        use chacha20poly1305::aead::{Aead, KeyInit, Payload};
        chacha20poly1305::ChaCha20Poly1305::new(key.into()).decrypt(nonce.into(), Payload { msg: sealed, aad }).ok()
    }
}

// ---------- DPAPI: ключ, защищённый учётной записью Windows ----------

#[cfg(windows)]
mod dpapi {
    use core::ffi::c_void;
    #[repr(C)]
    struct Blob {
        cb: u32,
        pb: *mut u8,
    }
    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(data_in: *const Blob, descr: *const u16, entropy: *const Blob, reserved: *mut c_void, prompt: *mut c_void, flags: u32, data_out: *mut Blob) -> i32;
        fn CryptUnprotectData(data_in: *const Blob, descr: *mut *mut u16, entropy: *const Blob, reserved: *mut c_void, prompt: *mut c_void, flags: u32, data_out: *mut Blob) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(h: *mut c_void) -> *mut c_void;
    }
    const UI_FORBIDDEN: u32 = 0x1;

    fn call(data: &[u8], protect: bool) -> Option<Vec<u8>> {
        let mut buf = data.to_vec();
        let inp = Blob { cb: buf.len() as u32, pb: buf.as_mut_ptr() };
        let mut out = Blob { cb: 0, pb: core::ptr::null_mut() };
        let ok = unsafe {
            if protect {
                CryptProtectData(&inp, core::ptr::null(), core::ptr::null(), core::ptr::null_mut(), core::ptr::null_mut(), UI_FORBIDDEN, &mut out)
            } else {
                CryptUnprotectData(&inp, core::ptr::null_mut(), core::ptr::null(), core::ptr::null_mut(), core::ptr::null_mut(), UI_FORBIDDEN, &mut out)
            }
        };
        super::wipe(&mut buf);
        if ok == 0 || out.pb.is_null() {
            return None;
        }
        let v = unsafe {
            let buffer = std::slice::from_raw_parts_mut(out.pb, out.cb as usize);
            let result = buffer.to_vec();
            if !protect {
                super::wipe(buffer);
            }
            LocalFree(out.pb as *mut c_void);
            result
        };
        Some(v)
    }
    pub fn protect(d: &[u8]) -> Option<Vec<u8>> {
        call(d, true)
    }
    pub fn unprotect(d: &[u8]) -> Option<Vec<u8>> {
        call(d, false)
    }
}

/// Защитить ключ учётной записью Windows. Не Windows (тестовый сервер) — как есть.
pub fn protect_key(k: &[u8]) -> Option<Vec<u8>> {
    #[cfg(windows)]
    {
        dpapi::protect(k)
    }
    #[cfg(not(windows))]
    {
        Some(k.to_vec())
    }
}

pub fn unprotect_key(b: &[u8]) -> Option<Vec<u8>> {
    #[cfg(windows)]
    {
        dpapi::unprotect(b)
    }
    #[cfg(not(windows))]
    {
        Some(b.to_vec())
    }
}

// ---------- код восстановления: base32 без похожих букв ----------

const B32: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

pub fn to_code(bytes: &[u8]) -> String {
    let mut out = String::new();
    let (mut acc, mut bits) = (0u32, 0);
    for &b in bytes {
        acc = (acc << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(B32[((acc >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(B32[((acc << (5 - bits)) & 31) as usize] as char);
    }
    out.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).to_string()).collect::<Vec<_>>().join("-")
}

pub fn from_code(code: &str, len: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in code.chars().filter(|c| c.is_alphanumeric()) {
        let c = c.to_ascii_uppercase();
        let v = B32.iter().position(|&x| x as char == c)? as u32;
        acc = (acc << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    (out.len() >= len).then(|| out[..len].to_vec())
}

#[cfg(test)]
mod tests {
    #[test]
    fn pbkdf2_vectors() {
        let h = |b: &[u8]| b.iter().map(|x| format!("{:02x}", x)).collect::<String>();
        assert_eq!(h(&super::pbkdf2(b"password", b"salt", 1)), "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b");
        assert_eq!(h(&super::pbkdf2(b"password", b"salt", 2)), "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43");
    }

    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        let s: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn sha256_vectors() {
        assert_eq!(sha256(b"abc").to_vec(), hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
        assert_eq!(sha256(b"").to_vec(), hex("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"));
        assert_eq!(sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq").to_vec(), hex("248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"));
    }

    #[test]
    fn aes256_empty_nist() {
        let c = seal(true, &[0;32], &[0;12], &[], &[]).unwrap();
        assert_eq!(c, hex("530f8afbc74536b9a963b4f1c4cb738b"));
    }

    #[test]
    fn aead_vector() {
        // RFC 8439, 2.8.2
        let key: [u8; 32] = hex("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f").try_into().unwrap();
        let nonce: [u8; 12] = hex("070000004041424344454647").try_into().unwrap();
        let aad = hex("50515253c0c1c2c3c4c5c6c7");
        let pt = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
        let sealed = seal(false, &key, &nonce, &aad, pt).unwrap();
        let (ct, tag) = sealed.split_at(sealed.len() - 16);
        assert_eq!(&ct[..16], &hex("d31a8d34648e60db7b86afbc53ef7ec2")[..]);
        assert_eq!(tag.to_vec(), hex("1ae10b594f09e26a7e902ecbd0600691"));
        assert_eq!(open(false, &key, &nonce, &aad, &sealed).unwrap(), pt.to_vec());
        let mut bad = sealed.clone();
        bad[3] ^= 1;
        assert!(open(false, &key, &nonce, &aad, &bad).is_none());
    }

    #[test]
    fn codes() {
        let k = random(32).unwrap();
        let c = to_code(&k);
        assert_eq!(from_code(&c, 32).unwrap(), k);
        assert_eq!(from_code(&c.to_lowercase().replace('-', " "), 32).unwrap(), k);
        assert_ne!(random(16).unwrap(), random(16).unwrap());
    }
}
/// Очистить принадлежащий вызывающему буфер с секретом.
pub(super) fn wipe(bytes: &mut [u8]) {
    use zeroize::Zeroize;
    bytes.zeroize();
}
