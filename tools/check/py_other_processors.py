"""Tests the Python package the way other processors get it, on a PC that has AVX2.

It is built from copies of the code in which nobody asks for AVX2: `old_intel` is as it is for older
processors of Intel and AMD, with little code. `like_arm` has the code with vectors of 16 bytes do
everything, as it is for ARM. Then all tests run with them.

Usage: python -I tools/check/py_other_processors.py [old_intel like_arm] [--rounds N] [--seed N] [--python 3.15t]

The other versions of Python come from tools/setup/get_pythons.py.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FILE = "crates/core/src/simd.rs"
NO_AVX2 = ("LEVEL.get_or_init(Level::new)", "LEVEL.get_or_init(Level::baseline)")
SSE2 = "impl Simd for fearless_simd::x86::Sse2 {\n    const SMALL: bool = "
KINDS = {"old_intel": [NO_AVX2], "like_arm": [NO_AVX2, (SSE2 + "true", SSE2 + "false")]}


def build(kind, version, python):
    """Builds a copy of the package with these changes. Returns the folder that it is in."""
    copy = ROOT / "bench/out/other_processors" / (kind + version)
    shutil.rmtree(copy, ignore_errors=True)
    # Cargo looks at the times of the files, so they have to be new ones.
    shutil.copytree(ROOT / "crates", copy / "crates", copy_function=shutil.copyfile)
    for other in ("Cargo.toml", "Cargo.lock", "README.md"):
        shutil.copyfile(ROOT / other, copy / other)
    text = (copy / FILE).read_text(encoding="utf-8")
    for old, new in KINDS[kind]:
        assert text.count(old) == 1, f"{FILE} has changed, so this has to change as well: {old}"
        text = text.replace(old, new)
    (copy / FILE).write_text(text, encoding="utf-8", newline="\n")
    target = ROOT / "target/other_processors" / (kind + version)
    # The last one is so that it does not get a copy of Python itself.
    env = dict(os.environ, PYO3_PYTHON=str(python), CARGO_TARGET_DIR=str(target), PYO3_BUILD_EXTENSION_MODULE="1")
    command = ["cargo", "build", "--release", "--locked", "-p", "boltjson-python", "--color", "never"]
    built, name = target / "release/libboltjson.so", "boltjson.so"
    if sys.platform == "win32":
        # The same as in py_build.sh.
        system = "x86_64-pc-windows-gnullvm"
        linker = next((ROOT / "bench/tools/llvm").glob("*/bin/x86_64-w64-mingw32-clang.exe"))
        env |= {"PYO3_USE_RAW_DYLIB": "1", "CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER": linker.as_posix()}
        command += ["--target", system]
        built, name = target / system / "release/boltjson.dll", "boltjson.pyd"
    done = subprocess.run(command, cwd=copy, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8",
                          errors="replace")
    if done.returncode:
        sys.exit(f"{kind}: it does not compile\n{done.stdout[-4000:]}")
    place = copy / "place"
    shutil.copytree(ROOT / "python/boltjson", place / "boltjson")
    shutil.copyfile(built, place / "boltjson" / name)
    return place


def test(kind, place, file, python, args):
    env = dict(os.environ, PYTHONPATH=str(place), PYTHONUTF8="1", PYTHONDONTWRITEBYTECODE="1", BOLTJSON_ROUNDS=args.rounds,
               BOLTJSON_SEED=args.seed)
    done = subprocess.run([python, "-m", "pytest", str(file), "-q", "-p", "no:cacheprovider"], cwd=ROOT, env=env,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8", errors="replace")
    last = (done.stdout.strip().splitlines() or ["nothing"])[-1]
    # Number 5: there are no tests that this Python can run.
    is_fine = done.returncode in (0, 5)
    print(f"{kind} {file.name}: {last if is_fine else 'HAS PROBLEMS' + chr(10) + done.stdout[-3000:]}", flush=True)
    return is_fine, int((re.findall(r"(\d+) passed", last) or [0])[0])


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("kinds", nargs="*", default=list(KINDS))
    parser.add_argument("--rounds", default="1")
    parser.add_argument("--seed", default="0")
    parser.add_argument("--python", default="")
    args = parser.parse_args()
    sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace")
    python = ROOT / "bench/tools/python" / args.python / "tools/python.exe" if args.python else sys.executable
    with ThreadPoolExecutor(6) as pool:
        places = dict(zip(args.kinds, pool.map(lambda kind: build(kind, args.python, python), args.kinds)))
        # The largest files first, because they take longest.
        files = sorted((ROOT / "tests").glob("test_*.py"), key=lambda file: -file.stat().st_size)
        jobs = [(kind, places[kind], file, python, args) for file in files for kind in args.kinds]
        results = list(pool.map(lambda job: test(*job), jobs))
    for kind in args.kinds:
        passed = sum(count for job, (_, count) in zip(jobs, results) if job[0] == kind)
        print(f"{kind}: {passed} tests passed")
    sys.exit(not all(is_fine for is_fine, _ in results))


main()
