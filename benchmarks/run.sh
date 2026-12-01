#!/bin/sh
# Measure rune workloads and emit machine metadata. Print every command.
# No comparison claim is published without a measurement from this script.
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"

PINNED=""
if command -v taskset >/dev/null 2>&1; then
    PINNED="taskset -c 0"
fi

time_file="${TMPDIR:-/tmp}/rune-bench-time.$$"
row_file="${TMPDIR:-/tmp}/rune-bench-row.$$"

measure_wall() {
    if command -v /usr/bin/time >/dev/null 2>&1; then
        /usr/bin/time -f '%e' -o "$time_file" "$@"
    else
        start=$(python3 -c 'import time; print(time.time())')
        "$@"
        end=$(python3 -c 'import time; print(time.time())')
        python3 -c "print(f'{float($end)-float($start):.3f}')" > "$time_file"
    fi
}

median3() {
    python3 - "$1" "$2" "$3" <<'PY'
import sys
vals = sorted(float(x) for x in sys.argv[1:4])
print(f"{vals[1]:.2f}")
PY
}

cpu_name() {
    if command -v lscpu >/dev/null 2>&1; then
        name=$(lscpu | awk -F: '/Model name|Nom de modele/ {gsub(/^ +| +$/, "", $2); print $2; exit}')
        if [ -n "$name" ]; then
            echo "$name"
            return
        fi
    fi
    if [ -f /proc/cpuinfo ]; then
        name=$(awk -F: '/model name/ {gsub(/^ +| +$/, "", $2); print $2; exit}' /proc/cpuinfo)
        if [ -n "$name" ]; then
            echo "$name"
            return
        fi
    fi
    if command -v sysctl >/dev/null 2>&1; then
        name=$(sysctl -n machdep.cpu.brand_string 2>/dev/null || true)
        if [ -n "$name" ]; then
            echo "$name"
            return
        fi
    fi
    echo "unknown"
}

logical_cpus() {
    if command -v nproc >/dev/null 2>&1; then
        nproc
    elif command -v getconf >/dev/null 2>&1; then
        getconf _NPROCESSORS_ONLN 2>/dev/null || echo unknown
    elif command -v sysctl >/dev/null 2>&1; then
        sysctl -n hw.logicalcpu 2>/dev/null || echo unknown
    else
        echo "unknown"
    fi
}

cargo build --release --quiet

cache="${TMPDIR:-/tmp}/rune-bench-cache"
rm -rf "$cache"
export XDG_CACHE_HOME="$cache"

echo "== machine =="
echo "date: $(date -u +%Y-%m-%d)"
echo "cpu: $(cpu_name)"
echo "logical_cpus: $(logical_cpus)"
echo "system: $(uname -s) $(uname -r) $(uname -m)"
echo "rust: $(rustc -V 2>/dev/null || echo unknown), $(cargo -V 2>/dev/null || echo unknown)"
echo "clang: $(clang --version 2>/dev/null | head -n 1 || echo unknown)"
echo "python: $(python3 --version 2>/dev/null || echo unknown)"
if [ -n "$PINNED" ]; then
    echo "pinning: $PINNED"
else
    echo "pinning: none"
fi

echo "== workloads =="

write_workload() {
    name="$1"
    file="${TMPDIR:-/tmp}/rune-bench-${name}.py"
    cat > "$file"
    echo "$file"
}

