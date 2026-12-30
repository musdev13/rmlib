# extra::ely

Ely.by integration: authentication, `authlib-injector` patch, and a local beta skin proxy.

Ely.by is a third-party authentication service for Minecraft that emulates the Mojang auth API. It has two ways of working with the game:

- **`authlib-injector`** — a JVM agent injected into the game process that intercepts auth calls and redirects them to Ely.by. Used for all modern versions.
- **Beta skin proxy** — a local HTTP proxy that serves Ely.by skins to old beta clients that request `/MinecraftSkins/<name>` directly. Used only for old beta versions.

This module gives you both, plus a login helper for the Ely.by auth endpoint.

## Enable

```toml
[dependencies]
rmlib = { git = "https://github.com/musdev13/rmlib", default-features = false, features = ["core", "ely"] }
```

```rust
use rmlib::extra::ely::{login, install_patch, start_beta_proxy, AuthResult, ProxyGuard};
```

## `AuthResult`

```rust
#[derive(Debug, Serialize)]
pub struct AuthResult {
    pub access_token: String,
    pub client_token: String,
    pub profile_id: String,
    pub profile_name: String,
    pub refresh_token: Option<String>, // browser login only
    pub expires_in: Option<u64>,       // seconds
}
```

The result of a successful Ely.by login. Derives `Debug`, `Serialize` (so it can be stored as JSON directly).

| Field | Meaning |
|---|---|
| `access_token` | The token to pass as `-Dhttp.proxy…` / the game's access token. |
| `client_token` | The client token Ely.by assigned for this session. |
| `profile_id` | The Ely.by profile UUID. |
| `profile_name` | The profile display name (the Minecraft username). |

The values map directly to the `uuid` / `token` / `username` fields of `core::run::LaunchOptions`.

## `login`

```rust
pub async fn login(
    login: String,
    passwd: String,
) -> Result<AuthResult, Box<dyn std::error::Error>>
```

Authenticates against `https://authserver.ely.by/auth/authenticate`.

### Parameters

| Parameter | Meaning |
|---|---|
| `login` | Ely.by username or email. |
| `passwd` | Ely.by password. |

### Behaviour

1. Sends a JSON POST to `authserver.ely.by/auth/authenticate` with the launcher's hard-coded client token (`93301754-cd11-4a00-bd50-f69dffaf4b0b`) and `requestUser: true`.
2. Parses the response into `AuthApiResponse` (internal).
3. Extracts `selected_profile` from the response. If it is missing → `Err("Selected profile not found in response")`.
4. Returns `AuthResult` with the access token, client token, profile UUID and profile name.

### Errors

Returns `Err` for:

- Network failure (from `reqwest`).
- Invalid JSON from Ely.by (`reqwest::Error` from `.json::<AuthApiResponse>()`).
- Missing `selectedProfile` field.

### Example

```rust
use rmlib::extra::ely::login;

let result = login("PlayerName".into(), "hunter2".into()).await?;
println!("logged in as {} ({})", result.profile_name, result.profile_id);
println!("token = {}", result.access_token);
```

Store the token; it is what you later set as `token` in `core::run::LaunchOptions` (and `profile_id` as `uuid`, `profile_name` as `username`).

## `install_patch`

```rust
pub async fn install_patch(
    libs_path_option: Option<PathBuf>,
    is_json: bool,
) -> std::io::Result<()>
```

Downloads the latest `authlib-injector.jar` from GitHub into `<libs>/authlib-injector.jar`.

