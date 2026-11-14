#!/bin/bash
# Behavioral suite: every .java program here is compiled with javac, dexed
# with d8, then run under both the system JDK and dalvikvm. Any stdout
# difference is a failure. Usage: run.sh <dalvikvm-binary> [d8-path]
set -u
DALVIKVM="${1:?usage: run.sh <dalvikvm-binary> [d8-path]}"
D8="${2:-d8}"
SRC_DIR="$(cd "$(dirname "$0")" && pwd)"
WORK="$SRC_DIR/.work"
rm -rf "$WORK"
mkdir -p "$WORK"
fail=0
total=0
for src in "$SRC_DIR"/*.java; do
    name="$(basename "$src" .java)"
    total=$((total + 1))
    dir="$WORK/$name"
    mkdir -p "$dir"
    if ! javac -d "$dir" "$src" 2>"$dir/javac.err"; then
        echo "FAIL $name (javac: $(head -n 1 "$dir/javac.err"))"
        fail=1
        continue
    fi
    (cd "$dir" && "$D8" --min-api 21 --output . ./*.class >/dev/null 2>&1)
    if [ ! -f "$dir/classes.dex" ]; then
        echo "FAIL $name (d8 produced no classes.dex)"
        fail=1
        continue
    fi
    (cd "$dir" && timeout 120 java -cp . "$name" > jdk.out 2>&1)
    (cd "$dir" && timeout 120 "$DALVIKVM" -cp classes.dex "$name" > vm.out 2>&1)
    if diff --text "$dir/jdk.out" "$dir/vm.out" > "$dir/diff.out"; then
        echo "PASS $name ($(wc -l < "$dir/jdk.out") checks)"
    else
        echo "FAIL $name"
        cat "$dir/diff.out"
        fail=1
    fi
done
rm -rf "$WORK"
if [ $fail -eq 0 ]; then
    echo "behavior: all $total programs match the JDK"
else
    echo "behavior: FAILURES present"
fi
exit $fail
