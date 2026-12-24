#!/bin/sh
# Builds what bench/race.py needs: the racer in Rust, and those for the C++ libraries from bench/get_rivals.py.
# Usage: sh bench/cpp/build.sh [rust|simdjson|glaze|others|simdjson_numbers|glaze_numbers|yyjson_numbers|
#                               simdjson_small|glaze_small ...]
#
# simdjson and Glaze use the reflection of C++26 here, so this needs GCC 16. If yours has another name:
# CXX=g++-16 CC=gcc-16 sh bench/cpp/build.sh
set -e
cd "$(dirname "$0")/.."
if [ -d tools/gcc16/mingw64/bin ]; then
  PATH="$PWD/tools/gcc16/mingw64/bin:$PATH"
fi
CXX=${CXX:-g++}
CC=${CC:-gcc}
FLAGS="-O3 -march=native -DNDEBUG"
EXE=
case "$(uname -s)" in
MINGW* | MSYS* | CYGWIN*)
  # Then they also run where GCC is not in the PATH.
  FLAGS="$FLAGS -static"
  EXE=.exe ;;
esac
INC="-Irivals/simdjson_bench"
SIMDJSON="-std=c++26 -freflection $FLAGS $INC -Irivals/simdjson rivals/simdjson/simdjson.cpp"
GLAZE="-std=c++26 -freflection $FLAGS $INC -Irivals/glaze/include"
mkdir -p out
if [ $# = 0 ]; then
  set -- rust simdjson glaze others simdjson_numbers glaze_numbers yyjson_numbers simdjson_small glaze_small
fi
for what in "$@"; do
  echo "$what"
  case "$what" in
  # In its folder, because the flags for this processor are in rust/.cargo.
  rust) (cd rust && cargo build --release --locked) ;;
  simdjson | simdjson_numbers | simdjson_small)
    $CXX $SIMDJSON "cpp/race_$what.cpp" -o "out/race_$what$EXE" ;;
  glaze | glaze_numbers | glaze_small)
    $CXX $GLAZE "cpp/race_$what.cpp" -o "out/race_$what$EXE" ;;
  others)
    $CC -std=c11 $FLAGS -c rivals/yyjson/yyjson.c -o out/yyjson.o
    $CXX -std=c++20 $FLAGS $INC -Irivals/yyjson -Irivals/rapidjson/include -Irivals/nlohmann \
      cpp/race_others.cpp out/yyjson.o -o "out/race_others$EXE" ;;
  yyjson_numbers)
    $CC -std=c11 $FLAGS -c rivals/yyjson/yyjson.c -o out/yyjson_n.o
    $CXX -std=c++20 $FLAGS -Irivals/yyjson cpp/race_yyjson_numbers.cpp out/yyjson_n.o \
      -o "out/race_yyjson_numbers$EXE" ;;
  *)
    echo "there is no such racer"
    exit 1 ;;
  esac
done
