"""Runs clippy for each version of Python, because some of the code is only there for some of them.

Usage: python -I tools/check/clippy.py [3.13 3.14t ...]

The versions come from tools/setup/get_pythons.py.
"""
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PYTHONS = ROOT / "bench/tools/python"


def check(version, *options):
    env = dict(os.environ, PYO3_PYTHON=str(PYTHONS / version / "tools/python.exe"), PYO3_USE_RAW_DYLIB="1",
               CLIPPY_CONF_DIR=str(ROOT))
    command = ["cargo", "clippy", "-p", "boltjson-python", "-p", "boltjson-peek", *options, "--target", "x86_64-pc-windows-gnullvm",
               "--target-dir", str(ROOT / "target/clippy"), "--color", "never", "--", "-D", "warnings"]
    done = subprocess.run(command, cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8",
                          errors="replace")
    print(version, *options, "is fine" if done.returncode == 0 else f"has problems\n{done.stdout[-3000:]}", flush=True)
    return done.returncode


def main():
    versions = sys.argv[1:] or sorted((path.name for path in PYTHONS.iterdir() if (path / "tools/python.exe").exists()),
                                      key=lambda name: (int(name.strip("t").split(".")[1]), name))
    codes = [check(version, *options) for version in versions for options in ((), ("--no-default-features",))]
    sys.exit(any(codes))


main()
