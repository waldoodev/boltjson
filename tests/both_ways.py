"""Used by test_both_ways.py: writes many random values and says what came out.

Usage: python both_ways.py SEED COUNT [NUMBER]     a line for each value, or all of the one with this number
"""
import hashlib
import random
import sys

import boltjson
from test_objects import members, of_each_kind
from test_styles import turns
from things import outcome, random_options, swap, value, wrap


def make(rng):
    kind = rng.randrange(8)
    if kind == 0:
        # From some depth on, this is done in another way.
        thing = value(rng)
        for _ in range(rng.randrange(25, 45)):
            thing = wrap(rng, thing)
        return thing
    if kind == 1:
        rows = [members(rng) for _ in range(rng.randrange(1, 5))]
        return [rng.choice(list(of_each_kind(rng.choice(rows)))) for _ in range(12)]
    if kind == 2:
        return [{"first": turns(rng), "second": wrap(rng, turns(rng))} for _ in range(rng.randrange(1, 20))]
    if kind == 3:
        # The output goes on in pieces of 8192 bytes.
        return ["x" * rng.randrange(7000, 8192), value(rng), turns(rng), value(rng)]
    return value(rng)


def default(thing):
    return {"class": type(thing).__name__, "values": [1, {"a": "b"}]}


def main():
    seed, count, *number = map(int, sys.argv[1:])
    rng = random.Random(seed)
    for i in range(count):
        thing = swap(make(rng), boltjson)
        options = [None, random_options(rng), random_options(rng)]
        results = [outcome(boltjson.dumps, thing, default, option) for option in options for _ in range(2)]
        if not number:
            print(i, hashlib.sha256(repr(results).encode()).hexdigest())
        elif number == [i]:
            print(options, results)


main()
