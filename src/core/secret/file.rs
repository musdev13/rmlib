use std::fs::File;
use std::io::ErrorKind;
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

const LOCK: &str = "logins.lock";

#[derive(Serialize, Deserialize)]
struct Sealed {
    /// Name of the [`Cipher`].
    encrypted: String,
    data: String,
}

/// The error says why the password store is closed; `None` is for damaged or foreign data.
type Opened = Result<Vec<u8>, Option<String>>;

struct Cipher {
    name: &'static str,
    /// With `true` the user may be asked for the password of the store.
    encrypt: fn(&[u8], bool) -> Option<Vec<u8>>,
    decrypt: fn(&[u8]) -> Opened,
}

#[cfg(windows)]
const SYSTEM: Cipher = Cipher {
    name: "dpapi",
    encrypt: |data, _| super::dpapi::protect(data),
    decrypt: |data| super::dpapi::unprotect(data).ok_or(None),
};

#[cfg(target_os = "linux")]
const SYSTEM: Cipher = Cipher {
    name: "secret-service",
    encrypt: super::keyring::encrypt,
    decrypt: super::keyring::decrypt,
};

#[cfg(not(any(windows, target_os = "linux")))]
const SYSTEM: Cipher = Cipher {
    name: "none",
    encrypt: |_, _| None,
    decrypt: |_| Err(None),
};

/// A file of a closed password store.
#[cfg(test)]
pub(crate) const CLOSED: &str = r#"{"encrypted":"closed","data":""}"#;

#[derive(Debug)]
pub(crate) enum SecretError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Unreadable(String),
    /// The file is whole: only the password store is closed.
    Closed(String),
}

impl From<std::io::Error> for SecretError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<serde_json::Error> for SecretError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

/// An open file, as older versions saved it, is encrypted on the way.
pub(crate) fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, SecretError> {
    read_with(&SYSTEM, path)
}

/// The file is open if nothing on this computer can encrypt it: see [`is_encrypted`].
pub(crate) fn write<T: Serialize>(path: &Path, value: &T) -> Result<(), SecretError> {
    write_with(&SYSTEM, path, value)
}

