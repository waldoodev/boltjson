"""Checks that everything compiles for all systems that there are wheels for, without having one of them.

Nothing can be run this way, but it finds what is only wrong for other systems and processors.

Usage: python -I tools/check/other_systems.py [WORD ...] [--python 3.10 3.14t ...]     only systems with one of the words

It needs `python -I tools/setup/get_std.py` first.
"""
import argparse
import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
STD = ROOT / "bench/tools/std"
VERSIONS = ["3.10", "3.11", "3.12", "3.13", "3.14", "3.15", "3.14t", "3.15t"]


def check(system, version, *options):
    env = dict(os.environ, PYO3_CROSS="1", PYO3_CROSS_PYTHON_VERSION=version, CLIPPY_CONF_DIR=str(ROOT),
               CARGO_ENCODED_RUSTFLAGS="\x1f".join(["--sysroot", str(STD / system)]))
    # A folder for each system, so that they do not wait for each other.
    command = ["cargo", "clippy", "--locked", *options, "--target", system, "--target-dir",
               str(ROOT / "target/other" / system), "--color", "never", "--", "-D", "warnings"]
    done = subprocess.run(command, cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8",
                          errors="replace")
    if done.returncode:
        print(system, version, *options, f"has problems\n{done.stdout[-3000:]}", flush=True)
    return done.returncode == 0


def check_all(system, versions):
    everything = ("--workspace", "--all-targets")
    without_direct = ("-p", "boltjson-python", "--no-default-features")
    results = [check(system, version, *options) for version in versions for options in (everything, without_direct)]
    print(f"{system}: {sum(results)} of {len(results)} are fine", flush=True)
    return all(results)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("words", nargs="*")
    parser.add_argument("--python", nargs="*", default=VERSIONS)
    args = parser.parse_args()
    systems = sorted(path.name for path in STD.iterdir() if not path.name.startswith("wasm"))
    systems = [system for system in systems if not args.words or any(word in system for word in args.words)]
    with ThreadPoolExecutor(4) as pool:
        sys.exit(not all(list(pool.map(lambda system: check_all(system, args.python), systems))))


main()
