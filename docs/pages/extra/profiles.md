# extra::profiles

Saved account profiles and launch instance files.

A **profile** is a small JSON document with the credentials and identifiers of a logged-in account, so a launcher can start the game without asking for the password / device code every time.

An **instance** is a JSON document with launch settings (version, RAM, loader, paths, flags) — no tokens.

Profiles live under the auth directory:

```text
auth_path/profiles/ely/<username>.json
auth_path/profiles/ms/<username>.json
```

They are [encrypted](../core/secret.md) where the system allows it: another user or computer cannot open a copy.

Instance files live wherever the caller puts them; by default `<game_path>/rml.json` (`DEFAULT_INSTANCE_FILE`).

`auth_path` comes from `core::config` (`~/rml/auth` by default). Every profile function has an `_at` variant taking `Option<&Path>`:

- `Some(dir)` — use `dir` as the auth directory instead of the configured `auth_path`; `~` is expanded.
- `None` — resolve `auth_path` from `paths.json`.

## Default account and offline names

Both are in `<auth_path>/accounts.json`; without the file there are none.

```rust
pub enum DefaultAccount {
    Offline { username: String },
    Profile { kind: ProfileKind, username: String },
}

pub fn default_account_at(auth_dir: Option<&Path>) -> Result<Option<DefaultAccount>, ProfileError>
pub fn set_default_account_at(auth_dir: Option<&Path>, account: &DefaultAccount) -> Result<(), ProfileError>
pub fn clear_default_account_at(auth_dir: Option<&Path>) -> Result<(), ProfileError>
pub fn offline_players_at(auth_dir: Option<&Path>) -> Result<Vec<String>, ProfileError>
pub fn add_offline_player_at(auth_dir: Option<&Path>, username: &str) -> Result<(), ProfileError>
pub fn remove_offline_player_at(auth_dir: Option<&Path>, username: &str) -> Result<bool, ProfileError>
```

Each also has a variant without `_at` for the configured `auth_path`.

Names are checked like profile names. A default profile has to be saved already (`NotFound` otherwise); deleting it, or removing the default offline name, clears the default.

`Instances::prepare`, and so every launch of an instance, uses the default when neither the instance nor the launch gives `username`, `uuid`, `token` or `xuid`. It is not used against the settings: a default profile is skipped with `profile: false` or with an `ely` of the other kind, a default offline name with `profile: true`. An unreadable `accounts.json` stops the launch. `InstanceConfig::apply_default_account` does the same for a caller that launches itself.

## Choosing launch credentials

