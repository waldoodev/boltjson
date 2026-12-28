"""What happens if other threads change a value while it is being written, on a Python without the global lock.

Usage: python -I bench/python/changing.py [--python 3.15t] [--seconds N] [--only WORD] [LIBRARY ...]

For each library and each kind of value there is a new process, where some threads write the value again and again, and
some others change it. Whatever comes out has to be a document with values that have been there at some time, or there
can be an error. The process must not end.
The Pythons come from tools/setup/get_pythons.py, and our build for them from tools/build/pythons.py.
"""
import argparse
import collections
import json
import os
import random
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WRITERS = CHANGERS = 4


def text(rng):
    """Each one says how long it is and what it is made of."""
    size = rng.choice([5, 30, 200, 5000, 300_000])
    return f"{size}:" + rng.choice("abcdé漢") * size


def is_right(value):
    if isinstance(value, dict):
        return all(name.startswith("name ") and is_right(inner) for name, inner in value.items())
    if isinstance(value, list):
        return all(map(is_right, value))
    if isinstance(value, str):
        size, _, letters = value.partition(":")
        return letters[:1] * int(size) == letters
    return value is None or 0 <= value <= 100


def small(rng):
    return rng.choice([lambda: "3:aaa", rng.random, lambda: rng.randrange(100), lambda: ["4:bbbb"], lambda: None])()


def small_members(rng):
    return {f"name {i}": small(rng) for i in range(60)}


def change_members(rng, shared):
    name = f"name {rng.randrange(400)}"
    if rng.random() < 0.5:
        shared[name] = small(rng)
    else:
        shared.pop(name, None)


def replace_values(rng, shared):
    shared[f"name {rng.randrange(10)}"] = text(rng)


def change_list(rng, shared):
    if len(shared) > 200:
        shared.clear()
    shared.append(small(rng))


def change_inside(rng, shared):
    if rng.random() < 0.5:
        shared[rng.randrange(len(shared))] = small_members(rng)
    else:
        change_members(rng, shared[rng.randrange(len(shared))])


CASES = {
    "a dict gets and loses members": (small_members, change_members),
    "texts in a dict are replaced": (lambda rng: {f"name {i}": text(rng) for i in range(10)}, replace_values),
    "a list grows and is cleared": (lambda rng: [small(rng)], change_list),
    "dicts in a list are changed and replaced": (lambda rng: [small_members(rng) for _ in range(5)], change_inside),
}


def work(who, case, seconds):
    sys.path += [str(ROOT / "bench"), str(ROOT / "bench/python")]
    import contenders
    dumps, results = contenders.get(who)[1], collections.Counter()
    assert not sys._is_gil_enabled(), "this Python has a global lock"
    make, change = CASES[case]
    shared, end = make(random.Random(1)), time.monotonic() + seconds

    def write():
        while time.monotonic() < end:
            try:
                result = bytes(dumps(shared))
            except Exception as error:
                results[f"{type(error).__name__}: {error}"[:90]] += 1
                continue
            try:
                results["ok" if is_right(json.loads(result)) else "WRONG VALUES"] += 1
            except ValueError:
                results["NO JSON"] += 1

    def turn(seed):
        rng = random.Random(seed)
        while time.monotonic() < end:
            try:
                change(rng, shared)
            except (IndexError, RuntimeError):
                pass

    threads = [threading.Thread(target=write) for _ in range(WRITERS)]
    threads += [threading.Thread(target=turn, args=(seed,)) for seed in range(CHANGERS)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    print(json.dumps(results))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("libraries", nargs="*", default=["boltjson", "ssrjson", "fastsimdjson", "msgspec", "jiter", "json"])
    parser.add_argument("--python", default="3.15t")
    parser.add_argument("--seconds", type=float, default=3)
    parser.add_argument("--only", default="")
    args = parser.parse_args()
    python = ROOT / "bench/tools/python" / args.python / "tools/python.exe"
    env = dict(os.environ, BOLTJSON_PLACE=str(ROOT / "bench/out" / f"py_{args.python}"))
    for case in CASES:
        if args.only not in case:
            continue
        print(case)
        for who in args.libraries:
            command = [python, "-I", __file__, "--work", who, case, str(args.seconds)]
            done = subprocess.run(command, capture_output=True, text=True, encoding="utf-8", errors="backslashreplace",
                                  env=env, timeout=60 + args.seconds)
            if done.returncode not in (0, 1):
                result = f"ENDS THE PROCESS with code {done.returncode & 0xFFFFFFFF:#x}"
            elif done.returncode:
                result = done.stderr.strip().splitlines()[-1][:100]
            else:
                found = json.loads(done.stdout)
                ok, others = found.pop("ok", 0), ", ".join(f"{count} x {what}" for what, count in found.items())
                result = f"{ok:>8} documents" + (f", and {others}" if others else "")
            print(f"    {who:14} {result}", flush=True)


if __name__ == "__main__":
    if sys.argv[1:2] == ["--work"]:
        work(sys.argv[2], sys.argv[3], float(sys.argv[4]))
    else:
        main()