The JAR is what `core::run` adds as `-javaagent:<path>=ely.by` when `ely = true` — see [Arguments](../core/run/arguments.md#build_arguments).

### Parameters

| Parameter | Meaning |
|---|---|
| `libs_path_option` | Override the libraries directory. `None` uses `core::config::get_libs_path()`. |
| `is_json` | If `true`, suppresses progress printing. Use `true` when the caller is producing machine-readable output. |

### Behaviour

1. Resolves the libs path (tilde-expanded).
2. Fetches `https://api.github.com/repos/yushijinhun/authlib-injector/releases` (uses `get_github_json_str`).
3. Picks the first release, finds its `.jar` asset, and downloads it to `<libs>/authlib-injector.jar`.
4. Creates the libs directory if missing.

### Errors

Returns `Err(std::io::Error)` for:

- Network / HTTP errors from GitHub.
- Invalid JSON in the release response.
- Missing release / missing JAR asset.
- Download failure.

The error messages are best-effort and may be wrapped from lower layers (`HttpError`, `serde_json::Error`) as `std::io::Error`.

### Example

```rust
use rmlib::extra::ely::install_patch;

install_patch(None, false).await?;
// now run_client with ely = true will find authlib-injector.jar
```

## `start_beta_proxy`

```rust
pub fn start_beta_proxy(port: u16) -> Option<ProxyGuard>
```

Starts a local HTTP server that forwards legacy skin requests to Ely.by.

Old beta clients (pre-1.6) request skins by hitting `http://<host>:<port>/MinecraftSkins/<username>`. This proxy intercepts those requests, fetches the skin from `https://skinsystem.ely.by/skins/<username>.png`, and returns it as `image/png`.

### Parameters

| Parameter | Meaning |
|---|---|
| `port` | The TCP port to listen on (bound on `127.0.0.1`). |

### Returns

- `Some(ProxyGuard)` — the proxy is running. Dropping the guard stops it.
- `None` — the port is busy or binding failed. A short message is printed to stderr.

### Behaviour

- Spawns a background thread with a `TcpListener`.
- Accepts connections in a loop; each connection is handled in its own thread.
- Reads the request line, extracts `/MinecraftSkins/<name>`, fetches the corresponding skin from `skinsystem.ely.by`, and writes it back as `200 OK` with `Content-Type: image/png`.
- Any other URL → `404 Not Found`.
- Requests are logged to stdout.
- The loop checks a shared `AtomicBool` every 50 ms; `ProxyGuard::drop` flips it to `false` and the loop exits.

### Example

```rust
use rmlib::extra::ely::start_beta_proxy;

let _proxy = start_beta_proxy(43523).expect("proxy port busy");
// game is launched with `-Dhttp.proxyHost=127.0.0.1 -Dhttp.proxyPort=43523`
// (that is what core::run does when ely = true and betafix = true)
std::thread::sleep(std::time::Duration::from_secs(60));
// _proxy drops here, stopping the proxy thread
```

The port `43523` is what `core::run` hardcodes when `ely = true, betafix = true` — see [Arguments](../core/run/arguments.md#build_arguments). If you want a different port, you must both call `start_beta_proxy(your_port)` **and** customise the JVM args yourself (`build_argv` accepts custom jvm args).

## `ProxyGuard`

```rust
pub struct ProxyGuard {
    running: Arc<AtomicBool>,
}

impl Drop for ProxyGuard {
    fn drop(&mut self) { /* stops the proxy thread */ }
}
```

RAII handle to a running beta proxy.

- Holding the guard keeps the proxy running.
- Dropping it signals the background thread to stop; the thread exits within ~50 ms.
- There is no explicit `stop` method — drop is the only way.

### Skin catalogue

`rmlib::extra::ely::skins` works with the skins on <https://ely.by>: browsing, uploading, editing, deleting and wearing them.

!!! warning
    The site has no public API for this. The requests were worked out from the site itself (December 2026) and can break without notice.

### Session

Reading the catalogue is anonymous. Account operations need an `ElySession`: the value of the site's `identity` cookie. It is **not** the game token returned by `login`, and it gives full access to the account on the site. `Debug` does not print it.

| Function | Meaning |
|---|---|
| `ElySession::parse(text)` | Accepts `KEY`, `identity=KEY`, a whole `Cookie` header, or a request to the site copied from the developer tools of a browser (as cURL or for PowerShell). |
| `resolve_session(explicit, auth_dir)` | The explicit key, then the `ELY_COOKIE` environment variable, then the saved session. |
| `save_session_at` / `load_session_at` / `delete_session_at` | `<auth_path>/ely-site.json`, [encrypted](../core/secret.md) where the system allows it, mode `0600` on Unix. `None` uses `auth_path` from the config. |
| `browser::import_session(browser, profile)` | Reads the cookie from an installed browser. Neither verifies nor saves it. |

Browser support:

| Browser | Linux | Windows |
|---|---|---|
| Firefox, Floorp | yes | yes |
| Chrome, Chromium | yes; the key comes from the system keyring (Secret Service) when the browser uses it | only cookies in the older `v10` format |

Current Chrome versions on Windows lock cookies to the browser itself (`v20`, app-bound encryption). These are not decrypted: the error asks to provide the key by hand. Chrome import is tested on synthetic databases only, not on a real Chrome profile, and the Windows code is only checked to compile.

`Browser::Auto` tries Firefox and Floorp first and turns to Chrome and Chromium only if they have no session.

### Several site accounts

`ely-site.json` holds the current session. `ely-sites.json` beside it keeps any number of accounts of the site, and which Ely.by game profile each belongs to. `None` uses `auth_path` from the config.

| Function | What it does |
|---|---|
| `site_accounts_at(auth_dir)` | `SiteAccounts`: `names`, the `current` one, and `links` from the name of a game profile to that of a site account |
| `add_site_at(auth_dir, name, session)` | Saves the session under the user name on the site and makes it current. The same name gets the new key |
| `site_session_at(auth_dir, name)` | The session of a saved account, for `ElySkins::new` |
| `site_id_at(auth_dir, name)` | Its number, as in `https://ely.by/u<number>`, if it was kept. A page by user name, `https://ely.by/<name>`, can belong to somebody else |
| `remember_site_id_at(auth_dir, name, id)` | Keeps the `id` that `whoami` gave. A new key for the same name forgets it |
| `select_site_at(auth_dir, name)` | Makes it current |
| `link_site_at(auth_dir, profile, name)` | Links a game profile to a site account; `None` takes the link away. Needs the feature `profiles` |
| `forget_site_at(auth_dir, name)` | Removes it. If it was current, the first of the others becomes so |
| `name_current_site_at(auth_dir, name)` | Gives the current account its user name if it was saved without one; `is_unnamed_site(name)` tells such a placeholder |

`save_session_at` changes only the current session, and `delete_session_at` leaves the other accounts and makes none of them current.

A file that is damaged or was [encrypted by another user or computer](../core/secret.md#files-that-cannot-be-read) is `ElySkinsError::Unreadable` and does not prevent signing in or out:

- Without `ely-site.json` no account is current; choosing one or signing in writes it anew. `delete_session_at` removes it, and with it the saved account if there is only one: with several it is not known which was current.
- `add_site_at` renames an unreadable `ely-sites.json` to `ely-sites.unreadable.json` and starts a new list, because the old one holds the other accounts and the links. Rename it back when it can be read again. `delete_session_at` leaves it as it is.
- While the password store with their key is closed, `add_site_at` and `select_site_at` fail and change nothing: the files are whole. `delete_session_at` removes `ely-site.json` all the same.

### `ElySkins`

Create it with `ElySkins::anonymous()` or `ElySkins::new(session)`.

| Method | Session | Result |
|---|---|---|
| `list(&SkinFilter)` | no | `SkinPage`, 40 skins per page, at most 250 pages |
| `mine(&SkinFilter)` | yes | Skins uploaded by the account |
| `stored(&SkinFilter)` | yes | Skins saved by the account, including other people's |
| `tags(term)`, `users(term)` | no | Suggestions |
| `info(id)` | no | `SkinInfo` |
| `download(id, SkinFormat)` | no | PNG bytes; `save_png` writes them to a file |
| `whoami()` | yes | `ElyAccount` with the worn skin |
| `upload(png)` | yes | `UploadResult` |
| `edit(id, &SkinEdit)` | yes | Updated `SkinInfo`; fields left as `None` are kept |
| `delete(id)` | yes | The deleted `SkinInfo`. Irreversible. |
| `apply(id)`, `takeoff()` | yes | `ApplyResult` with the previous and current skin |

`prepare_edit` and `prepare_delete` run the same checks without changing anything.

- The site has no search by skin name.
- **Duplicates.** Uploading an image that already exists creates nothing. `UploadResult::mine` is `false` when it belongs to someone else: it can be worn but not edited.
- The site detects the arm model itself. Correct it with `SkinEdit::slim`.
- A skin that is being worn cannot be deleted.
- Uploads are limited to `MAX_SKIN_SIZE` (196608 bytes). 64x64 is known to work; 64x32 and HD uploads are untested.

### Example

```rust
use rmlib::extra::ely::skins::{ElySkins, SkinFilter, SkinType, resolve_session};

let filter = SkinFilter {
    skin_type: Some(SkinType::Slim),
    tags: vec!["anime".into()],
    ..SkinFilter::default()
};
let page = ElySkins::anonymous().list(&filter).await?;

let account = ElySkins::new(resolve_session(None, None)?);
let result = account.apply(page.items[0].id).await?;
println!("previous skin: {:?}", result.previous);
```

### Errors

`ElySkinsError`. The site often reports failures with HTTP 200; these become `Api(message)`. Others worth handling: `NotAuthenticated`, `NotOwner(id)`, `NotFound`, `InvalidArgument` (rejected before the change is sent), `Browser`.

## Notes

When both `LaunchOptions.ely` and `LaunchOptions.betafix` are true, `spawn_client` starts the local Ely.by beta skin proxy on port 43523 and keeps it alive until the launched process exits. A port conflict is returned as a launch error. Applications using the lower-level `build_argv` and spawning Java themselves must start `start_beta_proxy(43523)` and keep its guard alive.

- The proxy thread is detached. Dropping the guard does **not** wait for in-flight connections to finish; it just stops accepting new ones.
- Dropping the guard while the proxy is serving a request may cause that request to end abruptly. That is acceptable for the beta skin use case.

## End-to-end Ely.by flow

```rust
use rmlib::core::run::{LaunchOptions, run_client};
use rmlib::extra::ely::{login, install_patch, start_beta_proxy};

// 1. Log in to Ely.by.
let auth = login("PlayerName".into(), "hunter2".into()).await?;

// 2. Install the authlib-injector patch (once).
install_patch(None, false).await?;

// 3a. Modern version: launch with the authlib-injector agent.
let opts = LaunchOptions {
    version_id: "1.20.1".to_string(),
    ram_count: "4G".to_string(),
    username: auth.profile_name,
    uuid: auth.profile_id,
    xuid: "noxuid".to_string(),
    token: auth.access_token,
    ely: true,   // injects -javaagent:authlib-injector.jar=ely.by
    versions_path: "~/rml/versions".to_string(),
    assets_path: "~/rml/assets".to_string(),
    libs_path: "~/rml/libs".to_string(),
    native_path: "~/rml/libs/natives".to_string(),
    game_path: "~/.minecraft".to_string(),
    ..Default::default()
};
run_client(&opts).await?;

// 3b. Old beta: rmlib starts and keeps the skin proxy alive for this game.
let opts = LaunchOptions {
    version_id: "b1.7.3".to_string(),
    ely: true,
    betafix: true,
    ..opts
};
run_client(&opts).await?;
```

## Notes

When both `LaunchOptions.ely` and `LaunchOptions.betafix` are true, `spawn_client` starts the local Ely.by beta skin proxy on port 43523 and keeps it alive until the launched process exits. A port conflict is returned as a launch error. Applications using the lower-level `build_argv` and spawning Java themselves must start `start_beta_proxy(43523)` and keep its guard alive.

- **Ely.by is a third-party service.** It can change its API without notice. The `login` endpoint is the traditional Mojang-compatible `auth/authenticate`; if that changes, `login` will need updating.
- **The client token is hard-coded** (`93301754-cd11-4a00-bd50-f69dffaf4b0b`). This is what the CLI passes to Ely.by. It is not a secret, but every installation of the launcher uses the same token — Ely.by treats it as a "launcher identifier", not per-user.
- **The auth token is passed on the command line.** `-Dhttp.proxy…` and `-javaagent:…` are visible in `ps`. That is inherent to how authlib-injector works; it is not a leak introduced by this crate.

## See also

- [Arguments](../core/run/arguments.md) — `ely` / `betafix` flags in `build_arguments`
- [core::run — Command](../core/run/command.md) — `LaunchOptions` and `run_client`
- [Features](../getting-started/features.md) — `ely` feature
## Browser sign-in

`login_with_browser` uses Ely.by's OAuth device-code flow with the public `ELY_CLIENT_ID` constant (`rml`), registered for this launcher. The caller receives the verification URL and user code through a callback, opens the URL for the user, and the library polls until authorization completes or expires. The returned `AuthResult.access_token` is the Minecraft session token. No Ely.by password passes through the launcher.

Applications that manage configuration themselves can call `login_with_browser_with_client_id(client_id, callback)` to pass the registered client ID directly. Ely.by does not document the device-code flow publicly; its device and token endpoints still require a valid registered client ID.

The browser login also returns a `refresh_token` and `expires_in`; save it with `Profile::from_ely` to have it [renewed](profiles.md#renewing-logins). `ElyDeviceCode::verification_uri_complete`, when given, has the code filled in.

## Site sign-in

`skins::connect_site_at(auth_dir, profile_name, open)` (features `ely` and `profiles`) saves the site account of a saved Ely.by profile and links the two. It takes the session from Firefox or Floorp; if there is none, `open` must show `SITE_LOGIN_URL` in the browser, and it waits up to a minute. Chrome and Chromium are read once, as that may ask for the keyring password. A session of another account is not saved.
