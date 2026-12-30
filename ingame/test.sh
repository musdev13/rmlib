#!/bin/sh
# Compiles the agent's classes with test/*.java and runs the tests. Needs build/asm.jar, which build.sh fetches.
set -eu
cd "$(dirname "$0")"
rm -rf build/test
"${JAVA_HOME:+$JAVA_HOME/bin/}javac" -Xlint:-options --release 8 -encoding UTF-8 -cp build/asm.jar -d build/test src/rml/ingame/*.java test/rml/ingame/*.java
"${JAVA_HOME:+$JAVA_HOME/bin/}java" -cp build/test:build/asm.jar rml.ingame.RecipeTest "$@"
