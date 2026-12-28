"""Does a stream with repair=True say the same as `loads(text until now, repair=True)` after each piece?

Usage: python -I tools/check/same_stream.py [--rounds N] [--seed N] [--show KIND] [--count N]

This takes the damaged documents of bench/repair. There may be differences while the text is not complete: a valid
document stays as it is in the stream, even if its end looks like something else. At the end, there must be none.
"""
import argparse
import random
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "bench/out/py"), str(ROOT / "bench/repair")]
sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace")

import boltjson  # noqa: E402
from damage import cases  # noqa: E402
from documents import TUNING  # noqa: E402

parser = argparse.ArgumentParser()
parser.add_argument("--rounds", type=int, default=5)
parser.add_argument("--seed", type=int, default=1)
parser.add_argument("--show", default=None)
parser.add_argument("--count", type=int, default=5)
args = parser.parse_args()


def repaired(text):
    try:
        return boltjson.loads(text, repair=True)
    except boltjson.JSONDecodeError:
        return None


rng = random.Random(args.seed)
looks, others, wrong, shown = Counter(), Counter(), Counter(), 0
for kind, text, *_ in cases(TUNING, args.seed, args.rounds):
    stream = boltjson.Stream(repair=True)
    at = 0
    while at < len(text):
        piece = text[at:at + rng.randint(1, 7)]
        at += len(piece)
        stream.feed(piece)
        found, expected = stream.value, repaired(text[:at])
        looks[kind] += 1
        if repr(found) != repr(expected):
            others[kind] += 1
            if args.show == kind and shown < args.count:
                shown += 1
                print(repr(text[:at])[-300:], f"\n  stream: {found!r:.600}\n  loads:  {expected!r:.600}\n")
    try:
        result = stream.close()
    except boltjson.JSONDecodeError:
        result = None
    if repr(result) != repr(repaired(text)):
        wrong[kind] += 1
        print("WRONG AT THE END:", repr(text))
for kind, count in looks.items():
    print(f"{kind:34}{count:>8} looks{others[kind]:>8} others{others[kind] / count:>8.2%}{wrong[kind]:>6} wrong at the end")
print(f"{'all':34}{sum(looks.values()):>8} looks{sum(others.values()):>8} others"
      f"{sum(others.values()) / sum(looks.values()):>8.2%}{sum(wrong.values()):>6} wrong at the end")
