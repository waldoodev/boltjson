"""How many pages of memory Windows has to hand out for each document that is read or written.

Usage: python -I tools/py_faults.py [loads:FILE|dumps:FILE ...]
"""
import ctypes
import importlib
import json
import statistics
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "bench" / "out" / "py"))


class Counters(ctypes.Structure):
    _fields_ = [("cb", ctypes.c_ulong), ("faults", ctypes.c_ulong), ("rest", ctypes.c_size_t * 8)]


psapi, kernel32 = ctypes.WinDLL("psapi"), ctypes.WinDLL("kernel32")
kernel32.GetCurrentProcess.restype = ctypes.c_void_p
psapi.GetProcessMemoryInfo.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_ulong]
# The same fast core as in the races.
process = ctypes.c_void_p(kernel32.GetCurrentProcess())
kernel32.SetProcessAffinityMask(process, ctypes.c_size_t(1 << 8))
kernel32.SetPriorityClass(process, 0x80)


def faults():
    counters = Counters(cb=ctypes.sizeof(Counters))
    psapi.GetProcessMemoryInfo(kernel32.GetCurrentProcess(), ctypes.byref(counters), counters.cb)
    return counters.faults


def look(name, work, count=400):
    for _ in range(50):
        work()
    before, times = faults(), []
    for _ in range(count):
        start = time.perf_counter_ns()
        work()
        times.append((time.perf_counter_ns() - start) / 1000)
    times.sort()
    spread = "  ".join(f"{times[int(count * p)]:7.1f}" for p in (0, 0.1, 0.25, 0.5, 0.75, 0.9))
    print(f"  {name:<10}{(faults() - before) / count:8.1f} pages per document   {spread} us")


# As in py_run.py.
OTHER_MEMORY = [bytes(100_000) for _ in range(320)]

for job in sys.argv[1:] or ["loads:twitter", "loads:citm_catalog", "loads:canada", "dumps:twitter", "dumps:canada"]:
    job, file = job.split(":")
    text = (ROOT / "bench" / "data" / f"{file}.json").read_bytes()
    value = json.loads(text)
    print(job, file)
    for who in ["orjson", "boltjson", "orjson", "boltjson"]:
        module = importlib.import_module(who)
        look(who, (lambda: module.loads(text)) if job == "loads" else (lambda: module.dumps(value)))
