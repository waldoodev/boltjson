"""What `loads` says about documents that are not valid."""
import json
import random

import boltjson
import pytest

from things import ROUNDS, SEED, document


def test_each_beginning_ends_too_early():
    rng = random.Random(SEED)
    for _ in range(50 * ROUNDS):
        text = f"[{document(rng)}]"
        for end in rng.sample(range(1, len(text)), min(100, len(text) - 1)):
            for data in [text[:end], text[:end].encode()]:
                with pytest.raises(boltjson.JSONDecodeError) as caught:
                    boltjson.loads(data)
                error = caught.value
                assert (error.msg, error.pos, error.doc) == ("the text ends too early", end, text[:end])


def test_places_are_the_same_as_in_json():
    # The module of Python gives other reasons, but these mistakes have only one place.
    for text in ['{"a": 1, "b": x}', '["żółw", 名]', '[1, 2,\n 3 4]', '{"a": 1\n\n"b"}', '{"a" 1}', "[1] 2", '["\\x"]',
                 '{"😀": tru}', "[\n\n\n?]"]:
        with pytest.raises(json.JSONDecodeError) as expected:
            json.loads(text)
        for data in [text, text.encode()]:
            with pytest.raises(boltjson.JSONDecodeError) as caught:
                boltjson.loads(data)
            for name in ["doc", "pos", "lineno", "colno"]:
                assert getattr(caught.value, name) == getattr(expected.value, name), (name, text)
