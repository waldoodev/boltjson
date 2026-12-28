"""How much stack the deepest documents need. Each job gets a new thread, and Windows only gives
a thread the pages of its stack that it has really touched.

Usage: python -I tools/check/py_stack.py [boltjson orjson ...] [--deep N]
"""
import ctypes
import dataclasses
import importlib
import sys
import threading
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "bench" / "out" / "py"))


class Region(ctypes.Structure):
    _fields_ = [("base", ctypes.c_size_t), ("whole", ctypes.c_size_t), ("first", ctypes.c_ulong),
                ("part", ctypes.c_ushort), ("size", ctypes.c_size_t), ("state", ctypes.c_ulong),
                ("protect", ctypes.c_ulong), ("type", ctypes.c_ulong)]


kernel32 = ctypes.WinDLL("kernel32")
kernel32.VirtualQuery.argtypes = [ctypes.c_size_t, ctypes.c_void_p, ctypes.c_size_t]
COMMITTED, GUARD = 0x1000, 0x100


def touched():
    """How many bytes of its stack this thread has touched so far."""
    low, high = ctypes.c_size_t(), ctypes.c_size_t()
    kernel32.GetCurrentThreadStackLimits(ctypes.byref(low), ctypes.byref(high))
    at, region = low.value, Region()
    while at < high.value:
        kernel32.VirtualQuery(at, ctypes.byref(region), ctypes.sizeof(region))
        if region.state == COMMITTED and not region.protect & GUARD:
            return high.value - at
        at = region.base + region.size


@dataclasses.dataclass
class Point:
    x: object


@dataclasses.dataclass
class Slots:
    __slots__ = ["x"]
    x: object


class Other:
    def __init__(self, x):
        self.x = x


KINDS = {
    "lists": lambda x: [x],
    "long lists": lambda x: ["a", x, 1.5],
    "dicts": lambda x: {"a": x},
    "other dicts": lambda x: {"a rather long name that is not remembered " + str(id(x)): x},
    "tuples": lambda x: (x,),
    "dataclasses": Point,
    "slots": Slots,
}


def main():
    args, deep = sys.argv[1:], 1000
    if "--deep" in args:
        i = args.index("--deep")
        deep = int(args[i + 1])
        del args[i:i + 2]
    texts = {
        "lists": b"[" * deep + b"]" * deep,
        "dicts": b'{"a":' * deep + b"1" + b"}" * deep,
        "mixed": b'[1,{"a":"b","c":' * (deep // 2) + b"1" + b"}]" * (deep // 2),
        "broken lists": b"[" * deep,
        "broken dicts": b'{"a":' * deep,
        "far too deep": b"[" * 100000,
    }
    whos = args or ["boltjson", "orjson"]
    print(f"{'':28}" + "".join(f"{who:>12}" for who in whos))
    jobs = [("loads", kind, None) for kind in texts]
    jobs += [("dumps", kind, option) for option in (None, "OPT_SORT_KEYS", "OPT_INDENT_2") for kind in KINDS]
    for job, kind, option in [("loads", "nothing", None)] + jobs:
        line = f"{job} {kind} {(option or '')[4:]:12}"
        for who in whos:
            module, value, result = importlib.import_module(who), 1, []
            if job == "loads":
                value = texts.get(kind, b"1")
            else:
                # There, 254 is the most.
                for _ in range(deep if who == "boltjson" else min(deep, 250)):
                    value = KINDS[kind](value)
            option_number = getattr(module, option) if option else None

            def run():
                before = touched()
                try:
                    module.loads(value) if job == "loads" else module.dumps(value, option=option_number)
                except ValueError:
                    pass
                result.append((before, touched()))

            thread = threading.Thread(target=run)
            thread.start()
            thread.join()
            result = f"{(result[0][1] - result[0][0]) / 1024:.0f} KB" if result else "error"
            line += f"{result:>12}"
        print(f"{line}" if job else "")


main()
