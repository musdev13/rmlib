---
name: release
description: Use when preparing or changing the rmlib release process.
---

# rmlib release checks

1. Read `.github/workflows/release.yml` and `.github/workflows/ci.yml`. Treat the release workflow as authoritative for release-only steps and CI as the source for regular checks.
2. Confirm `Cargo.toml` version and the release tag agree. The required tag format is `v<RMLIB_VERSION>-<MUSUTILS_VERSION>`; the workflow checks out musutils at `v<MUSUTILS_VERSION>`. Ensure the selected musutils tag exists and is the intended dependency revision.
3. Run the release workflow's Linux FFI/header validation locally, from the `rmlib` root:
   - `cargo build --locked --release --features ffi`
   - `cargo install cbindgen --version 0.29.4 --locked` (only if that exact version is not installed)
   - `cbindgen --config cbindgen.toml --output rmlib.h`
   - `cc -x c -fsyntax-only rmlib.h`
   - `grep -q rmlib_version rmlib.h`
   Confirm `target/release/librmlib.so` and generated `rmlib.h` exist; both are attached to the GitHub Release, and so is the committed `ingame/prebuilt/rml-ingame.jar`.
4. Reproduce CI checks as well: `make fmt-check`, `make clippy`, `make clippy-ffi`, `make test`, `make test-ffi`, and `mkdocs build --strict`. Install documentation dependencies from `req.txt` if needed. These are not run by the release workflow itself.
5. If FFI exports changed, also follow `.agents/skills/ffi-exports/SKILL.md` and verify the generated header, tests, and FFI docs stay aligned.
6. Do not push tags or publish a release unless explicitly requested. In the release summary, list the commands run and distinguish CI checks from release-specific FFI/header validation.
