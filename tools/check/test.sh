# Runs all tests of the engine and shows what matters.
# Usage: sh tools/check/test.sh [times as long as usual] [part of a test name]
cd "$(dirname "$0")/../.." || exit 1
export BOLTJSON_ROUNDS="${1:-1}"
cargo test -p boltjson --color never -- ${2:+"$2"} --nocapture >bench/out/test.txt 2>&1
grep -E "^error" -A 9 bench/out/test.txt | grep -v "to rerun pass" | head -50
grep -E "^test .*(FAILED|ok)$|still fine|panicked at|test result" -A 3 bench/out/test.txt |
  grep -v "^--$\|^$\|^note\|^running\|RUNNING" | cut -c1-900 | head -70
