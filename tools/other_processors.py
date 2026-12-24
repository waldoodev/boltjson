"""Runs the tests of the engine as WebAssembly in Node.

WebAssembly has vectors of 16 bytes and none of the code for Intel, so this is as close to a
processor with ARM as it gets without one. It is done twice: with vectors, and without any, which
is what all processors get that nobody thought of.

Usage: python -I tools/other_processors.py [times as long as usual] [first seed]

It needs Node, and Rust's library for wasm32-wasip1: either `rustup target add wasm32-wasip1`, or
`python -I tools/get_std.py wasm32-wasip1`, which leaves the installation of Rust as it is.
"""
import json
import os
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
KINDS = {"with vectors": "+simd128", "without vectors": "-simd128"}


def flags(feature):
    result = ["-C", f"target-feature={feature}"]
    own = ROOT / "bench/tools/std/wasm32-wasip1"
    if own.exists():
        toolchain = Path(subprocess.check_output(["rustc", "--print", "sysroot"], encoding="utf-8").strip())
        linker = next(toolchain.glob("lib/rustlib/*/bin/rust-lld*"))
        result += ["--sysroot", str(own), "-C", f"linker={linker}"]
    # Spaces in the names of folders are no problem this way.
    return "\x1f".join(result)


def build(kind):
    """Returns the programs with the tests."""
    env = dict(os.environ, CARGO_ENCODED_RUSTFLAGS=flags(KINDS[kind]))
    folder = ROOT / "target/wasm" / kind.replace(" ", "_")
    command = ["cargo", "test", "-p", "boltjson", "--lib", "--tests", "--no-run", "--target", "wasm32-wasip1",
               "--target-dir", str(folder), "--message-format", "json-render-diagnostics", "--color", "never"]
    done = subprocess.run(command, cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, encoding="utf-8",
                          errors="replace")
    if done.returncode != 0:
        sys.exit(f"{kind}: it does not compile\n{done.stderr[-4000:]}")
    messages = [json.loads(line) for line in done.stdout.splitlines() if line.startswith("{")]
    return [(kind, message["target"]["name"], message["executable"]) for message in messages if message.get("executable")]


def test(kind, name, program, rounds, seed):
    env = dict(os.environ, BOLTJSON_ROUNDS=rounds, BOLTJSON_SEED=seed)
    done = subprocess.run(["node", "--no-warnings", str(ROOT / "tools/wasi.mjs"), program], env=env, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT, encoding="utf-8", errors="replace")
    passed = re.search(r"test result: ok\. (\d+) passed", done.stdout)
    is_fine = done.returncode == 0 and passed is not None
    print(kind, name, f"{passed[1]} passed" if is_fine else f"HAS PROBLEMS\n{done.stdout[-3000:]}", flush=True)
    return is_fine


def main():
    rounds, seed = (sys.argv[1:] + ["1", "0"][len(sys.argv) - 1:])[:2]
    with ThreadPoolExecutor(8) as pool:
        programs = [program for programs in pool.map(build, KINDS) for program in programs]
        results = list(pool.map(lambda program: test(*program, rounds, seed), programs))
    print(f"{sum(results)} of {len(results)} programs are fine")
    sys.exit(not all(results))


main()
