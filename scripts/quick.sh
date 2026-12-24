#!/bin/sh
# make quick T=<part> [F="<cargo flags>"]
# Format check, one clippy, and only the tests matching T.
set -eu
cd "$(dirname "$0")/.."

t=${1:-}
[ $# -eq 0 ] || shift
case $t in
'' | *[!A-Za-z0-9_:]*)
    echo 'usage: make quick T=<part> [F="<cargo flags>"]' >&2
    exit 2
    ;;
esac

cargo fmt --check
cargo clippy --all-targets "$@" -- -D warnings

# Integration targets: "whole" ones have T in their name and run in full,
# "named" ones have a fn or mod with T in its name and run filtered by T.
whole= named=
for path in tests/*.rs tests/*/main.rs; do
    [ -f "$path" ] || continue
    case $path in
    */main.rs) src=${path%/main.rs} name=${src#tests/} ;;
    *) src=$path name=${path#tests/} name=${name%.rs} ;;
    esac
    case $name in
    *"$t"*) whole="$whole --test $name" ;;
    *)
        if grep -rqE "(fn|mod) +[A-Za-z0-9_]*${t##*::}" "$src"; then
            named="$named --test $name"
        fi
        ;;
    esac
done

total=0
# run <filter or ""> <cargo test args>: run the tests, if there are any
run() {
    filter=$1
    shift
    list=$(cargo test "$@" -- $filter --list)
    n=$(printf '%s\n' "$list" | grep -c ': test$') || return 0
    total=$((total + n))
    cargo test "$@" -- $filter
}

run "$t" --lib "$@"
if [ -n "$whole" ]; then run "" "$@" $whole; fi
if [ -n "$named" ]; then run "$t" "$@" $named; fi

if [ "$total" -eq 0 ]; then
    echo "quick: no tests match T=$t (feature-gated tests may need F=\"--features ...\")" >&2
    exit 1
fi
