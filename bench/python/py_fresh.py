"""How long it takes to write objects that are new each time.

Python keeps the UTF-8 of a text that is not only ASCII once somebody has asked for it. So whoever writes the same
document again and again, as most benchmarks do, does not see what that costs the first time.

Usage: python -I bench/python/py_fresh.py [NAME...] [--files twitter,...] [--rounds N] [--by LIBRARY] [--tiny]
NAME is a library or one of the builds in bench/out/py_kept. LIBRARY makes the objects; that is json if nothing else
is said. With --tiny, the process has next to no other memory. Then Windows takes the memory of most results back.
"""
import ctypes
import json
import statistics
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CORE = 8


class Counters(ctypes.Structure):
    _fields_ = [("cb", ctypes.c_ulong), ("faults", ctypes.c_ulong), ("rest", ctypes.c_size_t * 8)]


def child(who, file, rounds, by, tiny):
    import gc
    sys.path += [str(ROOT / "bench"), str(ROOT / "bench/python")]
    import contenders
    psapi, kernel32 = ctypes.WinDLL("psapi"), ctypes.WinDLL("kernel32")
    kernel32.GetCurrentProcess.restype = ctypes.c_void_p
    psapi.GetProcessMemoryInfo.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_ulong]
    counters = Counters(cb=ctypes.sizeof(Counters))
    process = kernel32.GetCurrentProcess()

    def faults():
        psapi.GetProcessMemoryInfo(process, ctypes.byref(counters), counters.cb)
        return counters.faults

    # As in py_run.py.
    others = [] if tiny == "True" else [bytes(100_000) for _ in range(320)]
    text = (ROOT / "bench" / "data" / f"{file}.json").read_bytes()
    _, dumps = contenders.get(who)
    loads = json.loads if by == "json" else contenders.get(by)[0]
    fresh, again, pages = [], [], []
    for _ in range(int(rounds)):
        value = loads(text)
        gc.disable()
        before = faults()
        start = time.perf_counter_ns()
        dumps(value)
        middle = time.perf_counter_ns()
        dumps(value)
        end = time.perf_counter_ns()
        pages.append((faults() - before) / 2)
        gc.enable()
        fresh.append(middle - start)
        again.append(end - middle)
    del others
    print(json.dumps([statistics.median(fresh) / 1000, statistics.median(again) / 1000, statistics.median(pages)]))


def run(*args):
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.SetProcessAffinityMask.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
    kernel32.SetPriorityClass.argtypes = [ctypes.c_void_p, ctypes.c_uint32]
    p = subprocess.Popen([sys.executable, "-I", __file__, "--child", *args], stdout=subprocess.PIPE, text=True)
    kernel32.SetProcessAffinityMask(int(p._handle), 1 << CORE)
    kernel32.SetPriorityClass(int(p._handle), 0x80)
    out, _ = p.communicate()
    return json.loads(out) if p.returncode == 0 else [float("nan")] * 3


def main():
    names, files, rounds, by, tiny = [], ["twitter", "citm_catalog", "github_events"], 100, "json", False
    args = iter(sys.argv[1:])
    for arg in args:
        if arg == "--files":
            files = next(args).split(",")
        elif arg == "--rounds":
            rounds = int(next(args))
        elif arg == "--by":
            by = next(args)
        elif arg == "--tiny":
            tiny = True
        else:
            names.append(arg)
    names = names or ["boltjson", "orjson", "ssrjson", "fastsimdjson", "msgspec"]
    title = f"objects by {by}, us: new / again (pages)"
    print(f"{title:42}" + "".join(f"{name:>24}" for name in names))
    for file in files:
        row = f"{file:42}"
        for name in names:
            # The middle one of three processes.
            fresh, again, pages = sorted(run(name, file, str(rounds), by, str(tiny)) for _ in range(3))[1]
            row += f"{fresh:9.1f} /{again:7.1f} ({pages:3.0f})"
        print(row, flush=True)


if __name__ == "__main__":
    child(*sys.argv[2:]) if sys.argv[1:2] == ["--child"] else main()
