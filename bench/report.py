"""Draws the charts in docs/ and fills in the tables of docs/benchmarks.md and of both READMEs.

Usage: python bench/report.py            (or --check: only says if something is out of date)

All numbers come from bench/results, which race.py and py_race.py write with --save, and from_github.py for other
computers. A table goes between `<!-- NAME -->` and `<!-- /NAME -->`, and so do the numbers inside of a sentence.
"""
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RESULTS = ROOT / "bench" / "results"
OURS = "boltjson"
NAMES = {"json": "json (standard library)", "Serde": "Serde (serde_json)", "rapidjson": "python-rapidjson",
         "nlohmann": "nlohmann/json"}

LIGHT = {"surface": "#ffffff", "edge": "#d9d9d9", "text": "#191919", "quiet": "#666666",
         "ours": "#257de0", "others": "#8a8a8a", "base": "#c2c2c2"}
DARK = {"surface": "#0d1117", "edge": "#30363d", "text": "#efefef", "quiet": "#9c9c9c",
        "ours": "#338ced", "others": "#868686", "base": "#474747"}
FONT = "-apple-system, BlinkMacSystemFont, 'Segoe UI', Helvetica, Arial, sans-serif"


def results(name):
    return json.loads((RESULTS / f"{name}.json").read_text(encoding="utf-8"))


def times(rows, key="median_us"):
    return {row["who"]: row[key] for row in rows}


def speeds(rows):
    """Bytes per nanosecond are gigabytes per second. Like the charts of simdjson, these are the best runs."""
    return {row["who"]: row["bytes"] / row["best_ns"] for row in rows}


class Drawing:
    """An SVG picture with a card around it."""
    WIDTH, LEFT, RIGHT = 640, 24, 616

    def __init__(self, colors):
        self.colors, self.parts, self.y = colors, [], 0

    def text(self, x, y, words, color="text", size=12.5, weight=400, anchor="start"):
        words = str(words).replace("&", "&amp;").replace("<", "&lt;")
        self.parts.append(f'<text x="{x:g}" y="{y:g}" fill="{self.colors[color]}" font-size="{size}" '
                          f'font-weight="{weight}" text-anchor="{anchor}">{words}</text>')

    def bar(self, x, y, width, height, color):
        """Square where it starts, round where it ends."""
        r = min(4, width)
        self.parts.append(f'<path d="M{x:g},{y:g} h{width - r:.1f} a{r:g},{r:g} 0 0 1 {r:g},{r:g} v{height - 2 * r:g} '
                          f'a{r:g},{r:g} 0 0 1 -{r:g},{r:g} h-{width - r:.1f} z" fill="{self.colors[color]}"/>')

    def head(self, title, under):
        self.text(self.LEFT, 40, title, size=16, weight=600)
        self.text(self.LEFT, 60, under, "quiet", 12)
        self.y = 90

    def panel(self, title, note, values, unit, seconds=None):
        """One bar for each library. With `seconds`, they grow at the same speed, for so long."""
        base, full = 128, 400
        self.text(self.LEFT, self.y, title, size=13, weight=600)
        self.text(self.RIGHT, self.y, note, "quiet", 12, anchor="end")
        top = self.y + 10
        for i, (who, value) in enumerate(values.items()):
            y, width = top + 22 * i, full * value / max(values.values())
            self.bar(base, y, width, 16, "ours" if who == OURS else "others")
            self.text(base + width + 8, y + 12.5, unit(value), weight=600 if who == OURS else 400)
        bottom = top + 22 * len(values) - 6
        if seconds:
            # This covers the bars and moves away.
            self.parts.append(f'<rect class="cover" style="animation-duration:{seconds:.2f}s" x="{base}" y="{top - 2}" '
                              f'width="500" height="{bottom - top + 4}" fill="{self.colors["surface"]}"/>')
        for i, who in enumerate(values):
            self.text(self.LEFT, top + 22 * i + 12.5, who, weight=600 if who == OURS else 400)
        self.parts.append(f'<path d="M{base},{top - 3} V{bottom + 3}" stroke="{self.colors["base"]}"/>')
        self.y = bottom + 34

    def foot(self, *lines):
        self.parts.append(f'<path d="M{self.LEFT},{self.y - 16} H{self.RIGHT}" stroke="{self.colors["edge"]}"/>')
        for line in lines:
            self.text(self.LEFT, self.y + 2, line, "quiet", 11.5)
            self.y += 16

    def done(self, title, words, moves):
        height = round(self.y + 6)
        style = """
<style>
.cover { transform: translateX(512px) }
@media (prefers-reduced-motion: no-preference) {
  .cover { animation: race linear 1s 0.6s both }
}
@keyframes race { from { transform: none } }
</style>""" if moves else ""
        size = f'width="{self.WIDTH}" height="{height}" viewBox="0 0 {self.WIDTH} {height}"'
        return (f'<svg xmlns="http://www.w3.org/2000/svg" {size} font-family="{FONT}" role="img">\n'
                f"<title>{title}</title>\n<desc>{words}</desc>{style}\n"
                f'<rect width="{self.WIDTH}" height="{height}" rx="8" fill="{self.colors["surface"]}"/>\n'
                + "\n".join(self.parts)
                + f'\n<rect x="0.5" y="0.5" width="{self.WIDTH - 1}" height="{height - 1}" rx="8" fill="none" '
                f'stroke="{self.colors["edge"]}"/>\n</svg>\n')


