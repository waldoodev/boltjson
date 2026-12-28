"""How long does it take to write things that are no plain dicts, lists, texts and numbers? In us, for 1000 of each.

Usage: python -I bench/python/py_types.py [--rounds N] [--only NAME,NAME] [--kinds WORD] [--save FILE]
NAME is a kept build or any name in contenders.py. Each of them runs in a process of its own, several times in turns.
A dash means that it cannot do that without a function that turns the value into something else. For `json`, there is
such a function each time, because it knows none of these.
"""
import dataclasses
import datetime
import enum
import json
import random
import statistics
import sys
import uuid
import zoneinfo
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path += [str(ROOT / "bench"), str(ROOT / "bench/python")]
import contenders  # noqa: E402
import machine  # noqa: E402

COUNT = 1000


@dataclasses.dataclass
class Item:
    id: int
    name: str
    price: float
    tags: list
    is_new: bool
    note: object


@dataclasses.dataclass(slots=True)
class SlotsItem:
    id: int
    name: str
    price: float
    tags: list
    is_new: bool
    note: object


class State(enum.Enum):
    OPEN = "open"
    CLOSED = "closed"
    WAITING = "waiting"


class Color(str, enum.Enum):
    RED = "red"
    GREEN = "green"
    BLUE = "blue"


class Unknown:
    def __init__(self, value):
        self.value = value


def kinds():
    """Each kind of value, and the option of orjson that it needs."""
    rng = random.Random(5)
    zone = datetime.timezone.utc
    paris = datetime.timezone(datetime.timedelta(hours=2))

    def moment(zone):
        return datetime.datetime(rng.randrange(1970, 2040), rng.randrange(1, 13), rng.randrange(1, 29), rng.randrange(24),
                                 rng.randrange(60), rng.randrange(60), rng.randrange(10**6), zone)

    def fields(i):
        return i, f"Item {i}", round(rng.uniform(1, 100), 2), ["a", "b"], i % 3 == 0, None

    rows = range(COUNT)
    yield "dicts", "", [dict(zip(("id", "name", "price", "tags", "is_new", "note"), fields(i))) for i in rows]
    yield "dataclasses", "", [Item(*fields(i)) for i in rows]
    yield "dataclasses, slots", "", [SlotsItem(*fields(i)) for i in rows]
    yield "tuples", "", [fields(i) for i in rows]
    yield "datetime, UTC", "", [moment(zone) for _ in rows]
    yield "datetime, +02:00", "", [moment(paris) for _ in rows]
    # This makes a new zone for each of them.
    yield "datetime, from text", "", [datetime.datetime.fromisoformat(moment(paris).isoformat()) for _ in rows]
    yield "datetime, Paris", "", [moment(zoneinfo.ZoneInfo("Europe/Paris")) for _ in rows]
    yield "datetime, no zone", "", [moment(None) for _ in rows]
    yield "date", "", [moment(None).date() for _ in rows]
    yield "UUID", "", [uuid.UUID(int=rng.randrange(2**128)) for _ in rows]
    yield "enum", "", [rng.choice(list(State)) for _ in rows]
    yield "enum, of str", "", [rng.choice(list(Color)) for _ in rows]
    yield "whole numbers as names", "OPT_NON_STR_KEYS", {rng.randrange(10**9): None for _ in rows}
    yield "by a function", "default", [Unknown(i) for i in rows]
    try:
        import numpy
    except ImportError:
        return
    make = numpy.random.default_rng(5)
    yield "numpy, float64", "OPT_SERIALIZE_NUMPY", make.uniform(-100, 100, 1000)
    yield "numpy, float32", "OPT_SERIALIZE_NUMPY", make.uniform(-1, 1, 1000).astype("float32")
    yield "numpy, 2 decimals", "OPT_SERIALIZE_NUMPY", make.uniform(-100, 100, 1000).round(2)
    yield "numpy, 500 x 2", "OPT_SERIALIZE_NUMPY", make.uniform(-100, 100, (500, 2))
    yield "numpy, int64", "OPT_SERIALIZE_NUMPY", make.integers(-10**9, 10**9, 1000)
    yield "numpy, int32 to 255", "OPT_SERIALIZE_NUMPY", make.integers(0, 256, 1000).astype("int32")
    yield "numpy, bool", "OPT_SERIALIZE_NUMPY", make.integers(0, 2, 1000).astype(bool)
    yield "numpy, datetime64", "OPT_SERIALIZE_NUMPY", make.integers(0, 2 * 10**9, 1000).astype("datetime64[s]")
    yield "numpy, arrays of 3", "OPT_SERIALIZE_NUMPY", list(make.uniform(-100, 100, (1000, 3)))
    yield "numpy, float64 alone", "OPT_SERIALIZE_NUMPY", list(make.uniform(-100, 100, 1000))
    yield "numpy, int64 alone", "OPT_SERIALIZE_NUMPY", list(make.integers(-10**6, 10**6, 1000))


