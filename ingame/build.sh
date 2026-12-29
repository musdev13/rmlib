#!/bin/sh
# Builds build/rml-ingame.jar and copies it to prebuilt/, which is what the launcher embeds. Needs a JDK (9 or
# newer), curl and sha256sum. The same JDK gives the same bytes; the committed jar is made with OpenJDK 17:
#   JAVA_HOME=/usr/lib/jvm/java-17-openjdk ingame/build.sh
set -eu
cd "$(dirname "$0")"
ASM=9.11.1
mkdir -p build
for x in asm asm-commons asm-tree; do
    [ -f build/$x.jar ] || curl -sSfo build/$x.jar "https://repo1.maven.org/maven2/org/ow2/asm/$x/$ASM/$x-$ASM.jar"
done
sha256sum -c --quiet <<'SUMS'
6a5095ec53726156a78b2cd2efd45bc4e877754eca7c234f61224a53d6bfa661  build/asm-commons.jar
2b15c3c1b288a9fad3bb2cd6d988ba9521554914ed1f2a2029141fa3f483154a  build/asm-tree.jar
ae4e6e10d59d0a1500317764b21881ad883f8550e33c66e6142f7032c6fb566c  build/asm.jar
SUMS
CP=build/asm.jar:build/asm-commons.jar:build/asm-tree.jar
rm -rf build/classes build/tools
"${JAVA_HOME:+$JAVA_HOME/bin/}javac" -Xlint:-options --release 8 -encoding UTF-8 -cp build/asm.jar -d build/classes src/rml/ingame/*.java
"${JAVA_HOME:+$JAVA_HOME/bin/}javac" -encoding UTF-8 -cp "$CP" -d build/tools tools/Pack.java
"${JAVA_HOME:+$JAVA_HOME/bin/}java" -cp "build/tools:$CP" Pack build/classes build/asm.jar res build/rml-ingame.jar
mkdir -p prebuilt
cp build/rml-ingame.jar prebuilt/rml-ingame.jar
sha256sum prebuilt/rml-ingame.jar