def python_chart(colors):
    loads, dumps = (times(results(f"python_{job}")[f"{job} twitter"]) for job in ("loads", "dumps"))
    shown = [OURS, "fastsimdjson", "ssrjson", "orjson", "jiter", "msgspec"]
    drawing = Drawing(colors)
    drawing.head("The same file, all at the same speed: who is done first?",
                 "Python 3.12, twitter.json (632 KB). Shorter is better.")
    slower = {}
    for title, all_times in (("Reading, loads()", loads), ("Writing, dumps()", dumps)):
        values = dict(sorted(((who, all_times[who]) for who in shown), key=lambda pair: pair[1]))
        # The cover moves a little further than the longest bar.
        whole = max(values.values()) * 512 / 400
        slower[title] = round(3.6e6 / whole / 500) * 500
        drawing.panel(title, f"{all_times['orjson'] / all_times[OURS]:.1f}× faster than orjson", values,
                      lambda time: f"{time:,.0f} µs", whole * slower[title] / 1e6)
    drawing.foot(
        f"Python's own json needs {loads['json']:,.0f} µs to read it and {dumps['json']:,.0f} µs to write it.",
        "In slow motion: reading is drawn {:,} times slower than it is, writing {:,} times.".format(*slower.values()))
    words = "; ".join(f"{job}: " + ", ".join(f"{who} {all_times[who]:,.0f} µs" for who in [*shown, "json"])
                      for job, all_times in (("loads", loads), ("dumps", dumps)))
    return drawing.done("Reading and writing twitter.json in Python", words, True)


def engine_chart(colors):
    engine = results("engine")
    parse, write = speeds(engine["parse"]), speeds(engine["write_reuse"])
    drawing = Drawing(colors)
    drawing.head("twitter.json into Rust or C++ structs, and out again",
                 "Gigabytes per second, best run of each library. Longer is better.")
    for title, values in (("Reading", parse), ("Writing, into a buffer that is used again", write)):
        values = dict(sorted(values.items(), key=lambda pair: -pair[1]))
        note = "{:.1f}× simdjson, {:.1f}× Serde".format(*(values[OURS] / values[who] for who in ("simdjson", "Serde")))
        drawing.panel(title, note, values, lambda speed: f"{speed:.1f}" if speed >= 1 else f"{speed:.2f}")
    drawing.foot("One core of an Intel i5-13600KF, Windows 11. All libraries were built for this processor,",
                 "the C++ ones with GCC 16.2 -O3 -march=native. How it was measured: docs/benchmarks.md")
    words = "; ".join(f"{job}: " + ", ".join(f"{who} {speed:.2f} GB/s" for who, speed in values.items())
                      for job, values in (("reading", parse), ("writing", write)))
    return drawing.done("Reading and writing twitter.json in Rust and C++", words, False)


