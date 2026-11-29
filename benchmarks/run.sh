#!/bin/sh
# Measure the rune slice on one pinned core. Print every command with its result.
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"

cargo build --release --quiet

cache="${TMPDIR:-/tmp}/rune-bench-cache"
rm -rf "$cache"
export XDG_CACHE_HOME="$cache"

echo "rune cold compile"
taskset -c 0 ./target/release/rune examples/fib.py

echo "rune cache hit"
taskset -c 0 ./target/release/rune examples/fib.py

echo "rune fallback"
taskset -c 0 ./target/release/rune examples/fib.py --fallback

echo "cpython"
taskset -c 0 /usr/bin/time -f 'wall: %e s' python3 examples/fib.py

rustc -O -o "${TMPDIR:-/tmp}/rune-bench-fib" benchmarks/fib.rs
echo "rustc -O"
taskset -c 0 /usr/bin/time -f 'wall: %e s' "${TMPDIR:-/tmp}/rune-bench-fib"

native=$(XDG_CACHE_HOME="$cache" taskset -c 0 ./target/release/rune examples/fib.py 2>/dev/null)
fallback_output=$(taskset -c 0 ./target/release/rune examples/fib.py --fallback 2>/dev/null)
if [ "$native" != "$fallback_output" ]; then
    echo "parity: failed"
    exit 1
fi
echo "parity: ok ($native)"
