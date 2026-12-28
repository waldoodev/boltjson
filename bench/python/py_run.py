"""One contender does one job for a while. py_race.py starts this.

Usage: python -I bench/python/py_run.py WHO JOB FILE MS

JOB is loads, dumps, dumps_sorted, dumps_indented or dumps_both.
FILE is the name of a document, or varied/NAME for many like it. Those are read or written
in turns, and the time is that for one of them.
"""
import json
import statistics
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path += [str(ROOT / "bench"), str(ROOT / "bench/python")]
import contenders  # noqa: E402

# In a process with less than some MB of memory, Windows takes the memory of each long result
# back as soon as it is dropped, and has to hand it out again for the next one, page by page.
# This happens to all contenders, but not each time to all of them, so it would be mere luck
# who wins. Programs that do something besides reading JSON have more memory than that.
OTHER_MEMORY = [bytes(100_000) for _ in range(320)]


def measure(work, each, ms):
    """Returns the best and the median time in us. Each sample takes at least 100 us."""
    clock = time.perf_counter_ns
    count, end = 1, 0
    while True:
        start = clock()
        for _ in range(count):
            for one in each:
                work(one)
        spent = clock() - start
        if spent > 100_000:
            break
        count *= 2
    samples = []
    end = clock() + ms * 1_000_000
    while clock() < end or len(samples) < 5:
        start = clock()
        for _ in range(count):
            for one in each:
                work(one)
        samples.append((clock() - start) / count / len(each) / 1000)
    return min(samples), statistics.median(samples)


def main():
    who, job, file, ms = sys.argv[1:]
    loads, dumps = contenders.get(who)
    place = ROOT / "bench" / "data" / file
    paths = sorted(place.glob("*.json")) if place.is_dir() else [place.with_name(place.name + ".json")]
    each, work = [path.read_bytes() for path in paths], loads
    size = sum(map(len, each)) // len(each)
    if job != "loads":
        style = job.partition("_")[2]
        dumps = contenders.styled(who, style) if style else dumps
        if not dumps:
            sys.exit("cannot do that")
        each, work = [json.loads(text) for text in each], dumps
        size = sum(len(dumps(value)) for value in each) // len(each)
    best, median = measure(work, each, int(ms))
    print(size, best, median)


if __name__ == "__main__":
    main()
