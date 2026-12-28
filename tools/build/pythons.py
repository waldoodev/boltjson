"""Builds the package for other versions of Python and runs all tests with them.

Usage: python -I tools/build/pythons.py [3.13 3.14t ...] [--checked] [--only-builds | --only-tests] [-k WHAT]

The versions come from tools/setup/get_pythons.py, and the builds end up in bench/out/py_VERSION. Those that are `--checked`
stop at each overflow, and they end up in bench/out/py_checked_VERSION.
"""
import argparse
import os
import shutil
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PYTHONS = ROOT / "bench/tools/python"
TARGET = "x86_64-pc-windows-gnullvm"
PACKAGES = ["pytest", "orjson", "msgspec", "jiter", "numpy", "pytz", "python-dateutil", "tzdata"]

parser = argparse.ArgumentParser()
parser.add_argument("versions", nargs="*", default=["3.10", "3.11", "3.13", "3.14", "3.15"])
parser.add_argument("--checked", action="store_true")
parser.add_argument("--only-builds", action="store_true")
parser.add_argument("--only-tests", action="store_true")
parser.add_argument("-k", default="")
args = parser.parse_args()
KIND = "checked_" if args.checked else ""


def run(command, **others):
    done = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8",
                          errors="replace", **others)
    return done.returncode, done.stdout


def prepare(version):
    """Installs what the tests need, into this copy of Python."""
    python = PYTHONS / version / "tools/python.exe"
    if run([python, "-I", "-m", "pip", "--version"])[0]:
        run([python, "-I", "-m", "ensurepip"])
    missing = []
    for package in PACKAGES:
        module = {"python-dateutil": "dateutil"}.get(package, package)
        if run([python, "-I", "-m", "pip", "show", "-q", package])[0]:
            code, text = run([python, "-I", "-m", "pip", "install", "-q", "--disable-pip-version-check",
                              "--only-binary", ":all:", package])
            if code:
                missing.append(module)
    return missing


def build(version):
    clang = next((ROOT / "bench/tools/llvm").glob("*/bin/x86_64-w64-mingw32-clang.exe"))
    target = ROOT / "target/pythons" / f"{KIND}{version}"
    env = dict(os.environ, PYO3_PYTHON=str(PYTHONS / version / "tools/python.exe"), PYO3_USE_RAW_DYLIB="1",
               CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=clang.as_posix(),
               CARGO_PROFILE_RELEASE_DEBUG="line-tables-only")
    if args.checked:
        env |= {"CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS": "true", "CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS": "true"}
    code, text = run(["cargo", "build", "--release", "-p", "boltjson-python", "--features", "lab", "--target", TARGET,
                      "--target-dir", target, "--color", "never"], env=env)
    if code:
        return text[-3000:]
    place = ROOT / "bench/out" / f"py_{KIND}{version}"
    shutil.rmtree(place, ignore_errors=True)
    shutil.copytree(ROOT / "python/boltjson", place / "boltjson")
    shutil.copyfile(target / TARGET / "release/boltjson.dll", place / "boltjson/boltjson.pyd")


def test(version):
    env = dict(os.environ, PYTHONPATH=str(ROOT / "bench/out" / f"py_{KIND}{version}"), PYTHONUTF8="1")
    command = [PYTHONS / version / "tools/python.exe", "-m", "pytest", ROOT / "tests", "-q", "-p", "no:cacheprovider"]
    command += ["-k", args.k] if args.k else []
    return run(command, env=env)


def work(version):
    start = time.time()
    missing = prepare(version)
    failure = None if args.only_tests else build(version)
    if failure:
        return version, f"does not build\n{failure}"
    if args.only_builds:
        return version, f"built ({time.time() - start:.0f} s)"
    code, text = test(version)
    lines = text.strip().splitlines()
    result = f"{lines[-1] if lines else code}   ({time.time() - start:.0f} s)"
    result += f"   without {', '.join(missing)}" if missing else ""
    return version, result + ("\n" + "\n".join(lines[-60:]) if code else "")


sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace")
with ThreadPoolExecutor(3) as pool:
    for version, result in pool.map(work, args.versions):
        print(f"{version}: {result}", flush=True)