pub(crate) fn remove(path: &Path) -> std::io::Result<bool> {
    let _lock = lock(path);
    match std::fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Whether the file of a saved login is encrypted. The user is not asked for anything.
pub fn is_encrypted(path: &Path) -> std::io::Result<bool> {
    Ok(sealed(&std::fs::read(path)?).is_some())
}

fn sealed(content: &[u8]) -> Option<Sealed> {
    serde_json::from_slice(content).ok()
}

fn read_with<T: DeserializeOwned>(cipher: &Cipher, path: &Path) -> Result<Option<T>, SecretError> {
    let content = match std::fs::read(path) {
        Ok(content) => content,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if let Some(sealed) = sealed(&content) {
        let plain = unseal(cipher, &sealed).map_err(|closed| {
            let file = format!("{} cannot be decrypted", path.display());
            match closed {
                Some(why) => SecretError::Closed(format!(
                    "{file}: the system password store is not available ({why}); start or \
                     unlock it and try again"
                )),
                None => SecretError::Unreadable(format!(
                    "{file}: it belongs to another user or computer, or is damaged; sign in again"
                )),
            }
        })?;
        return Ok(Some(serde_json::from_slice(&plain)?));
    }
    let value = serde_json::from_slice(&content)?;
    seal_open_file(cipher, path, &content);
    Ok(Some(value))
}

/// Best effort: the next reading tries again.
fn seal_open_file(cipher: &Cipher, path: &Path, open: &[u8]) -> Option<()> {
    let text = seal(cipher, open, false)?;
    // It is about to replace the only copy
    if unseal(cipher, &sealed(text.as_bytes())?).ok()? != open {
        return None;
    }
    let lock = lock_file(path).ok()?;
    lock.try_lock().ok()?;
    // Another program may have saved a newer login since, or signed out
    if std::fs::read(path).ok()? != open {
        return None;
    }
    musutils::fs::write_atomic_private(path, text).ok()
}

fn write_with<T: Serialize>(cipher: &Cipher, path: &Path, value: &T) -> Result<(), SecretError> {
    let open = serde_json::to_string_pretty(value)?;
    let text = seal(cipher, open.as_bytes(), true).unwrap_or(open);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let _lock = lock(path);
    musutils::fs::write_atomic_private(path, text)?;
    Ok(())
}

fn seal(cipher: &Cipher, open: &[u8], may_ask: bool) -> Option<String> {
    let sealed = Sealed {
        encrypted: cipher.name.into(),
        data: STANDARD.encode((cipher.encrypt)(open, may_ask)?),
    };
    serde_json::to_string_pretty(&sealed).ok()
}

fn unseal(cipher: &Cipher, sealed: &Sealed) -> Opened {
    if cfg!(test) && sealed.encrypted == "closed" {
        return Err(Some("closed for a test".into()));
    }
    if sealed.encrypted != cipher.name {
        return Err(None);
    }
    let data = STANDARD.decode(&sealed.data).map_err(|_| None)?;
    (cipher.decrypt)(&data)
}

fn lock_file(path: &Path) -> std::io::Result<File> {
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_file_name(LOCK))
}

/// Keeps a reader from putting back an older login. Nothing under it waits for the user.
/// A disk that has no locks does not prevent saving.
fn lock(path: &Path) -> Option<File> {
    let file = lock_file(path).ok()?;
    file.lock().ok()?;
    Some(file)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn flip(data: &[u8]) -> Vec<u8> {
        data.iter().map(|byte| byte ^ 0xAA).collect()
    }

    const FLIP: Cipher = Cipher {
        name: "flip",
        encrypt: |data, _| Some(flip(data)),
        decrypt: |data| Ok(flip(data)),
    };
    const NONE: Cipher = Cipher {
        name: "none",
        encrypt: |_, _| None,
        decrypt: |_| Err(None),
    };

    fn dir() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ms.json");
        (dir, path)
    }

    fn login(token: &str) -> Value {
        json!({"token": token})
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn an_open_file_is_encrypted_by_the_first_reading() {
        let (_dir, path) = dir();
        std::fs::write(&path, r#"{"token":"topsecret"}"#).unwrap();
        assert!(!is_encrypted(&path).unwrap());
        for _ in 0..2 {
            assert_eq!(read(&path).unwrap(), Some(login("topsecret")));
            assert!(is_encrypted(&path).unwrap());
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(!text.contains("topsecret"), "{text}");
        }
        write(&path, &login("another")).unwrap();
        assert!(is_encrypted(&path).unwrap());
        assert_eq!(read(&path).unwrap(), Some(login("another")));
    }

    #[test]
    fn without_a_store_the_file_stays_open() {
        let (_dir, path) = dir();
        write_with(&NONE, &path, &login("t")).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), login("t"));
        assert_eq!(read_with(&NONE, &path).unwrap(), Some(login("t")));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        assert!(!is_encrypted(&path).unwrap());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn a_failed_encryption_keeps_the_login() {
        let broken = Cipher {
            decrypt: |_| Ok(b"{}".to_vec()),
            ..FLIP
        };
        for cipher in [NONE, broken] {
            let (_dir, path) = dir();
            std::fs::write(&path, r#"{"token":"t"}"#).unwrap();
            assert_eq!(read_with(&cipher, &path).unwrap(), Some(login("t")));
            let text = std::fs::read_to_string(&path).unwrap();
            assert_eq!(text, r#"{"token":"t"}"#);
        }
    }

    #[test]
    fn a_damaged_open_file_is_left_alone() {
        for text in ["", "not json", r#"{"token":"#, r#"{"other":1}"#] {
            let (dir, path) = dir();
            std::fs::write(&path, text).unwrap();
            #[derive(Debug, Deserialize)]
            struct Login {
                #[serde(rename = "token")]
                _token: String,
            }
            let error = read_with::<Login>(&FLIP, &path).unwrap_err();
            assert!(matches!(error, SecretError::Json(_)), "{text}: {error:?}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }

    #[test]
    fn an_unreadable_file_says_what_to_do_and_can_be_replaced() {
        let (_dir, path) = dir();
        write_with(&FLIP, &path, &login("t")).unwrap();
        let whole = std::fs::read_to_string(&path).unwrap();
        let foreign = whole.replace("flip", "secret-service");
        let garbled = r#"{"encrypted":"flip","data":"%%%"}"#.to_string();
        for text in [foreign, garbled] {
            std::fs::write(&path, &text).unwrap();
            let error = read_with::<Value>(&FLIP, &path).unwrap_err();
            let SecretError::Unreadable(message) = error else {
                panic!("{error:?}");
            };
            assert!(message.contains("ms.json"), "{message}");
            assert!(message.ends_with("sign in again"), "{message}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
        write_with(&FLIP, &path, &login("new")).unwrap();
        assert_eq!(read_with(&FLIP, &path).unwrap(), Some(login("new")));
        std::fs::write(&path, garbled_block(&whole)).unwrap();
        assert!(remove(&path).unwrap());
        assert!(!remove(&path).unwrap());
        assert_eq!(read_with::<Value>(&FLIP, &path).unwrap(), None);
    }

    #[test]
    fn a_closed_store_asks_to_open_it() {
        let (_dir, path) = dir();
        std::fs::write(&path, CLOSED).unwrap();
        let error = read::<Value>(&path).unwrap_err();
        let SecretError::Closed(message) = error else {
            panic!("{error:?}");
        };
        assert!(message.contains("ms.json"), "{message}");
        assert!(message.contains("unlock it and try again"), "{message}");
        assert!(!message.contains("sign in"), "{message}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), CLOSED);
        assert!(remove(&path).unwrap());
    }

    fn garbled_block(text: &str) -> String {
        let mut sealed = sealed(text.as_bytes()).unwrap();
        let mut data = STANDARD.decode(&sealed.data).unwrap();
        let middle = data.len() / 2;
        data[middle] ^= 1;
        sealed.data = STANDARD.encode(data);
        serde_json::to_string(&sealed).unwrap()
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_damaged_block_is_noticed() {
        let (_dir, path) = dir();
        write(&path, &login("t")).unwrap();
        let text = garbled_block(&std::fs::read_to_string(&path).unwrap());
        std::fs::write(&path, text).unwrap();
        let error = read::<Value>(&path).unwrap_err();
        assert!(matches!(error, SecretError::Unreadable(_)), "{error:?}");
        assert!(is_encrypted(&path).unwrap());
    }

    #[test]
    fn encrypting_does_not_undo_what_another_program_did() {
        let (_dir, path) = dir();
        let old = br#"{"token":"old"}"#;
        assert!(seal_open_file(&FLIP, &path, old).is_none());
        assert!(!path.exists());
        write_with(&NONE, &path, &login("new")).unwrap();
        assert!(seal_open_file(&FLIP, &path, old).is_none());
        assert_eq!(read_with(&NONE, &path).unwrap(), Some(login("new")));
        std::fs::write(&path, old).unwrap();
        let saving = lock(&path).unwrap();
        assert_eq!(read_with(&FLIP, &path).unwrap(), Some(login("old")));
        assert!(!is_encrypted(&path).unwrap());
        drop(saving);
        assert_eq!(read_with(&FLIP, &path).unwrap(), Some(login("old")));
        assert!(is_encrypted(&path).unwrap());
    }

    #[test]
    fn readers_and_a_writer_at_once() {
        let (_dir, path) = dir();
        std::fs::write(&path, r#"{"token":"0"}"#).unwrap();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..50 {
                        assert!(read_with::<Value>(&FLIP, &path).unwrap().is_some());
                    }
                });
            }
            scope.spawn(|| {
                // Open every other time, for the readers to encrypt
                for n in 1..=50 {
                    let cipher = if n % 2 == 0 { NONE } else { FLIP };
                    write_with(&cipher, &path, &login(&n.to_string())).unwrap();
                }
            });
        });
        assert_eq!(read_with(&FLIP, &path).unwrap(), Some(login("50")));
    }
}
