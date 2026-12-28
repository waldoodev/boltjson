"""How long does it take to write or read one value of each kind? In nanoseconds, for each value
in a list with many of them.

Usage: python -I tools/speed/py_items.py [dumps|loads] [NAME...] [--count N] [--only WORD] [--new]
NAME is a kept build or any name in contenders.py. With 2000 values, the objects of Python are not all in the fastest
cache any more. With 50 of them they are. With --new, nobody has written these objects before. That matters for strings
that are not ASCII, because Python can remember their UTF-8.
"""
import ctypes
import json
import random
import statistics
import string
import subprocess
import sys
import time
import uuid
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path += [str(ROOT / "bench"), str(ROOT / "bench/python")]
import contenders  # noqa: E402

COUNT = 2000


def text(rng, length):
    return "".join(rng.choices(string.ascii_letters + " ", k=length))


def words(rng, length, letters):
    """A text like a real one: with spaces, and now and then with a comma."""
    parts, size = [], 0
    while size < length:
        word = "".join(rng.choices(letters, k=rng.randrange(2, 9))) + rng.choice([" ", " ", " ", ", "])
        parts.append(word)
        size += len(word)
    return "".join(parts)[:length]


def lines(rng, length):
    """Some lines of text with quotes in them."""
    parts, size = [], 0
    while size < length:
        line = words(rng, rng.randrange(20, 90), string.ascii_lowercase)
        parts.append(rng.choice([line, line, f'"{line}"', f"- {line}", ""]) + "\n")
        size += len(parts[-1])
    return "".join(parts)[:length]


POLISH = string.ascii_lowercase * 2 + "ąćęłńóśźż"
CHINESE = "的一是不了人我在有他这为之大来以个中上们到说国和地也子时道出而要于就下得可你年生"


def kinds(rng):
    """For each kind of value, what makes one of them."""
    names = [text(rng, 7) for _ in range(20)]
    yield "None", lambda: None
    yield "True or False", lambda: rng.random() < 0.5
    yield "int below 10", lambda: rng.randrange(10)
    yield "int below 256", lambda: rng.randrange(256)
    yield "int, 1 to 9 digits", lambda: rng.randrange(10 ** rng.randrange(1, 10))
    yield "int, 6 digits", lambda: rng.randrange(100000, 1000000)
    yield "int, 18 digits", lambda: rng.randrange(10**17, 10**18)
    yield "float, then str", lambda: [rng.uniform(-100, 100), "a"]
    yield "float with 2 places", lambda: [round(rng.uniform(-100, 100), 2), "a"]
    yield "str, empty", lambda: ""
    for length in (3, 7, 15, 16, 31, 32, 50, 100, 300, 1000):
        yield f"str, {length}", lambda length=length: text(rng, length)
    yield "str, 1 to 30", lambda: text(rng, rng.randrange(1, 31))
    yield "str, 20 with escapes", lambda: text(rng, 9) + "\n" + text(rng, 10)
    yield "str, 20 not ASCII", lambda: text(rng, 9) + "é" + text(rng, 10)
    yield "lines, 100", lambda: lines(rng, 100)
    yield "lines, 1000", lambda: lines(rng, 1000)
    yield "Polish, 30", lambda: words(rng, 30, POLISH)
    yield "Polish, 300", lambda: words(rng, 300, POLISH)
    yield "Chinese, 30", lambda: words(rng, 30, CHINESE)
    yield "Chinese, 300", lambda: words(rng, 300, CHINESE)
    yield "with an emoji, 60", lambda: words(rng, 58, string.ascii_lowercase) + " 😀"
    yield "str, same 7", lambda: names[0]
    yield "[]", lambda: []
    yield "{}", lambda: {}
    yield "[None]", lambda: [None]
    yield "[1, 2]", lambda: [rng.randrange(256), rng.randrange(256)]
    yield "[9 digits, 9 digits]", lambda: [rng.randrange(10**8, 10**9), rng.randrange(10**8, 10**9)]
    yield "{name: None}", lambda: {names[0]: None}
    yield "{name: str 7}", lambda: {names[0]: text(rng, 7)}
    yield "{5 names: int}", lambda: {name: rng.randrange(1000) for name in names[:5]}
    yield "{5 names: 9 digits}", lambda: {name: rng.randrange(10**8, 10**9) for name in names[:5]}
    yield "{5 names: str 7}", lambda: {name: text(rng, 7) for name in names[:5]}
    yield "{20 names: int}", lambda: {name: rng.randrange(1000) for name in names}
    yield "{5 other names: int}", lambda: {text(rng, 7): rng.randrange(1000) for _ in range(5)}
    chinese = ["名字", "年龄", "城市", "电话号码", "标题"]
    yield "{5 Chinese names: int}", lambda: {name: rng.randrange(1000) for name in chinese}
    yield "{5 other Polish names: int}", lambda: {words(rng, 8, POLISH): rng.randrange(1000) for _ in range(5)}