def table(head, rows, best=min):
    """A table in Markdown with the best number of each row in bold."""
    lines = ["| " + " | ".join(head) + " |", "|---" + "|--:" * (len(head) - 1) + "|"]
    for name, numbers in rows:
        found = [n for n in numbers if n is not None]
        digits = 2 if min(found) < 10 else 1 if min(found) < 100 else 0
        cells = ["-" if n is None else f"**{n:,.{digits}f}**" if n == best(found) else f"{n:,.{digits}f}"
                 for n in numbers]
        lines.append("| " + " | ".join([name, *cells]) + " |")
    return "\n".join(lines)


FILES = {"twitter": "twitter.json, 632 KB", "citm_catalog": "citm_catalog.json, 1.7 MB",
         "github_events": "github_events.json, 65 KB", "mini_twitter": "twitter.json without spaces, 467 KB",
         "canada": "canada.json, 2.3 MB", "vectors": "embeddings, 2.0 MB"}


def python_table(job, shown, all_rows=None):
    all_rows = all_rows or results(f"python_{job}")
    rows = []
    for file, name in FILES.items():
        found = times(all_rows[f"{job} {file}"])
        rows.append((name, [found.get(who) for who in shown]))
    return table(["µs", *shown], rows)


# What the processors in computers.json are called here.
COMPUTERS = {
    "AMD EPYC 7763 64-Core Processor": "AMD EPYC 7763, Linux",
    "AMD EPYC 9V74 80-Core Processor": "AMD EPYC 9V74, Linux",
    "AMD EPYC 9V45 96-Core Processor": "AMD EPYC 9V45, Linux",
    "INTEL(R) XEON(R) PLATINUM 8573C": "Intel Xeon Platinum 8573C, Linux",
    "Intel(R) Xeon(R) 6973P-C": "Intel Xeon 6973P-C, Linux",
    "Intel(R) Xeon(R) 6975P-C": "Intel Xeon 6975P-C, Linux",
    "Neoverse-N2": "ARM Neoverse N2, Linux",
    "Apple M1 (Virtual)": "Apple M1, macOS",
    "AMD EPYC 7763 64-Core Processor (Windows)": "AMD EPYC 7763, Windows",
    "AMD EPYC 9V45 96-Core Processor (Windows)": "AMD EPYC 9V45, Windows",
    "Cobalt 100 (Windows)": "ARM Cobalt 100, Windows",
}


def on_computers(shown, **jobs):
    """One document on all of them."""
    found, rows = results("computers"), []
    for what, job in jobs.items():
        for processor, name in COMPUTERS.items():
            if job in found[processor]["tables"]:
                row = times(found[processor]["tables"][job])
                rows.append((f"{what}, {name}", [row.get(who) for who in shown]))
    return table(["µs", *shown], rows)


def each_computer():
    """All files on each of them, to unfold."""
    parts = []
    for processor, name in COMPUTERS.items():
        found = results("computers")[processor]["tables"]
        parts += ["<details>", f"<summary>{name}</summary>", "Reading, in µs:", python_table("loads", FEW, found), "Writing, in µs:", python_table("dumps", FEW, found), "</details>"]
    return "\n\n".join(parts)


def others_ahead():
    """All cases in which another library was the fastest one there, and by how much."""
    cases = []
    for processor, name in COMPUTERS.items():
        found = results("computers")[processor]["tables"]
        for job, what in ("loads", "reading"), ("dumps", "writing"):
            for file, title in FILES.items():
                all_times = times(found[f"{job} {file}"])
                ahead = all_times[OURS] / min(all_times.values())
                if ahead > 1:
                    cases.append((ahead, f"{what} {title.split(',')[0]}, {name}", all_times))
    return sorted(cases, key=lambda case: -case[0])


def ahead_table():
    shown = [*FEW[:-1], "jiter"]
    return table(["µs", *shown], [(name, [all_times.get(who) for who in shown]) for _, name, all_times in others_ahead()])


