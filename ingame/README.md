# The in-game menu agent

A Java agent without mappings; `src/` is compiled to Java 8 bytecode. The launcher embeds `prebuilt/rml-ingame.jar`,
so building the Rust crates needs no Java.

After a change here, rebuild the committed JAR and commit it along:

```sh
JAVA_HOME=/usr/lib/jvm/java-17-openjdk ingame/build.sh
```

The same JDK (OpenJDK 17) gives the same bytes. The build downloads ASM 9.11.1 from Maven Central and checks its
hashes; its license goes into the JAR (`res/ASM-LICENSE.txt`).

Agent options, comma separated: `hotkey=NAME` (`rshift`, `rctrl`, `ralt`, `insert`, `home`, `end`, `pageup`,
`pagedown`, `f6` to `f10`; the list is also in `src/extra/ingame/settings.rs`) and `debug`.

## Recipes

Versions with recipe files (1.12 and later) read those from the game's archive; older ones are read from the running
game by the shape of its classes (`Live.java` lists what is looked for). From 1.12 on `LiveRecipes` also reads what the
world really has, from the integrated server or the connection, and marks what data packs, mods or the server added.
Servers of 1.21.2 and later do not send their recipes. `ingame/test.sh` tests the file formats; give
it paths of client jars to read those as well.

## Items

`GameState` is what the menu knows of the running game; `Adapter` finds it by the shape of the classes and has one
implementation per group of versions: up to 1.2.5, 1.3 to 1.12, 1.13 and later. Since 1.20.5 items have components in place
of a compound tag; `ItemCodec` reads and makes them with the game's own codec. The interface is called on the game's thread only; in singleplayer
since 1.3 `Adapter` hands changes to the integrated server's thread. On a server an item changes only through the
usual command, or through the creative inventory's packet in creative mode. `res/items.txt` names the items of Alpha.

## Inventory

The inventory section writes slots through `Change`: only if they still hold what was seen, all of them or none, with a
read-back. What was done can be taken back until the player leaves the world. On a server without the creative
inventory one slot command makes one change, so moving is not offered there.

## Commands, Brewing, Kits, World, Points

`Version` tells the running version; `Commands` and `Banner` write the syntax of each range, `Brewing` is our own table.
Kits and points are kept in `.rml-menu` in the game's folder (`Store`). A kit goes only into empty slots. `Probe` finds
by shape the player's position, a server's address and, before 1.3, the world's clock. A tab that cannot work in the
running version is not shown.

The particle generator's "Preview" shows the particle in the client's world only (`Particles`): the world's method is
found by its shape, and since 1.13 the particle objects are read from the class that registers them. The menu is not
drawn for three seconds. Where something is not found, the button goes off.

## Files and Config

`Disk` and `TextFile` hold every write to the disk: nothing is deleted for good (it goes to `.rml-trash` in the game's
folder, or next to the item if that is on another disk), nothing is overwritten by a rename or copy, links are not
followed by copies and deletes, and a save is atomic, keeps encoding and line endings, leaves one `.rml-bak` and is
refused if the file changed since it was read. Disk work runs on `Work`'s threads.

"SFTP" in Files runs the system's `ssh ... -s host sftp` (`Sftp`, protocol 3), so keys, ssh-agent, ssh config and
known_hosts apply; host key checking is strict and there are no passwords. A saved connection (`.rml-menu/sftp.snbt`)
is a name, host, port, user and start folder. A save goes through a temporary file that is renamed over the original
with its permissions. The editor works on a copy kept under `.rml-menu/sftp`. Deleting on a server has no undo, and
only empty folders can be deleted. Download and upload take single files and never overwrite. `ingame/test.sh` runs
`SftpTest` against canned replies; with `-Drml.test.sftp` it also talks to a real server (see the class).
