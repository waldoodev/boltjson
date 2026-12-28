# Runs one of the fuzz targets on Windows, where cargo-fuzz does not work with this kind of Rust.
# Usage: sh tools/check/fuzz.sh build
#        sh tools/check/fuzz.sh read|repair|stream|write SECONDS [more for libFuzzer]
#
# The linker and the fuzzer come from tools/setup/get_llvm.py. What it has found is kept in
# bench/out/fuzz/TARGET. On other systems: cargo fuzz run TARGET -- -dict=fuzz/json.dict
cd "$(dirname "$0")/../.." || exit 1
root="$(cygpath -m "$PWD")"
programs="$root/target/fuzz/x86_64-pc-windows-gnullvm/release"
if [ "$1" = "build" ]; then
  llvm="$(cygpath -m "$PWD"/bench/tools/llvm/*/ | head -1)"
  clang="${llvm}bin/x86_64-w64-mingw32-clang.exe"
  mkdir -p target/fuzz
  "$clang" -c tools/check/fuzz_sections.c -o target/fuzz/sections.o || exit 1
  export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER="$clang"
  CUSTOM_LIBFUZZER_PATH="$(cygpath -m "$llvm"lib/clang/*/lib/windows/libclang_rt.fuzzer-x86_64.a)"
  export CUSTOM_LIBFUZZER_PATH CUSTOM_LIBCXX=c++
  export PATH="$PATH:$PWD/bench/tools/gcc16/mingw64/bin"
  # The same as what cargo-fuzz uses, without the checks for memory. The stack is small, so that it is noticed if
  # something takes more of it for longer texts.
  flags="-C passes=sancov-module -C llvm-args=-sanitizer-coverage-level=4"
  flags="$flags -C llvm-args=-sanitizer-coverage-inline-8bit-counters"
  flags="$flags -C llvm-args=-sanitizer-coverage-pc-table -C llvm-args=-sanitizer-coverage-trace-compares"
  flags="$flags -C link-arg=$root/target/fuzz/sections.o -C link-arg=-L${llvm}x86_64-w64-mingw32/lib"
  flags="$flags -C link-arg=-Wl,--stack,262144"
  export RUSTFLAGS="$flags --cfg fuzzing -C link-dead-code -C debug-assertions -C codegen-units=1"
  export CARGO_TARGET_DIR="$root/target/fuzz"
  cd fuzz || exit 1
  cargo build --release --target x86_64-pc-windows-gnullvm --color never >../bench/out/fuzz_build.txt 2>&1
  grep "undefined symbol\|^error" ../bench/out/fuzz_build.txt | cut -c1-200 | sort -u | head -20
  tail -1 ../bench/out/fuzz_build.txt | cut -c1-200
  exit
fi
target="$1"
seconds="$2"
shift 2
# The library for C++ is there.
export PATH="$(echo "$PWD"/bench/tools/llvm/*/bin):$PATH"
mkdir -p "bench/out/fuzz/$target"
cd bench/out/fuzz || exit 1
"$programs/$target.exe" "$target" -dict="$root/fuzz/json.dict" -max_total_time="$seconds" -print_final_stats=1 "$@"
