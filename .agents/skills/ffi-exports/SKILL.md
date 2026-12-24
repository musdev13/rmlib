---
name: ffi-exports
description: Use when adding, changing, or removing a public C ABI export in rmlib.
---

# FFI export changes

1. Read the relevant `src/ffi/exports/` module and matching section of `CONTRIBUTING.md`; FFI is gated by the `ffi` feature.
2. Implement the `rmlib_*` export using the existing string, error, and panic-boundary helpers. Never allow a panic across the C ABI; follow established sentinel return values and `set_last_error` behavior.
3. Add or update coverage in `tests/ffi.rs`.
4. Keep every public surface in sync: `rmlib.h` if present, plus the matching `docs/pages/ffi/` page (signature, arguments, return value, and errors).
5. Run `make fmt-check`, `make test-ffi`, and `make clippy-ffi`; use `make docs-check` when docs changed.
6. Search for the symbol with `rg` to confirm declarations, tests, and docs agree. `src/ffi/exports.rs` is documented as the source of truth in `CONTRIBUTING.md`.
