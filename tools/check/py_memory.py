"""What happens when there is not enough memory.

Every case runs in a process of its own that only gets a few MB more than it has already. The right
answer is a MemoryError (or that it works), and that the library goes on working after it. The
wrong one is that the process ends.

Usage: python -I tools/check/py_memory.py [boltjson orjson] [--only WHAT] [--python 3.15t]
"""
import argparse
import os
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parents[2] / "bench"
CASES = [
    "loads str", "loads str escaped", "loads str foreign", "loads str foreign escaped", "loads floats", "loads ints",
    "loads lists", "loads dicts", "loads words", "loads names", "loads deep", "loads bytearray",
    "dumps str", "dumps str escaped", "dumps str foreign", "dumps floats", "dumps ints", "dumps lists", "dumps dicts",
    "dumps again", "dumps array", "dumps rows", "dumps turned", "dumps times", "dumps uuids",
    "dumps sorted", "dumps late", "dumps late lists",
    "repair str", "repair str escaped", "repair str foreign", "repair bad utf-8", "repair floats", "repair dicts",
    "repair words", "repair deep",
    "stream str", "stream str escaped", "stream str foreign", "stream floats", "stream lists", "stream dicts",
    "stream names", "stream deep",
]
# Only this library can do these.
OWN = ("repair", "stream")


def limit(more):
    """Lets this process have only so many bytes more than now."""
    import ctypes
    from ctypes import wintypes

    class Basic(ctypes.Structure):
        _fields_ = [("PerProcessUserTimeLimit", ctypes.c_int64), ("PerJobUserTimeLimit", ctypes.c_int64),
                    ("LimitFlags", wintypes.DWORD), ("MinimumWorkingSetSize", ctypes.c_size_t),
                    ("MaximumWorkingSetSize", ctypes.c_size_t), ("ActiveProcessLimit", wintypes.DWORD),
                    ("Affinity", ctypes.c_size_t), ("PriorityClass", wintypes.DWORD), ("SchedulingClass", wintypes.DWORD)]

    class Extended(ctypes.Structure):
        _fields_ = [("Basic", Basic), ("Io", ctypes.c_uint64 * 6), ("ProcessMemoryLimit", ctypes.c_size_t),
                    ("JobMemoryLimit", ctypes.c_size_t), ("PeakProcess", ctypes.c_size_t), ("PeakJob", ctypes.c_size_t)]

    class Counters(ctypes.Structure):
        _fields_ = [("Size", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD), ("Others", ctypes.c_size_t * 8),
                    ("PrivateUsage", ctypes.c_size_t)]

    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    now = Counters(Size=ctypes.sizeof(Counters))
    kernel.K32GetProcessMemoryInfo.argtypes = [wintypes.HANDLE, ctypes.c_void_p, wintypes.DWORD]
    kernel.CreateJobObjectW.restype = wintypes.HANDLE
    kernel.GetCurrentProcess.restype = wintypes.HANDLE
    kernel.SetInformationJobObject.argtypes = [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD]
    kernel.AssignProcessToJobObject.argtypes = [wintypes.HANDLE, wintypes.HANDLE]
    job = kernel.CreateJobObjectW(None, None)
    info = Extended()
    info.Basic.LimitFlags = 0x100  # JOB_OBJECT_LIMIT_PROCESS_MEMORY
    assert kernel.K32GetProcessMemoryInfo(kernel.GetCurrentProcess(), ctypes.byref(now), now.Size), ctypes.get_last_error()
    info.ProcessMemoryLimit = now.PrivateUsage + more
    assert kernel.SetInformationJobObject(job, 9, ctypes.byref(info), ctypes.sizeof(info)), ctypes.get_last_error()
    assert kernel.AssignProcessToJobObject(job, kernel.GetCurrentProcess()), ctypes.get_last_error()


