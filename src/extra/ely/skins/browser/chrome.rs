use std::path::{Path, PathBuf};

use rusqlite::OptionalExtension;
use sha2::{Digest, Sha256};

use super::{Browser, Found, ImportedSession, open_copy, subdirectories};
use crate::extra::ely::skins::{ElySession, ElySkinsError};

#[cfg(windows)]
const CHROME_ROOTS: &[&str] = &["%LOCALAPPDATA%/Google/Chrome/User Data"];
#[cfg(windows)]
const CHROMIUM_ROOTS: &[&str] = &["%LOCALAPPDATA%/Chromium/User Data"];
#[cfg(not(windows))]
const CHROME_ROOTS: &[&str] = &[
    "~/.config/google-chrome",
    "~/.var/app/com.google.Chrome/config/google-chrome",
];
#[cfg(not(windows))]
const CHROMIUM_ROOTS: &[&str] = &[
    "~/.config/chromium",
    "~/snap/chromium/common/chromium",
    "~/.var/app/org.chromium.Chromium/config/chromium",
];

/// Microseconds between 1601-01-01, Chrome's epoch, and 1970-01-01.
const EPOCH_OFFSET: i64 = 11_644_473_600_000_000;
/// Since this database version the value starts with the SHA-256 of the cookie host.
const HOST_HASH_VERSION: i64 = 24;

fn database(profile: &Path) -> Option<PathBuf> {
    ["Network/Cookies", "Cookies"]
        .iter()
        .map(|name| profile.join(name))
        .find(|path| path.is_file())
}

pub(super) fn profiles(browser: Browser) -> Vec<PathBuf> {
    let roots = match browser {
        Browser::Chromium => CHROMIUM_ROOTS,
        _ => CHROME_ROOTS,
    };
    roots
        .iter()
        .flat_map(|root| subdirectories(&super::expand_root(root), |p| database(p).is_some()))
        .collect()
}

struct Cookie {
    host: String,
    value: String,
    encrypted: Vec<u8>,
    last_access: i64,
    has_host_hash: bool,
}

