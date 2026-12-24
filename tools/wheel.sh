# Builds a package like the ones for PyPI, installs it into an empty environment, and runs all tests there.
# Usage: sh tools/wheel.sh [--only-build]
#
# The linker comes from tools/get_llvm.py. On other systems, `maturin build --release` is all it takes.
cd "$(dirname "$0")/.." || exit 1
CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER="$(cygpath -m bench/tools/llvm/*/bin/x86_64-w64-mingw32-clang.exe)"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER
export PYO3_USE_RAW_DYLIB=1
PYTHON=.venv/Scripts/python.exe
WHERE=bench/out/wheel
rm -rf "$WHERE"
$PYTHON -m maturin build --release --strip --target x86_64-pc-windows-gnullvm --target-dir target/wheel -i $PYTHON \
  --out "$WHERE" >bench/out/wheel.txt 2>&1 || {
  tail -40 bench/out/wheel.txt
  exit 1
}
grep -i "warning" -A 5 bench/out/wheel.txt
$PYTHON -I -m zipfile -l "$WHERE"/*.whl
[ "$1" = "--only-build" ] && exit
$PYTHON -m venv "$WHERE/venv"
NEW="$WHERE/venv/Scripts/python.exe"
$NEW -m pip install -q --disable-pip-version-check "$WHERE"/*.whl pytest orjson numpy pytz python-dateutil tzdata mypy
echo "type hints:"
# The compiled module inside of the package has none of its own.
$NEW -m mypy.stubtest boltjson --ignore-missing-stub
$NEW -m mypy --strict tests/hints.py
echo "tests:"
$NEW -m pytest tests -q -p no:cacheprovider | tail -3
