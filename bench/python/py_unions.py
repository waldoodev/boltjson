"""Reading objects that can be for one of several classes: calls of tools, and the filter of a search with others inside.

Usage: python -I bench/python/py_unions.py [--only NAME,NAME] [--rounds N] [--ms N] [--save FILE]

NAME is one of these. Each of them runs in a process of its own, several times in turns, and the middle one of all
processes counts. The numbers are microseconds.

dataclasses     boltjson
structs         msgspec with its own classes. They need a tag, because it cannot tell others apart
models          boltjson with models of pydantic
models+tag      the same, and `Field(discriminator=...)` says which member tells the class
pydantic        pydantic with the same models
pydantic+tag    the same with the discriminator

In the last case, no member says which class it is. Only the names of the members do.
"""
import dataclasses
import datetime
import json
import statistics
import sys
import typing
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path += [str(ROOT / "bench"), str(ROOT / "bench/python")]
import contenders  # noqa: E402
import machine  # noqa: E402
import py_run  # noqa: E402

ALL = ["dataclasses", "structs", "models", "models+tag", "pydantic", "pydantic+tag"]
TOOLS = {
    "search": {"query": str, "most": int},
    "open_page": {"url": str},
    "read_file": {"path": str, "first_line": int, "last_line": int},
    "write_file": {"path": str, "text": str},
    "run": {"command": str, "seconds": int},
    "send_mail": {"to": list[str], "subject": str, "text": str},
    "add_event": {"title": str, "day": datetime.date, "people": list[str]},
    "weather": {"city": str, "days": int},
    "convert": {"amount": float, "source": str, "target": str},
    "translate": {"text": str, "language": str},
    "remember": {"name": str, "value": str},
    "ask": {"question": str, "choices": list[str]},
}
CALLS = [
    {"tool": "search", "query": "hotels in Lisbon near the river", "most": 10},
    {"tool": "open_page", "url": "https://example.com/hotels/lisbon?page=2"},
    {"tool": "read_file", "path": "notes/travel.md", "first_line": 1, "last_line": 80},
    {"tool": "write_file", "path": "notes/hotels.md", "text": "# Hotels\n\n- Casa do Rio, 120 € a night\n- Hotel Azul, 95 €\n"},
    {"tool": "run", "command": "python tools/prices.py --city lisbon", "seconds": 60},
    {"tool": "send_mail", "to": ["ann@example.com", "bob@example.com"], "subject": "Lisbon", "text": "I have found two hotels."},
    {"tool": "add_event", "title": "Flight to Lisbon", "day": "2027-03-14", "people": ["Ann", "Bob"]},
    {"tool": "weather", "city": "Lisbon", "days": 5},
    {"tool": "convert", "amount": 215.5, "source": "EUR", "target": "USD"},
    {"tool": "translate", "text": "Where is the station?", "language": "pt"},
    {"tool": "remember", "name": "favourite seat", "value": "at the window"},
    {"tool": "ask", "question": "Which of the two do you want?", "choices": ["Casa do Rio", "Hotel Azul"]},
]
FILTERS = {
    "is": {"field": str, "value": str | int},
    "and": {"filters": "list[Filter]"},
    "or": {"filters": "list[Filter]"},
    "not": {"filter": "Filter"},
}
LEVELS = (1, 2, 4, 8)
ANSWERS = {
    "answer": {"text": str, "sources": list[str]},
    "question": {"question": str, "choices": list[str]},
}


def filter_of(levels, number=0):
    """Something like `age is 1 or not (city is 2 and ...)`."""
    one = {"op": "is", "field": f"field{number}", "value": number}
    if levels == 1:
        return one
    if levels % 3 == 0:
        return {"op": "not", "filter": filter_of(levels - 1, number + 1)}
    return {"op": "and" if levels % 2 else "or", "filters": [one, filter_of(levels - 1, number + 1)]}


DOCUMENTS = {
    "one call": CALLS[0],
    "calls": [call for _ in range(20) for call in CALLS],
    **{f"filter {levels}": filter_of(levels) for levels in LEVELS},
    "answer": {"text": "Casa do Rio is the cheaper one, it has a view of the river.", "sources": ["https://example.com/hotels/lisbon"]},
}


def classes(who, tag, all_members):
    """One class for each of them. What makes it depends on who is going to read them."""
    made = []
    for value, members in all_members.items():
        name = value.title().replace("_", "")
        own = [(tag, typing.Literal[value])] if tag else []
        if who == "structs":
            import msgspec
            made.append(msgspec.defstruct(name, list(members.items()), tag_field=tag, tag=value, module=__name__))
        elif who == "dataclasses":
            made.append(dataclasses.make_dataclass(name, [*own, *members.items()]))
            made[-1].__module__ = __name__
        else:
            import pydantic
            hints = {name: (hint, ...) for name, hint in (*own, *members.items())}
            made.append(pydantic.create_model(name, __module__=__name__, **hints))
    return made


def union_of(who, tag, all_members):
    union = typing.Union[tuple(classes(who, tag, all_members))]
    if who.endswith("+tag"):
        import pydantic
        return typing.Annotated[union, pydantic.Field(discriminator=tag)]
    return union


def reader(who, kind):
    if who == "structs":
        import msgspec
        return msgspec.json.Decoder(kind).decode
    if who.startswith("pydantic"):
        import pydantic
        return pydantic.TypeAdapter(kind).validate_json
    loads = contenders.get("boltjson")[0]
    return lambda text: loads(text, type=kind)


def child(who, ms):
    if "models" in who or "pydantic" in who:
        sys.path.append(str(ROOT / "bench/rivals/py_more/pydantic"))
    call = union_of(who, "tool", TOOLS)
    # The names in the types are looked up in this module.
    globals()["Filter"] = union_of(who, "op", FILTERS)
    kinds = {"one call": call, "calls": list[call]}
    if who != "structs" and "+tag" not in who:
        kinds["answer"] = union_of(who, None, ANSWERS)
    for what, value in DOCUMENTS.items():
        if what == "answer" and what not in kinds:
            continue
        text = json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode()
        read = reader(who, kinds.get(what, globals()["Filter"]))
        # Right after the first time, it has to be the class with this name.
        for one, given in zip(*[found if type(found) is list else [found] for found in (read(text), value)]):
            name = "answer" if what == "answer" else next(iter(given.values())).replace("_", "")
            assert type(one).__name__.lower() == name, (who, what)
        best, median = py_run.measure(read, [text], ms)
        print(f"{what}\t{len(text)}\t{best}\t{median}")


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
                what, size, best, median = line.split("\t")
                sizes[what] = int(size)
                found.setdefault(what, {}).setdefault(name, []).append((float(best), float(median)))
    print(f"{'us, middle of all':24}" + "".join(f"{name:>14}" for name in names))
    saved = {}
    for what, rows in found.items():
        saved[what] = [{"who": name, "bytes": sizes[what], "best_us": min(best for best, _ in rows[name]),
                        "median_us": statistics.median(median for _, median in rows[name])} for name in names if name in rows]
        took = {row["who"]: f"{row['median_us']:.2f}" for row in saved[what]}
        print(f"{what + ',':10}{sizes[what]:>8,} bytes" + "".join(f"{took.get(name, '-'):>14}" for name in names))
    if save:
        save.write_text(json.dumps(saved, indent=1) + "\n", encoding="utf-8", newline="\n")


main()
