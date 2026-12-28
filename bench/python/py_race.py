"""Referee for the Python package: every contender in turns, each time in a new process on
one fast core.

Usage: python -I bench/python/py_race.py [loads:FILE|dumps:FILE|dumps_sorted:FILE|dumps_indented:FILE|dumps_both:FILE ...]
                                  [--rounds N] [--ms N] [--only NAME,NAME] [--python 3.15] [--save FILE]

FILE is the name of a document in bench/data, or varied/NAME for many like it.
`--python` takes another version from tools/setup/get_pythons.py, and our build for it from tools/build/pythons.py.
"""
import json
import os
import statistics
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path += [str(ROOT / "bench"), str(ROOT / "bench/python")]
import contenders  # noqa: E402
import machine  # noqa: E402

FILES = ["twitter", "citm_catalog", "github_events", "mini_twitter", "canada", "vectors"]


def run(who, job, file, ms, version):
    python, env = sys.executable, dict(os.environ)
    if version:
        python = ROOT / "bench/tools/python" / version / "tools/python.exe"
        env["BOLTJSON_PLACE"] = str(ROOT / "bench/out" / f"py_{version}")
    try:
        out = machine.output([python, "-I", ROOT / "bench/python/py_run.py", who, job, file, ms], env=env)
    except RuntimeError as error:
        return str(error)
    size, best, median = out.split()
    return int(size), float(best), float(median)


def main():
    args, jobs, rounds, ms, only, version, save = sys.argv[1:], [], 5, 300, None, None, None
    while args:
        arg = args.pop(0)
        if arg == "--rounds":
            rounds = int(args.pop(0))
        elif arg == "--ms":
            ms = int(args.pop(0))
        elif arg == "--only":
            only = args.pop(0).split(",")
        elif arg == "--python":
            version = args.pop(0)
        elif arg == "--save":
            save = Path(args.pop(0))
        else:
            jobs.append(tuple(arg.split(":")))
    jobs = jobs or [(job, file) for job in ("loads", "dumps") for file in FILES]
    saved = {}
    for job, file in jobs:
        # pysimdjson only reads.
        field = [who for who in only or contenders.ALL if job == "loads" or who != "pysimdjson"]
        results = {who: [] for who in field}
        for i in range(rounds):
            for who in field[i % len(field):] + field[:i % len(field)]:
                results[who].append(run(who, job, file, ms, version))
        print(f"\n{job} {file}")
        rows = []
        for who, runs in results.items():
            fine = [r for r in runs if not isinstance(r, str)]
            if not fine:
                print(f"  {who:<12}{runs[0]}")
                continue
            median, best = statistics.median(r[2] for r in fine), min(r[1] for r in fine)
            rows.append((median, best, fine[0][0], who))
        for median, best, size, who in sorted(rows):
            print(f"  {who:<12}{median:>10.2f} us   best {best:>10.2f}   {size / median / 1000:>6.2f} GB/s"
                  f"   {median / min(rows)[0]:>5.2f}x")
        saved[f"{job} {file}"] = [{"who": who, "bytes": size, "best_us": best, "median_us": median}
                                  for median, best, size, who in sorted(rows)]
    if save:
        save.write_text(json.dumps(saved, indent=1) + "\n", encoding="utf-8", newline="\n")


main()
