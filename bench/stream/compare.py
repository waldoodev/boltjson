"""How long it takes to follow the answer of a language model. It comes in pieces of about four characters, and after each
of them, somebody wants to see what is in it until now.

Usage: python -I bench/stream/compare.py [--only NAME,NAME] [--rounds N] [--sizes 1000,10000,100000]
                                            [--kinds items,file,mistake] [--save FILE]

There are three kinds of answers: many small values, a tool call that writes a file, which is one long string, and the
small values once more, but with a comma too many near the start.

All others read everything again after each piece. This takes so long for large answers that only some of the pieces are
measured then, and the sum is calculated from them. Putting the text together is free for them.

The rivals are in bench/requirements.txt.
"""
import argparse
import json
import random
import re
import statistics
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.append(str(ROOT / "bench"))
import machine  # noqa: E402

FIELD = ["boltjson", "jiter", "partial_json_parser", "langchain", "json_repair"]
SAMPLES = 60

WORDS = """the a of to and in is it that for on with as this was at by an be from or are model answer time city people
water light house small large green river price order quick simple number value name place street market music""".split()


def words(rng, least, most):
    text = " ".join(rng.choices(WORDS, k=rng.randint(least, most)))
    return text[0].upper() + text[1:] + "."


def items(size):
    """What somebody gets who asks for data from a text."""
    rng = random.Random(size)
    result = {"query": "best offers near me", "items": []}
    while len(json.dumps(result)) < size:
        result["items"].append({
            "id": len(result["items"]) + 1,
            "name": words(rng, 2, 4)[:-1],
            "description": words(rng, 8, 30),
            "price": round(rng.uniform(1, 900), 2),
            "in_stock": rng.random() < 0.7,
            "tags": rng.sample(WORDS, rng.randint(0, 4)),
            "seller": {"name": words(rng, 1, 2)[:-1], "rating": rng.randint(1, 50) / 10, "site": None},
        })
    return json.dumps(result, indent=2 if size > 5000 else None)


def file(size):
    """A tool call that writes some code."""
    rng = random.Random(size)
    lines = ['"""' + words(rng, 5, 9) + '"""', ""]
    while sum(map(len, lines)) < size * 0.9:
        name, other = rng.sample(WORDS, 2)
        lines += [f"def {name}_{len(lines)}({other}):", f'    """{words(rng, 4, 12)}"""', f"    if {other} is None:",
                  f'        raise ValueError("no {other}: {words(rng, 2, 5)}")',
                  f"    return [{name} for {name} in {other} if {name} != '{rng.choice(WORDS)}']", "", ""]
    return json.dumps({"path": "src/tools.py", "content": "\n".join(lines)})


def with_mistake(text):
    """There is a comma after the last tag of the first item that has some."""
    at = re.search(r'"tags": \[[^\]]*"', text).end()
    return text[:at] + "," + text[at:]


def reader(who):
    """What reads the text from its start, and if it needs bytes."""
    if who == "jiter":
        import jiter
        return lambda text: jiter.from_json(text, partial_mode="trailing-strings"), True
    if who == "partial_json_parser":
        import partial_json_parser
        return partial_json_parser.loads, False
    if who == "langchain":
        from langchain_core.utils.json import parse_partial_json
        return parse_partial_json, False
    if who == "json_repair":
        import json_repair
        return lambda text: json_repair.loads(text, stream_stable=True), False
    raise ValueError(who)


def follow(pieces, repair):
    """Returns the time for all of them, the time for the last look, and the result."""
    import boltjson
    stream = boltjson.Stream(repair=repair)
    start = time.perf_counter()
    for piece in pieces:
        last = time.perf_counter()
        stream.feed(piece)
        stream.value
    result = stream.close()
    end = time.perf_counter()
    return end - start, end - last, result


def child(who, kind, size, rounds):
    text = (file if kind == "file" else items)(size)
    right, is_broken = json.loads(text), kind == "mistake"
    if is_broken:
        text = with_mistake(text)
    rng = random.Random(1)
    pieces, at = [], 0
    while at < len(text):
        pieces.append(text[at:at + rng.randint(1, 7)])
        at += len(pieces[-1])
    if who == "boltjson":
        # Measuring the time of the last look takes some time as well, but this is small.
        runs = [follow(pieces, is_broken) for _ in range(1 if is_broken and size > 50_000 else rounds * 5)]
        total, last = (statistics.median(run[i] for run in runs) for i in (0, 1))
        result = runs[0][2]
    else:
        read, needs_bytes = reader(who)
        ends = [0]
        for piece in pieces:
            ends.append(ends[-1] + len(piece))
        del ends[0]
        some = ends if len(ends) <= 400 else [ends[(2 * i + 1) * len(ends) // (2 * SAMPLES)] for i in range(SAMPLES)]
        times = []
        for end in [*some, len(text)]:
            start_of_text = text[:end].encode() if needs_bytes else text[:end]
            best = []
            for _ in range(rounds):
                start = time.perf_counter()
                try:
                    result = read(start_of_text)
                except Exception:
                    # Some cannot read the first few characters.
                    result = None
                best.append(time.perf_counter() - start)
            times.append(statistics.median(best))
        last = times.pop()
        total = sum(times) * len(pieces) / len(times)
    print(json.dumps([len(text), len(pieces), total * 1e3, last * 1e6, result == right]))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--only", default=",".join(FIELD))
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--sizes", default="1000,10000,100000")
    parser.add_argument("--kinds", default="items,file,mistake")
    parser.add_argument("--save", type=Path)
    parser.add_argument("--child", nargs=3)
    args = parser.parse_args()
    if args.child:
        sys.path[:0] = [str(ROOT / "bench/out/py"), str(ROOT / "bench/rivals/py_stream")]
        who, kind, size = args.child
        return child(who, kind, int(size), args.rounds)
    saved = []
    for kind in args.kinds.split(","):
        for size in args.sizes.split(","):
            fastest = None
            for who in args.only.split(","):
                command = [sys.executable, "-I", __file__, "--rounds", str(args.rounds), "--child", who, kind, size]
                try:
                    out = machine.output(command)
                except RuntimeError as error:
                    print(f"  {who:<20}{error}")
                    continue
                length, count, total, last, is_right = json.loads(out)
                if fastest is None:
                    print(f"\n{kind}, {length:,} characters in {count:,} pieces")
                    saved.append({"kind": kind, "characters": length, "pieces": count, "ms": {}})
                saved[-1]["ms"][who] = total if is_right else None
                fastest = fastest or total
                print(f"  {who:<20}{total:>12.2f} ms{total / fastest:>9.1f}x   last look {last:>10.1f} us"
                      f"{'' if is_right else '   WRONG RESULT'}", flush=True)
    if args.save:
        args.save.write_text(json.dumps(saved, indent=1) + "\n", encoding="utf-8", newline="\n")


main()