measure_simple() {
    label="$1"
    source="$2"
    echo "-- ${label} (3 runs, median reported) --"
    r1=""; r2=""; r3=""; c1=""; c2=""; c3=""
    i=1
    while [ "$i" -le 3 ]; do
        echo "command: $PINNED ./target/release/rune $source (run $i)"
        # shellcheck disable=SC2086
        measure_wall $PINNED ./target/release/rune "$source"
        val=$(cat "$time_file")
        eval "r$i=$val"
        echo "rune wall: ${val} s"
        i=$((i + 1))
    done
    i=1
    while [ "$i" -le 3 ]; do
        echo "command: $PINNED python3 $source (run $i)"
        # shellcheck disable=SC2086
        measure_wall $PINNED python3 "$source"
        val=$(cat "$time_file")
        eval "c$i=$val"
        echo "cpython wall: ${val} s"
        i=$((i + 1))
    done
    native_out=$($PINNED ./target/release/rune "$source" 2>/dev/null)
    cpython_out=$(python3 "$source" 2>/dev/null)
    parity="ok"
    if [ "$native_out" != "$cpython_out" ]; then
        parity="failed"
        echo "parity: failed"
        exit 1
    fi
    echo "parity: ok"
    r_m=$(median3 "$r1" "$r2" "$r3")
    c_m=$(median3 "$c1" "$c2" "$c3")
    echo "| ${label} | n/a | n/a | ${r_m} s | n/a | ${c_m} s | n/a | ${parity} |" >> "$row_file"
    echo "medians: rune=${r_m}s cpython=${c_m}s"
}

measure_fib() {
    echo "-- fib.py (3 runs, median reported) --"

    cold1=""; cold2=""; cold3=""
    hit1=""; hit2=""; hit3=""
    fallback1=""; fallback2=""; fallback3=""
    cpy1=""; cpy2=""; cpy3=""
    rust1=""; rust2=""; rust3=""

    i=1
    while [ "$i" -le 3 ]; do
        rm -rf "$cache"
        echo "command: XDG_CACHE_HOME=$cache $PINNED ./target/release/rune examples/fib.py (cold run $i)"
        # shellcheck disable=SC2086
        measure_wall env XDG_CACHE_HOME="$cache" $PINNED ./target/release/rune examples/fib.py
        val=$(cat "$time_file")
        eval "cold$i=$val"
        echo "cold wall: ${val} s"

        echo "command: XDG_CACHE_HOME=$cache $PINNED ./target/release/rune examples/fib.py (cache hit run $i)"
        # shellcheck disable=SC2086
        measure_wall env XDG_CACHE_HOME="$cache" $PINNED ./target/release/rune examples/fib.py
        val=$(cat "$time_file")
        eval "hit$i=$val"
        echo "cache hit wall: ${val} s"
        i=$((i + 1))
    done

    i=1
    while [ "$i" -le 3 ]; do
        echo "command: $PINNED ./target/release/rune examples/fib.py --fallback (run $i)"
        # shellcheck disable=SC2086
        measure_wall $PINNED ./target/release/rune examples/fib.py --fallback
        val=$(cat "$time_file")
        eval "fallback$i=$val"
        echo "fallback wall: ${val} s"
        i=$((i + 1))
    done

    i=1
    while [ "$i" -le 3 ]; do
        echo "command: $PINNED python3 examples/fib.py (run $i)"
        # shellcheck disable=SC2086
        measure_wall $PINNED python3 examples/fib.py
        val=$(cat "$time_file")
        eval "cpy$i=$val"
        echo "cpython wall: ${val} s"
        i=$((i + 1))
    done

    bridge_wall="n/a"
    if [ -n "${RUNE_BRIDGE:-}" ]; then
        b1=""; b2=""; b3=""
        i=1
        while [ "$i" -le 3 ]; do
            echo "command: $PINNED $RUNE_BRIDGE examples/fib.py (run $i)"
            # shellcheck disable=SC2086
            measure_wall $PINNED "$RUNE_BRIDGE" examples/fib.py
            val=$(cat "$time_file")
            eval "b$i=$val"
            echo "bridge wall: ${val} s"
            i=$((i + 1))
        done
        bridge_wall="$(median3 "$b1" "$b2" "$b3") s"
    else
        echo "bridge: n/a (RUNE_BRIDGE not set, tracked in #98)"
    fi

    rustc -O -o "${TMPDIR:-/tmp}/rune-bench-fib" benchmarks/fib.rs
    i=1
    while [ "$i" -le 3 ]; do
        echo "command: $PINNED ${TMPDIR:-/tmp}/rune-bench-fib (run $i)"
        # shellcheck disable=SC2086
        measure_wall $PINNED "${TMPDIR:-/tmp}/rune-bench-fib"
        val=$(cat "$time_file")
        eval "rust$i=$val"
        echo "rustc -O wall: ${val} s"
        i=$((i + 1))
    done

    native_out=$(XDG_CACHE_HOME="$cache" $PINNED ./target/release/rune examples/fib.py 2>/dev/null)
    cpython_out=$(python3 examples/fib.py 2>/dev/null)
    fallback_out=$($PINNED ./target/release/rune examples/fib.py --fallback 2>/dev/null)
    parity="ok"
    if [ "$native_out" != "$cpython_out" ] || [ "$fallback_out" != "$cpython_out" ]; then
        parity="failed"
        echo "parity: failed"
        exit 1
    fi
    echo "parity: ok ($native_out)"

    cold_m=$(median3 "$cold1" "$cold2" "$cold3")
    hit_m=$(median3 "$hit1" "$hit2" "$hit3")
    fallback_m=$(median3 "$fallback1" "$fallback2" "$fallback3")
    cpy_m=$(median3 "$cpy1" "$cpy2" "$cpy3")
    rust_m=$(median3 "$rust1" "$rust2" "$rust3")

    echo "| fib.py | ${cold_m} s | ${hit_m} s | ${fallback_m} s | ${cpy_m} s | ${rust_m} s | ${bridge_wall} | ${parity} |" > "$row_file"
    echo "medians: cold=${cold_m}s cache_hit=${hit_m}s fallback=${fallback_m}s cpython=${cpy_m}s rustc=${rust_m}s"
}

