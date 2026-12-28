"""Runs a command on GitHub, and if it fails, puts the reason on the page of the run.

Usage: python tools/check/explain.py COMMAND [ARGUMENT ...]

The logs are only for people who are logged in, and they are long. These notes are for everybody. GitHub takes up to ten of
them from a step, so the first one has the end of the output, and the others have what comes after the first failure.
"""
import re
import subprocess
import sys

NOTES, LENGTH = 9, 3500
# The first two are how pytest and cargo start with what went wrong.
FAILURE = re.compile(r"^(=+ (FAILURES|ERRORS) =+|failures:|error(\[\w+\])?:|.*(panicked at|SUMMARY: ))", re.MULTILINE)


def note(title, text):
    text = text.replace("%", "%25").replace("\r", "").replace("\n", "%0A")
    print(f"::error title={title}::{text}", flush=True)


def main():
    lines = []
    with subprocess.Popen(sys.argv[1:], stdout=subprocess.PIPE, stderr=subprocess.STDOUT) as process:
        for line in process.stdout:
            sys.stdout.buffer.write(line)
            sys.stdout.buffer.flush()
            lines.append(line)
    if process.returncode:
        text = re.sub(r"\x1b\[[0-9;]*m", "", b"".join(lines).decode("utf-8", "replace"))
        # What ends up in a note has to fit into the encoding of the output, and that one is an old one on Windows.
        text = text.encode("ascii", "backslashreplace").decode()
        note("How it ended", text[-LENGTH:])
        found = FAILURE.search(text)
        rest = text[found.start():-LENGTH] if found else ""
        for n in range(min(NOTES - 1, -(-len(rest) // LENGTH))):
            note(f"What failed, part {n + 1}", rest[n * LENGTH:][:LENGTH])
    return process.returncode


if __name__ == "__main__":
    # A signal has a negative number, and that would be fine for a shell.
    sys.exit(min(abs(main()), 255))
