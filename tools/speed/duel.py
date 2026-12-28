"""Compares versions of the engine much more exactly than race.py does.

Usage: python -I tools/speed/duel.py keep NAME            builds what is there now and keeps it as NAME
       python -I tools/speed/duel.py NAME NAME... [--rounds N] [--jobs job:file,...] [--ms N]
       python -I tools/speed/duel.py drop NAME...         forgets versions (or `drop all`)

Every round starts each version once for a short time, in a random order. Where the
memory of a process ends up matters too, so many short runs tell more than a few
long ones, each with everything in other places. Differences are to the first
version, with the range they are in for nine of ten repetitions of the whole duel.
"""
import ctypes
import os
import random
import shutil
import statistics
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
KEPT = ROOT / "bench/out/kept"
# On the target that Rust uses on this PC, each access to a thread local takes several calls of
# Windows. For a small document that is longer than all the rest. With this one it is a single
# instruction, like on Linux, on macOS and with Microsoft's tools. tools/setup/get_llvm.py has the linker.
TARGET = "x86_64-pc-windows-gnullvm"
EXE = ROOT / "target/race" / TARGET / "release/race-rust.exe"
LINKER = next((ROOT / "bench/tools/llvm").glob("*/bin/x86_64-w64-mingw32-clang.exe"), "")
JOBS = "write_spread:six_tweets,write_spread:twitter,mixed_spread:twitter,write:twitter"
CHECKS = ("twitter", "same_tweet", "mini_twitter", "six_tweets")

kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
kernel32.SetProcessAffinityMask.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
kernel32.SetPriorityClass.argtypes = [ctypes.c_void_p, ctypes.c_uint32]


def data(name):
    return str(ROOT / "bench/data" / f"{name}.json")


def keep(name):
    built = subprocess.run(["cargo", "build", "--release", "--color", "never", "--target", TARGET], cwd=ROOT / "bench/rust",
                           env={**os.environ, "CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER": str(LINKER)},
                           capture_output=True, text=True, encoding="utf-8", errors="replace")
    if built.returncode:
        lines = built.stderr.splitlines()
        first = next((i for i, line in enumerate(lines) if line.startswith("error")), 0)
        sys.exit("\n".join(lines[first:first + 40]))
    for file in CHECKS:
        subprocess.run([str(EXE), "check", "-", data(file), "1"], check=True, stdout=subprocess.DEVNULL)
    KEPT.mkdir(parents=True, exist_ok=True)
    shutil.copy(EXE, KEPT / f"{name}.exe")
    print("kept", name)


def run(exe, job, file, ms, shift):
    p = subprocess.Popen([str(exe), job, "boltjson", data(file), str(ms)], stdout=subprocess.PIPE, text=True, env={**os.environ, "RACE_SHIFT": str(shift)})
    kernel32.SetProcessAffinityMask(int(p._handle), 1 << 8)
    kernel32.SetPriorityClass(int(p._handle), 0x80)
    out, _ = p.communicate(timeout=60)
    return float(out.split("\t")[4])


def main():
    args = sys.argv[1:]
    if args[0] == "keep":
        return keep(args[1])
    if args[0] == "drop":
        for path in KEPT.glob("*.exe"):
            if path.stem in args[1:] or args[1] == "all":
                path.unlink()
        return None
    rounds, jobs, ms, names = 16, JOBS, 25, []
    while args:
        a = args.pop(0)
        if a == "--rounds":
            rounds = int(args.pop(0))
        elif a == "--jobs":
            jobs = args.pop(0)
        elif a == "--ms":
            ms = int(args.pop(0))
        else:
            names.append(a)
    jobs = [job.split(":") for job in jobs.split(",")]
    times = {(name, *job): [] for name in names for job in jobs}
    for _ in range(rounds):
        turns = list(times)
        random.shuffle(turns)
        shift = random.randrange(4096)
        for name, job, file in turns:
            times[name, job, file].append(run(KEPT / f"{name}.exe", job, file, ms, shift))
    width = max(map(len, names)) + 2
    for job, file in jobs:
        print(f"\n{job} {file}")
        base = times[names[0], job, file]
        for name in names:
            mine = times[name, job, file]
            line = f"  {name:{width}}{statistics.median(mine):9.1f} ns   best {min(mine):9.1f}"
            if name != names[0]:
                # Draw both again and again from what was measured.
                changes = sorted(
                    statistics.median(random.choices(mine, k=rounds)) / statistics.median(random.choices(base, k=rounds)) - 1
                    for _ in range(2000)
                )
                change = statistics.median(mine) / statistics.median(base) - 1
                line += f"   {100 * change:+5.1f}%  ({100 * changes[100]:+.1f} to {100 * changes[1899]:+.1f})"
            print(line)


main()
