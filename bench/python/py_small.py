"""Times very small documents, where the work around the reading and writing counts most.

Usage: python -I bench/python/py_small.py [--only NAME,NAME] [--rounds N] [--save FILE]

NAME is a kept build or any name in contenders.py. Each of them runs in a process of its own, several times in turns.
The numbers are nanoseconds, and the middle one of all processes counts.
"""
import json
import statistics
import sys
import timeit
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path += [str(ROOT / "bench"), str(ROOT / "bench/python")]
import contenders  # noqa: E402
import machine  # noqa: E402

DOCUMENTS = {
    "null": None,
    "number": 12345,
    "short text": "hello world",
    "empty dict": {},
    "message": {"message": "Hello, World!"},
    "answer": {"id": 17, "name": "Ann", "ok": True, "score": 0.75, "tags": ["a", "b"], "next": None},
    "chat": {"model": "some-model", "messages": [
        {"role": "system", "content": "You are a helpful assistant."},
        {"role": "user", "content": "What is the capital of France?"},
        {"role": "assistant", "content": "The capital of France is Paris.\nAnything else?"},
        {"role": "user", "content": "Tell me \"more\" about it, please."}],
        "temperature": 0.7, "max_tokens": 1024, "stream": False},
    "people": [{"id": i, "name": f"Person {i}", "email": f"person{i}@example.com", "age": 20 + i % 50,
                "active": i % 3 != 0} for i in range(20)],
}


def child(name):
    for work, title in zip(contenders.get(name), ("loads", "dumps")):
        for what, value in DOCUMENTS.items():
            text = json.dumps(value, separators=(",", ":")).encode()
            timer = timeit.Timer("work(given)", globals={"work": work, "given": text if title == "loads" else value})
            count = max(1, int(0.004 / max(timer.timeit(1000) / 1000, 1e-8)))
            times = [timer.timeit(count) / count * 1e9 for _ in range(41)]
            print(f"{title} {what}\t{len(text)}\t{statistics.median(times)}")


def main():
    args, rounds, save = sys.argv[1:], 5, None
    names = ["boltjson", "orjson", "fastsimdjson", "ssrjson", "msgspec", "json"]
    if args and args[0] == "--child":
        return child(args[1])
    while args:
        arg = args.pop(0)
        if arg == "--only":
            names = args.pop(0).split(",")
        elif arg == "--rounds":
            rounds = int(args.pop(0))
        elif arg == "--save":
            save = Path(args.pop(0))
    found, sizes = {}, {}
    for i in range(rounds):
        for name in names[i % len(names):] + names[:i % len(names)]:
            for line in machine.output([sys.executable, "-I", __file__, "--child", name]).splitlines():
                what, size, time = line.split("\t")
                sizes[what] = int(size)
                found.setdefault(what, {}).setdefault(name, []).append(float(time))
    print(f"{'ns, middle of all':22}" + "".join(f"{name:>14}" for name in names))
    results = {}
    for what, times in found.items():
        middle = {name: statistics.median(times[name]) for name in names}
        results[what] = {"bytes": sizes[what], "ns": middle}
        print(f"{what:22}" + "".join(f"{time:14.1f}" for time in middle.values()))
    if save:
        save.write_text(json.dumps(results, indent=1) + "\n", encoding="utf-8", newline="\n")


main()
