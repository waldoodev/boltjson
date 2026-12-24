"""Puts real files into JSON, writes something around it like language models do, and checks that nothing in them changes.

Usage: python -X utf8 -I tools/real_files.py FOLDER_WITH_BOLTJSON FOLDER ... [--damage KIND] [--seconds N] [--show N]

FOLDER is any folder with source code or other texts. These are the kinds of damage:

    none      There is nothing wrong with the JSON. That is the default.
    cut       It ends in the middle of the text, or right after it.
    single    Backslashes that JSON does not know stand alone, like in "\\d+". Models often do this with code.
    latex     The same with all backslashes, but only parts of files with LaTeX in them.
    paths     The same in sentences with the names of the files.
"""
import argparse
import collections
import json
import os
import random
import re
import sys
import time

TEXTS = set(
    ".py .js .ts .go .c .h .cpp .hpp .rs .java .rb .pl .pm .sh .ps1 .bat .cmd .vim .lua .tcl .md .txt .rst .html .css .xml .yml .yaml .toml .ini .cfg "
    ".conf .mk .cmake .sql .tex .csv .tsv .json .cs .php .swift .kt .m4 .awk .in .am .ac .asm .s .el .r .jl .hs .scala .mjs .cjs".split()
) | {""}
AROUND = [
    "Here is the file:\n\n```json\n{}\n```\n\nIs there anything else?",
    "```json\n{}\n```",
    "Sure! {}",
]
LATEX = re.compile(r"\\(?:frac|alpha|beta|gamma|sigma|lambda|sum|int|sqrt|math[a-z]+|left|cdot|partial|leq?|geq?|infty|pi|mu|in)(?![a-zA-Z])")
SENTENCES = [
    "Open {} first, then look at {}.",
    "{}",
    "The files are:\n{}\n{}",
    "copy {} {}",
    "I changed {}.\n\nNext, I will change {} as well.",
]


def files_in(folders, rng):
    """All texts, mixed, so that any part of them is a fair one."""
    found = []
    for folder in folders:
        for place, _, names in os.walk(folder):
            found += [os.path.join(place, name) for name in names if os.path.splitext(name)[1].lower() in TEXTS]
    rng.shuffle(found)
    return found


def texts_in(path, damage, rng):
    if damage == "paths":
        # Some of them without the first folders.
        path = os.path.normpath(path)
        parts = path.split("\\")
        some = path if rng.random() < 0.6 else "\\".join(parts[rng.randint(1, max(1, len(parts) - 2)):])
        sentence = rng.choice(SENTENCES)
        return [sentence.replace("{}", some)]
    try:
        with open(path, encoding="utf-8", newline="") as file:
            text = file.read(200_000)
    except (OSError, ValueError):
        return []
    if damage == "latex":
        return [part for part in re.split(r"\r?\n(?:[ \t]*\r?\n)+", text) if LATEX.search(part)]
    return [text] if text.strip() else []


def cut(document, text, rng):
    """Leaves the end away. Returns what is there, and what is still there of the text."""
    start = document.index('"content": "') + len('"content": "')
    end = document.rindex('",', 0, document.rindex('"is_new"'))
    if rng.random() < 0.2:
        return document[: end + 1], text
    at = rng.randint(start, end)
    # A half escape at the end is not a character yet, and neither is the first half of a pair.
    whole = re.sub(r"(?<!\\)((?:\\\\)*)\\(?:u[0-9a-f]{0,3})?$", r"\1", document[start:at])
    whole = re.sub(r"(?<!\\)((?:\\\\)*)\\ud[89ab][0-9a-f]{2}(?:\\(?:u[0-9a-f]{0,3})?)?$", r"\1", whole)
    return document[:at], json.loads(f'"{whole}"')


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("boltjson")
    parser.add_argument("folders", nargs="+")
    parser.add_argument("--damage", choices=["none", "cut", "single", "latex", "paths"], default="none")
    parser.add_argument("--seconds", type=float, default=60)
    parser.add_argument("--show", type=int, default=20)
    parser.add_argument("--only", help="show only changes with this in the text around them")
    options = parser.parse_args()
    sys.path.insert(0, options.boltjson)
    import boltjson

    rng, count, size, wrong, kinds = random.Random(5), 0, 0, [], collections.Counter()
    start = time.time()

    def test(path, text):
        nonlocal count, size
        document = json.dumps({"path": os.path.basename(path), "content": text, "is_new": True}, ensure_ascii=rng.random() < 0.5, indent=rng.choice([None, 2]))
        whole = rng.choice(AROUND)
        if options.damage == "cut":
            document, text = cut(document, text, rng)
            whole = whole[: whole.index("{}") + 2]
        elif options.damage != "none":
            # Two of them next to each other can mean anything.
            unknown = r'(?<!\\)\\\\(?!["\\/bfnrtu])' if options.damage == "single" else r'(?<!\\)\\\\(?!["\\/])'
            document, found = re.subn(unknown, r"\\", document)
            if not found:
                return
        whole = whole.replace("{}", document)
        count, size = count + 1, size + len(text)
        try:
            got = boltjson.loads(whole, repair=True)["content"]
        except Exception as error:
            wrong.append((path, f"{type(error).__name__}: {str(error)[:200]}"))
            return
        if got != text:
            at = next((i for i, (a, b) in enumerate(zip(got, text)) if a != b), min(len(got), len(text)))
            slash = text.rfind("\\", 0, at + 2)
            kinds["\\" + text[slash + 1 : slash + 2] if slash > at - 3 else repr(text[at : at + 1])] += 1
            wrong.append((path, f"{got[max(0, at - 30):at + 30]!r} instead of {text[max(0, at - 30):at + 30]!r}"))

    for path in files_in(options.folders, rng):
        if time.time() - start > options.seconds:
            break
        for text in texts_in(path, options.damage, rng):
            test(path, text)
    print(f"{count} texts with {size / 1e6:.1f} MB in {time.time() - start:.0f} s, {len(wrong)} of them changed")
    print("  ".join(f"{kind} {many}" for kind, many in kinds.most_common(40)))
    for path, what in [pair for pair in wrong if options.only is None or options.only in pair[1]][: options.show]:
        print(f"  {path}\n      {what}")


main()
