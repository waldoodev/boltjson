"""Finds functions that call themselves, also through others. How deep they go must never depend only on a text, or
somebody could write one that takes the whole stack.

Usage: python -I tools/check/recursion.py [FILE] [--all]

This reads the calls out of a compiled library or program, by default the one of the Python package. It cannot see
calls through a pointer. Functions of the standard library and of Python are only shown with --all.
"""
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OURS = re.compile(r"boltjson")


def calls_of(file):
    """For each function, the ones that it calls. A jump to another function takes nothing from the stack."""
    objdump = next((ROOT / "bench/tools/llvm").glob("*/bin/llvm-objdump.exe"))
    text = subprocess.run([str(objdump), "-d", "--no-show-raw-insn", "--demangle", file], capture_output=True,
                          encoding="utf-8", errors="replace").stdout
    calls, name = {}, None
    for line in text.splitlines():
        if match := re.match(r"^[0-9a-f]+ <(.*)>:$", line):
            name = match[1]
            calls.setdefault(name, {})
        elif name and (match := re.search(r"\t(call|jmp)q?\s+0x[0-9a-f]+ <(.*?)(\+0x[0-9a-f]+)?>$", line)):
            how, other, offset = match.groups()
            if not offset:
                calls[name][other] = calls[name].get(other, False) or how == "call"
    return calls


def circles(calls):
    """Groups of functions in which each one can reach all others. This is the algorithm of Tarjan."""
    index, low, stack, on_stack, found = {}, {}, [], set(), []
    for root in calls:
        if root in index:
            continue
        work = [(root, iter(calls[root]))]
        index[root] = low[root] = len(index)
        stack.append(root)
        on_stack.add(root)
        while work:
            name, others = work[-1]
            for other in others:
                if other not in calls:
                    continue
                if other not in index:
                    index[other] = low[other] = len(index)
                    stack.append(other)
                    on_stack.add(other)
                    work.append((other, iter(calls[other])))
                    break
                if other in on_stack:
                    low[name] = min(low[name], index[other])
            else:
                work.pop()
                if work:
                    low[work[-1][0]] = min(low[work[-1][0]], low[name])
                if low[name] == index[name]:
                    group = set()
                    while name not in group:
                        group.add(stack.pop())
                    on_stack -= group
                    found.append(group)
    return found


def main():
    args = [arg for arg in sys.argv[1:] if arg != "--all"]
    calls = calls_of(args[0] if args else str(ROOT / "bench/out/py/boltjson/boltjson.pyd"))
    count = 0
    for group in circles(calls):
        grows = any(calls[name].get(other) for name in group for other in group)
        if grows and ("--all" in sys.argv or any(OURS.search(name) for name in group)):
            count += 1
            print(f"{len(group)} functions:" if len(group) > 1 else "calls itself:")
            for name in sorted(group):
                print(f"    {name[:200]}")
    print(f"{len(calls):,} functions, {count} groups that call themselves")


main()
