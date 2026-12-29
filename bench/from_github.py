"""Takes the results of the workflow `speed` from GitHub's computers, for bench/results/computers.json.

Usage: python bench/from_github.py RUN               the number at the end of its address
       python bench/from_github.py --tell FILE ...   only in the workflow: these results of the races are for everybody

The logs of a run are only for people who are logged in, but its notes are for everybody. A step can have ten of them, with
up to 4096 characters each. What is already there for the same processor gets replaced.
"""
import json
import platform
import re
import subprocess
import sys
import urllib.request
from pathlib import Path

RESULTS = Path(__file__).resolve().parent / "results" / "computers.json"
API = "https://api.github.com/repos/waldoodev/boltjson"
TITLE, LENGTH = "results", 3800


def processor():
    if sys.platform == "win32":
        import winreg
        place = winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\CentralProcessor\0")
        # The same ones are there with Linux.
        return winreg.QueryValueEx(place, "ProcessorNameString")[0].strip() + " (Windows)"
    command = ["sysctl", "-n", "machdep.cpu.brand_string"] if sys.platform == "darwin" else ["lscpu"]
    text = subprocess.run(command, capture_output=True, text=True, check=True).stdout
    return text.strip() if sys.platform == "darwin" else re.search(r"^Model name: *(.*)$", text, re.MULTILINE)[1]


def tell(files):
    """Prints notes. Each one has some of the tables."""
    if sys.platform == "linux":
        system = platform.freedesktop_os_release()["PRETTY_NAME"]
    else:
        system = f"macOS {platform.mac_ver()[0]}" if sys.platform == "darwin" else f"Windows {platform.release()}"
    about = {"processor": processor(), "system": system, "python": platform.python_version()}
    notes = [{}]
    for file in files:
        for name, rows in json.loads(Path(file).read_text(encoding="utf-8")).items():
            # The race of the engine counts in nanoseconds, and its jobs are only one word.
            name, unit, size = (name, "us", 1) if " " in name else (f"engine {name}", "ns", 1000)
            if not any(row["who"] == "boltjson" for row in rows):
                sys.exit(f"{name}: there is no time for boltjson, so its program has crashed")
            rows = [[row["who"], *(round(row[f"{which}_{unit}"] / size, 3) for which in ("best", "median"))] for row in rows]
            if len(json.dumps({**about, "tables": {**notes[-1], name: rows}})) > LENGTH:
                notes.append({})
            notes[-1][name] = rows
    for tables in notes:
        text = json.dumps({**about, "tables": tables}).replace("%", "%25")
        print(f"::notice title={TITLE}::{text}")


def get(path):
    with urllib.request.urlopen(f"{API}/{path}", timeout=60) as answer:
        return json.load(answer)


def take(run):
    computers = json.loads(RESULTS.read_text(encoding="utf-8"))
    for job in get(f"actions/runs/{run}/jobs")["jobs"]:
        tables = {}
        for note in get(f"check-runs/{job['id']}/annotations?per_page=100"):
            if note["title"] == TITLE:
                about = json.loads(note["message"])
                for name, rows in about.pop("tables").items():
                    tables[name] = [{"who": who, "best_us": best, "median_us": median} for who, best, median in rows]
        if tables:
            processor = about.pop("processor")
            computers[processor] = {**about, "tables": tables}
        print(f"{job['name']}: {len(tables)} tables")
    save(computers)


def save(computers):
    """One line for each table, so that it is easy to see what has changed."""
    parts = []
    for processor, about in sorted(computers.items()):
        tables = ",\n".join(f"  {json.dumps(name)}: {json.dumps(rows)}" for name, rows in about["tables"].items())
        rest = json.dumps({name: value for name, value in about.items() if name != "tables"}).rstrip("}")
        parts.append(f' {json.dumps(processor)}: {rest}, "tables": {{\n{tables}\n }}}}')
    RESULTS.write_text("{\n" + ",\n".join(parts) + "\n}\n", encoding="utf-8", newline="\n")


if sys.argv[1:2] == ["--tell"]:
    tell(sys.argv[2:])
else:
    take(sys.argv[1])
