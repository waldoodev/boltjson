"""Makes 20 variants of each document, so that nobody can learn one by heart.

The items of the longest lists come in another order, and every text and number that is not
one of a few usual ones for its member is another one of the same length and kind. What
repeats inside of a document still does.

Usage: python -I tools/speed/make_varied.py [FILE ...]
"""
import json
import random
import sys
from collections import Counter, defaultdict
from pathlib import Path

DATA = Path(__file__).resolve().parents[2] / "bench/data"
COUNT = 20


def other_text(text, dice):
    """Another text whose characters are of the same kinds."""
    out = []
    for c in text:
        if "0" <= c <= "9":
            c = dice.choice("0123456789")
        elif "a" <= c <= "z":
            c = dice.choice("abcdefghijklmnopqrstuvwxyz")
        elif "A" <= c <= "Z":
            c = dice.choice("ABCDEFGHIJKLMNOPQRSTUVWXYZ")
        elif "\u3041" <= c <= "\u3096":
            c = chr(dice.randint(0x3041, 0x3096))
        elif "\u30a1" <= c <= "\u30fa":
            c = chr(dice.randint(0x30A1, 0x30FA))
        elif "\u4e00" <= c <= "\u9fa0":
            c = chr(dice.randint(0x4E00, 0x9FA0))
        out.append(c)
    return "".join(out)


def other_number(number, dice):
    text = repr(number)
    digits = [i for i, c in enumerate(text) if c.isdigit()]
    # The first digit stays, and so do exponents.
    stop = text.find("e") if "e" in text else len(text)
    out = list(text)
    for i in digits[1:]:
        if i < stop:
            out[i] = dice.choice("0123456789")
    if isinstance(number, float) and out[stop - 1] == "0":
        out[stop - 1] = "7"
    return type(number)("".join(out))


def look(value, name, seen, lists):
    """Collects the values of all members, and the lists."""
    if isinstance(value, dict):
        for k, v in value.items():
            look(v, k, seen, lists)
    elif isinstance(value, list):
        lists.append(value)
        for v in value:
            look(v, name + "[]", seen, lists)
    else:
        seen[name][repr(value)] += 1


def vary(value, name, usual, known, dice):
    if isinstance(value, dict):
        return {k: vary(v, k, usual, known, dice) for k, v in value.items()}
    if isinstance(value, list):
        return [vary(v, name + "[]", usual, known, dice) for v in value]
    if value is None or isinstance(value, bool) or (name, repr(value)) in usual:
        return value
    key = repr(value)
    if key not in known:
        change = other_text if isinstance(value, str) else other_number
        known[key] = change(value, dice)
    return known[key]


def styles():
    yield {"separators": (",", ":")}
    yield {}
    for indent in (1, 2, 4):
        yield {"indent": indent}
        yield {"indent": indent, "separators": (",", " : ")}


def main():
    for file in sys.argv[1:] or ["twitter", "citm_catalog", "github_events", "canada", "vectors"]:
        text = (DATA / f"{file}.json").read_text(encoding="utf-8")
        document = json.loads(text)
        # Write it as it was written, or at least with about as many spaces.
        style = min(styles(), key=lambda s: abs(len(json.dumps(document, ensure_ascii=False, **s)) - len(text)))
        seen, lists = defaultdict(Counter), []
        look(document, "", seen, lists)
        usual = {(name, value) for name, values in seen.items() for value, n in values.items()
                 if n >= 4 or len(value) <= 3 or len(values) <= sum(values.values()) / 8}
        longest = max(lists, key=lambda l: len(l) * isinstance(l[0], (dict, list)) if l else 0)
        out = DATA / "varied" / file
        out.mkdir(parents=True, exist_ok=True)
        size = 0
        for i in range(COUNT):
            dice = random.Random(i)
            dice.shuffle(longest)
            varied = json.dumps(vary(document, "", usual, {}, dice), ensure_ascii=False, **style)
            (out / f"{i:02}.json").write_text(varied, encoding="utf-8", newline="\n")
            size += len(varied.encode())
        print(f"{file}: {COUNT} variants, {size // COUNT} bytes each (it has {len(text.encode())}), "
              f"{len(longest)} items in another order")


main()
