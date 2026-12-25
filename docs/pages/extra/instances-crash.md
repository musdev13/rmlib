# extra::instances::crash

Feature `instances`. Tells why the game stopped, from its logs. Nothing is printed or changed.

```rust
use rmlib::extra::instances::crash::{CrashContext, inspect};

let mut context = CrashContext::default();
context.instance = Some("fun".into());
context.game_dir = Some("/path/to/game".into());
let report = inspect("/path/to/game".as_ref(), &context)?;
for finding in &report.analysis.findings {
    println!("{}: {}", finding.cause.title(), finding.summary);
}
```

| Item | Notes |
|---|---|
| `analyze(text, &context) -> Analysis` | Pure function over the text of a log, crash report or `hs_err` file |
| `inspect(game_dir, &context)` | Analyses the last run; `CrashReport { sources, older, analysis }` |
| `inspect_file(path, &context)` | One file |
| `find_evidence(game_dir)` | The files of the last run, and older reports left out |
| `read_evidence(path)` | At most the first 512 KiB and the last 4 MiB, lossily decoded |
| `mask(text)` | Hides tokens (also after `token=`, `token:`, `session token`, `Bearer`, and JWTs), account ids and user names; drops control characters |

A `Finding` has `cause` (`CrashCause`), `confidence` (`High`, `Medium`, `Low`), `summary`, `evidence` (the masked log line), `mods`, `fix`, an optional `rml` `command` and the `source` file. `CrashContext` fills the commands: instance name, game directory, Minecraft version and loader (the last two are otherwise read from the log).

`Analysis::is_unknown()` is true when there is nothing better than a `Low` hint; `exceptions` and `suspected_mods` then show what is there. Mod ids from the log are put into commands only if they are plain identifiers.

The last run is that of the newer of `logs/rml-latest.log` and `logs/latest.log`. A crash report or `hs_err_pid*.log` belongs to it if the log names it or it was written after the log was created (or, where that time is unknown, at most two minutes before the last log line).

A class of Forge, NeoForge, Fabric or Quilt that is missing while another loader runs is reported as a mod for another loader (`High` when the loader is known, else `Medium`). Quilt runs Fabric mods, so those are not foreign there. A damaged jar under `mods` is to be reinstalled; `rml verify --repair` is suggested only for game files or when the file is not named.

The causes `PortInUse`, `Eula`, `SessionLock` and `BrokenPlugin` are only found for servers, see [Server](server.md#why-a-server-crashed).
