"""Runs the tests of the Python package with other random numbers, several at once.

Usage: python -I tools/check/py_seeds.py [--rounds N] [--first SEED] [--at-once N] [--checked] [-k WHAT]

`--checked` takes the build that stops at each overflow (sh tools/build/py_build.sh --checked).
"""
import argparse
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

parser = argparse.ArgumentParser()
parser.add_argument("--rounds", type=int, default=3)
parser.add_argument("--first", type=int, default=2)
parser.add_argument("--at-once", type=int, default=6)
parser.add_argument("--checked", action="store_true")
parser.add_argument("-k", default="")
args = parser.parse_args()

start = time.time()
running = []
build = ROOT / "bench/out" / ("py_checked" if args.checked else "py")
for seed in range(args.first, args.first + args.at_once):
    env = dict(os.environ, BOLTJSON_ROUNDS=str(args.rounds), BOLTJSON_SEED=str(seed), PYTHONPATH=str(build),
               PYTHONUTF8="1")
    command = [sys.executable, "-m", "pytest", str(ROOT / "tests"), "-q", "-x", "-p", "no:cacheprovider"]
    command += ["-k", args.k] if args.k else []
    running.append((seed, subprocess.Popen(command, env=env, cwd=ROOT, encoding="utf-8", stdout=subprocess.PIPE,
                                           stderr=subprocess.STDOUT)))
failed = False
for seed, process in running:
    lines = process.communicate()[0].strip().splitlines()
    print(f"seed {seed}: {lines[-1] if lines else 'nothing'}")
    if process.returncode:
        failed = True
        print("\n".join(lines[-40:]).encode("ascii", "replace").decode())
print(f"{time.time() - start:.0f} s")
sys.exit(failed)
