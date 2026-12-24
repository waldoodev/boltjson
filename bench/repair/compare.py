"""How often do the tools for broken JSON give back the original data?

Usage: python -I bench/repair/compare.py [--held-out] [--rounds N] [--seed N] [--show KIND]
                                         [--count N] [--only boltjson,json_repair,jsonrepair] [--save FILE]

--show prints the texts of one kind of damage that the first of the tools got wrong. It cannot be
used together with --held-out.

jsonrepair is for JavaScript. It needs Node, and bench/get_rivals.py gets it.
"""

import argparse
import json
import os
import pathlib
import shutil
import subprocess
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
OUT = ROOT / "bench" / "out"
sys.path.insert(0, str(HERE))
sys.path.insert(0, os.environ.get("BOLTJSON_PLACE", str(OUT / "py")))

import damage  # noqa: E402
import documents  # noqa: E402

FAILED = object()


def boltjson_tool():
    import boltjson

    return lambda text: boltjson.loads(text, repair=True)


def json_repair_tool():
    import json_repair

    return json_repair.loads


def run_python(tool, texts):
    results, took = [], 0.0
    for text in texts:
        start = time.perf_counter()
        try:
            result = tool(text)
        except Exception:
            result = FAILED
        took += time.perf_counter() - start
        results.append(result)
    return results, took


def run_node(texts):
    OUT.mkdir(exist_ok=True)
    paths = [OUT / "repair_texts.json", OUT / "repair_results.json"]
    paths[0].write_text(json.dumps(texts), encoding="utf-8")
    folder = ROOT / "bench" / "rivals" / "jsonrepair"
    command = ["node", "--no-warnings", str(HERE / "compare.mjs"), str(folder), *map(str, paths)]
    subprocess.run(command, check=True)
    found = json.loads(paths[1].read_text(encoding="utf-8"))
    results = []
    for text, _ in found:
        try:
            results.append(FAILED if text is None else json.loads(text))
        except ValueError:
            results.append(FAILED)
    return results, sum(took for _, took in found) / 1e6


def is_same(first, second):
    """Like ==, but `True` is not 1, and 1.0 is 1 as it is in JSON."""
    if isinstance(first, bool) or isinstance(second, bool):
        return first is second
    if isinstance(first, dict) and isinstance(second, dict):
        return list(first) == list(second) and all(is_same(first[key], second[key]) for key in first)
    if isinstance(first, list) and isinstance(second, list):
        return len(first) == len(second) and all(map(is_same, first, second))
    return first == second


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--held-out", action="store_true")
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--show")
    parser.add_argument("--count", type=int, default=10)
    parser.add_argument("--only", default="boltjson,json_repair,jsonrepair")
    parser.add_argument("--save", type=pathlib.Path)
    options = parser.parse_args()
    if options.show and options.held_out:
        sys.exit("the texts of the held-out documents are not for looking at")

    chosen = documents.HELD_OUT if options.held_out else documents.TUNING
    cases = list(damage.cases(chosen, options.seed, options.rounds))
    texts = [text for _, text, _ in cases]
    tools = options.only.split(",")
    if "jsonrepair" in tools and not (shutil.which("node") and (ROOT / "bench/rivals/jsonrepair").exists()):
        tools.remove("jsonrepair")
        print("without jsonrepair, because that needs Node and bench/get_rivals.py")
    right, took, wrong = {}, {}, []
    for name in tools:
        if name == "jsonrepair":
            results, took[name] = run_node(texts)
        else:
            tool = boltjson_tool() if name == "boltjson" else json_repair_tool()
            results, took[name] = run_python(tool, texts)
        right[name] = {}
        for (kind, text, good), result in zip(cases, results):
            is_right = any(is_same(result, one) for one in good)
            right[name].setdefault(kind, []).append(is_right)
            if name == tools[0] and not is_right:
                wrong.append((kind, text, good, result))

    if options.show:
        sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace")
        shown = [case for case in wrong if case[0].startswith(options.show)]
        for kind, text, good, result in shown[: options.count]:
            result = "<error>" if result is FAILED else json.dumps(result, ensure_ascii=False)
            print(f"{text}\n--- right: {json.dumps(good[0], ensure_ascii=False)}\n--- found: {result}\n")
        print(len(shown), "are wrong")
        return

    print(f"{'':28}{'texts':>7}" + "".join(f"{name:>13}" for name in tools))
    for kind in damage.KINDS:
        rows = [right[name].get(kind, []) for name in tools]
        if rows[0]:
            shares = "".join(f"{100 * sum(row) / len(row):>12.1f}%" for row in rows)
            print(f"{kind:28}{len(rows[0]):>7}{shares}")
    totals = [[one for row in right[name].values() for one in row] for name in tools]
    # Each kind counts the same, no matter how many texts it has.
    means = [[sum(row) / len(row) for row in right[name].values()] for name in tools]
    print(f"{'all texts':28}{len(texts):>7}" + "".join(f"{100 * sum(t) / len(t):>12.1f}%" for t in totals))
    print(f"{'mean of all kinds':35}" + "".join(f"{100 * sum(m) / len(m):>12.1f}%" for m in means))
    size = sum(len(text.encode()) for text in texts)
    print(f"{'microseconds for one':35}" + "".join(f"{took[n] / len(texts) * 1e6:>13.1f}" for n in tools))
    print(f"{'MB/s':35}" + "".join(f"{size / took[name] / 1e6:>13.2f}" for name in tools))
    if options.save:
        found = {"texts": len(texts), "tools": {
            name: {"right": sum(total) / len(total), "us": took[name] / len(texts) * 1e6,
                   "kinds": {kind: sum(row) / len(row) for kind, row in right[name].items()}}
            for name, total in zip(tools, totals)}}
        options.save.write_text(json.dumps(found, indent=1) + "\n", encoding="utf-8", newline="\n")


main()
