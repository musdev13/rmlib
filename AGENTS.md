# Agent instructions

- `rmlib` is the Rust library behind `rml`; reusable behavior is under `src/core/` and optional areas under `src/extra/`.
- Features are declared in `Cargo.toml`. Most optional areas depend on `core`; `ffi` enables the C ABI module in `src/ffi/`.
- For a task, inspect only the touched module, its tests, and the relevant feature declarations. Use `rg` for symbol searches; skip `target/`, `dist/`, and generated docs.
- Preserve public Rust and C ABI behavior. For FFI export changes, follow `.agents/skills/ffi-exports/SKILL.md` and the detailed conventions in `CONTRIBUTING.md`.
- A new capability meant for users also needs a command in `../rml` and a place in `rml tui`; see `AGENTS.md` there. If the task covers only `rmlib`, say in your report that this is left to do.
- Choose the narrow Make target (`test-ffi`, `test-core`, etc.) matching the changed feature. `make check` runs broad tests, lint, and strict docs build.
- Release workflow details are in `.github/workflows/release.yml`; use `.agents/skills/release/SKILL.md` when changing release behavior.