: > "$row_file"
measure_fib

plain_file=$(write_workload plain <<'PY'
values = [1, 2, 3, 4, 5]
print(sum(values))
print("ok")
PY
)
measure_simple "plain.py" "$plain_file"

http_file=$(write_workload http-loopback <<'PY'
import http.client
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer

class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        body = b"ok"
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format, *args):
        pass

server = HTTPServer(("127.0.0.1", 0), Handler)
port = server.server_port
thread = threading.Thread(target=server.handle_request, daemon=True)
thread.start()
conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
conn.request("GET", "/")
response = conn.getresponse()
print(response.status)
print(response.read().decode())
conn.close()
server.server_close()
thread.join(timeout=5)
PY
)
measure_simple "http-loopback.py" "$http_file"

scan_file=$(write_workload stream-scan <<'PY'
import io

total = 0
lines = 0
for chunk in range(2000):
    buf = io.StringIO()
    for i in range(500):
        value = chunk * 500 + i
        buf.write(f"{value}\n")
    buf.seek(0)
    for line in buf:
        total += int(line)
        lines += 1
print(lines)
print(total)
PY
)
measure_simple "stream-scan.py" "$scan_file"

echo "== resource budgets (#121) =="
echo "cpu_workers: n/a (runtime not implemented)"
echo "suspended_task_memory: n/a (runtime not implemented)"
echo "queue_depth: n/a (runtime not implemented)"
echo "gpu_context_creation_delay: n/a (runtime not implemented)"
echo "gpu_memory_headroom: n/a (runtime not implemented)"

echo "== summary =="
echo "| workload | cold compile wall (median of 3) | cache hit wall (median of 3) | rune/fallback wall (median of 3) | cpython wall (median of 3) | rustc -O wall (median of 3) | bridge | parity |"
echo "| --- | --- | --- | --- | --- | --- | --- | --- |"
cat "$row_file"
rm -f "$row_file" "$time_file"
echo ""
echo "resource budgets (#121): cpu_workers=n/a suspended_task_memory=n/a queue_depth=n/a gpu_context_creation_delay=n/a gpu_memory_headroom=n/a"