`find_profile(auth_dir, kind, username, refresh, on_warning)` loads a saved profile and, with `refresh`, renews a token that is about to expire (see [Renewing logins](#renewing-logins)). An unreadable file or a failed refresh is reported as an `AccountWarning`; after a failed refresh the saved token is used. `AccountWarning::NotEncrypted` tells that the file of the profile is open, because nothing on this computer can encrypt it.

`Account::resolve(username, uuid, token, xuid, profile)` picks each value: explicit, then profile, then the offline default.

## Enable

```toml
[dependencies]
rmlib = { git = "https://github.com/musdev13/rmlib", default-features = false, features = ["profiles"] }
```

```rust
use rmlib::extra::profiles::{Profile, ProfileKind, save_profile_at, load_profile_at, delete_profile_at, list_profiles_at, profile_path_at, profiles_dir_at, refresh_ms_profile_at, ProfileError};
use rmlib::extra::profiles::{InstanceConfig, DEFAULT_INSTANCE_FILE, instance_default_path, save_instance, load_instance};
```

`profiles` implies `core`.

## Profile types

```rust
pub enum ProfileKind {
    Ely,
    Ms,
}

pub struct Profile {
    pub username: String,
    pub uuid: Option<String>,
    pub access_token: String,
    pub client_token: Option<String>,
    pub xuid: Option<String>,
    pub has_license: Option<bool>,
    pub refresh_token: Option<String>,
    pub expires_at: Option<u64>,
}
```

- `ProfileKind::Ely` — an Ely.by account; the file goes to `profiles/ely/`.
- `ProfileKind::Ms` — an official Microsoft account; the file goes to `profiles/ms/`.

`ProfileKind::as_dir()` returns `"ely"` / `"ms"`.

| Field | Meaning |
|---|---|
| `username` | The Minecraft username. Also the file name, so the profile is looked up by it. |
| `uuid` | The profile UUID. |
| `access_token` | The token passed to the game. |
| `client_token` | Ely.by only: the client token of the session; renews a password login. |
| `xuid` | Microsoft only: the Xbox user id. |
| `has_license` | Microsoft only: if `true`, the account owns Minecraft. |
| `refresh_token` | The OAuth refresh token: of Microsoft, or of an Ely.by browser login. |
| `expires_at` | When `access_token` expires, as Unix time in seconds. |

Optional fields are omitted from the JSON when they are `None`. Files saved without `refresh_token` and `expires_at` still load; the fields are `None`.

### Example profile

Before it is encrypted:

```json
{
  "username": "Musek",
  "uuid": "069a79f4-44e9-4726-a5be-fca90e38aaf5",
  "access_token": "…",
  "client_token": "…",
  "has_license": true
}
```

## Profile store functions

Each function comes in two forms: `*_at` (explicit auth directory) and a plain variant (configured `auth_path`).

```rust
pub fn save_profile_at(auth_dir: Option<&Path>, kind: ProfileKind, profile: &Profile) -> Result<PathBuf, ProfileError>
pub fn save_profile(kind: ProfileKind, profile: &Profile) -> Result<PathBuf, ProfileError>

pub fn load_profile_at(auth_dir: Option<&Path>, kind: ProfileKind, username: &str) -> Result<Option<Profile>, ProfileError>
pub fn load_profile(kind: ProfileKind, username: &str) -> Result<Option<Profile>, ProfileError>

pub fn delete_profile_at(auth_dir: Option<&Path>, kind: ProfileKind, username: &str) -> Result<(), ProfileError>
pub fn delete_profile(kind: ProfileKind, username: &str) -> Result<(), ProfileError>

pub fn list_profiles_at(auth_dir: Option<&Path>, kind: ProfileKind) -> Result<Vec<String>, ProfileError>
pub fn list_profiles(kind: ProfileKind) -> Result<Vec<String>, ProfileError>
```

- `save_profile*` writes the file atomically, creating `profiles/<kind>/` if needed. Returns the written path.
- `load_profile*` returns `Ok(None)` if the file does not exist, `ProfileError::Unreadable` if it cannot be decrypted and `ProfileError::Json` if it cannot be parsed. Reading encrypts a file that is not encrypted yet.
- `delete_profile*` removes the file, readable or not; deleting a missing profile is not an error.
- `list_profiles*` returns the usernames (file stems), sorted. A missing directory yields an empty list.

```rust
use rmlib::extra::profiles::{load_profile, ProfileKind};

if let Some(profile) = load_profile(ProfileKind::Ely, "Musek")? {
    println!("uuid: {:?}", profile.uuid);
}
```

## Renewing logins

```rust
pub async fn refresh_profile_at(auth_dir: Option<&Path>, kind: ProfileKind, username: &str) -> Result<Profile, ProfileError>
pub async fn refresh_all_profiles_at(auth_dir: Option<&Path>) -> Vec<(ProfileKind, String, Result<Profile, ProfileError>)>
pub fn profile_needs_refresh(profile: &Profile, kind: ProfileKind) -> bool
impl Profile { pub fn from_ely(login: AuthResult) -> Profile } // feature `ely`
```

The player signs in once; `find_profile` and these functions keep the login alive. Save an Ely.by login with `Profile::from_ely`, so that its refresh token and expiry are kept.

- A token is renewed an hour before it expires (Microsoft) or 6 hours before (Ely.by). `refresh_all_profiles_at` renews such profiles one at a time and returns only those.
- An Ely.by browser login uses its `refresh_token`, a password login its `client_token`. Without the `ely` feature Ely.by profiles are returned as saved.
- `ProfileError::SignInAgain` means the server refused the login: sign in again. An Ely.by token that still works is returned until it expires. Other failures leave the profile as it was.
- Processes renewing one profile wait for each other, so only one asks the server.

## `refresh_ms_profile` / `refresh_ms_profile_at`

```rust
pub async fn refresh_ms_profile_at(auth_dir: Option<&Path>, username: &str) -> Result<Profile, ProfileError>
pub async fn refresh_ms_profile(username: &str) -> Result<Profile, ProfileError>
```

Renews the Minecraft token of a saved Microsoft profile and returns the profile.

The Minecraft token lives about a day, so a saved profile goes stale. Each profile keeps its own `refresh_token`: `ms.json` holds the tokens of one account, while there can be several Microsoft profiles.

### Parameters

| Parameter | Meaning |
|---|---|
| `auth_dir` | Override the auth directory. `None` uses `auth_path` from `paths.json`. |
| `username` | The profile name — the file stem under `profiles/ms/`. |

### Behaviour

1. Loads `profiles/ms/<username>.json`. No profile → `ProfileError::NotFound`.
2. If `expires_at` is more than an hour away, returns the profile as is, without network access.
3. Otherwise, if there is no `refresh_token` → `ProfileError::NoRefreshToken`, also without network access.
4. Exchanges `refresh_token` for new Microsoft tokens with [`core::auth::refresh_tokens`](../core/auth.md#refresh_tokens) and runs [`get_profile`](../core/auth.md#get_profile). The new `refresh_token` is saved even if `get_profile` fails, since Microsoft may revoke the old one.
5. Updates `access_token`, `expires_at`, `uuid`, `xuid` and `has_license`, writes the file atomically and returns the profile. `username` is kept. If the response has no token lifetime, `expires_at` is set a day ahead. If Minecraft reports no license, only `xuid` and `has_license` are updated: the old `uuid` and `access_token` stay, and the next call refreshes the profile again.

`ms.json` is not read or written. There is no interactive login: if the refresh token is expired or revoked, the `ProfileError::SignInAgain` is returned and the account has to log in again.

### Returns

- `Ok(profile)` — the refreshed profile, or the stored one if it is still fresh.
- `Err(ProfileError::NotFound(_))` — there is no Microsoft profile with this name.
- `Err(ProfileError::NoRefreshToken)` — the token expires within an hour and the profile has no `refresh_token`.
- `Err(ProfileError::Auth(_))` — refreshing the tokens or getting the Minecraft profile failed.
- `Err(ProfileError::Io(_))`, `Json(_)`, `Unreadable(_)` or `Config(_)` — as for `load_profile*` and `save_profile*`.

### Example

```rust
use rmlib::extra::profiles::refresh_ms_profile;

let profile = refresh_ms_profile("Musek").await?;
println!("token expires at {:?}", profile.expires_at);
```

### Notes

- Refreshing requires network access to `login.live.com`, `*.auth.xboxlive.com` and `api.minecraftservices.com`; a fresh profile is returned without it.
- The username is not updated, because the file is looked up by it. After the account is renamed, save the profile again under the new name.

## Path helpers

```rust
pub fn profiles_dir_at(auth_dir: Option<&Path>, kind: ProfileKind) -> Result<PathBuf, ProfileError>
pub fn profile_path_at(auth_dir: Option<&Path>, kind: ProfileKind, username: &str) -> Result<PathBuf, ProfileError>
pub fn profile_path(kind: ProfileKind, username: &str) -> Result<PathBuf, ProfileError>
```

Usernames are validated: empty, `.`, `..`, and names containing `/` or `\` are rejected with `ProfileError::Io` (`InvalidInput`): they are not file names. On Windows `:` is rejected too.

## Instance config

```rust
pub const DEFAULT_INSTANCE_FILE: &str = "rml.json";

pub struct InstanceConfig {
    pub version_id: Option<String>,
    pub ram: Option<String>,
    pub username: Option<String>,
    pub ely: Option<bool>,
    pub betafix: Option<bool>,
    pub profile: Option<bool>,
    pub jvm_args: Option<String>,
    pub game_args: Option<String>,
    pub versions: Option<PathBuf>,
    pub assets: Option<PathBuf>,
    pub libs: Option<PathBuf>,
    pub game_path: Option<PathBuf>,
    pub spawn_path: Option<PathBuf>,
    pub java: Option<PathBuf>,
    pub fabric: Option<String>,
    pub quilt: Option<String>,
    pub neoforge: Option<String>,
    pub forge: Option<String>,
    pub auth_path: Option<PathBuf>,
}
```

Launch settings without account secrets: there is no `uuid`, `token` or `xuid`. Only `username` (and the `profile` flag) relate to the account.

Every field is `Option`; a field that is `None` is omitted from the JSON, so the file stays sparse and portable. Loading a sparse file gives `None` for absent fields.

### Functions

```rust
pub fn instance_default_path(game_path: &Path) -> PathBuf
pub fn save_instance(path: &Path, cfg: &InstanceConfig) -> Result<(), ProfileError>
pub fn load_instance(path: &Path) -> Result<InstanceConfig, ProfileError>
```

- `instance_default_path(game_path)` returns `<game_path>/rml.json`.
- `save_instance` writes the file atomically, creating parent directories. Keys of the file that are not in `InstanceConfig`, such as `wrapper` or `env`, are kept.
- `load_instance` errors with `ProfileError::Io` (`NotFound`) if the file is absent, and `ProfileError::Json` if it cannot be parsed.

```rust
use std::path::Path;
use rmlib::extra::profiles::{InstanceConfig, instance_default_path, save_instance};

let game = Path::new("./game");
let cfg = InstanceConfig {
    version_id: Some("26.3".to_string()),
    ram: Some("6G".to_string()),
    fabric: Some("0.20.1".to_string()),
    ..Default::default()
};
save_instance(&instance_default_path(game), &cfg)?;
```

### Merging

```rust
pub fn merge_missing_from(&mut self, other: &InstanceConfig)
```

Fills fields that are `None` in `self` from `other`; fields already set in `self` are kept. This is what a launcher uses to layer sources:

1. command-line flags (highest priority),
2. the instance file,
3. the profile (for the account),
4. built-in defaults.

```rust
let mut cfg = InstanceConfig { username: Some("Nonamepromaks".into()), ..Default::default() };
cfg.merge_missing_from(&loaded_from_file); // fills the rest, keeps the username
```

## Error type

```rust
pub enum ProfileError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Config(musutils::fs::config::ConfigError),
    Auth(AuthError),
    NotFound(String),
    NoRefreshToken,
    Unreadable(String),
}
```

| Variant | Cause |
|---|---|
| `Io` | Reading / writing / removing the file failed, the file is missing, or a username / path is invalid. |
| `Json` | A file exists but is not valid JSON or does not match the expected type. |
| `Config` | `paths.json` could not be loaded (so `auth_path` is unknown). |
| `Auth` | Refreshing a Microsoft profile failed — see [`AuthError`](../core/auth.md#error-type). |
| `NotFound` | `refresh_ms_profile*` found no Microsoft profile with this name. |
| `NoRefreshToken` | The token of a Microsoft profile expires within an hour and the profile has no `refresh_token`. |
| `Unreadable` | The file was encrypted by another user or computer, is damaged, or the password store with its key is not available. The text says what to do. |

## See also

- [Config](../core/config.md) — `auth_path`.
- [Saved logins](../core/secret.md) — how the profiles are encrypted.
- [Auth](../core/auth.md) — official Microsoft login, whose `McProfile` maps onto `Profile`.
- [Ely.by](ely.md) — Ely.by login, whose `AuthResult` maps onto `Profile`.