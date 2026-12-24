"""How long the tools for broken JSON take for larger documents with one kind of mistake in them.

Usage: python -I bench/repair/speed.py [--rounds N] [--files twitter,github_events]

Times are the best of all rounds. The Python tools make objects, jsonrepair and boltjson.repair only
make a new text. `right` says if the original data came back.
"""

import argparse
import json
import os
import pathlib
import subprocess
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
OUT = ROOT / "bench" / "out"
sys.path.insert(0, os.environ.get("BOLTJSON_PLACE", str(OUT / "py")))

import json_repair  # noqa: E402
import boltjson  # noqa: E402


def damages(text, value):
    """Some broken forms of a document."""
    middle = text.index('": "', len(text) // 2) + 3
    end = text.index('"', middle + 1)
    yield "valid", text
    yield "last bracket is missing", text.rstrip()[:-1]
    yield "in a block of Markdown", f"Here is the data:\n\n```json\n{text}\n```\n\nAnything else?"
    yield "one comma too many", text[:end + 1] + "," + text[end + 1 :]
    yield "one quote is missing", text[:end] + text[end + 1 :]
    yield "Python", repr(value)


def run_node(texts):
    OUT.mkdir(exist_ok=True)
    paths = [OUT / "repair_texts.json", OUT / "repair_results.json"]
    paths[0].write_text(json.dumps(texts), encoding="utf-8")
    folder = ROOT / "bench" / "rivals" / "jsonrepair"
    command = ["node", "--no-warnings", str(HERE / "compare.mjs"), str(folder), *map(str, paths)]
    subprocess.run(command, check=True)
    return json.loads(paths[1].read_text(encoding="utf-8"))


def best(job, rounds):
    times = []
    for _ in range(rounds):
        start = time.perf_counter()
        result = job()
        times.append(time.perf_counter() - start)
    return result, min(times)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--files", default="twitter,github_events,citm_catalog")
    options = parser.parse_args()
    print(f"{'milliseconds':42}{'loads':>10}{'repair':>10}{'json_repair':>14}{'jsonrepair':>13}")
    for name in options.files.split(","):
        text = (ROOT / "bench" / "data" / f"{name}.json").read_text(encoding="utf-8")
        value = json.loads(text)
        cases = list(damages(text, value))
        # The first runs of a function are slow in Node.
        of_node = run_node([broken for _, broken in cases] * options.rounds)
        for i, (kind, broken) in enumerate(cases):
            cells = []
            result, took = best(lambda: boltjson.loads(broken, repair=True), options.rounds)
            cells.append((took, result == value))
            result, took = best(lambda: boltjson.repair(broken), options.rounds)
            cells.append((took, json.loads(result) == value))
            result, took = best(lambda: json_repair.loads(broken), 1)
            cells.append((took, result == value))
            result = of_node[i][0]
            took = min(took for _, took in of_node[i :: len(cases)]) / 1e6
            cells.append((took, result is not None and json.loads(result) == value))
            shown = [f"{took * 1e3:.2f}{' ' if is_right else '!'}" for took, is_right in cells]
            widths = (10, 10, 14, 13)
            print(f"{name:15}{kind:27}" + "".join(f"{cell:>{w}}" for cell, w in zip(shown, widths)))
    print("! means that the original data did not come back")


main()
