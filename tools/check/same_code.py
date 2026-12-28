"""Says which functions of two builds have other machine code, no matter where they are.

If nothing is different but some addresses, all that was measured with the first build is still true for the second one.

Usage: python -I tools/check/same_code.py NAME NAME     the names are those from py_build.sh
"""
import collections
import itertools
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OBJDUMP = ROOT / "bench/tools/gcc16/mingw64/bin/objdump.exe"

START = re.compile(r"^[0-9a-f]+ <(.*)>:$")
# How far away something is from here.
DISTANCE = re.compile(r"\brip *[+-] *0x[0-9a-f]+")
TARGET = re.compile(r"\b([0-9a-f]{9}) <(.*?)(\+0x[0-9a-f]+)?>")
# What does not matter in a name: the numbers of crates, constants and `impl` blocks, references to other parts of the same
# name, and the crate that a function with parameters was made for, because two of them can share one.
NUMBER = re.compile(r"\.llvm\.\d+|anon\.[0-9a-f]+\.\d+|(?<=C)s[0-9A-Za-z]+_|(?<=B)[0-9A-Za-z]{0,3}_|(?<=M)s[0-9A-Za-z]*_|"
                    r"(?<=E)C(s[0-9A-Za-z]+_)?\d+[a-z_]+$")


def finish(lines):
    """The instructions of a function, with the numbers of others in it where it jumps to one of them."""
    places = {address: i for i, (address, _) in enumerate(lines)}

    def target(found):
        place = places.get(int(found[1], 16))
        return f"to {place}" if place is not None else NUMBER.sub("", found[2])

    return tuple(DISTANCE.sub("rip", TARGET.sub(target, text)) for _, text in lines)


def functions(name):
    """The instructions of each function."""
    path = ROOT / "bench/out/py_kept" / name / "boltjson/boltjson.pyd"
    if not path.exists():
        sys.exit(f"there is no build with the name {name}")
    command = [str(OBJDUMP), "-d", "--no-show-raw-insn", "-M", "intel", str(path)]
    found, here = collections.defaultdict(list), None
    with subprocess.Popen(command, stdout=subprocess.PIPE, text=True, encoding="utf-8", errors="replace") as process:
        for line in process.stdout:
            line = line.rstrip()
            if start := START.match(line):
                here = []
                found[NUMBER.sub("", start[1])].append(here)
            elif here is not None and line.startswith(" ") and ":" in line:
                address, text = line.split(":", 1)
                text = re.sub(r"\s+", " ", text.split("#")[0]).strip()
                # Between the functions, there is only something to fill the gap.
                if text and not re.match(r"int3|(data16 |cs )*nop|xchg ax,ax", text):
                    here.append((int(address, 16), text))
    return {name: sorted(map(finish, bodies)) for name, bodies in found.items()}


def main():
    old, new = map(functions, sys.argv[1:3])
    size = sum(len(body) for bodies in new.values() for body in bodies)
    print(f"{sum(map(len, old.values()))} and {sum(map(len, new.values()))} functions, {size} instructions")
    differences = 0
    for name in sorted({*old, *new}):
        before, after = old.get(name, []), new.get(name, [])
        if before != after:
            differences += 1
            print(f"  {sum(map(len, before)):7} {sum(map(len, after)):7}  {name[:150]}")
            pairs = ((a, b) for body, other in zip(before, after) for a, b in zip(body, other) if a != b)
            for a, b in itertools.islice(pairs, 2):
                print(f"          {a}\n          {b}")
    print(f"{differences} are different" if differences else "all of them are the same")


main()