def more_kinds(rng):
    yield "datetime", lambda: datetime.fromtimestamp(rng.randrange(10**9), timezone.utc)
    yield "uuid", lambda: uuid.UUID(int=rng.randrange(2**128))
    yield "tuple of 2 ints", lambda: (rng.randrange(256), rng.randrange(256))


def child(job, name, is_new, count, only):
    COUNT, is_new = int(count), is_new == "True"
    # In a process with hardly any memory, Windows takes that of large results away each time.
    others = [bytes(100_000) for _ in range(320)]
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.GetCurrentProcess.restype = ctypes.c_void_p
    process = ctypes.c_void_p(kernel32.GetCurrentProcess())
    kernel32.SetProcessAffinityMask(process, ctypes.c_size_t(1 << 8))
    kernel32.SetPriorityClass(process, 0x80)
    work = contenders.get(name)[job == "dumps"]
    rng = random.Random(3)
    results = {}
    for title, make in [*kinds(rng), *(more_kinds(rng) if job == "dumps" and not is_new else ())]:
        if only not in title:
            continue
        value = [make() for _ in range(COUNT)]
        if job == "loads":
            value = json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode()
        try:
            work(value)
        except Exception:
            # Not everybody can write everything.
            continue
        times, rounds = [], range(1 if is_new else max(1, 2000 // COUNT))
        source = json.dumps(value) if is_new else None
        for _ in range(80):
            if is_new:
                value = None
                value = json.loads(source)
            start = time.perf_counter_ns()
            for _ in rounds:
                work(value)
            times.append(time.perf_counter_ns() - start)
        results[title] = statistics.median(times) / COUNT / len(rounds)
    del others
    print(json.dumps(results))


def main():
    job, *names = sys.argv[1:]
    is_new = "--new" in names
    names = [name for name in names if name != "--new"]
    options = {"--count": str(COUNT), "--only": ""}
    for option in options:
        if option in names:
            i = names.index(option)
            options[option] = names[i + 1]
            del names[i:i + 2]
    runs = {name: [] for name in names}
    for _ in range(3):
        for name in names:
            args = [sys.executable, "-I", __file__, "--child", job, name, str(is_new), *options.values()]
            runs[name].append(json.loads(subprocess.run(args, capture_output=True, text=True, check=True).stdout))
    print(f"{job + ', nanoseconds':24}", *(f"{name[:12]:>12}" for name in names))
    for title in runs[names[0]][0]:
        times = [min(run.get(title, float("nan")) for run in runs[name]) for name in names]
        others = [x for x in times[1:] if x == x]
        mark = f"  <-- {times[0] / min(others):.2f}x" if others and times[0] > 1.02 * min(others) else ""
        print(f"{title:24}", *(f"{x:12.2f}" for x in times), mark)


if __name__ == "__main__":
    if sys.argv[1] == "--child":
        child(*sys.argv[2:])
    else:
        main()
