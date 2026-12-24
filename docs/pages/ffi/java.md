# FFI — Java

Installing and finding the Java a Minecraft version needs.

Mirrors [`core::java`](../core/java.md).

The manager exports also list, verify, repair, install idempotently and remove Java
runtimes. JSON-returning functions return an allocated string; free it with
`rmlib_string_free`.

```c
#include "rmlib.h"
```

## `rmlib_java_required`

```c
char *rmlib_java_required(const char *version_json);
```

Same as `core::java::required_java`: reads `javaVersion` from a version JSON.

**Feature:** `core` + `ffi`.

### Returns

| Value | Meaning |
|---|---|
| JSON string | `{"component": "java-runtime-delta", "major": 21}`. Free with `rmlib_string_free`. |
| `NULL` | `version_json` is not valid JSON — message via `rmlib_last_error`. |

## `rmlib_java_install`

```c
int32_t rmlib_java_install(
    const char *opts_json,
    rmlib_event_callback on_event,
    void *user_data
);
```

Same as `core::java::install_java`: downloads a Java runtime into `runtime_path`.

**Feature:** `core` + `ffi`.

### Options schema

```json
{
  "component": "java-runtime-delta",
  "major": 21,
  "runtime_path": null,
  "soft": true,
  "max_concurrent": 150
}
```

| Key | Type | Default | Meaning |
|---|---|---|---|
| `component` | string | **required** | Mojang runtime component, e.g. from `rmlib_java_required`. |
| `major` | number | `8` | Major Java version. Picks the Temurin build on Linux ARM64. |
| `runtime_path` | string or `null` | config default | The directory with all runtimes. |
| `soft` | bool | `true` | Skip the install when the same build is already installed. |
| `max_concurrent` | number | `150` | Max concurrent file downloads. |

`on_event` and `user_data` work as in [`rmlib_version_install_with_progress`](install.md#rmlib_version_install_with_progress). `NULL` → no events.

### Returns

| Value | Meaning |
|---|---|
| `0` | Java is installed. Get its path with `rmlib_java_find`. |
| `-1` | No build for this platform, a failed download, or bad options — message via `rmlib_last_error`. |

**Network required.**

## `rmlib_java_list`

```c
char *rmlib_java_list(const char *runtime_path);
```

Returns a JSON array of managed and detected system Java entries. Each entry has
`name`, `kind` (`managed` or `system`), `version` and `executable`. A `NULL`
`runtime_path` uses the configured runtime directory.

## `rmlib_java_install_runtime`

```c
char *rmlib_java_install_runtime(
    const char *opts_json,
    rmlib_event_callback on_event,
    void *user_data
);
```

Its options accept `"provider": "mojang"`, `"adoptium"` or `"openjdk"` (default
`"mojang"`). `adoptium` and `openjdk` both select Eclipse Temurin builds, an OpenJDK
distribution, through Adoptium. Use distinct `component` names if storing multiple
providers for the same Java major.
Java 27 can be installed with `major: 27` and `component: "openjdk-27"`.

Installs the selected runtime, skipping downloads when the installed files pass
the manager's local verification.

```json
{"component":"java-runtime-delta","major":21,"runtime_path":null}
```

Returns JSON with `executable` and `already_installed`; returns `NULL` on error,
also when `component` is a Java of another `major`. Without `major`, it is taken from
a standard `component`, else it is `8`.
Install progress uses the standard event callback.

## `rmlib_java_install_for_version`

```c
char *rmlib_java_install_for_version(
    const char *opts_json,
    rmlib_event_callback on_event,
    void *user_data
);
```

Reads the game's required Java component and major from version metadata, then
installs that runtime. Supply either:

- `version_json`: a parsed Minecraft version JSON object, used locally; or
- `fetch: true` and `version_id`: fetch metadata for that game version from Mojang.

Optional `provider` selects `mojang`, `adoptium` or `openjdk`; optional
`runtime_path` selects the runtime directory.

```json
{"version_json":{"id":"b1.7.3","javaVersion":{"component":"jre-legacy","majorVersion":8}},"provider":"mojang","runtime_path":null}
```

Returns JSON with `game_java_component`, the selected component and major,
`provider`, `executable` and `already_installed`. Free it with
`rmlib_string_free`.

## `rmlib_java_verify`

```c
char *rmlib_java_verify(
    const char *opts_json,
    rmlib_event_callback on_event,
    void *user_data
);
```

Checks the install marker, Java executable, release metadata and the SHA-1 of every
file of a Mojang build. Set `repair` to `true` to download the damaged files of a
managed runtime again. Pass `major` when runtime metadata
is missing and the component name does not identify a standard Java major.
Repairs can choose `"provider": "mojang"`, `"adoptium"` or `"openjdk"`; omitted
provider defaults to Mojang.

```json
{"name":"java-runtime-delta","runtime_path":null,"repair":true,"major":21}
```

Returns JSON with `name`, `missing`, `corrupt` and `repaired`; returns `NULL` on
error. System runtimes can be checked but cannot be repaired by rmlib.

## `rmlib_java_remove`

```c
char *rmlib_java_remove(const char *opts_json);
```

Removes an rml-managed runtime by selector, exact installed version, or both.
System runtimes cannot be removed.

```json
{"version":"21.0.5","runtime_path":null}
```

Use `name` to disambiguate a version installed under multiple components. Returns
JSON describing the removed runtime; returns `NULL` if there is no unique managed
match or the selected runtime is a system Java.

The existing `rmlib_java_install` remains the lower-level installer with caller
controlled `soft` and download concurrency. `rmlib_java_install_runtime` is the
manager operation that checks local health and avoids an unnecessary download.

## `rmlib_java_find`

```c
char *rmlib_java_find(const char *component, const char *runtime_path);
```

Same as `core::java::find_java`. `runtime_path` may be `NULL` — then `runtime_path` from `paths.json` is used.

**Feature:** `core` + `ffi`.

### Returns

| Value | Meaning |
|---|---|
| Path string | The Java executable of the installed runtime. Free with `rmlib_string_free`. |
| `NULL` | The runtime is not installed. Also `NULL` if `component` is `NULL` or the config cannot be read — message via `rmlib_last_error`. |

## `rmlib_java_find_system`

```c
char *rmlib_java_find_system(uint32_t major);
```

Same as `core::java::find_system_java`: a JDK or JRE already on the system that fits Java `major`.

**Feature:** `core` + `ffi`.

### Returns

| Value | Meaning |
|---|---|
| Path string | The Java executable. Free with `rmlib_string_free`. |
| `NULL` | No Java on the system fits. |

### Example (Python)

```python
import ctypes, json

lib = ctypes.CDLL("./target/release/librmlib.so")
lib.rmlib_java_required.restype = ctypes.c_void_p
lib.rmlib_java_find.restype = ctypes.c_void_p

def take(ptr):
    if not ptr:
        return None
    s = ctypes.string_at(ptr).decode()
    lib.rmlib_string_free(ptr)
    return s

with open("versions/1.21.4/1.21.4.json", "rb") as f:
    req = json.loads(take(lib.rmlib_java_required(f.read())))

if lib.rmlib_java_install(json.dumps(req).encode(), None, None) == 0:
    print(take(lib.rmlib_java_find(req["component"].encode(), None)))
```
