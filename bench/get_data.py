"""Gets the documents for the benchmarks. They end up in bench/data.

Usage: python bench/get_data.py

Four of them come from https://github.com/simdjson/simdjson-data, and they have to be just the ones that the numbers in
docs/benchmarks.md were made with. The others are made here.
"""
import hashlib
import json
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

DATA = Path(__file__).resolve().parent / "data"
SOURCE = "https://raw.githubusercontent.com/simdjson/simdjson-data/master/jsonexamples"
FILES = {
    "twitter.json": "30721e496a8d73cfc50658923c34eb2c0fbe15ee6835005e43ee624d8dedf200",
    "citm_catalog.json": "a73e7a883f6ea8de113dff59702975e60119b4b58d451d518a929f31c92e2059",
    "github_events.json": "c9eebb2cf2d46649059e9d48700919bacb3e8e0fb58452065a1a9de7778fd22e",
    "canada.json": "f83b3b354030d5dd58740c68ac4fecef64cb730a0d12a90362a7f23077f50d78",
}


def download(url, times=5):
    """Now and then, GitHub is busy. Then this waits a little longer each time."""
    for seconds in range(times):
        time.sleep(4 * seconds)
        try:
            with urllib.request.urlopen(url, timeout=60) as answer:
                return answer.read()
        except OSError as error:
            print(url, error)
    sys.exit("it cannot be downloaded")


def get(name, right):
    path = DATA / name
    if path.exists() and hashlib.sha256(path.read_bytes()).hexdigest() == right:
        return print(name, "is there already")
    document = download(f"{SOURCE}/{name}")
    if hashlib.sha256(document).hexdigest() != right:
        sys.exit(f"{name} is not the same document any more, so the numbers could not be compared")
    path.write_bytes(document)
    print(name, len(document))


def main():
    DATA.mkdir(exist_ok=True)
    for name, right in FILES.items():
        get(name, right)
    tweets = json.loads((DATA / "twitter.json").read_bytes())
    text = json.dumps(tweets, ensure_ascii=False, separators=(",", ":"))
    (DATA / "mini_twitter.json").write_text(text, encoding="utf-8", newline="\n")
    print("mini_twitter.json", len(text.encode()))
    # The embeddings, and the small ones for bench/race.py.
    for script in ("make_vectors.py", "make_small.py"):
        subprocess.run([sys.executable, Path(__file__).with_name(script)], check=True)


main()