def as_usual(value):
    """What `json` has to be told."""
    if isinstance(value, Item):
        return vars(value)
    if dataclasses.is_dataclass(value):
        return {field.name: getattr(value, field.name) for field in dataclasses.fields(value)}
    if isinstance(value, (datetime.date, datetime.datetime)):
        return value.isoformat()
    if isinstance(value, uuid.UUID):
        return str(value)
    if isinstance(value, Unknown | enum.Enum):
        return value.value
    if value.dtype.kind == "M":
        return value.astype(str).tolist()
    return value.tolist()


def writer(who, option):
    """How this library writes a kind of value."""
    _, dumps = contenders.get(who)
    if who == "json":
        return lambda value: json.dumps(value, default=as_usual, separators=(",", ":")).encode()

    def by_function(value):
        return value.value

    if option == "default":
        if who == "msgspec":
            return lambda value: dumps(value, enc_hook=by_function)
        return lambda value: dumps(value, default=by_function)
    if who == "ssrjson" and "NUMPY" in option:
        import numpy
        sys.modules[who].setup_numpy_types(numpy)
    if not option or who in ("ssrjson", "msgspec"):
        return dumps
    option = getattr(sys.modules["boltjson" if (ROOT / "bench/out/py_kept" / who).is_dir() else who], option)
    return lambda value: dumps(value, option=option)


def is_alike(one, other):
    """Is it the same as what `json` writes? Floats of numpy can have fewer digits."""
    if type(one) is list and type(other) is list:
        return len(one) == len(other) and all(map(is_alike, one, other))
    if type(one) is float and type(other) is float:
        return abs(one - other) <= 1e-6 * abs(other)
    return one == other


def child(who, only):
    from py_run import measure
    for name, option, value in kinds():
        if only and only not in name:
            continue
        work = writer(who, option)
        try:
            found = json.loads(work(value))
        except Exception:
            found = None
        if found is not None and not is_alike(found, json.loads(writer("json", "")(value))):
            print(f"{who} writes {name} in another way:", str(found)[:100], file=sys.stderr)
        print(f"{name}\t{measure(work, [value], 60)[1] if found is not None else 0}", flush=True)


def main():
    args, rounds, only, save = sys.argv[1:], 5, "", None
    names = ["boltjson", "orjson", "msgspec", "fastsimdjson", "ssrjson", "json"]
    if args and args[0] == "--child":
        return child(args[1], args[2])
    while args:
        arg = args.pop(0)
        if arg == "--rounds":
            rounds = int(args.pop(0))
        elif arg == "--only":
            names = args.pop(0).split(",")
        elif arg == "--kinds":
            only = args.pop(0)
        elif arg == "--save":
            save = Path(args.pop(0))
    found = {}
    for i in range(rounds):
        for name in names[i % len(names):] + names[:i % len(names)]:
            for line in machine.output([sys.executable, "-I", __file__, "--child", name, only]).splitlines():
                kind, time = line.split("\t")
                found.setdefault(kind, {}).setdefault(name, []).append(float(time))
    print(f"{'us, middle':26}" + "".join(f"{name:>14}" for name in names))
    results = {}
    for kind, times in found.items():
        middle = {name: statistics.median(times.get(name, [0])) for name in names}
        results[kind] = {name: time or None for name, time in middle.items()}
        print(f"{kind:26}" + "".join(f"{time:14.2f}" if time else f"{'-':>14}" for time in middle.values()))
    if save:
        save.write_text(json.dumps(results, indent=1) + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
