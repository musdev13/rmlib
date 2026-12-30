# FFI — Run

Assembling the `java` command and launching the game.

Mirrors `core::run::build_argv`, `core::run::build_command`, `core::run::run_client`, `core::run::spawn_client` — see [Command](../core/run/command.md) for the Rust-side semantics and the full list of parameters.

All exports on this page require `core` **and** `ffi`.

```c
#include "rmlib.h"
```

## `rmlib_build_argv`

```c
char *rmlib_build_argv(const char *opts_json);
```

Builds the full `java` argument vector for a launch — same as `core::run::build_argv`. For 1.7–1.16.5 first downloads the [log configuration against Log4Shell](../core/run/command.md#prepare_log_config), if it is not there.

### Options schema

```json
{
  "version_id": "1.20.1",
  "fabric_version": null,
  "quilt_version": null,
  "neoforge_version": null,
  "forge_version": null,
  "ram_count": "2G",
  "username": "Steve",
  "profile_name": null,
  "uuid": "00000000-0000-0000-0000-000000000000",
  "xuid": "noxuid",
  "token": "token",
  "ely": false,
  "betafix": false,
  "versions_path": "~/rml/versions",
  "assets_path": "~/rml/assets",
  "libs_path": "~/rml/libs",
  "native_path": "~/rml/libs/natives",
  "game_path": "~/.minecraft",
  "custom_jvm_args": [],
  "custom_game_args": [],
  "version_json": null,
  "client_jar": null,
  "java_path": null,
  "runtime_path": null,
  "logs": false
}
```

| Key | Type | Default | Meaning |
|---|---|---|---|
| `version_id` | string | — | Version to launch. **Required** — missing → `NULL`, `"missing version_id"` — unless `version_json` or `client_jar` is given: see [files given directly](../core/run/command.md#files-given-directly). |
| `fabric_version` | string or `null` | `null` | Fabric Loader version. |
| `quilt_version` | string or `null` | `null` | Quilt Loader version. |
| `neoforge_version` | string or `null` | `null` | NeoForge version. |
| `forge_version` | string or `null` | `null` | Forge version. |
| `ram_count` | string | `"2G"` | Heap size for `-Xmx`. |
| `username` | string | — | Player name. **Required** — missing → `NULL`, `"missing username"`. |
| `profile_name` | string or `null` | `null` | Saved profile selector used for this launch; shown in launch diagnostics. |
| `uuid` | string | `""` | Player UUID. |
| `xuid` | string | `""` | Xbox user ID. |
| `token` | string | `""` | Access token. |
| `ely` | bool | `false` | Enable the Ely.by authlib-injector path. |
| `betafix` | bool | `false` | Enable the beta-fix proxy. |
| `versions_path` | string | — | Versions directory. **Required**. |
| `assets_path` | string | — | Assets directory. **Required**. |
| `libs_path` | string | — | Libraries directory. **Required**. |
| `native_path` | string | `""` | Natives directory. |
| `game_path` | string | `""` | Game directory. When empty, the current directory is used and a warning is printed to stderr, unless `logs` is `true`. |
| `custom_jvm_args` | array of strings | `[]` | Extra JVM args. |
| `custom_game_args` | array of strings | `[]` | Extra game args. |
| `version_json` | string or `null` | `null` | Version JSON used instead of the installed one. A missing or non-regular file is an error. |
| `client_jar` | string or `null` | `null` | Client JAR used instead of the installed one; refused with NeoForge, and with Forge for Minecraft 1.13 and newer. A missing or non-regular file is an error. |
| `java_path` | string or `null` | `null` | Path to a Java executable (e.g. `/usr/lib/jvm/temurin-21/bin/java`). Becomes `argv[0]`; when absent or empty, the Java installed in `runtime_path` is used, then a fitting Java on the system, else `java` from `PATH`. |
| `runtime_path` | string or `null` | `null` | Java runtimes directory, see [FFI — Java](java.md). `null` looks for neither installed nor system Java. |
| `logs` | bool | `false` | If `true`, suppresses informational messages during assembly. |

### Returns

NUL-terminated UTF-8 **JSON array of strings** — the same vector the Rust `build_argv` returns. Free with `rmlib_string_free`.

```json
[
  "java",
  "-Xmx2G",
  "-Djava.library.path=…",
  "-cp",
  "…",
  "net.minecraft.client.main.Main",
  "--username",
  "Steve",
  "…"
]
```

### Errors

`NULL` when:

- the JSON options string is missing required keys (`version_id`, `username`, `versions_path`, `assets_path`, `libs_path`);
- the JSON is malformed;
- the version JSON cannot be read or parsed — same conditions that make the Rust `build_argv` return `Err(String)`. The message is the Rust error string;
- the log configuration against Log4Shell is missing and cannot be downloaded;
- the whole call panics.

Message via `rmlib_last_error`.

### Example (Python)

```python
import ctypes, json

lib = ctypes.CDLL("./target/release/librmlib.so")
lib.rmlib_build_argv.argtypes = [ctypes.c_char_p]
lib.rmlib_build_argv.restype = ctypes.c_void_p
lib.rmlib_last_error.restype = ctypes.c_void_p
lib.rmlib_string_free.argtypes = [ctypes.c_void_p]

opts = {
    "version_id": "1.20.1",
    "ram_count": "2G",
    "username": "Steve",
    "uuid": "00000000-0000-0000-0000-000000000000",
    "token": "token",
    "versions_path": "~/rml/versions",
    "assets_path": "~/rml/assets",
    "libs_path": "~/rml/libs",
    "native_path": "~/rml/libs/natives",
    "game_path": "~/.minecraft",
}

ptr = lib.rmlib_build_argv(json.dumps(opts).encode())
if not ptr:
    err = lib.rmlib_last_error()
    print("error:", ctypes.string_at(err).decode())
    lib.rmlib_string_free(err)
else:
    argv = json.loads(ctypes.string_at(ptr).decode())
    lib.rmlib_string_free(ptr)
    print(" ".join(argv))
```

**Network required** only if the version JSON, its libraries or the log configuration against Log4Shell need fetching — otherwise it reads the local version JSON. No process is spawned.

## `rmlib_build_command`

```c
char *rmlib_build_command(const char *opts_json);
```

Builds the same command as `rmlib_build_argv`, but returns it as a single shell-style string.

### Options schema

Identical to `rmlib_build_argv`.

### Returns

NUL-terminated UTF-8 string — the arguments joined with spaces; arguments containing a space are quoted with `"…"`. Free with `rmlib_string_free`.

### Errors

Same conditions as `rmlib_build_argv`. Message via `rmlib_last_error`.

### Example (C)

```c
const char *opts = "{"
    "\"version_id\":\"1.20.1\","
    "\"ram_count\":\"2G\","
    "\"username\":\"Steve\","
    "\"versions_path\":\"~/rml/versions\","
    "\"assets_path\":\"~/rml/assets\","
    "\"libs_path\":\"~/rml/libs\","
    "\"native_path\":\"~/rml/libs/natives\","
    "\"game_path\":\"~/.minecraft\""
    "}";

char *cmd = rmlib_build_command(opts);
if (cmd) {
    printf("%s\n", cmd);
    rmlib_string_free(cmd);
}
```

No process is spawned. Useful for logging, reproducing a launch manually, or piping into a debugger.

## `rmlib_run_client`

```c
int32_t rmlib_run_client(const char *opts_json);
```

Assembles the command (same as `rmlib_build_argv`) and **spawns a Java executable**, then blocks until the game exits.

The export prints the resolved launch configuration, including player identifiers,
selected profile, Ely.by and Betacraft flags, paths, Java executable, loaders and
custom arguments. Access tokens are shown only as their first and last six
characters separated by `...`; tokens of 12 characters or fewer appear as `***`.

### Options schema

Same as `rmlib_build_argv` (`logs` is ignored), plus:

| Key | Type | Default | Meaning |
|---|---|---|---|
| `spawn_path` | string | `""` | Working directory for the `java` process. `~` / `..` expanded. |

### Behaviour

- Prints `preparing launch sequence...`, `spawn dir - …`, `spawning java process...`, `instance started successfully! Press Ctrl+C to exit.`, then waits for the process and prints the exit status.
- Prints the game's stdout and stderr as they come, without escape sequences and control characters.
- If the command cannot be assembled (a `build_argv` error) or the Java executable (custom or from `PATH`) cannot be spawned, returns `-1`. Message via `rmlib_last_error`.
- For versions before 1.6 copies their sounds to `<game_path>/resources` first, about 50 MB. Files that already exist are not replaced. `rmlib_build_argv` does not do this.
- **Blocks** until the game process exits. This can be hours. Do not call it on a UI thread.

### Returns

| Value | Meaning |
|---|---|
| `0` | The game started and exited. Its own exit status is **not** reported — use `rmlib_spawn_client` and `rmlib_game_wait` if you need it. |
| `-1` | Missing required JSON keys, JSON parse error, the command could not be assembled, sounds could not be copied, `java` could not be spawned or waited for, or a panic. Message via `rmlib_last_error`. |

### Example (Python)

```python
import ctypes, json

lib.rmlib_run_client.argtypes = [ctypes.c_char_p]
lib.rmlib_run_client.restype = ctypes.c_int

opts = {
    "version_id": "1.20.1",
    "ram_count": "4G",
    "username": "Steve",
    "uuid": "…",
    "token": "…",
    "versions_path": "~/rml/versions",
    "assets_path": "~/rml/assets",
    "libs_path": "~/rml/libs",
    "native_path": "~/rml/libs/natives",
    "game_path": "~/.minecraft",
    "spawn_path": "~/.minecraft",
    # Optional: use a specific JDK. Omit / null to use `java` from PATH.
    "java_path": "/usr/lib/jvm/temurin-21/bin/java",
}

rc = lib.rmlib_run_client(json.dumps(opts).encode())
# rc == 0 → run_client returned; the game has exited.
# rc == -1 → the game did not start; see rmlib_last_error.
```

**Blocks until the game exits.** If `java_path` is omitted, `java` must be on `PATH`.

## `rmlib_run_client_to_log`

```c
int32_t rmlib_run_client_to_log(const char *opts_json, const char *log_path);
```

Like `rmlib_run_client`, but captures the game's stdout and stderr and writes them to `log_path` as `[stdout] ...` / `[stderr] ...` lines. It expands `~`, creates the parent directory when needed and blocks until the game exits. The file is replaced once the game has started, so a failed launch keeps the previous log. Returns `0` on success and `-1` on launch or log I/O errors; read the message with `rmlib_last_error`.

## `rmlib_spawn_client`

```c
typedef struct RmlibGame RmlibGame;

RmlibGame *rmlib_spawn_client(const char *opts_json);
```

Assembles the command (same as `rmlib_build_argv`), spawns a Java executable and returns a handle without waiting for the game to exit — same as `core::run::spawn_client`. Prints nothing. For versions before 1.6 copies their sounds first, like `rmlib_run_client`.

### Options schema

Same as `rmlib_run_client`, plus:

| Key | Type | Default | Meaning |
|---|---|---|---|
| `capture_output` | bool | `false` | Read the game's stdout and stderr with `rmlib_game_next_line`; stdin is closed, and on Windows no console window opens. When `false`, the game uses the stdin, stdout and stderr of the current process. |

With `"capture_output": true`, read the lines until `NULL`. Output uses a bounded 4096-line channel; if the caller stops reading, the forwarding tasks pause and apply backpressure to the game process instead of dropping lines.

### Returns

| Case | Return value |
|---|---|
| Game started | An opaque handle (`RmlibGame *`). Must be freed with `rmlib_game_free`. |
| The command could not be assembled, sounds could not be copied, or `java` could not be spawned | `NULL`, message via `rmlib_last_error`. |

### Example (Python)

```python
import ctypes, json, threading

lib.rmlib_spawn_client.argtypes = [ctypes.c_char_p]
lib.rmlib_spawn_client.restype = ctypes.c_void_p
lib.rmlib_game_next_line.argtypes = [ctypes.c_void_p]
lib.rmlib_game_next_line.restype = ctypes.c_void_p
lib.rmlib_game_wait.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_int)]
lib.rmlib_game_wait.restype = ctypes.c_int
lib.rmlib_game_free.argtypes = [ctypes.c_void_p]
lib.rmlib_string_free.argtypes = [ctypes.c_void_p]

opts["capture_output"] = True
game = lib.rmlib_spawn_client(json.dumps(opts).encode())

def read_log():
    while (ptr := lib.rmlib_game_next_line(game)):
        line = json.loads(ctypes.string_at(ptr))
        lib.rmlib_string_free(ptr)
        print(line["stream"], line["text"])

reader = threading.Thread(target=read_log)
reader.start()

code = ctypes.c_int()
lib.rmlib_game_wait(game, ctypes.byref(code))
reader.join()
lib.rmlib_game_free(game)
```

### Lifetime

- The `rmlib_game_*` functions can be called from different threads at the same time — e.g. one reads the output, another waits, and the UI thread calls `rmlib_game_kill`.
- Freeing the handle does **not** stop the game.
- Do not use the handle after `rmlib_game_free`, and do not free it while another thread is still using it.

## `rmlib_game_pid`

```c
int64_t rmlib_game_pid(const RmlibGame *game);
```

Returns the process ID of the game, or `-1` if it is unknown or `game` is `NULL`.

## `rmlib_game_next_line`

```c
char *rmlib_game_next_line(const RmlibGame *game);
```

**Blocks** until the next output line and returns it as a JSON string.

### Returns

NUL-terminated UTF-8 JSON string. Free with `rmlib_string_free`.

```json
{"stream": "stdout", "text": "…"}
```

`stream` is `"stdout"` or `"stderr"`.

`NULL` once the game has closed its output, or immediately without `capture_output`. Also `NULL` if `game` is `NULL` — message via `rmlib_last_error`.

## `rmlib_game_kill`

```c
int32_t rmlib_game_kill(const RmlibGame *game);
```

Kills the game process. Returns immediately; use `rmlib_game_wait` to know when the process has exited.

### Returns

| Value | Meaning |
|---|---|
| `0` | The request was sent. |
| `-1` | `game` is `NULL`. Message via `rmlib_last_error`. |

## `rmlib_game_wait`

```c
int32_t rmlib_game_wait(const RmlibGame *game, int32_t *exit_code);
```

**Blocks** until the game exits. Can be called more than once.

`exit_code` receives the exit code of the game, or `-1` if it was terminated by a signal. Pass `NULL` if you do not need it.

### Returns

| Value | Meaning |
|---|---|
| `0` | The game exited. |
| `-1` | `game` is `NULL`, or waiting for the process failed. Message via `rmlib_last_error`. |

## `rmlib_game_try_wait`

```c
int32_t rmlib_game_try_wait(const RmlibGame *game, int32_t *exit_code);
```

Checks whether the game has exited. Returns immediately, so it can be called from a UI thread.

`exit_code` is the same as in `rmlib_game_wait` and is written only when the game has exited.

### Returns

| Value | Meaning |
|---|---|
| `1` | The game exited. |
| `0` | The game is still running. |
| `-1` | `game` is `NULL`, or waiting for the process failed. Message via `rmlib_last_error`. |

## `rmlib_game_free`

```c
void rmlib_game_free(RmlibGame *game);
```

Frees the handle returned by `rmlib_spawn_client`. The game keeps running. Passing `NULL` is a no-op.

## Which to use?

| Goal | Function |
|---|---|
| Inspect the argv before launching | `rmlib_build_argv` |
| Log / reproduce the command | `rmlib_build_command` |
| Actually start the game (blocking) | `rmlib_run_client` |
| Start the game and read its output, wait for it or kill it | `rmlib_spawn_client` |

If you need the game's exit code, use `rmlib_spawn_client` and `rmlib_game_wait` — `rmlib_run_client` does not return it.

## Note on the `logs` key

`rmlib_build_argv` accepts a `logs` boolean; `rmlib_run_client` accepts it too but the Rust `run_client` does not use it (it has no `logs` parameter — the Rust function passes `false` internally). The key is present for uniformity with `rmlib_build_argv`; it is ignored by `rmlib_run_client`.

## Thread model

`rmlib_run_client`, `rmlib_game_next_line` and `rmlib_game_wait` block the calling thread on a shared multi-threaded Tokio runtime. Calls from different threads run at the same time — a running game does **not** hold up other `rmlib_*` exports. Do not call them from inside a Tokio runtime you started yourself.

## See also

- [Errors and Strings](error.md)
- [Command](../core/run/command.md) — Rust-side semantics and the full parameter list
- [Installation](install.md) — populate `versions/` before running