fn read_cookie(database: &Path) -> Result<Option<Cookie>, ElySkinsError> {
    let (_dir, db) = open_copy(database)?;
    let version: i64 = db
        .query_row(
            "SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'version'",
            [],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(0);
    Ok(db
        .query_row(
            "SELECT host_key, value, encrypted_value, last_access_utc FROM cookies
             WHERE name = 'identity' AND host_key IN ('ely.by', '.ely.by')
             ORDER BY last_access_utc DESC LIMIT 1",
            [],
            |row| {
                Ok(Cookie {
                    host: row.get(0)?,
                    value: row.get(1)?,
                    encrypted: row.get(2)?,
                    last_access: row.get(3)?,
                    has_host_hash: version >= HOST_HASH_VERSION,
                })
            },
        )
        .optional()?)
}

pub(super) async fn read(browser: Browser, profile: &Path) -> Result<Option<Found>, ElySkinsError> {
    let database = database(profile).ok_or_else(|| {
        ElySkinsError::Browser(format!("no cookie database in {}", profile.display()))
    })?;
    let Some(cookie) = read_cookie(&database)? else {
        return Ok(None);
    };
    let value = if cookie.encrypted.is_empty() {
        cookie.value
    } else {
        let plain = decrypt(browser, profile, &cookie.encrypted).await?;
        strip_host_hash(plain, &cookie.host, cookie.has_host_hash)?
    };
    Ok(Some(Found {
        imported: ImportedSession {
            session: ElySession::parse(&value)?,
            browser,
            profile: profile.to_path_buf(),
        },
        last_access: cookie.last_access - EPOCH_OFFSET,
    }))
}

fn strip_host_hash(
    plain: Vec<u8>,
    host: &str,
    has_host_hash: bool,
) -> Result<String, ElySkinsError> {
    let value = if has_host_hash {
        plain
            .strip_prefix(Sha256::digest(host.as_bytes()).as_slice())
            .ok_or_else(undecryptable)?
    } else {
        &plain
    };
    String::from_utf8(value.to_vec()).map_err(|_| undecryptable())
}

fn undecryptable() -> ElySkinsError {
    manual("the browser cookie could not be decrypted")
}

fn manual(reason: &str) -> ElySkinsError {
    ElySkinsError::Browser(format!(
        "{reason}; copy the value of the `identity` cookie of https://ely.by from the browser's \
         developer tools and provide it directly"
    ))
}

#[cfg(target_os = "linux")]
async fn decrypt(
    browser: Browser,
    _profile: &Path,
    encrypted: &[u8],
) -> Result<Vec<u8>, ElySkinsError> {
    if let Some(data) = encrypted.strip_prefix(b"v10") {
        // The fixed password Chrome uses when no keyring is available.
        return linux::decrypt_cbc(b"peanuts", data).ok_or_else(undecryptable);
    }
    if let Some(data) = encrypted.strip_prefix(b"v11") {
        let passwords = linux::keyring_passwords(browser).await?;
        return passwords
            .iter()
            .find_map(|password| linux::decrypt_cbc(password, data))
            .ok_or_else(undecryptable);
    }
    Err(manual("unknown cookie encryption format"))
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::HashMap;

    use aes::Aes128;
    use cbc::cipher::{BlockModeDecrypt, KeyIvInit, block_padding::Pkcs7};
    use secret_service::{EncryptionType, SecretService};
    use sha1::Sha1;

    use super::{Browser, ElySkinsError, manual};

    pub(super) fn decrypt_cbc(password: &[u8], data: &[u8]) -> Option<Vec<u8>> {
        let mut key = [0u8; 16];
        pbkdf2::pbkdf2_hmac::<Sha1>(password, b"saltysalt", 1, &mut key);
        cbc::Decryptor::<Aes128>::new(&key.into(), &[b' '; 16].into())
            .decrypt_padded_vec::<Pkcs7>(data)
            .ok()
    }

    pub(super) async fn keyring_passwords(browser: Browser) -> Result<Vec<Vec<u8>>, ElySkinsError> {
        let application = match browser {
            Browser::Chromium => "chromium",
            _ => "chrome",
        };
        let read = async {
            let service = SecretService::connect(EncryptionType::Dh).await?;
            let found = service
                .search_items(HashMap::from([("application", application)]))
                .await?;
            for item in &found.locked {
                item.unlock().await?;
            }
            let mut passwords = Vec::new();
            for item in found.unlocked.iter().chain(&found.locked) {
                passwords.push(item.get_secret().await?);
            }
            Ok::<_, secret_service::Error>(passwords)
        };
        let passwords = read
            .await
            .map_err(|e| manual(&format!("the system keyring is not available ({e})")))?;
        if passwords.is_empty() {
            return Err(manual("the system keyring has no key for this browser"));
        }
        Ok(passwords)
    }
}

/// AES-256-GCM as used on Windows: a 12-byte nonce, then the ciphertext with its tag.
#[cfg(any(windows, test))]
fn decrypt_gcm(key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    use aes_gcm::aead::{Aead, KeyInit};

    let (nonce, ciphertext) = data.split_at_checked(12)?;
    let nonce: [u8; 12] = nonce.try_into().ok()?;
    aes_gcm::Aes256Gcm::new_from_slice(key)
        .ok()?
        .decrypt(&nonce.into(), ciphertext)
        .ok()
}

#[cfg(windows)]
async fn decrypt(
    _browser: Browser,
    profile: &Path,
    encrypted: &[u8],
) -> Result<Vec<u8>, ElySkinsError> {
    use base64::Engine;

    if encrypted.starts_with(b"v20") {
        return Err(manual(
            "this browser version locks its cookies to itself (app-bound encryption)",
        ));
    }
    let Some(data) = encrypted.strip_prefix(b"v10") else {
        return dpapi(encrypted); // Before Chrome 80.
    };
    let state = profile.parent().unwrap_or(profile).join("Local State");
    let state: serde_json::Value = serde_json::from_slice(&std::fs::read(state)?)?;
    let key = state["os_crypt"]["encrypted_key"]
        .as_str()
        .and_then(|key| base64::engine::general_purpose::STANDARD.decode(key).ok())
        .ok_or_else(undecryptable)?;
    let key = dpapi(key.strip_prefix(b"DPAPI").ok_or_else(undecryptable)?)?;
    decrypt_gcm(&key, data).ok_or_else(undecryptable)
}

/// Decrypt data protected for the current Windows user.
#[cfg(windows)]
fn dpapi(data: &[u8]) -> Result<Vec<u8>, ElySkinsError> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len()).map_err(|_| undecryptable())?,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // SAFETY: `input` points to `data`, which outlives the call and is not written to.
    // On success `output` is a LocalAlloc buffer of `cbData` bytes, copied and then freed.
    unsafe {
        let ok = CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        );
        if ok == 0 || output.pbData.is_null() {
            return Err(undecryptable());
        }
        let plain = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(plain)
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
async fn decrypt(
    _browser: Browser,
    _profile: &Path,
    _encrypted: &[u8],
) -> Result<Vec<u8>, ElySkinsError> {
    Err(manual("Chrome cookies are not supported on this system"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gcm_round_trip_and_wrong_key() {
        use aes_gcm::aead::{Aead, KeyInit};
        let nonce = [7u8; 12];
        let mut data = nonce.to_vec();
        data.extend(
            aes_gcm::Aes256Gcm::new_from_slice(&[1; 32])
                .unwrap()
                .encrypt(&nonce.into(), b"value".as_slice())
                .unwrap(),
        );
        assert_eq!(decrypt_gcm(&[1; 32], &data).unwrap(), b"value");
        assert!(decrypt_gcm(&[2; 32], &data).is_none());
        assert!(decrypt_gcm(&[1; 32], b"short").is_none());
    }

    #[test]
    fn host_hash_must_match() {
        let mut plain = Sha256::digest(b"ely.by").to_vec();
        plain.extend_from_slice(b"key");
        assert_eq!(
            strip_host_hash(plain.clone(), "ely.by", true).unwrap(),
            "key"
        );
        assert!(strip_host_hash(plain, "other.by", true).is_err());
        assert_eq!(
            strip_host_hash(b"key".to_vec(), "ely.by", false).unwrap(),
            "key"
        );
    }
}