def against_orjson(job):
    """How many times as fast as orjson this is on all of these computers, from the smallest difference to the largest one."""
    rows = [results(f"python_{job}")[f"{job} twitter"], *(results("computers")[processor]["tables"][f"{job} twitter"] for processor in COMPUTERS)]
    found = sorted(times(row)["orjson"] / times(row)[OURS] for row in rows)
    return f"{found[0]:.1f} to {found[-1]:.1f}"


def free_table(job):
    """The same on a Python without the global lock. orjson has no version for it."""
    found, rows = results("python_free"), []
    shown = [OURS, "fastsimdjson", "ssrjson", "msgspec", "jiter", "json"]
    for file, name in FILES.items():
        if f"{job} {file}" in found:
            row = times(found[f"{job} {file}"])
            rows.append((name, [row.get(who) for who in shown]))
    return table(["µs", *shown], rows)


def safe_table():
    """What it costs when `dumps` does not read Python's objects right from memory."""
    found = results("python_safe")
    shown = [OURS, "boltjson-safe", "fastsimdjson", "ssrjson", "orjson"]
    rows = []
    for file, name in FILES.items():
        row = times(found[f"dumps {file}"])
        rows.append((name, [row[who] for who in shown]))
    return table(["µs", OURS, "with `BOLTJSON_SAFE=1`", *shown[2:]], rows)


def everybody(job):
    found = times(results(f"python_{job}")[f"{job} twitter"])
    return sorted(found, key=found.get)


JOBS = {
    "parse": "twitter.json into structs", "parse_borrowed": "the same, strings stay in the text",
    "parse_canada": "canada.json", "parse_vectors": "embeddings (`f32`)", "parse_user": "a user, 62 bytes",
    "parse_borrowed_user": "the same, strings stay in the text", "parse_chat": "a chat request, 348 bytes",
    "parse_borrowed_chat": "the same, strings stay in the text",
    "write_reuse": "twitter.json, the buffer is used again", "write_mixed": "the same, tweets in random order",
    "write": "the same, new memory each time", "write_canada": "canada.json", "write_vectors": "embeddings (`f32`)",
    "write_user": "a user", "write_chat": "a chat request",
}


def engine_table(kind, small):
    engine = results("engine")
    shown = [OURS, "simdjson", "Glaze", "Serde", "sonic-rs"] + ([] if small else ["yyjson", "RapidJSON", "nlohmann"])
    rows = []
    for job, name in JOBS.items():
        if job.startswith(kind) and job.endswith(("_user", "_chat")) == small and job in engine:
            found = times(engine[job], "median_ns")
            rows.append((name, [found[who] / (1 if small else 1000) if who in found else None for who in shown]))
    return table(["ns" if small else "µs", *shown], rows)


FEW = [OURS, "fastsimdjson", "ssrjson", "orjson", "msgspec", "json"]
STYLES = {"dumps_sorted": "names in order", "dumps_indented": "indented", "dumps_both": "both"}


def styles_table(*files):
    """Writing the names in order, or everything on a line of its own."""
    found, rows = results("python_styles"), []
    for file in files:
        for style, name in STYLES.items():
            if f"{style} {file}" in found:
                row = times(found[f"{style} {file}"])
                rows.append((name if len(files) == 1 else f"{file}.json, {name}", [row.get(who) for who in FEW]))
    return table(["µs", *FEW], rows)


# The names in py_types.py have to be short, these don't.
TYPES = {
    "dicts": "dicts, to compare",
    "dataclasses, slots": "dataclasses with `slots`",
    "datetime, from text": "`datetime`, each with a time zone of its own",
    "datetime, Paris": "`datetime` with a `ZoneInfo`",
    "datetime, UTC": "`datetime` in UTC",
    "datetime, +02:00": "`datetime` with +02:00",
    "datetime, no zone": "`datetime` without a time zone",
    "date": "`date`",
    "enum": "enums",
    "enum, of str": "enums that are also a `str`",
    "UUID": "UUIDs",
    "by a function": "objects that go through `default`",
    "numpy, float64": "an array of numpy: `float64`",
    "numpy, float32": "`float32`",
    "numpy, 2 decimals": "`float64`, rounded to two places",
    "numpy, 500 x 2": "`float64`, 500 rows of 2",
    "numpy, int64": "`int64`",
    "numpy, int32 to 255": "`int32`, 0 to 255",
    "numpy, bool": "`bool`",
    "numpy, datetime64": "`datetime64`",
    "numpy, arrays of 3": "1,000 arrays with 3 `float64` each",
    "numpy, float64 alone": "1,000 single `numpy.float64`",
    "numpy, int64 alone": "1,000 single `numpy.int64`",
}


