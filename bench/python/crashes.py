"""Values that end the whole process in some libraries, and some that come out wrong.

Usage: python -I bench/python/crashes.py [LIBRARY...]

Each case runs in a process of its own. LIBRARY is orjson, boltjson or any other name in contenders.py.
"""
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

START = """
import dataclasses, datetime, enum, sys
sys.path.append({bench!r})
import contenders
dumps = contenders.get({who!r})[1]
"""

# What it is, the code, and what would be right. If there is nothing, anything is fine that does not end the process.
CASES = {
    "an enum whose value is the enum itself": ("""
class Color(enum.Enum):
    RED = 1
    @property
    def value(self):
        return self
print(dumps(Color.RED).decode())""", ()),
    "an enum whose value raises an error": ("""
class Color(enum.Enum):
    RED = 1
    @property
    def value(self):
        raise ValueError("no")
print(dumps(Color.RED).decode())""", ()),
    "a dataclass with slots, one of them deleted": ("""
@dataclasses.dataclass(slots=True)
class Point:
    x: int
    y: int
point = Point(1, 2)
del point.x
print(dumps(point).decode())""", ()),
    "a time zone that raises an error": ("""
class Zone(datetime.tzinfo):
    def utcoffset(self, when):
        raise ValueError("no")
print(dumps(datetime.datetime(2026, 1, 1, tzinfo=Zone())).decode())""", ()),
    "the year 1 in a zone of pytz": ("""
import pytz
print(dumps(datetime.datetime(1, 1, 1, tzinfo=pytz.timezone("Asia/Shanghai"))).decode())""", ()),
    "a time with 48,725 microseconds": ("""
print(dumps(datetime.time(1, 2, 3, 48725)).decode())""", ('"01:02:03.048725"',)),
    "a zone 59 minutes and 40 seconds ahead": ("""
zone = datetime.timezone(datetime.timedelta(minutes=59, seconds=40))
print(dumps(datetime.datetime(2026, 1, 1, tzinfo=zone)).decode())""", ('"2026-01-01T00:00:00+01:00"',)),
    "a zone 20 seconds behind": ("""
zone = datetime.timezone(datetime.timedelta(seconds=-20))
print(dumps(datetime.datetime(2026, 1, 1, tzinfo=zone)).decode())""",
                                 ('"2026-01-01T00:00:00+00:00"', '"2026-01-01T00:00:00Z"')),
}


def run(who, code, right):
    code = START.format(bench=str(ROOT / "bench/python"), who=who) + code
    done = subprocess.run([sys.executable, "-I", "-"], input=code, capture_output=True, text=True, encoding="utf-8",
                          errors="backslashreplace", timeout=60)
    if done.returncode not in (0, 1):
        return "ENDS THE PROCESS", f"code {done.returncode & 0xFFFFFFFF:#x}"
    if done.returncode:
        return "error", done.stderr.strip().splitlines()[-1]
    text = done.stdout.strip()
    return "ok" if not right or text in right else "WRONG", text


def main():
    for title, (code, right) in CASES.items():
        print(title)
        for who in sys.argv[1:] or ["orjson", "boltjson"]:
            result, text = run(who, code, right)
            print(f"    {who:14} {result:17} {text[:90]}")


if __name__ == "__main__":
    main()
