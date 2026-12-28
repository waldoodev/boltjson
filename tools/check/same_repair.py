"""Do two builds of the Python package repair broken texts in the same way?

Usage: python -I tools/check/same_repair.py FOLDER FOLDER [--rounds N] [--seed N] [--show N]

The texts are the ones of compare.py. Differences are only shown for the documents that are there for
tuning. For the others, there is only a number, so that they stay a fair test.
"""

import argparse
import json
import pathlib
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parents[2] / "bench/repair"
sys.path.insert(0, str(HERE))

import damage  # noqa: E402
import documents  # noqa: E402


def child(place):
    """Repairs the texts that come in, and writes what comes out."""
    sys.path.insert(0, place)
    import boltjson

    results = []
    for text in json.load(sys.stdin):
        try:
            results.append(boltjson.repair(text))
        except boltjson.JSONDecodeError as error:
            results.append(f"error: {error}")
    json.dump(results, sys.stdout)


def run(place, texts):
    command = [sys.executable, "-I", __file__, "--child", str(pathlib.Path(place).resolve())]
    done = subprocess.run(command, input=json.dumps(texts).encode(), stdout=subprocess.PIPE, check=True)
    return json.loads(done.stdout)


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace")
    if sys.argv[1] == "--child":
        return child(sys.argv[2])
    parser = argparse.ArgumentParser()
    parser.add_argument("places", nargs=2)
    parser.add_argument("--rounds", type=int, default=10)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--show", type=int, default=5)
    options = parser.parse_args()
    for name in ["TUNING", "HELD_OUT"]:
        cases = list(damage.cases(getattr(documents, name), options.seed, options.rounds))
        texts = [text for _, text, _ in cases]
        first, second = (run(place, texts) for place in options.places)
        others = [case for case in zip(cases, first, second) if case[1] != case[2]]
        print(f"{name}: {len(others)} of {len(texts)} are different")
        if name == "TUNING":
            for (kind, text, _), one, other in others[: options.show]:
                print(f"--- {kind}\n{text}\n--- first\n{one}\n--- second\n{other}\n")


main()
