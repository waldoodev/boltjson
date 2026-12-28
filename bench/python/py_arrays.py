"""Reading lists of numbers into arrays of numpy: an answer with embeddings, a matrix, points and the ids of tokens.

Usage: python -I bench/python/py_arrays.py [--only NAME,NAME] [--rounds N] [--ms N] [--save FILE]

NAME is a library. Each of them runs in a process of its own, several times in turns, and the middle one of all
processes counts. The numbers are microseconds.

boltjson reads right into the array, with `type=NDArray[...]`. pysimdjson can do that too, for 64 bits and only for all
numbers of a list in one row, so what is missing is done afterwards. All others make lists first, and numpy makes arrays
of them.
"""
import dataclasses
import json
import statistics
import sys
from pathlib import Path

import numpy as np
from numpy.typing import NDArray

ROOT = Path(__file__).resolve().parents[2]
sys.path += [str(ROOT / "bench"), str(ROOT / "bench/python")]
import contenders  # noqa: E402
import machine  # noqa: E402
import py_run  # noqa: E402

ALL = ["boltjson", "pysimdjson", "fastsimdjson", "ssrjson", "orjson", "msgspec", "json"]


@dataclasses.dataclass
class Item:
    embedding: NDArray[np.float32]


@dataclasses.dataclass
class Answer:
    data: list[Item]


# The name, the type of the numbers, and the shape.
CASES = {
    "embeddings": (np.float32, None),
    "matrix": (np.float32, (100, 1536)),
    "points": (np.float64, (20000, 3)),
    "tokens": (np.int64, (100000, )),
    "tokens32": (np.int32, (100000, )),
}


def document(case):
    """Everybody gets the same bytes, and there are no spaces in them."""
    answer = (ROOT / "bench/data/vectors.json").read_bytes()
    if case == "embeddings":
        return answer
    if case == "matrix":
        value = [one["embedding"] for one in json.loads(answer)["data"]]
    elif case == "points":
        value = np.random.default_rng(1).uniform(-180, 180, (20000, 3)).round(6).tolist()
    else:
        value = np.random.default_rng(1).integers(0, 200000, 100000).tolist()
    return json.dumps(value, separators=(",", ":")).encode()


def reader(who, case):
    dtype, shape = CASES[case]
    if who == "pysimdjson":
        import simdjson
        parser, form = simdjson.Parser(), "i" if dtype in (np.int32, np.int64) else "d"

        def array(found):
            # It belongs to the document, which is gone after the next one. So this has to be copied, as `array` does.
            return np.array(np.frombuffer(found.as_buffer(of_type=form), dtype=np.int64 if form == "i" else np.float64), dtype=dtype)

        def read(text):
            found = parser.parse(text)
            if case == "embeddings":
                return [array(one["embedding"]) for one in found["data"]]
            return array(found).reshape(shape)
        return read
    loads = contenders.get(who)[0]
    if who == "boltjson":
        kind = Answer if case == "embeddings" else NDArray[dtype]
        return lambda text: loads(text, type=kind)
    if case == "embeddings":
        return lambda text: [np.array(one["embedding"], dtype=dtype) for one in loads(text)["data"]]
    return lambda text: np.array(loads(text), dtype=dtype)


def child(who, ms):
    for case, (dtype, _) in CASES.items():
        text = document(case)
        read, value = reader(who, case), json.loads(text)
        found = read(text)
        if case == "embeddings":
            found = [one.embedding for one in found.data] if who == "boltjson" else found
            value = [one["embedding"] for one in value["data"]]
        # All of them have to come to the same numbers, to the last bit.
        right = np.array(value, dtype=dtype)
        assert np.stack(found).tobytes() == right.tobytes() and found[0].dtype == dtype, (who, case)
        best, median = py_run.measure(read, [text], ms)
        print(f"{case}\t{len(text)}\t{best}\t{median}")


def main():
    args, rounds, ms, names, save = sys.argv[1:], 5, 100, ALL, None
    if args and args[0] == "--child":
        return child(args[1], int(args[2]))
    while args:
        arg = args.pop(0)
        if arg == "--only":
            names = args.pop(0).split(",")
        elif arg == "--rounds":
            rounds = int(args.pop(0))
        elif arg == "--ms":
            ms = int(args.pop(0))
        elif arg == "--save":
            save = Path(args.pop(0))
        else:
            raise SystemExit(f"what is {arg}?")
    found, sizes = {}, {}
    for i in range(rounds):
        for name in names[i % len(names):] + names[:i % len(names)]:
            for line in machine.output([sys.executable, "-I", __file__, "--child", name, ms]).splitlines():
                case, size, best, median = line.split("\t")
                sizes[case] = int(size)
                found.setdefault(case, {}).setdefault(name, []).append((float(best), float(median)))
    print(f"{'us, middle of all':28}" + "".join(f"{name:>14}" for name in names))
    saved = {}
    for case, rows in found.items():
        saved[case] = [{"who": name, "bytes": sizes[case], "best_us": min(best for best, _ in rows[name]),
                        "median_us": statistics.median(median for _, median in rows[name])} for name in names if name in rows]
        took = {row["who"]: f"{row['median_us']:.0f}" for row in saved[case]}
        print(f"{case + ',':12}{sizes[case]:>10,} bytes" + "".join(f"{took.get(name, '-'):>14}" for name in names))
    if save:
        save.write_text(json.dumps(saved, indent=1) + "\n", encoding="utf-8", newline="\n")


main()
