# FFI — Java

Installing and finding the Java a Minecraft version needs.

Mirrors [`core::java`](../core/java.md).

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