def types_table():
    return table(["µs for 1,000", *FEW], [(TYPES.get(name, name), [row.get(who) for who in FEW])
                                          for name, row in results("python_types").items()])


# What bench/python/models.py reads.
CASES = {"tweets": "twitter.json, 13 of about 90 members of each tweet", "catalog": "citm_catalog.json, all of it",
         "events": "github_events.json, 10 members of each event", "embeddings": "embeddings, all of it",
         "people": "5,000 people with 4 members each, 267 KB", "answer": "an answer, 113 bytes", "account": "a user, 62 bytes"}


def classes_table(file, style, shown):
    """Reading right into classes. `shown` has the title for each library."""
    found, rows = results(file), []
    for case, what in CASES.items():
        row = times(found[f"{case} {style}"])
        rows.append((what, [row.get(who) for who in shown]))
    return table(["µs", *shown.values()], rows)


# What bench/python/py_unions.py reads.
UNIONS = {"one call": "a call of one of 12 tools", "calls": "240 of these calls", "filter 1": "a filter with nothing inside",
          "filter 2": "a filter with 2 levels", "filter 4": "a filter with 4 levels", "filter 8": "a filter with 8 levels", "answer": "an answer or a question, without a tag"}
IN_UNIONS = {"dataclasses": "boltjson, dataclasses", "structs": "msgspec, its own classes", "models": "boltjson, models",
             "pydantic": "Pydantic", "pydantic+tag": "Pydantic, `discriminator`"}


def unions_table():
    """Objects that can be for one of several classes."""
    found, rows = results("python_unions"), []
    for case, what in UNIONS.items():
        row = times(found[case])
        rows.append((f"{what}, {found[case][0]['bytes']:,} bytes", [row.get(who) for who in IN_UNIONS]))
    return table(["µs", *IN_UNIONS.values()], rows)


def in_unions(*shown):
    """What it takes to read a single call of one of 12 tools."""
    found = times(results("python_unions")["one call"])
    return " instead of ".join(f"{found[who]:.2f}" for who in shown)


# What bench/python/py_arrays.py reads.
ARRAYS = {"embeddings": "an answer with 100 embeddings, `float32`", "matrix": "a matrix of 100 × 1,536, `float32`", "points": "20,000 points with 3 numbers, `float64`",
          "tokens": "100,000 ids of tokens, `int64`", "tokens32": "the same as `int32`"}


def arrays_table():
    """Numbers that become arrays of numpy."""
    found = results("python_arrays")
    names = [row["who"] for row in found["embeddings"]]
    return table(["µs", *names], [(what, [times(found[case]).get(who) for who in names]) for case, what in ARRAYS.items()])


def arrays_factor(other):
    """How many times as fast it is, from the worst case to the best."""
    factors = [row[other] / row[OURS] for row in map(times, results("python_arrays").values())]
    return f"{int(min(factors))} to {int(max(factors))}"


def models_factor():
    """How many times longer Pydantic takes for its own models."""
    factors = sorted(row["pydantic"] / row[OURS] for row in map(times, results("python_models").values()))
    return f"{factors[0]:.1f} to {factors[-1]:.1f}"


def stream_long():
    """Following the longest answer with many small values."""
    ms = max((row for row in results("stream") if row["kind"] == "items"), key=lambda row: row["characters"])["ms"]
    return f"{duration(ms[OURS])} instead of {duration(ms['jiter'])} with jiter and {duration(ms['json_repair'])} with json_repair"


