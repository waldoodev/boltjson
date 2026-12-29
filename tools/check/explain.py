"""Runs a command on GitHub, and if it fails, puts the reason on the page of the run.

Usage: python tools/check/explain.py COMMAND [ARGUMENT ...]

The logs are only for people who are logged in, and they are long. These notes are for everybody. GitHub takes up to ten of
them from a step and cuts them if they are long. So the first one names all tests that have failed and has the end of the
output. The others show what went wrong, but not more than twice for the same test.
"""
import collections
import re
import subprocess
import sys

NOTES, LENGTH, LINE, TIMES = 9, 3500, 240, 2
# What pytest and cargo say about each test in the end. Then where the part about it starts, and what comes after such a part.
FAILED = re.compile(r"^(?:FAILED|ERROR) \S+?::(\w+)|^test (\S+) .*\.\.\. FAILED", re.MULTILINE)
PART = re.compile(r"^(?:_+ (?:ERROR at \w+ of )?(\w+).* _+|---- (\S+) stdout ----)$", re.MULTILINE)
END = re.compile(r"^(_+ .* _+|=+ .* =+|---- .* ----|failures:)$", re.MULTILINE)
# If this is not about tests, then something that went wrong starts like this.
FAILURE = re.compile(r"^(error(\[\w+\])?:|.*(panicked at|SUMMARY: ))", re.MULTILINE)


def note(title, text):
    text = text.replace("%", "%25").replace("\n", "%0A")
    print(f"::error title={title}::{text}", flush=True)


def shortened(part):
    """The first lines, and the first ones about the error itself. In what pytest says, these have an `E` at the start."""
    lines = [line[:LINE] for line in part.splitlines() if line.strip()]
    about = [line for line in lines if line.startswith("E ")]
    return "\n".join([line for line in lines if line not in about][:10] + about[:8]) + "\n"


def reasons(text):
    """What went wrong with each test, or all lines from the first error on."""
    seen = collections.Counter()
    for start in PART.finditer(text):
        name = start[1] or start[2]
        seen[name] += 1
        if seen[name] <= TIMES:
            end = END.search(text, start.end())
            yield shortened(text[start.start():end.start() if end else len(text)])
    if not seen and (first := FAILURE.search(text)):
        yield from (line[:LINE] + "\n" for line in text[first.start():].splitlines())


def explain(text):
    names = collections.Counter(one or other for one, other in FAILED.findall(text))
    names = ", ".join(f"{name} ({count} times)" if count > 1 else name for name, count in names.most_common())[:LENGTH - 1000]
    note("How it ended", f"{names}\n\n{text[len(names) - LENGTH:]}".strip())
    notes = [""]
    for reason in reasons(text):
        if len(notes[-1]) + len(reason) > LENGTH:
            notes.append("")
        notes[-1] += reason[:LENGTH]
    for number, reason in enumerate(filter(None, notes[:NOTES - 1]), 1):
        note(f"What failed, part {number} of {len(notes)}", reason)


def main():
    lines = []
    with subprocess.Popen(sys.argv[1:], stdout=subprocess.PIPE, stderr=subprocess.STDOUT) as process:
        for line in process.stdout:
            sys.stdout.buffer.write(line)
            sys.stdout.buffer.flush()
            lines.append(line)
    if process.returncode:
        text = re.sub(r"\x1b\[[0-9;]*m|\r", "", b"".join(lines).decode("utf-8", "replace"))
        # What ends up in a note has to fit into the encoding of the output, and that one is an old one on Windows.
        explain(text.encode("ascii", "backslashreplace").decode())
    return process.returncode


if __name__ == "__main__":
    # A signal has a negative number, and that would be fine for a shell.
    sys.exit(min(abs(main()), 255))
