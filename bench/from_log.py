"""Takes the tables of py_race.py out of the logs of the workflow `speed`, for bench/results/computers.json.

Usage: python -I bench/from_log.py LOG...

A log has one job, with the time at the start of each line, the way GitHub offers it for download. What is already there
for the same processor gets replaced.
"""
import json
import re
import sys
from pathlib import Path

RESULTS = Path(__file__).resolve().parent / "results" / "computers.json"
TIME = re.compile(r"^\ufeff?\d{4}-\d\d-\d\dT[\d:.]+Z ", re.M)
TABLE = re.compile(r"^((?:loads|dumps) \w+)\n((?:  \S+ +[\d.]+ us .*\n)+)", re.M)
ROW = re.compile(r"^  (\S+) +([\d.]+) us +best +([\d.]+)", re.M)


def only(pattern, text):
    """All that is found has to be the same."""
    found = {match.strip() for match in re.findall(pattern, text, re.M)}
    if len(found) != 1:
        sys.exit(f"{pattern} is there as {sorted(found)}")
    return found.pop()


def main():
    computers = json.loads(RESULTS.read_text(encoding="utf-8")) if RESULTS.exists() else {}
    for path in sys.argv[1:]:
        text = TIME.sub("", Path(path).read_text(encoding="utf-8").replace("\r\n", "\n"))
        tables = {}
        # The first table with a name has everybody in it.
        for name, rows in TABLE.findall(text):
            tables.setdefault(name, [{"who": who, "best_us": float(best), "median_us": float(median)}
                                     for who, median, best in ROW.findall(rows)])
        processor = only(r"^(?:Model name:|(?=Apple M))(.*)$", text)
        computers[processor] = {"system": only(r"^Image: (.*)$", text),
                                "python": only(r"^Successfully set up CPython \(([\d.]+t?)\)$", text), "tables": tables}
        print(f"{processor}: {len(tables)} tables")
    RESULTS.write_text(json.dumps(dict(sorted(computers.items())), indent=1) + "\n", encoding="utf-8", newline="\n")


main()