def tiny_table(job):
    rows = [(what.removeprefix(f"{job} ") + f", {row['bytes']:,} bytes", [row["ns"].get(who) for who in FEW])
            for what, row in results("python_small").items() if what.startswith(f"{job} ")]
    return table(["ns", *FEW], rows)


def threads_table():
    found, rows = results("python_threads"), []
    for job, speeds_of in found["speeds"].items():
        for who, row in speeds_of.items():
            rows.append((f"{job.split()[0]}, {who}", row))
    head = ["documents per second", *(f"{count} thread{'s' if count > 1 else ''}" for count in found["threads"])]
    lines = ["| " + " | ".join(head) + " |", "|---" + "|--:" * len(found["threads"]) + "|"]
    return "\n".join(lines + [f"| {name} | " + " | ".join(f"{speed:,.0f}" for speed in row) + " |" for name, row in rows])


def shares(name, row):
    """The largest one is the best here."""
    cells = [f"**{100 * share:.1f} %**" if share == max(row) else f"{100 * share:.1f} %" for share in row]
    return f"| {name} | " + " | ".join(cells) + " |"


def repair_table(kinds):
    found = results("repair")
    tools = found["tools"]
    lines = ["| | " + " | ".join(tools) + " |", "|---" + "|--:" * len(tools) + "|"]
    if kinds:
        lines += [shares(kind, [tool["kinds"][kind] for tool in tools.values()]) for kind in tools[OURS]["kinds"]]
        return "\n".join([*lines, shares("all texts", [tool["right"] for tool in tools.values()])])
    lines.append(shares("The original data comes back", [tool["right"] for tool in tools.values()]))
    took = [tool["us"] for tool in tools.values()]
    cells = [f"**{time:.1f} µs**" if time == min(took) else f"{time:.1f} µs" for time in took]
    return "\n".join([*lines, "| Time for one text | " + " | ".join(cells) + " |"])


def real_files_table():
    """How many texts of real files are still the same after an answer with them was repaired. Spaces at the end don't count."""
    found, tools = results("real_files"), [OURS, "json_repair"]
    kinds = {
        "none": "nothing is wrong, there are only words and a code block around it",
        "cut": "the answer stops somewhere in the file",
        "single": "single backslashes where JSON doesn't know them, like `\\d`",
        "raw": "single backslashes everywhere",
        "paths": "single backslashes in the paths of the files",
    }
    lines = ["| | texts | " + " | ".join(tools) + " |", "|---" + "|--:" * (len(tools) + 1) + "|"]
    for kind, says in kinds.items():
        rows = [found[kind][tool] for tool in tools]
        assert len({(row["texts"], row["bytes"]) for row in rows}) == 1, "they did not get the same texts"
        lines.append(shares(f"{says} | {rows[0]['texts']:,}", [1 - (row["changed"] - row["only_spaces"]) / row["texts"] for row in rows]))
    return "\n".join(lines)


def duration(ms):
    """With two or three digits that count, whatever it takes."""
    if ms >= 1000:
        return f"{ms / 1000:,.0f} s" if ms >= 10_000 else f"{ms / 1000:.1f} s"
    return f"{ms:.0f} ms" if ms >= 100 else f"{ms:.1f} ms" if ms >= 1 else f"{ms:.2f} ms"


def stream_table():
    names = {OURS: OURS, "jiter": "jiter", "partial_json_parser": "partial-json-parser", "langchain": "LangChain",
             "json_repair": "json_repair"}
    lines = ["| | " + " | ".join(names.values()) + " |", "|---" + "|--:" * len(names) + "|"]
    kinds = {"items": "many small values", "file": "one long text", "mistake": "with a mistake"}
    for row in results("stream"):
        what = kinds[row["kind"]]
        cells = ["-" if row["ms"].get(who) is None else duration(row["ms"][who]) for who in names]
        lines.append(f"| {row['characters']:,} characters, {what} | **{cells[0]}** | " + " | ".join(cells[1:]) + " |")
    return "\n".join(lines)


