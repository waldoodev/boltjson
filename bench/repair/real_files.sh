# Puts the same real files into JSON for boltjson and json_repair, and saves how many of them come back unchanged. This is for the
# table in docs/benchmarks.md, and takes some minutes. The files can be any, but not those that were there when the rules of
# the repair were written.
# Usage: sh bench/repair/real_files.sh PYTHON FOLDER_WITH_BOLTJSON FOLDER_WITH_JSON_REPAIR FOLDER ...
cd "$(dirname "$0")/../.." || exit 1
python="$1"
ours="$2"
theirs="$3"
shift 3
for damage in none cut paths single raw; do
  for library in boltjson json_repair; do
    place="$ours"
    [ $library = json_repair ] && place="$theirs"
    printf "%-7s %-12s" $damage $library
    "$python" -X utf8 -I tools/check/real_files.py "$place" "$@" --damage $damage --count 2000 --seconds 3000 --show 0 \
      --with $library --save bench/results/real_files.json | head -1
  done
done
