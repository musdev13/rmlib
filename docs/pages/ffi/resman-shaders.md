# FFI — `resman::shaders`

All exports require `resman-shaders` and `ffi`. Returned strings are JSON and must be freed with `rmlib_string_free`. Errors return `NULL`; read the message with `rmlib_last_error()`.

```c
char *rmlib_resman_shaders_scan(const char *game_path);
char *rmlib_resman_shaders_scan_dir(const char *dir);
char *rmlib_resman_shaders_info(const char *path);
char *rmlib_resman_shaders_info_priority(const char *path, const char *priority, int skip);
char *rmlib_resman_shaders_toggle(const char *path);
char *rmlib_resman_shaders_scan_priority_dir(const char *dir, const char *priority, int skip);
```

`scan` appends `shaderpacks` to the game path; `scan_dir` reads the given directory. `info` accepts a ZIP file or directory. `toggle` returns JSON with the new path and enabled state. `scan_priority_dir` accepts `local` or optional `modrinth` priority values and skips unresolved entries when `skip` is true. Modrinth lookup applies to ZIP files.
