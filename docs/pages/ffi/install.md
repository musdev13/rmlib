# FFI — Installation

Installing a vanilla version, Fabric, Quilt, NeoForge, or Forge. These functions take a single **JSON options string** instead of long argument lists.

Mirrors `core::version::install`, `extra::fabric`, `extra::quilt`, `extra::neoforge`, `extra::forge` — see [Version installation](../core/version-install.md), [Fabric](../extra/fabric.md), [Quilt](../extra/quilt.md), [NeoForge](../extra/neoforge.md), [Forge](../extra/forge.md).

```c
#include "rmlib.h"
```

## Common conventions

All functions on this page:

- return `int32_t` — `0` on success, `-1` on failure;
- block on the shared Tokio runtime;
- report the failure reason via `rmlib_last_error`;
- print progress to stdout / stderr — the same output the Rust functions produce.

The JSON options objects are decoded into a `serde_json::Value`; unknown keys are ignored, missing keys fall back to documented defaults (see each function).

## `rmlib_version_install`

```c
int32_t rmlib_version_install(const char *opts_json);
```

Installs a vanilla Minecraft version — same as `core::version::install::install`.

**Feature:** `core` + `ffi`.

### Options schema

```json
{
  "version_id": "1.20.1",
  "json_path": null,
  "versions_path": "~/rml/versions",
  "libs_path": "~/rml/libs",
  "assets_path": "~/rml/assets",
  "soft": true,
  "iclient": true,
  "ilibs": true,
  "iassets": true,
  "ijava": true,
  "runtime_path": null,
  "alibs": 150,
  "aassets": 350
}
```

| Key | Type | Default | Meaning |
|---|---|---|---|
| `version_id` | string or `null` | `null` | Install this version by ID. Conflicts with `json_path`. If both are `null`, the call fails with `-1`. |
| `json_path` | string or `null` | `null` | Install from a local JSON. Used only if `version_id` is `null`. |
| `versions_path` | string or `null` | config default | Override the versions directory. |
| `libs_path` | string or `null` | config default | Override the libraries directory. |
| `assets_path` | string or `null` | config default | Override the assets directory. |
| `soft` | bool | `true` | Skip files that already exist; the client JAR is also checked by its SHA-1. |
| `iclient` | bool | `true` | Download the client JAR. |
| `ilibs` | bool | `true` | Download libraries + extract natives. |
| `iassets` | bool | `true` | Download assets. |
| `ijava` | bool | `true` | Install the Java the version needs, see [FFI — Java](java.md). |
| `runtime_path` | string or `null` | config default | Override the Java runtimes directory. |
| `alibs` | number | `150` | Max concurrent library downloads. |
| `aassets` | number | `350` | Max concurrent asset downloads. |

### Returns

| Value | Meaning |
|---|---|
| `0` | Every requested component was installed. |
| `-1` | JSON parse error, invalid options, an install error, or a panic. Also returned when some library / asset downloads failed (`installation incomplete: …`) — rerun to retry them. Message via `rmlib_last_error`. |

### Example (Python)

```python
import ctypes, json

lib = ctypes.CDLL("./target/release/librmlib.so")
lib.rmlib_version_install.argtypes = [ctypes.c_char_p]
lib.rmlib_version_install.restype = ctypes.c_int
lib.rmlib_last_error.restype = ctypes.c_void_p
lib.rmlib_string_free.argtypes = [ctypes.c_void_p]

opts = {
    "version_id": "1.20.1",
    "soft": True,
    "iclient": True,
    "ilibs": True,
    "iassets": True,
    "alibs": 150,
    "aassets": 350,
}

rc = lib.rmlib_version_install(json.dumps(opts).encode())
if rc != 0:
    err = lib.rmlib_last_error()
    print("install failed:", ctypes.string_at(err).decode())
    lib.rmlib_string_free(err)
```

**Network required.** The install downloads the version JSON, client JAR, libraries, assets and Java.

## `rmlib_version_install_with_progress`

```c
typedef void (*rmlib_event_callback)(const char *event_json, void *user_data);

int32_t rmlib_version_install_with_progress(
    const char *opts_json,
    rmlib_event_callback on_event,
    void *user_data
);
```

Installs a vanilla Minecraft version and reports progress through a callback — same as `core::version::install::install_with`.

**Feature:** `core` + `ffi`.

### Parameters

| Parameter | Meaning |
|---|---|
| `opts_json` | Same options as `rmlib_version_install`. |
| `on_event` | Called with every install event. `NULL` → no events, same as `rmlib_version_install`. |
| `user_data` | Passed to `on_event` unchanged. |

