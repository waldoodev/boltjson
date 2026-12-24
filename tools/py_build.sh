# Builds the Python package and puts it where py_race.py looks for it.
# Usage: sh tools/py_build.sh [name to keep it under as well]
#        sh tools/py_build.sh --checked    (stops at each overflow; for tests only)
#        sh tools/py_build.sh --safe [name]    (without the direct access to Python's objects)
#
# This is not the target that Rust uses on this PC, because that one has slow thread locals,
# and each call from Python needs one. The packages for PyPI are not made with it either.
# The linker comes from tools/get_llvm.py.
cd "$(dirname "$0")/.." || exit 1
TARGET=x86_64-pc-windows-gnullvm
CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER="$(cygpath -m bench/tools/llvm/*/bin/x86_64-w64-mingw32-clang.exe)"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER
export PYO3_USE_RAW_DYLIB=1
# For tools/py_prof.py; does not change the code.
export CARGO_PROFILE_RELEASE_DEBUG=line-tables-only
WHERE=bench/out/py
BUILT=target
FEATURES="--features lab"
if [ "$1" = "--checked" ]; then
  export CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true
  WHERE=bench/out/py_checked
  BUILT=target/checked
  shift
fi
if [ "$1" = "--safe" ]; then
  FEATURES="--no-default-features --features lab"
  WHERE=bench/out/py_safe
  BUILT=target/safe
  shift
fi
mkdir -p "$WHERE"
cargo build --release -p boltjson-python $FEATURES --target $TARGET --target-dir $BUILT --color never >bench/out/py_build.txt 2>&1 || {
  grep -E "^(error|warning)" -A 14 bench/out/py_build.txt | head -90
  exit 1
}
grep -E "^warning" -A 9 bench/out/py_build.txt | head -40
cp $BUILT/$TARGET/release/boltjson.dll "$WHERE/boltjson.pyd"
if [ -n "$1" ]; then
  mkdir -p "bench/out/py_kept/$1" && cp $BUILT/$TARGET/release/boltjson.dll "bench/out/py_kept/$1/boltjson.pyd"
fi
