"""How much several threads get done at the same time. This only makes sense for a Python without the global lock.

Usage: python -I bench/python/py_threads.py [--python 3.15t] [loads:FILE|dumps:FILE ...] [--threads 1,2,4,8,16]
                                     [--only NAME ...] [--save FILE]

Each thread reads the same document again and again, or writes its own value. The Pythons come from
tools/setup/get_pythons.py, and our build for them from tools/build/pythons.py.
"""
import argparse
import json
import os
import statistics
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path += [str(ROOT / "bench"), str(ROOT / "bench/python")]
import contenders  # noqa: E402
import machine  # noqa: E402

SECONDS = 0.4


def work(who, job, file, count):
    loads, dumps = contenders.get(who)
    document = (ROOT / "bench/data" / f"{file}.json").read_bytes()
    done, start = [], threading.Barrier(count)

    def run():
        value = json.loads(document)
        one = (lambda: loads(document)) if job == "loads" else (lambda: dumps(value))
        for _ in range(20):
            one()
        start.wait()
        begin, times = time.perf_counter(), 0
        while time.perf_counter() - begin < SECONDS:
            one()
            times += 1
        done.append(times / (time.perf_counter() - begin))

    threads = [threading.Thread(target=run) for _ in range(count)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    # Documents per second, of all threads together.
    print(sum(done))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("jobs", nargs="*", default=["loads:twitter", "dumps:twitter"])
    parser.add_argument("--python", default="3.15t")
    parser.add_argument("--threads", default="1,2,4,8,16")
    parser.add_argument("--only", nargs="+", default=["boltjson", "fastsimdjson", "ssrjson", "msgspec", "jiter", "json"])
    parser.add_argument("--save")
    args = parser.parse_args()
    python = ROOT / "bench/tools/python" / args.python / "tools/python.exe"
    env = dict(os.environ, BOLTJSON_PLACE=str(ROOT / "bench/out" / f"py_{args.python}"))
    counts, speeds = [int(count) for count in args.threads.split(",")], {}
    for job, file in (job.split(":") for job in args.jobs):
        print(f"\n{job} {file}, documents per second with so many threads")
        print(f"  {'':12}", *(f"{count:>9}" for count in counts))
        for who in args.only:
            row = []
            try:
                for count in counts:
                    command = [python, "-I", __file__, "--work", who, job, file, count]
                    row.append(statistics.median(float(machine.output(command, core=None, env=env)) for _ in range(3)))
            except RuntimeError as error:
                print(f"  {who:12} {str(error)[:90]}")
                continue
            print(f"  {who:12}", *(f"{speed:>9.0f}" for speed in row), flush=True)
            speeds.setdefault(f"{job} {file}", {})[who] = row
    if args.save:
        text = json.dumps({"python": args.python, "threads": counts, "speeds": speeds}, indent=1)
        Path(args.save).write_text(text + "\n", encoding="utf-8", newline="\n")


if sys.argv[1:2] == ["--work"]:
    work(sys.argv[2], sys.argv[3], sys.argv[4], int(sys.argv[5]))
else:
    main()
