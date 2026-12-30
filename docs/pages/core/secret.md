# core::secret

Encryption of the files that hold logins. [`core::auth`](auth.md), [`extra::profiles`](../extra/profiles.md) and the site sessions of [`extra::ely`](../extra/ely.md#session) read and write them through this module, so a launcher has nothing to call: the functions that save and load logins are the same as without it.

| File in `auth_path` | What it gives access to |
|---|---|
| `ms.json` | the Microsoft account in the Xbox services |
| `profiles/ms/<username>.json` | the same, and the game |
| `profiles/ely/<username>.json` | the game with an Ely.by account |
| `ely-site.json`, `ely-sites.json` | the account on the site ely.by |

## Enable

```toml
[dependencies]
rmlib = { git = "https://github.com/musdev13/rmlib", default-features = false, features = ["core"] }
```

```rust
use rmlib::core::secret::is_encrypted;
```

## How they are encrypted

| System | Encryption | Who can open them |
|---|---|---|
| Windows | DPAPI, a part of Windows | the same user on the same computer |
| Linux | AES-256-GCM. The key is in the password store of the desktop: GNOME Keyring, KWallet or another one with the Secret Service API, as the item `Saved logins of rmlib` | who can unlock that store |
| Others | none | whoever can read the file |

This protects copies of the files: in a backup, in a shared folder, in an archive sent to somebody. It does not protect from a program that runs as the same user, since that can ask the system for the same thing as the launcher.

After an administrator resets the password of a Windows user, Windows no longer decrypts what it encrypted before, and the accounts have to sign in again. A change of the password by the user does no harm.

## Files of older versions

A file that is not encrypted yet is read as before and encrypted on the way, in place and atomically. If that fails, for example in a read-only directory, the file stays as it was and the next reading tries again. A damaged file is never touched.

Versions of rmlib without this module cannot read an encrypted file. To go back to one, sign in again there.

## Without a password store

Servers and light window managers often have none. Logins are then saved as before: open JSON, readable only by the owner of the file (`0600`). Once there is a store, the next reading encrypts them.

The store gets 5 seconds to answer, and the user a minute to type its password. After a failure it is not asked again for a minute. The password is asked for only to save a login or to open an encrypted one; encrypting an old file never asks.

## `is_encrypted`

```rust
pub fn is_encrypted(path: &Path) -> std::io::Result<bool>
```

Whether the file of a login is encrypted, for a launcher that warns about open ones. Nothing is decrypted and the user is not asked for anything. The path comes from [`tokens_file_at`](auth.md#token-storage), [`profile_path_at`](../extra/profiles.md#path-helpers) or [`session_path_at`](../extra/ely.md#session). A missing file is `NotFound`.

```rust
use rmlib::core::auth::tokens_file;
use rmlib::core::secret::is_encrypted;

let file = tokens_file()?;
if file.exists() && !is_encrypted(&file)? {
    eprintln!("warning: {} is not encrypted", file.display());
}
```

A launch with an open profile is also reported by [`find_profile`](../extra/profiles.md#choosing-launch-credentials) as `AccountWarning::NotEncrypted`.

## Files that cannot be read

An encrypted file of another user or computer, or a damaged one, is an error that says to sign in again: `AuthError::Unreadable`, `ProfileError::Unreadable` or `ElySkinsError::Unreadable`. With a password store that is closed or does not answer the error is the same, but its text says to start or unlock the store. A damaged file that was not encrypted is `Json` for `ms.json` and the profiles, and `Unreadable` for the site sessions.

A new login replaces such a file, and signing out or deleting the profile removes it. Only `ely-sites.json`, which holds other accounts as well, is not replaced but [renamed](../extra/ely.md#several-site-accounts).

While the password store is closed, the sessions of the site stay as they are: `add_site_at` and `select_site_at` fail. If the store is gone for good, delete `ely-site.json` and `ely-sites.json` by hand and sign in again.

## File format

```json
{
  "encrypted": "dpapi",
  "data": "AQAAANCMnd8BFdERjHoAwE/Cl+sBAAAA…"
}
```

`encrypted` is `dpapi` or `secret-service`, `data` is base64. With `secret-service` it starts with the 12 bytes of the nonce and ends with the tag. `logins.lock` beside the files keeps two programs from overwriting each other's changes; it is empty and may be deleted.

## See also

- [Auth](auth.md) — Microsoft login and `ms.json`.
- [Profiles](../extra/profiles.md) — saved accounts.
- [Ely.by](../extra/ely.md) — sessions of the site.
