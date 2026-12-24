"""Referee: runs every contender in turns on one fast core and prints a table.

First: python bench/get_data.py && python bench/get_rivals.py && sh bench/cpp/build.sh

Usage: python -I bench/race.py [job ...] [--file NAME] [--rounds N] [--ms N] [--only NAME,NAME]
                               [--save FILE] [--also EXE]
Jobs: parse, parse_borrowed, write, write_reuse; and to see what branch misses
cost: write_mixed (a new order every time), write_each (nothing to guess wrong)
Many numbers: parse_canada, write_canada, parse_vectors, write_vectors
Small documents: parse_user, parse_borrowed_user, write_user, and the same with _chat

How fast Serde writes depends on where its code happens to end up: 30 or 40 us for twitter.json, from
one build to the next. EXE is another build of the Rust racer. For Serde and sonic-rs, the faster one counts.
"""
import json
import statistics
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.append(str(ROOT / "bench"))
import machine  # noqa: E402

OUT = ROOT / "bench" / "out"
EXE = ".exe" if sys.platform == "win32" else ""
RUST = ROOT / "target/race/release" / f"race-rust{EXE}"
# The compiler that comes with Visual Studio is not on my PC, so this is what I use.
LLVM = ROOT / "target/race/x86_64-pc-windows-gnullvm/release/race-rust.exe"
RUST = LLVM if LLVM.exists() else RUST
TWITTER = ROOT / "bench" / "data" / "twitter.json"
DATA = None  # the file from the command line

SIMD, GLAZE, REST = (OUT / f"race_{name}{EXE}" for name in ("simdjson", "glaze", "others"))
NUMBERS = [("boltjson", RUST), ("sonic-rs", RUST), ("Serde", RUST)] + [
    (name, OUT / f"race_{name.lower()}_numbers{EXE}") for name in ("simdjson", "Glaze", "yyjson")]
SMALL = [("boltjson", RUST), ("sonic-rs", RUST), ("Serde", RUST)] + [
    (name, OUT / f"race_{name.lower()}_small{EXE}") for name in ("simdjson", "Glaze")]
FILES = {f"{job}_{file}": file for file in ("canada", "vectors") for job in ("parse", "write")}
FILES |= {f"{job}_{file}": f"small_{file}" for file in ("user", "chat")
          for job in ("parse", "parse_borrowed", "write")}
FIELD = {
    "parse": [("boltjson", RUST), ("simdjson", SIMD), ("sonic-rs", RUST), ("Serde", RUST),
              ("Glaze", GLAZE), ("yyjson", REST), ("RapidJSON", REST), ("nlohmann", REST)],
    "parse_borrowed": [("boltjson", RUST), ("simdjson", SIMD), ("sonic-rs", RUST), ("Serde", RUST)],
    "write": [("boltjson", RUST), ("simdjson", SIMD), ("Glaze", GLAZE), ("sonic-rs", RUST),
              ("Serde", RUST), ("yyjson", REST), ("RapidJSON", REST), ("nlohmann", REST)],
    "write_reuse": [("boltjson", RUST), ("simdjson", SIMD), ("Glaze", GLAZE), ("sonic-rs", RUST),
                    ("Serde", RUST)],
    "write_mixed": [("boltjson", RUST), ("simdjson", SIMD), ("Glaze", GLAZE), ("sonic-rs", RUST),
                    ("Serde", RUST)],
    "write_each": [("boltjson", RUST)],
    **{job: SMALL if file.startswith("small") else NUMBERS for job, file in FILES.items()},
}


def run(exe, job, who, ms):
    file = DATA if DATA or job not in FILES else ROOT / "bench" / "data" / f"{FILES[job]}.json"
    if not exe.exists():
        return None, [f"{exe.name} is not there, see bench/cpp/build.sh"]
    p = machine.start([exe, job, who, file or TWITTER, ms], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    out, err = p.communicate(timeout=120)
    if p.returncode or "\t" not in out:
        return None, (err or out).strip().splitlines()[-1:] or ["no output"]
    _, _, size, best, median = out.strip().split("\t")
    return (int(size), float(best), float(median)), None


def main():
    global DATA
    args, rounds, ms, only, jobs, save = sys.argv[1:], 5, 250, None, [], OUT / "last_race.json"
    also = None
    while args:
        a = args.pop(0)
        if a == "--rounds":
            rounds = int(args.pop(0))
        elif a == "--ms":
            ms = int(args.pop(0))
        elif a == "--file":
            DATA = ROOT / "bench" / "data" / (args.pop(0) + ".json")
        elif a == "--only":
            only = args.pop(0).split(",")
        elif a == "--save":
            save = Path(args.pop(0))
        elif a == "--also":
            also = Path(args.pop(0)).resolve()
        else:
            jobs.append(a)
    results = {}
    for job in jobs or list(FIELD):
        rows, failed = {}, {}
        field = FIELD[job] + [(who, also) for who, exe in FIELD[job] if also and exe == RUST and who != "boltjson"]
        for _ in range(rounds):
            for who, exe in field:
                if only and who not in only or who in failed:
                    continue
                got, err = run(exe, job, who, ms)
                if err:
                    failed[who] = err[0]
                else:
                    rows.setdefault((who, exe), []).append(got)
        table = {}
        for (who, _), runs in rows.items():
            size = runs[0][0]
            best = min(r[1] for r in runs)
            median = statistics.median(r[2] for r in runs)
            if who not in table or median < table[who][3]:
                table[who] = (who, size, best, median)
        table = sorted(table.values(), key=lambda t: t[3])
        print(f"\n{job}  ({rounds} rounds, core {machine.CORE})")
        print(f"  {'':12}{'median us':>10}{'best us':>10}{'GB/s med':>10}{'GB/s best':>11}")
        for who, size, best, median in table:
            print(f"  {who:12}{median/1e3:10.3f}{best/1e3:10.3f}{size/median:10.2f}{size/best:11.2f}")
        for who, why in failed.items():
            print(f"  {who:12}  - {why[:90]}")
        results[job] = [dict(who=w, bytes=s, best_ns=b, median_ns=m) for w, s, b, m in table]
    save.write_text(json.dumps(results, indent=1) + "\n", encoding="utf-8", newline="\n")


main()