### Callback

- `event_json` is one [`InstallEvent`](../core/version-install.md#installevent) as a JSON string.
- The string is owned by `rmlib` and freed when the callback returns. Copy it if you need it later; do **not** pass it to `rmlib_string_free`.
- The callback runs on the calling thread, before `rmlib_version_install_with_progress` returns, and is **never** called concurrently.

### Returns

Same as `rmlib_version_install`.

### Example (Python)

```python
import ctypes, json

EVENT_CB = ctypes.CFUNCTYPE(None, ctypes.c_char_p, ctypes.c_void_p)

lib = ctypes.CDLL("./target/release/librmlib.so")
lib.rmlib_version_install_with_progress.argtypes = [ctypes.c_char_p, EVENT_CB, ctypes.c_void_p]
lib.rmlib_version_install_with_progress.restype = ctypes.c_int

@EVENT_CB
def on_event(event_json, _user_data):
    event = json.loads(event_json)
    if event["type"] == "progress":
        print(f'{event["stage"]}: {event["done"]}/{event["total"]}')

opts = {"version_id": "1.20.1"}
rc = lib.rmlib_version_install_with_progress(json.dumps(opts).encode(), on_event, None)
```

**Network required.** The install downloads the version JSON, client JAR, libraries, assets and Java.

## `rmlib_fabric_install`

```c
int32_t rmlib_fabric_install(const char *opts_json);
```

Installs a Fabric-enabled version — same as `extra::fabric::install`.

**Feature:** `fabric` + `ffi`.

### Options schema

```json
{
  "version_id": "1.20.1",
  "fabric_version": "0.15.0",
  "versions_path": null,
  "libs_path": null,
  "assets_path": null
}
```

| Key | Type | Default | Meaning |
|---|---|---|---|
| `version_id` | string | — | Vanilla Minecraft version. **Required** — missing → `-1`, `"missing version_id"`. |
| `fabric_version` | string | — | Fabric Loader version. **Required** — missing → `-1`, `"missing fabric_version"`. |
| `versions_path` | string or `null` | config default | Override the versions directory. |
| `libs_path` | string or `null` | config default | Override the libraries directory. |
| `assets_path` | string or `null` | config default | Override the assets directory. |

### Returns

| Value | Meaning |
|---|---|
| `0` | The vanilla base, the Fabric profile and all libraries were installed. |
| `-1` | Missing required keys, JSON parse error, invalid options, an install error, or a panic. Also returned when some library / asset downloads failed (`installation incomplete: …`) — rerun to retry them. Message via `rmlib_last_error`. |

### Example (C)

```c
const char *opts = "{\"version_id\":\"1.20.1\",\"fabric_version\":\"0.15.0\"}";
if (rmlib_fabric_install(opts) != 0) {
    char *err = rmlib_last_error();
    fprintf(stderr, "%s\n", err ? err : "(no message)");
    rmlib_string_free(err);
}
```

**Network required.** Soft-installs the vanilla base and downloads the Fabric profile and libraries.

## `rmlib_fabric_fetch_list`

```c
char *rmlib_fabric_fetch_list(const char *version_id);
```

Lists available Fabric Loader versions for a Minecraft version — same as `extra::fabric::fetch_list`.

**Feature:** `fabric` + `ffi`.

### Parameters

| Parameter | Meaning |
|---|---|
| `version_id` | NUL-terminated UTF-8 Minecraft version. Required. |

### Returns

NUL-terminated UTF-8 JSON array of strings (e.g. `["0.15.4","0.15.3",…]`). Free with `rmlib_string_free`.

### Errors

`NULL` on `NULL` / non-UTF-8 input, on fetch failure, invalid JSON, or a response that is not a JSON array. Message via `rmlib_last_error`.

### Example (Python)

```python
import json

lib.rmlib_fabric_fetch_list.argtypes = [ctypes.c_char_p]
lib.rmlib_fabric_fetch_list.restype = ctypes.c_void_p

ptr = lib.rmlib_fabric_fetch_list(b"1.20.1")
if ptr:
    loaders = json.loads(ctypes.string_at(ptr).decode())
    lib.rmlib_string_free(ptr)
    print(loaders[0])   # newest
```

**Network required.** Hits `meta.fabricmc.net`.

## `rmlib_quilt_install`

```c
int32_t rmlib_quilt_install(const char *opts_json);
```

Installs a Quilt-enabled version — same as `extra::quilt::install`.

**Feature:** `quilt` + `ffi`.

### Options schema

```json
{
  "version_id": "1.20.1",
  "quilt_version": "0.29.2",
  "versions_path": null,
  "libs_path": null,
  "assets_path": null
}
```

| Key | Type | Default | Meaning |
|---|---|---|---|
| `version_id` | string | — | Vanilla Minecraft version. **Required** — missing → `-1`, `"missing version_id"`. |
| `quilt_version` | string | — | Quilt Loader version. **Required** — missing → `-1`, `"missing quilt_version"`. |
| `versions_path` | string or `null` | config default | Override the versions directory. |
| `libs_path` | string or `null` | config default | Override the libraries directory. |
| `assets_path` | string or `null` | config default | Override the assets directory. |

### Returns

| Value | Meaning |
|---|---|
| `0` | The vanilla base, the Quilt profile and all libraries were installed. |
| `-1` | Missing required keys, JSON parse error, invalid options, an install error, or a panic. Also returned when some library / asset downloads failed (`installation incomplete: …`) — rerun to retry them. Message via `rmlib_last_error`. |

### Example (C)

```c
const char *opts = "{\"version_id\":\"1.20.1\",\"quilt_version\":\"0.29.2\"}";
if (rmlib_quilt_install(opts) != 0) {
    char *err = rmlib_last_error();
    fprintf(stderr, "%s\n", err ? err : "(no message)");
    rmlib_string_free(err);
}
```

**Network required.** Soft-installs the vanilla base and downloads the Quilt profile and libraries.

## `rmlib_quilt_fetch_list`

```c
char *rmlib_quilt_fetch_list(const char *version_id);
```

Lists available Quilt Loader versions for a Minecraft version, newest first — same as `extra::quilt::fetch_list`.

**Feature:** `quilt` + `ffi`.

### Parameters

| Parameter | Meaning |
|---|---|
| `version_id` | NUL-terminated UTF-8 Minecraft version. Required. |

### Returns

NUL-terminated UTF-8 JSON array of strings (e.g. `["0.30.0-beta.2","0.29.2",…]`). Free with `rmlib_string_free`.

### Errors

`NULL` on `NULL` / non-UTF-8 input, on fetch failure, invalid JSON, or a response that is not a JSON array. Message via `rmlib_last_error`.

### Example (Python)

```python
import json

lib.rmlib_quilt_fetch_list.argtypes = [ctypes.c_char_p]
lib.rmlib_quilt_fetch_list.restype = ctypes.c_void_p

ptr = lib.rmlib_quilt_fetch_list(b"1.20.1")
if ptr:
    loaders = json.loads(ctypes.string_at(ptr).decode())
    lib.rmlib_string_free(ptr)
    print(loaders[0])   # newest, maybe a beta: those have a `-`
```

**Network required.** Hits `meta.quiltmc.org`.

## `rmlib_neoforge_install`

```c
int32_t rmlib_neoforge_install(const char *opts_json);
```

Installs a NeoForge-enabled version — same as `extra::neoforge::install`.

**Feature:** `neoforge` + `ffi`.

### Options schema

```json
{
  "version_id": "1.20.1",
  "neoforge_version": "20.4.100",
  "versions_path": null,
  "libs_path": null,
  "assets_path": null
}
```

| Key | Type | Default | Meaning |
|---|---|---|---|
| `version_id` | string | — | Vanilla Minecraft version. **Required**. |
| `neoforge_version` | string | — | NeoForge version. **Required**. |
| `versions_path` | string or `null` | config default | Override the versions directory. |
| `libs_path` | string or `null` | config default | Override the libraries directory. |
| `assets_path` | string or `null` | config default | Override the assets directory. |

### Returns

| Value | Meaning |
|---|---|
| `0` | The vanilla base and NeoForge were installed. |
| `-1` | Missing required keys, JSON parse error, invalid options, an install error, or a panic. Also returned when some library / asset downloads of the vanilla base failed (`installation incomplete: …`) — rerun to retry them. Message via `rmlib_last_error`. |

The NeoForge installer runs `java` as a subprocess — `java` must be on `PATH`. If it cannot be started or exits with an error, the call returns `-1` (`mod loader installer failed: …`).

### Example (C)

```c
const char *opts = "{\"version_id\":\"1.20.1\",\"neoforge_version\":\"20.4.100\"}";
if (rmlib_neoforge_install(opts) != 0) {
    char *err = rmlib_last_error();
    fprintf(stderr, "%s\n", err ? err : "(no message)");
    rmlib_string_free(err);
}
```

**Network required** and **`java` on `PATH`**.

## `rmlib_neoforge_fetch_list`

```c
char *rmlib_neoforge_fetch_list(const char *version_id);
```

Lists available NeoForge versions for a Minecraft version — same as `extra::neoforge::fetch_list`.

**Feature:** `neoforge` + `ffi`.

### Parameters

| Parameter | Meaning |
|---|---|
| `version_id` | NUL-terminated UTF-8 Minecraft version. Required. |

### Returns

NUL-terminated UTF-8 JSON array of strings, newest first. Free with `rmlib_string_free`.

### Errors

`NULL` on `NULL` / non-UTF-8 input, fetch failure, invalid UTF-8 in the response, or an XML parse error. Message via `rmlib_last_error`.

Note: an unknown-format `version_id` returns `[]` **without** a network request — the Rust function returns an empty vector without contacting the server.

## `rmlib_forge_install`

```c
int32_t rmlib_forge_install(const char *opts_json);
```

Installs a Forge-enabled version, for Minecraft 1.6 and newer — same as `extra::forge::install`.

**Feature:** `forge` + `ffi`.

### Options schema

```json
{
  "version_id": "1.20.1",
  "forge_version": "47.4.32",
  "versions_path": null,
  "libs_path": null,
  "assets_path": null
}
```

| Key | Type | Default | Meaning |
|---|---|---|---|
| `version_id` | string | — | Vanilla Minecraft version. **Required**. |
| `forge_version` | string | — | Forge version. **Required**. |
| `versions_path` | string or `null` | config default | Override the versions directory. |
| `libs_path` | string or `null` | config default | Override the libraries directory. |
| `assets_path` | string or `null` | config default | Override the assets directory. |

### Returns

| Value | Meaning |
|---|---|
| `0` | The vanilla base and Forge were installed. |
| `-1` | Missing required keys, JSON parse error, invalid options, an install error, or a panic. Also returned when some library / asset downloads of the vanilla base failed (`installation incomplete: …`) — rerun to retry them. Message via `rmlib_last_error`. |

Since Minecraft 1.13 the steps of the installer run `java` as a subprocess: the one of the base version, else that on `PATH`. If it cannot be started or exits with an error, the call returns `-1` (`mod loader installer failed: …`).

### Example (C)

```c
const char *opts = "{\"version_id\":\"1.20.1\",\"forge_version\":\"47.4.32\"}";
if (rmlib_forge_install(opts) != 0) {
    char *err = rmlib_last_error();
    fprintf(stderr, "%s\n", err ? err : "(no message)");
    rmlib_string_free(err);
}
```

**Network required.** Hits `maven.minecraftforge.net`.

## `rmlib_forge_fetch_list`

```c
char *rmlib_forge_fetch_list(const char *version_id);
```

Lists available Forge versions for a Minecraft version — same as `extra::forge::fetch_list`.

**Feature:** `forge` + `ffi`.

### Parameters

| Parameter | Meaning |
|---|---|
| `version_id` | NUL-terminated UTF-8 Minecraft version. Required. |

### Returns

NUL-terminated UTF-8 JSON array of strings, newest first. Free with `rmlib_string_free`.

### Errors

`NULL` on `NULL` / non-UTF-8 input, a version before 1.6, fetch failure, invalid UTF-8 in the response, or an XML parse error. Message via `rmlib_last_error`.

## Progress output

All install functions print progress to stdout / stderr, exactly as the Rust versions do (`Status::Task`, `Status::Ok`, `Status::Err` with colored labels). This is not controllable through the FFI — if you are capturing output, expect it to appear on the process' stdout.

## See also

- [Errors and Strings](error.md)
- [Version installation](../core/version-install.md)
- [Fabric](../extra/fabric.md), [Quilt](../extra/quilt.md), [NeoForge](../extra/neoforge.md), [Forge](../extra/forge.md)
- [Run](run.md) — launching after install
## Cancellable installation

```c
void *rmlib_cancellation_new(void);
int32_t rmlib_cancellation_cancel(const void *token);
void rmlib_cancellation_free(void *token);
int32_t rmlib_version_install_cancelable(const char *options_json, const void *token);
```

Create a token, pass it to `rmlib_version_install_cancelable` from one thread, and call `rmlib_cancellation_cancel` from another to stop the install. The install returns a nonzero error code on cancellation. The token is a shared handle; only free it after the install call has returned.
