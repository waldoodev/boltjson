"""How much of the time for reading is Python's garbage collector?

Each new list and most dicts are counted, and when there have been enough of them, the collector
goes through all young objects. From Python 3.12 on that happens as soon as `loads` is done.

Usage: python -I bench/python/py_gc.py [FILE,FILE...] [NAME,NAME...]     (names from contenders.py)

    as it is    results are dropped right away, as in py_race.py
    off         the collector is switched off for everybody
    kept        the last 8 results are kept, and after each one a list is made, as programs do
"""
import ctypes
import gc
import json
import statistics
import subprocess
import sys
import time
from collections import deque
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path += [str(ROOT / "bench"), str(ROOT / "bench/python")]
import contenders  # noqa: E402

WAYS = ["as it is", "off", "kept"]


def child(name, file):
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.GetCurrentProcess.restype = ctypes.c_void_p
    process = ctypes.c_void_p(kernel32.GetCurrentProcess())
    kernel32.SetProcessAffinityMask(process, ctypes.c_size_t(1 << 8))
    kernel32.SetPriorityClass(process, 0x80)
    other_memory = [bytes(100_000) for _ in range(320)]
    loads = contenders.get(name)[0]
    text = (ROOT / "bench/data" / f"{file}.json").read_bytes()
    clock = time.perf_counter_ns
    results = {}
    for way in WAYS:
        gc.collect()
        gc.disable() if way == "off" else gc.enable()
        last, times = deque(maxlen=8 if way == "kept" else 1), []
        end = clock() + 400_000_000
        while clock() < end:
            start = clock()
            if way == "kept":
                last.append(loads(text))
                for _ in range(10):
                    [[]]
            else:
                loads(text)
            times.append(clock() - start)
        last.clear()
        results[way] = statistics.median(times) / 1000
    print(json.dumps(results), len(other_memory))


def main():
    files = (sys.argv[1] if len(sys.argv) > 1 else "twitter,citm_catalog,github_events").split(",")
    names = (sys.argv[2] if len(sys.argv) > 2 else "boltjson,orjson,fastsimdjson,ssrjson,jiter").split(",")
    for file in files:
        print(f"\n{'loads ' + file + ', us':24}" + "".join(f"{way:>12}" for way in WAYS))
        for name in names:
            runs = []
            for _ in range(5):
                out = subprocess.run([sys.executable, "-I", __file__, "--child", name, file], capture_output=True,
                                     text=True, check=True).stdout
                runs.append(json.loads(out[:out.index("}") + 1]))
            print(f"{name:24}" + "".join(f"{statistics.median(run[way] for run in runs):12.1f}" for way in WAYS),
                  flush=True)


if __name__ == "__main__":
    if sys.argv[1:2] == ["--child"]:
        child(*sys.argv[2:])
    else:
        main()
