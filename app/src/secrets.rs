//! Saved logins. Passwords and tokens are never written as plain text: each one is encrypted
//! with the Windows Data Protection API for the current Windows user, so the file is useless on
//! another account or another computer. On other systems nothing is saved.

use std::collections::HashMap;

fn path() -> std::path::PathBuf {
    crate::feeds::app_dir().join("logins.json")
}

#[cfg(windows)]
mod dpapi {
    use std::ffi::c_void;

    #[repr(C)]
    struct Blob {
        len: u32,
        data: *mut u8,
    }

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(input: *const Blob, descr: *const u16, entropy: *const Blob, reserved: *mut c_void, prompt: *mut c_void, flags: u32, output: *mut Blob) -> i32;
        fn CryptUnprotectData(input: *const Blob, descr: *mut *mut u16, entropy: *const Blob, reserved: *mut c_void, prompt: *mut c_void, flags: u32, output: *mut Blob) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(mem: *mut c_void) -> *mut c_void;
    }

    /// Never show a system prompt.
    const UI_FORBIDDEN: u32 = 0x1;
    /// Ties the encryption to this program's use, so another DPAPI blob cannot be swapped in.
    const ENTROPY: &[u8] = b"rdrflow terminal saved login";

    fn run(input: &[u8], protect: bool) -> Option<Vec<u8>> {
        let inp = Blob { len: input.len() as u32, data: input.as_ptr() as *mut u8 };
        let ent = Blob { len: ENTROPY.len() as u32, data: ENTROPY.as_ptr() as *mut u8 };
        let mut out = Blob { len: 0, data: std::ptr::null_mut() };
        // SAFETY: the blobs point at live slices for the duration of the call; the output buffer
        // is allocated by the system and released with LocalFree after it is copied.
        let ok = unsafe {
            if protect {
                CryptProtectData(&inp, std::ptr::null(), &ent, std::ptr::null_mut(), std::ptr::null_mut(), UI_FORBIDDEN, &mut out)
            } else {
                CryptUnprotectData(&inp, std::ptr::null_mut(), &ent, std::ptr::null_mut(), std::ptr::null_mut(), UI_FORBIDDEN, &mut out)
            }
        };
        if ok == 0 || out.data.is_null() {
            return None;
        }
        let bytes = unsafe { std::slice::from_raw_parts(out.data, out.len as usize).to_vec() };
        unsafe {
            LocalFree(out.data as *mut c_void);
        }
        Some(bytes)
    }

    pub fn protect(plain: &[u8]) -> Option<Vec<u8>> {
        run(plain, true)
    }
    pub fn unprotect(cipher: &[u8]) -> Option<Vec<u8>> {
        run(cipher, false)
    }
}

#[cfg(not(windows))]
mod dpapi {
    pub fn protect(_: &[u8]) -> Option<Vec<u8>> {
        None
    }
    pub fn unprotect(_: &[u8]) -> Option<Vec<u8>> {
        None
    }
}

/// Whether logins can be saved on this system.
pub fn available() -> bool {
    cfg!(windows)
}

fn to_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

pub fn encrypt(plain: &str) -> Option<String> {
    dpapi::protect(plain.as_bytes()).map(|b| to_hex(&b))
}

pub fn decrypt(hex: &str) -> Option<String> {
    String::from_utf8(dpapi::unprotect(&from_hex(hex)?)?).ok()
}

/// Saved values by name; entries that cannot be decrypted (another user, a damaged file) are dropped.
pub fn load() -> HashMap<String, String> {
    let Ok(text) = std::fs::read_to_string(path()) else { return HashMap::new() };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return HashMap::new() };
    v.as_object().map(|o| o.iter().filter_map(|(k, x)| Some((k.clone(), decrypt(x.as_str()?)?))).collect()).unwrap_or_default()
}

/// Writes exactly these values (encrypted); an empty set removes the file.
pub fn save(values: &HashMap<String, String>) -> bool {
    let p = path();
    if values.is_empty() {
        let _ = std::fs::remove_file(&p);
        return true;
    }
    let mut out = serde_json::Map::new();
    for (k, v) in values {
        match encrypt(v) {
            Some(h) => {
                out.insert(k.clone(), serde_json::Value::String(h));
            }
            None => return false,
        }
    }
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    crate::feeds::write_atomic(&p, serde_json::Value::Object(out).to_string().as_bytes()).is_ok()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_no_plain_text() {
        let secret = "p@ss w0rd — пароль";
        let hex = encrypt(secret).expect("DPAPI is available on Windows");
        assert!(!hex.contains("p@ss"), "nothing readable in the stored form");
        assert_ne!(hex, to_hex(secret.as_bytes()), "not just hex of the text");
        assert_eq!(decrypt(&hex).as_deref(), Some(secret));
        // a damaged entry is refused, not turned into garbage
        // (the last bytes are the integrity check; the first ones are a header Windows does not verify)
        let n = hex.len();
        let mut broken = hex.clone();
        broken.replace_range(n - 2..n, if &hex[n - 2..n] == "00" { "01" } else { "00" });
        assert_eq!(decrypt(&broken), None);
        assert_eq!(decrypt("zz"), None);
    }
}
