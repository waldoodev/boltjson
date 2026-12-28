# Runs all races for Python one after the other and writes the results to bench/results. Then it fills in
# the tables and charts. This takes about half an hour, and nothing else should run meanwhile.
# Usage: sh bench/all.sh [python]
#
# The race against C++ is not in here: bench/race.py. The last two need a Python without the global lock:
# tools/setup/get_pythons.py, and our build for it: tools/build/pythons.py.
cd "$(dirname "$0")/.." || exit 1
python="${1:-python}"
files="twitter citm_catalog github_events mini_twitter canada vectors"
run() {
  echo "--- $*"
  "$python" -I "$@" || exit 1
}
each() {
  for file in $2; do echo "$1:$file"; done
}
run bench/python/py_race.py $(each loads "$files") --rounds 7 --save bench/results/python_loads.json
run bench/python/py_race.py $(each dumps "$files") --rounds 7 --save bench/results/python_dumps.json
some="twitter citm_catalog github_events"
run bench/python/py_race.py $(each dumps_sorted "$some") $(each dumps_indented "$some") $(each dumps_both "$some") \
  --rounds 7 --save bench/results/python_styles.json
run bench/python/py_race.py $(each dumps "$files") --only boltjson,boltjson-safe,fastsimdjson,ssrjson,orjson \
  --rounds 7 --save bench/results/python_safe.json
run bench/python/py_types.py --rounds 7 --save bench/results/python_types.json
cases="tweets catalog events embeddings people answer account"
in_style() {
  for case in $cases; do echo "$case:$1"; done
}
run bench/python/py_typed.py $(in_style plain) --rounds 7 --save bench/results/python_classes.json
run bench/python/py_typed.py $(in_style model) --rounds 7 --save bench/results/python_models.json
run bench/python/py_unions.py --rounds 7 --save bench/results/python_unions.json
run bench/python/py_arrays.py --rounds 7 --save bench/results/python_arrays.json
run bench/python/py_small.py --rounds 7 --save bench/results/python_small.json
run bench/stream/compare.py --save bench/results/stream.json
run bench/repair/compare.py --held-out --rounds 20 --save bench/results/repair.json
if [ -d bench/tools/python/3.15t ]; then
  run bench/python/py_race.py $(each loads "$files") $(each dumps "$files") --rounds 7 --python 3.15t \
    --only boltjson,fastsimdjson,ssrjson,msgspec,jiter,json --save bench/results/python_free.json
  run bench/python/py_threads.py --save bench/results/python_threads.json
fi
"$python" -X utf8 bench/report.py
