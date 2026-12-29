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
