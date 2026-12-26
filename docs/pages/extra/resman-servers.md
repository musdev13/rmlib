# extra::resman::servers

Feature `resman-servers` (on by default; `instances` is not needed). The multiplayer server list of a game directory, `servers.dat`. Nothing is printed. To run a server yourself see [server](server.md).

```rust
use rmlib::extra::instances::Instances;
use rmlib::extra::resman::servers::Servers;

let instance = Instances::load()?.get("fun")?;
let servers = Servers::of(&instance);
servers.add("Friends", "play.example.org:25566")?;
servers.remove("Friends")?;
```

| Item | Notes |
|---|---|
| `Servers::at(game_dir)`, `Servers::of(&instance)` | `of` needs `instances` |
| `path()` | `<game dir>/servers.dat` |
| `list()` | In the order of the file: `Server` has `index` (from 1), `name`, `address`, `hidden`, `icon` (base64 PNG; `icon_png()` decodes it). Empty without the file |
| `find(selector)` | The one server with this name, address or index |
| `add(name, address)` | At the end of the list; makes the file if there is none |
| `remove(selector)` | If more than one fits, nothing is removed and `ServerError::Ambiguous` lists them |
| `remove_at(index, name, address)` | For a list shown earlier: `ServerError::Changed` if another server is there now |

An address is `host`, `host:port` or `[IPv6]:port`, without whitespace or control characters. A name may not be empty or hold control characters; names and addresses may repeat.

Entries the game does not show (`hidden`) are listed and kept. Everything else in the file, unknown tags included, is written back with the same types and bytes. A damaged file, one over 32 MiB or one nested over 512 deep is `ServerError::Corrupt` and is not touched. The file is replaced atomically; a link stays a link.

## A running game

The game writes `servers.dat` from what it holds when its list is edited, which undoes changes made meanwhile. With `instances`, changes are `ServerError::Running` while a game started by this library runs for the instance. Other games (another launcher, or a directory without `rml.json`) cannot be detected: close them first.

Errors are the `ServerError` enum.
