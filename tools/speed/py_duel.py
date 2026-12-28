"""Compares versions of the Python package much more exactly than py_race.py does, in the same
way as duel.py. `sh tools/build/py_build.sh NAME` keeps a version. Any other name is a library from contenders.py.

Usage: python -I tools/speed/py_duel.py NAME NAME... [--rounds N] [--jobs job:file,...] [--ms N]
"""
import ctypes
import os
import random
import statistics
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
KEPT = ROOT / "bench/out/py_kept"
JOBS = "loads:twitter,loads:citm_catalog,loads:github_events"

kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
kernel32.SetProcessAffinityMask.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
kernel32.SetPriorityClass.argtypes = [ctypes.c_void_p, ctypes.c_uint32]


def run(name, job, file, ms):
    who = "boltjson" if (KEPT / name).exists() else name
    p = subprocess.Popen([sys.executable, "-I", str(ROOT / "bench/python/py_run.py"), who, job, file, str(ms)],
                         stdout=subprocess.PIPE, text=True, env={**os.environ, "BOLTJSON_PLACE": str(KEPT / name)})
    kernel32.SetProcessAffinityMask(int(p._handle), 1 << 8)
    kernel32.SetPriorityClass(int(p._handle), 0x80)
    return float(p.communicate(timeout=100)[0].split()[2])


def main():
    args, rounds, jobs, ms, names = sys.argv[1:], 9, JOBS, 60, []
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
        for name, job, file in turns:
            times[name, job, file].append(run(name, job, file, ms))
    width = max(map(len, names)) + 2
    for job, file in jobs:
        print(f"\n{job} {file}")
        base = times[names[0], job, file]
        for name in names:
            mine = times[name, job, file]
            line = f"  {name:{width}}{statistics.median(mine):9.2f} us   best {min(mine):9.2f}"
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
