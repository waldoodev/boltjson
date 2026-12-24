"""Makes answers with embeddings, as AI services send them.

vectors.json: 100 vectors with 1536 numbers, as short as 32 bits allow, no spaces.
vectors_one.json: only one of them. This fits into the fastest memory of the processor.
vectors_pretty.json: the same for 64 bits, and each number on a line of its own.
"""
import json
import math
import random
import struct
from pathlib import Path

DATA = Path(__file__).resolve().parent / "data"


def narrow(x):
    return struct.unpack("f", struct.pack("f", x))[0]


def shortest(x):
    """The shortest text that is still the same number with 32 bits."""
    for digits in range(1, 10):
        text = f"{x:.{digits}g}"
        if narrow(float(text)) == x:
            return repr(float(text))
    raise ValueError(x)


def answer(vectors, number, inner, outer):
    data = [
        '{"object":"embedding","index":%d,"embedding":[%s]}' % (i, inner + ("," + inner).join(map(number, v)) + outer)
        for i, v in enumerate(vectors)
    ]
    end = '"model":"text-embedding-3-small","usage":{"prompt_tokens":812,"total_tokens":812}}'
    return '{"object":"list","data":[' + ",".join(data) + "]," + end


def main():
    dice = random.Random(1)
    vectors = []
    for _ in range(100):
        v = [dice.gauss(0, 1) for _ in range(1536)]
        length = math.sqrt(sum(x * x for x in v))
        vectors.append([narrow(x / length) for x in v])
    for name, text in [
        ("vectors_one", answer(vectors[:1], shortest, "", "")),
        ("vectors", answer(vectors, shortest, "", "")),
        ("vectors_pretty", answer(vectors, repr, "\n        ", "\n      ")),
    ]:
        json.loads(text)
        (DATA / f"{name}.json").write_text(text, encoding="utf-8", newline="\n")
        print(name, len(text), text[:160].replace("\n", "~"))


main()
