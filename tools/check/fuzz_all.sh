# Runs all fuzz targets at the same time, each of them once for short and once for longer texts.
# Usage: sh tools/check/fuzz_all.sh SECONDS
# Build them first: sh tools/check/fuzz.sh build
cd "$(dirname "$0")/../.." || exit 1
for target in read repair stream write; do
  for size in 200 5000; do
    sh tools/check/fuzz.sh "$target" "$1" -max_len="$size" -timeout=10 -reload=30 >"bench/out/fuzz_${target}_$size.txt" 2>&1 &
  done
done
wait
for target in read repair stream write; do
  for size in 200 5000; do
    file="bench/out/fuzz_${target}_$size.txt"
    echo "$target, up to $size bytes: $(grep -c "panicked\|ERROR" "$file") problems, $(grep "DONE" "$file" | cut -c1-120)"
    grep -A 4 "panicked\|ERROR\|SUMMARY" "$file" | cut -c1-300 | head -8
  done
done
