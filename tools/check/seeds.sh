# Runs one of the comparisons with Serde with several seeds at the same time.
# Usage: sh tools/check/seeds.sh TEST ROUNDS SEED...
#   e.g. sh tools/check/seeds.sh all_types 30 2 3 4 5
cd "$(dirname "$0")/../.." || exit 1
name="$1"
export BOLTJSON_ROUNDS="$2"
shift 2
built=$(cargo test -p boltjson --test "$name" --no-run --color never 2>&1)
exe=$(echo "$built" | sed -n 's/.*Executable .*(\(.*\)).*/\1/p' | tr '\\' '/')
if [ -z "$exe" ]; then
  echo "$built" | grep -E "^(error|warning)" -A 14 | head -60
  exit 1
fi
for seed; do
  BOLTJSON_SEED=$seed "./$exe" --nocapture >"bench/out/seed_$seed.txt" 2>&1 &
done
wait
for seed; do
  echo "seed $seed: $(grep "^test result" "bench/out/seed_$seed.txt")"
  grep "panicked at" -A 12 "bench/out/seed_$seed.txt" | tr -d '\r\t' | tr '\n' ' ' | tr -s ' ' | cut -c1-1600
done