def tables():
    return {
        "loads": lambda: python_table("loads", FEW),
        "dumps": lambda: python_table("dumps", FEW),
        "all loads": lambda: python_table("loads", everybody("loads")),
        "all dumps": lambda: python_table("dumps", everybody("dumps")),
        "computers": lambda: on_computers(FEW, reading="loads twitter", writing="dumps twitter"),
        "ahead": ahead_table,
        "each computer": each_computer,
        "styles": lambda: styles_table("twitter"),
        "all styles": lambda: styles_table("twitter", "citm_catalog", "github_events"),
        "safe": safe_table,
        "types": types_table,
        "classes": lambda: classes_table("python_classes", "plain", {
            **{who: who for who in (OURS, "fastsimdjson", "ssrjson", "msgspec")}, "msgspec-struct": "msgspec, its own classes", "pydantic": "Pydantic"}),
        "models": lambda: classes_table("python_models", "model", {
            OURS: OURS, "pydantic": "Pydantic", "orjson+pydantic": "orjson, then Pydantic"}),
        "unions": unions_table,
        "arrays": arrays_table,
        "tiny loads": lambda: tiny_table("loads"),
        "tiny dumps": lambda: tiny_table("dumps"),
        "free loads": lambda: free_table("loads"),
        "free dumps": lambda: free_table("dumps"),
        "threads": threads_table,
        "engine reading": lambda: engine_table("parse", False),
        "engine writing": lambda: engine_table("write", False),
        "engine computers": lambda: on_computers([OURS, "Serde", "sonic-rs"], reading="engine parse", writing="engine write_reuse"),
        "small reading": lambda: engine_table("parse", True),
        "small writing": lambda: engine_table("write", True),
        "repair": lambda: repair_table(False),
        "repair kinds": lambda: repair_table(True),
        "real files": real_files_table,
        "stream": stream_table,
    }


def words():
    """The same for numbers inside of a sentence."""
    return {
        "measured": lambda: {9: "nine", 10: "ten", 11: "eleven", 12: "twelve"}.get(len(COMPUTERS) + 1, str(len(COMPUTERS) + 1)),  # with mine
        "reading": lambda: against_orjson("loads"),
        "writing": lambda: against_orjson("dumps"),
        "ahead by": lambda: f"{100 * others_ahead()[0][0] - 100:.0f} %",
        "tools": lambda: in_unions("models", "pydantic"),
        "tagged": lambda: in_unions("pydantic+tag"),
        "models-pydantic": models_factor,
        "stream-long": stream_long,
        "arrays-orjson": lambda: arrays_factor("orjson"),
        "arrays-pysimdjson": lambda: arrays_factor("pysimdjson"),
    }


def main():
    files = {}
    for name, chart in (("python", python_chart), ("engine", engine_chart)):
        for mode, colors in (("light", LIGHT), ("dark", DARK)):
            files[ROOT / "docs" / f"{name}-{mode}.svg"] = chart(colors)
    for name in ("README.md", "crates/core/README.md", "docs/benchmarks.md", "docs/types.md"):
        path = ROOT / name
        if not path.exists():
            continue
        text = path.read_text(encoding="utf-8")
        for name, make in tables().items():
            place = re.compile(rf"(<!-- {name} -->\n).*?(<!-- /{name} -->)", re.S)
            if place.search(text):
                new = make()
                text = place.sub(lambda found: found[1] + new + "\n" + found[2], text)
        for name, make in words().items():
            place = re.compile(rf"(<!-- {name} -->)[^\n]*?(<!-- /{name} -->)")
            text = place.sub(lambda found: found[1] + make() + found[2], text)
        files[path] = text
    old = [path for path, text in files.items() if not path.exists() or path.read_text(encoding="utf-8") != text]
    for path in old:
        print(path.relative_to(ROOT).as_posix(), "is out of date" if "--check" in sys.argv else "written")
    if "--check" in sys.argv:
        sys.exit(bool(old))
    (ROOT / "docs").mkdir(exist_ok=True)
    for path in old:
        path.write_text(files[path], encoding="utf-8", newline="\n")


main()
