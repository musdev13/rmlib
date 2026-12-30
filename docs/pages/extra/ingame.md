# In-game menu

Feature `ingame` (in the default features). The library carries a Java agent that draws a menu inside the game; a tap
of the hotkey opens it. It has recipes, the inventory, items, files and configs. It is new, so it is **off unless enabled**.

At launch `-javaagent` is added beside the one of authlib-injector. The JAR is written to `libs/rml-ingame.jar` when
it is missing or different; users need neither a JDK nor a download. The game starts without the menu, with a warning
on stderr, when Java is older than 8, its version cannot be told, the path of `libs` contains `=` or the JAR cannot be
written. A game that draws with Vulkan cannot show the menu.

## Without rml

Each release has the agent as a file of its own, [`rml-ingame.jar`](https://github.com/musdev13/rmlib/releases/latest/download/rml-ingame.jar).
In another launcher add it to the JVM arguments; the game needs Java 8 or newer:

```text
-javaagent:/path/to/rml-ingame.jar=hotkey=rshift
```

`=hotkey=…` can be left out; the names are in the table below. The path must not contain `=`; put the argument in
quotes if it has spaces. rml adds the agent by itself, so do not add it there.

## Settings

| `MenuSettings` field | Meaning | If nothing says otherwise |
|---|---|---|
| `enabled` | Add the menu | `false` |
| `hotkey` | One of `HOTKEYS`: `rshift`, `rctrl`, `ralt`, `insert`, `home`, `end`, `pageup`, `pagedown`, `f6` to `f10`. An unknown name is reported and Right Shift used | `rshift` |
| `opengl` | **Changes the game's setting:** writes `preferredGraphicsBackend:"opengl"` into `options.txt` of the game, for versions that have this option, when the game is started with the menu. Other lines are kept; turning this off does not put the old value back | `false` |

`None` leaves a value to the next place: the launch (`LaunchExtras::menu`), then `"menu"` in the `rml.json` of the
instance, then `menu.json` of the configuration directory, for all games.

`Instances::prepare` adds the stored settings by itself. Others call `complete`:

```rust
use rmlib::core::run::LaunchExtras;
use rmlib::extra::ingame::complete;

let mut extras = LaunchExtras::default();
extras.menu.enabled = Some(true);
extras.menu = complete(&extras.menu, None);
```

`load_global_settings`, `save_global_settings`, `load_instance_settings`, `save_instance_settings` and
`Instances::menu_settings`, `Instances::set_menu_settings` read and store them. `options.txt` is changed only by the
functions that start the game, not by those that return a command. The C ABI has no menu settings.

The agent is built from [`ingame/`](https://github.com/musdev13/rmlib/tree/dev/ingame); see its README to rebuild it.
