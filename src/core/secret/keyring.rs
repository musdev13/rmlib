//! The key of the saved logins in the Secret Service: GNOME Keyring, KWallet and others.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Generate, Key};
use secret_service::{EncryptionType, Error, SecretService};
use tokio::time::timeout;

use super::gcm;

const LABEL: &str = "Saved logins of rmlib";
/// For a store that hangs, in calls that ask the user for nothing.
const ANSWER: Duration = Duration::from_secs(5);
/// For the user to type the password of the store.
const UNLOCK: Duration = Duration::from_secs(60);
/// A store that failed is left alone for this long, or every file would wait for it.
const PAUSE: Duration = Duration::from_secs(60);

/// Usually one. Two programs that started at once may have made one each.
type Keys = Vec<Vec<u8>>;

struct State {
    keys: Keys,
    failed: Option<(Instant, String)>,
}

static STATE: Mutex<State> = Mutex::new(State {
    keys: Vec::new(),
    failed: None,
});

#[derive(Debug)]
enum Failure {
    Locked,
    Store(String),
}

impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        Self::Store(e.to_string())
    }
}

pub(super) fn encrypt(data: &[u8], unlock: bool) -> Option<Vec<u8>> {
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    if state.keys.is_empty() {
        load(&mut state, unlock, true).ok()?;
    }
    gcm::encrypt(state.keys.first()?, data)
}

pub(super) fn decrypt(data: &[u8]) -> Result<Vec<u8>, Option<String>> {
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let open = |keys: &Keys| keys.iter().find_map(|key| gcm::decrypt(key, data));
    if let Some(plain) = open(&state.keys) {
        return Ok(plain);
    }
    // Another program may have added its key since
    let Err(failure) = load(&mut state, true, false) else {
        return open(&state.keys).ok_or(None);
    };
    Err(Some(match failure {
        Failure::Locked => "it is locked".into(),
        Failure::Store(why) => why,
    }))
}

fn load(state: &mut State, unlock: bool, create: bool) -> Result<(), Failure> {
    if let Some((at, why)) = &state.failed
        && at.elapsed() < PAUSE
    {
        return Err(Failure::Store(why.clone()));
    }
    match ask(unlock, create) {
        Ok(keys) => {
            state.failed = None;
            state.keys = keys;
            Ok(())
        }
        Err(failure) => {
            if let Failure::Store(why) = &failure {
                state.failed = Some((Instant::now(), why.clone()));
            }
            Err(failure)
        }
    }
}

/// Asks on a thread of its own: the callers are not async, but may be inside a runtime.
fn ask(unlock: bool, create: bool) -> Result<Keys, Failure> {
    // Not the store of whoever runs the unit tests
    if cfg!(test) {
        return Ok(vec![vec![7; 32]]);
    }
    let limit = if unlock { UNLOCK } else { ANSWER };
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let answer = match runtime {
            Ok(runtime) => runtime.block_on(async {
                let keys = timeout(limit, fetch(unlock, create)).await;
                keys.unwrap_or_else(|_| Err(silent()))
            }),
            Err(e) => Err(Failure::Store(e.to_string())),
        };
        let _ = send.send(answer);
    });
    // Longer than the limit, for a call that blocks the whole thread
    receive
        .recv_timeout(limit + Duration::from_secs(1))
        .unwrap_or_else(|_| Err(silent()))
}

fn silent() -> Failure {
    Failure::Store("it did not answer".into())
}

async fn soon<T>(answer: impl Future<Output = T>) -> Result<T, Failure> {
    timeout(ANSWER, answer).await.map_err(|_| silent())
}

async fn fetch(unlock: bool, create: bool) -> Result<Keys, Failure> {
    let attributes = || HashMap::from([("application", "rmlib")]);
    let service = soon(SecretService::connect(EncryptionType::Dh)).await??;
    let default = match soon(service.get_default_collection()).await? {
        Err(Error::NoResult) => None,
        collection => Some(collection?),
    };
    // Before the search: KeePassXC finds nothing while it is locked, or asks by itself
    if let Some(collection) = &default
        && soon(collection.is_locked()).await??
    {
        if !unlock {
            return Err(Failure::Locked);
        }
        collection.unlock().await?;
    }

    let found = service.search_items(attributes()).await?;
    let mut items = found.unlocked;
    if items.is_empty() && !found.locked.is_empty() {
        if !unlock {
            return Err(Failure::Locked);
        }
        for item in found.locked {
            item.unlock().await?;
            items.push(item);
        }
    }
    let mut keys = Keys::new();
    for item in &items {
        keys.push(item.get_secret().await?);
    }
    keys.retain(|key| key.len() == 32);
    if !keys.is_empty() {
        return Ok(keys);
    }
    // KeePassXC has none while no database is open. Another collection will not do: that of
    // the session is gone after a restart
    let none = || Failure::Store("it has no default collection".into());
    let collection = default.ok_or_else(none)?;
    if !create {
        return Ok(keys);
    }
    let key = Key::<Aes256Gcm>::generate();
    // Never in place of another one: it opens files that are saved already
    let replace = false;
    let item = collection
        .create_item(
            LABEL,
            attributes(),
            &key,
            replace,
            "application/octet-stream",
        )
        .await?;
    let kept = item.get_secret().await?;
    if kept != key.as_slice() {
        return Err(Failure::Store("it did not keep the key".into()));
    }
    Ok(vec![kept])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_store_that_failed_is_left_alone_for_a_while() {
        let failed = |at| State {
            keys: Keys::new(),
            failed: Some((at, "gone".into())),
        };
        let mut state = failed(Instant::now());
        let error = load(&mut state, true, true).unwrap_err();
        assert!(matches!(error, Failure::Store(why) if why == "gone"));
        if let Some(earlier) = Instant::now().checked_sub(PAUSE) {
            let mut state = failed(earlier);
            load(&mut state, true, true).unwrap();
            assert!(state.failed.is_none() && state.keys.len() == 1);
        }
    }

    #[test]
    fn only_data_of_the_same_key_is_opened() {
        let data = encrypt(b"login", false).unwrap();
        assert_eq!(decrypt(&data).unwrap(), b"login");
        let other = gcm::encrypt(&[1; 32], b"login").unwrap();
        assert_eq!(decrypt(&other), Err(None));
    }
}
