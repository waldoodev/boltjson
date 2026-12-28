"""Reading documents right into classes. The classes are in bench/python/models.py.

Usage: python -I bench/python/py_typed.py [CASE:STYLE ...] [--rounds N] [--ms N] [--only NAME,NAME] [--python 3.15] [--save FILE]

STYLE is plain (dataclasses), slots, frozen, dict (TypedDict) or model (pydantic). msgspec-struct always uses its own classes.
"""
import json
import os
import statistics
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path += [str(ROOT / "bench"), str(ROOT / "bench/python")]
import contenders  # noqa: E402
import machine  # noqa: E402
import models  # noqa: E402

ALL = ["boltjson", "fastsimdjson", "ssrjson", "msgspec", "msgspec-struct", "pydantic"]
# For models of pydantic. The last one reads the JSON first and then makes the model of the dicts, as many programs do.
MODELS = ["boltjson", "pydantic", "orjson+pydantic"]


def reader(who, case, style):
    """Returns the document and how to read it."""
    if "pydantic" in who or style == "model":
        sys.path.append(str(ROOT / "bench/rivals/py_more/pydantic"))
    file, kind = models.model(case, "struct" if who == "msgspec-struct" else style)
    text = (ROOT / "bench/data" / f"{file}.json").read_bytes()
    if who.startswith("msgspec"):
        import msgspec
        return text, msgspec.json.Decoder(kind).decode
    if who.endswith("pydantic"):
        import pydantic
        adapter = pydantic.TypeAdapter(kind)
        if who == "pydantic":
            return text, adapter.validate_json
        loads = contenders.get(who.split("+")[0])[0]
        return text, lambda data: adapter.validate_python(loads(data))
    if who == "untyped":
        # Not into classes at all.
        return text, contenders.get("boltjson")[0]
    loads = contenders.get(who)[0]
    return text, lambda data: loads(data, type=kind)


def run(who, case, style, ms, version):
    python, env = sys.executable, dict(os.environ)
    if version:
        python = ROOT / "bench/tools/python" / version / "tools/python.exe"
        env["BOLTJSON_PLACE"] = str(ROOT / "bench/out" / f"py_{version}")
    try:
        out = machine.output([python, "-I", __file__, "--one", who, case, style, ms], env=env)
    except RuntimeError as error:
        return str(error).strip().splitlines()[-1]
    size, best, median = out.split()
    return int(size), float(best), float(median)


def main():
    args, jobs, rounds, ms, only, version, save = sys.argv[1:], [], 5, 300, None, None, None
    if args[:1] == ["--one"]:
        import py_run
        text, read = reader(*args[1:4])
        read(text)
        print(len(text), *py_run.measure(read, [text], int(args[4])))
        return
    while args:
        arg = args.pop(0)
        if arg == "--rounds":
            rounds = int(args.pop(0))
        elif arg == "--ms":
            ms = int(args.pop(0))
        elif arg == "--only":
            only = args.pop(0).split(",")
        elif arg == "--python":
            version = args.pop(0)
        elif arg == "--save":
            save = Path(args.pop(0))
        else:
            jobs.append(tuple(arg.split(":")))
    jobs = jobs or [(case, "plain") for case in models.CASES]
    saved = {}
    for case, style in jobs:
        field = only or (MODELS if style == "model" else ALL)
        results = {who: [] for who in field}
        for i in range(rounds):
            for who in field[i % len(field):] + field[:i % len(field)]:
                results[who].append(run(who, case, style, ms, version))
        print(f"\n{case}, {style}")
        rows = []
        for who, runs in results.items():
            fine = [r for r in runs if not isinstance(r, str)]
            if not fine:
                print(f"  {who:<16}{runs[0]}")
                continue
            median, best = statistics.median(r[2] for r in fine), min(r[1] for r in fine)
            rows.append((median, best, fine[0][0], who))
        for median, best, size, who in sorted(rows):
            print(f"  {who:<16}{median:>10.2f} us   best {best:>10.2f}   {size / median / 1000:>6.2f} GB/s"
                  f"   {median / min(rows)[0]:>5.2f}x")
        saved[f"{case} {style}"] = [{"who": who, "bytes": size, "best_us": best, "median_us": median}
                                    for median, best, size, who in sorted(rows)]
    if save:
        save.write_text(json.dumps(saved, indent=1) + "\n", encoding="utf-8", newline="\n")


main()
