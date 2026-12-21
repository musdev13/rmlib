# rmlib

Rust library for installing and launching Minecraft Java Edition.

Clone musutils 0.8 and rmlib 0.16 into sibling directories. For an application
in a third sibling directory, add the following dependency.

```toml
[dependencies]
rmlib = { version = "0.16", path = "../rmlib", default-features = false, features = ["core"] }
```

Call this from a Tokio runtime to install a version.

```rust
use rmlib::core::version::{VersionError, install::InstallOptions};

async fn install() -> Result<(), VersionError> {
    InstallOptions {
        version_id: Some("1.21.1".into()),
        ..Default::default()
    }.install().await
}
```

Paths::load uses defaults in memory when the file is absent. Call
`rmlib::core::config::init(false)?` to persist defaults. Path getters now
return Result. Leave LaunchOptions.native_path empty to use the version's
native directory. Use spawn_client for a Child handle or await run_client.
Use build_argv for execution. Command strings use POSIX quoting and may
contain credentials. Never log them.

## C interface

Build with `cargo build --release --features ffi`. Run
`cbindgen --config cbindgen.toml --output rmlib.h` in this directory.
Pass NUL-terminated UTF-8 strings valid for the full call. Optional directory
arguments accept NULL. Free each returned string exactly once with
`rmlib_string_free`. On a NULL string or negative error code, read
`rmlib_last_error` on the same thread. Keep tokens private. Device-code
polling blocks, so call it on a worker thread.

Run `cargo test --all-features` for the full test suite.
