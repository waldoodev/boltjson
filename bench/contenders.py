"""The libraries that take part in the races for Python.

Each of them gets the fastest call it has for turning bytes into Python's own objects, and those
into bytes again. If a library can only write a `str`, encoding that is part of its time.
"""
import importlib
import json
import os
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ALL = ["boltjson", "orjson", "fastsimdjson", "ssrjson", "msgspec", "jiter", "yyjson", "pysimdjson", "ujson",
       "rapidjson", "json"]
# pip install -r bench/requirements.txt is all it takes. On the PC of the author, some of them are in folders of their
# own, because they need other versions of the same packages.
FOLDERS = {"rapidjson": "py_more/python-rapidjson", "jiter": "py_stream"}
# Not in ALL, only on demand: boltjson when it asks Python for everything instead of reading its objects from memory.
SAFE = "boltjson-safe"


def styled(who, style):
    """Returns how it writes objects with their names in order (`sorted`), over many lines (`indented`), or
    `both`. This is `None` if it cannot do that."""
    is_sorted, is_indented = style != "indented", style != "sorted"
    get(who)  # finds the module
    ours = who == SAFE or (ROOT / "bench/out/py_kept" / who).is_dir()
    name = "msgspec.json" if who == "msgspec" else "boltjson" if ours else who
    module = importlib.import_module(name)
    if name in ("boltjson", "orjson", "fastsimdjson"):
        option = is_sorted * module.OPT_SORT_KEYS | is_indented * module.OPT_INDENT_2
        dumps = module.dumpb if name == "fastsimdjson" else module.dumps
        return lambda value: dumps(value, option=option)
    if who == "msgspec":
        order = "sorted" if is_sorted else None
        if is_indented:
            return lambda value: module.format(module.encode(value, order=order))
        return lambda value: module.encode(value, order=order)
    if who == "json":
        look = {"indent": 2} if is_indented else {"separators": (",", ":")}
        return lambda value: json.dumps(value, ensure_ascii=False, sort_keys=is_sorted, **look).encode()
    if who == "ssrjson" and style == "indented":
        return lambda value: module.dumps_to_bytes(value, indent=2)
    if who in ("yyjson", "ujson", "rapidjson"):
        look = {"sort_keys": is_sorted, "ensure_ascii": False} | ({"indent": 2} if is_indented else {})
        return lambda value: module.dumps(value, **look).encode()
    return None


def get(who):
    """Returns how it reads and how it writes. `who` can also be one of our builds that were kept."""
    if who == "json":
        return json.loads, lambda value: json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode()
    if who == "msgspec":
        module = importlib.import_module("msgspec.json")
        return module.decode, module.encode
    if who == "pysimdjson":
        return importlib.import_module("simdjson").loads, None
    if who == SAFE:
        os.environ["BOLTJSON_SAFE"] = "1"
        who = "boltjson"
    kept = ROOT / "bench/out/py_kept" / who
    if who == "boltjson" or kept.is_dir():
        place = kept if kept.is_dir() else os.environ.get("BOLTJSON_PLACE") or ROOT / "bench/out/py"
        sys.path.insert(0, str(place))
        module = importlib.import_module("boltjson")
        return module.loads, module.dumps
    sys.path.append(str(ROOT / "bench/rivals" / FOLDERS.get(who, f"py_more/{who}")))
    module = importlib.import_module(who)
    if who == "jiter":
        return module.from_json, module.to_json
    if who == "fastsimdjson":
        return module.loads, module.dumpb
    if who == "ssrjson":
        return module.loads, module.dumps_to_bytes
    if who == "yyjson":
        return module.loads, lambda value: module.dumps(value).encode()
    if who in ("ujson", "rapidjson"):
        return module.loads, lambda value: module.dumps(value, ensure_ascii=False).encode()
    return module.loads, module.dumps