def make(case):
    """A document of about 20 MB, or the value for it."""
    kind = case.split(" ", 1)[1]
    size = 20_000_000
    match kind:
        case "str" | "again" | "bad utf-8" | "bytearray":
            value = "a" * size
        case "str escaped":
            value = "a\n" * (size // 3)
        case "str foreign":
            value = "ł" * (size // 2)
        case "str foreign escaped":
            value = "ł\n" * (size // 4)
        case "floats":
            value = [i + 0.12345678901 for i in range(size // 18)]
        case "ints":
            value = [i + 10**17 for i in range(size // 19)]
        case "lists":
            value = [[] for _ in range(size // 3)]
        case "dicts":
            value = [{"a": i} for i in range(size // 14)]
        case "words":
            value = [None] * (size // 5)
        case "names" | "sorted":
            value = {f"name{i}": None for i in range(size // 17)}
        case "late" | "late lists":
            # Without the global lock, all that comes after the first long value is written somewhere else at first.
            value = {f"name{i}": [i] if kind == "late lists" else None for i in range(size // 17)}
            value = {"first": ["x" * 2000], **value}
        case "deep":
            value = [[[[[["a" * 100] * 10] * 10] * 10] * 10] * 20]
        case "array" | "rows" | "turned" | "times":
            import numpy
            value = numpy.arange(size // 20 * 2) + 0.123
            if kind == "times":
                value = value.astype("i8").view("M8[s]")
            elif kind != "array":
                value = value.reshape(-1, 2) if kind == "rows" else value.reshape(2, -1).T
        case "uuids":
            import uuid
            value = [uuid.UUID(int=i << 90) for i in range(1000)] * (size // 39_000)
    return value


def in_pieces(library, text, repair):
    """Reads a document piece by piece. If there is no memory for a piece, it tries the same one again."""
    # Some characters are cut in two by this.
    size = 131_071
    stream = library.Stream(repair=repair)
    for at in range(0, len(text), size):
        piece = text[at:at + size]
        for chance in range(3):
            try:
                stream.feed(piece)
                break
            except MemoryError:
                if chance == 2:
                    raise
        if at // size % 16 == 0:
            try:
                stream.value
            except MemoryError:
                pass
    for _ in range(3):
        try:
            return stream.close()
        except MemoryError:
            pass
    return stream.close()


def child(name, case, more):
    import json
    library = __import__(name)
    value = make(case)
    is_text = not case.startswith("dumps")
    thing = json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode() if is_text else value
    option = library.OPT_SERIALIZE_NUMPY | (library.OPT_SORT_KEYS if case.endswith("sorted") else 0)
    job = library.loads if is_text else lambda value: library.dumps(value, option=option)
    thing = bytearray(thing) if case.endswith("bytearray") else thing
    if case.startswith("repair"):
        # The last bracket or quote is missing.
        thing = thing[:-1] + b"\xff" if case.endswith("utf-8") else thing[:-1]
        job = lambda text: library.loads(text, repair=True)
    if case.startswith("stream"):
        repair = "dicts" in case or "escaped" in case
        thing = b"```json\n" + thing + b"\n```" if repair else thing
        job = lambda text: in_pieces(library, text, repair)
    # The first document of all needs some memory that is kept for the next ones.
    small = library.dumps(library.loads('{"a":[1,2.5,"b"]}'))
    if case == "dumps again":
        job(value)
    is_same = case.startswith("stream")
    if is_text and not is_same:
        del value
    limit(more * 1_000_000)
    outcomes = []
    for _ in range(3):
        try:
            result = job(thing)
            outcomes.append("works" if not is_same or result == value else "WRONG RESULT")
            del result
        except BaseException as e:
            outcomes.append(type(e).__name__)
    assert library.dumps(library.loads(small)) == small
    print(" ".join(sorted(set(outcomes))))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("names", nargs="*", default=["boltjson", "orjson"])
    parser.add_argument("--only", default="")
    parser.add_argument("--python")
    args = parser.parse_args()
    python, place = sys.executable, HERE / "out/py"
    if args.python:
        python, place = HERE / "tools/python" / args.python / "tools/python.exe", HERE / "out" / f"py_{args.python}"
    env = dict(os.environ, PYTHONPATH=str(place), PYTHONUTF8="1")
    for case in CASES:
        if not case.startswith(args.only):
            continue
        for name in args.names:
            if case.startswith(OWN) and name != "boltjson":
                continue
            cells = []
            # The last one is enough for all of them.
            for more in (2, 8, 16, 24, 32, 48, 64, 96, 160, 1000):
                command = [python, __file__, "--child", name, case, str(more)]
                p = subprocess.run(command, capture_output=True, text=True, env=env)
                cell = p.stdout.strip() if p.returncode == 0 else f"ENDS {p.returncode & 0xFFFFFFFF:#x} {p.stderr.strip().splitlines()[-1][:60] if p.stderr.strip() else ''}"
                cells.append(cell)
            line = [cell for i, cell in enumerate(cells) if i == 0 or cell != cells[i - 1]]
            print(f"{case:26} {name:8} {'  ->  '.join(line)}", flush=True)


if __name__ == "__main__":
    if sys.argv[1:2] == ["--child"]:
        child(sys.argv[2], sys.argv[3], int(sys.argv[4]))
    else:
        main()
