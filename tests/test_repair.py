"""`loads(..., repair=True)` and `repair(...)`.

What the repair does with all kinds of mistakes is tested in Rust, see crates/core/tests. This is about what Python
adds to it.
"""
import gc
import json
import random
import sys

import boltjson
import pytest

from things import ROUNDS, SEED, document

BROKEN = [
    ('{"a": 1', {"a": 1}),
    ("{'a': 1, 'b': None}", {"a": 1, "b": None}),
    ("[1, 2,", [1, 2]),
    ('Sure!\n```json\n{"a": [true]}\n```\nMore?', {"a": [True]}),
    ('{"a": "say "hi" to her", "b": 2}', {"a": 'say "hi" to her', "b": 2}),
    ('{"żółw": "名 😀', {"żółw": "名 😀"}),
    ('{"a": 1}\n{"b": 2}', [{"a": 1}, {"b": 2}]),
    ('{"a": 123456789012345678901234567890', {"a": 123456789012345678901234567890}),
]


def repaired(data):
    return boltjson.loads(data, repair=True)


@pytest.mark.parametrize("kind", [str.encode, lambda text: bytearray(text.encode()), lambda text: memoryview(text.encode()),
                                  str])
@pytest.mark.parametrize("text, right", BROKEN)
def test_broken_documents(text, right, kind):
    data = kind(text)
    with pytest.raises(boltjson.JSONDecodeError):
        boltjson.loads(data)
    with pytest.raises(boltjson.JSONDecodeError):
        boltjson.loads(data, repair=False)
    assert repaired(data) == right
    new = boltjson.repair(data)
    assert type(new) is str
    assert json.loads(new) == right


def test_valid_documents_stay_as_they_are():
    rng = random.Random(SEED)
    for _ in range(300 * ROUNDS):
        text = document(rng)
        assert boltjson.repair(text) == text
        assert boltjson.repair(text.encode()) == text
        assert repr(repaired(text)) == repr(boltjson.loads(text))


def test_random_damage():
    rng = random.Random(SEED)
    for _ in range(1000 * ROUNDS):
        text = document(rng)
        for _ in range(rng.randint(1, 3)):
            place = rng.randrange(len(text) + 1)
            text = text[:place] + rng.choice(["", "", '"', "'", ",", "}", "]", "{", "[", ":", "\\"]) + text[place + 1:]
        try:
            new = boltjson.repair(text)
        except boltjson.JSONDecodeError as error:
            assert error.msg == "there is no JSON in this text"
            continue
        # The module of Python agrees that this is valid.
        assert repr(repaired(text)) == repr(json.loads(new)), text
        assert boltjson.repair(new) == new


def test_text_that_is_not_utf8():
    # It ends in the middle of a character.
    assert repaired(b'{"a": "z\xc5') == {"a": "z"}
    assert repaired(b'{"a": "z\xf0\x9f\x98') == {"a": "z"}
    # There are bytes that mean nothing, or something in another encoding.
    assert repaired(b'{"a": "z\xc5"}') == {"a": "z\ufffd"}
    assert repaired(b'{"a": "\xff\xfez"}') == {"a": "\ufffd\ufffdz"}
    assert repaired(b'{"a": "z\xff') == {"a": "z\ufffd"}
    assert repaired(b'["\xff", "z\xc5') == ["\ufffd", "z"]
    assert boltjson.repair(b'{"a": "caf\xe9"}') == '{"a": "caf\ufffd"}'
    with pytest.raises(boltjson.JSONDecodeError):
        boltjson.loads(b'{"a": "z\xc5"}')


def test_line_breaks_at_the_end():
    """A file ends with a line break, also if the document in it was cut off. It must not change anything."""
    rng = random.Random(SEED)
    for _ in range(300 * ROUNDS):
        text = document(rng)
        text = text[:rng.randrange(len(text) + 1)]
        for end in ("\n", "\r\n", "\n\n", "\n  "):
            for data, longer in [(text, text + end), (text.encode(), (text + end).encode())]:
                try:
                    new = boltjson.repair(data)
                except boltjson.JSONDecodeError as error:
                    assert error.msg == "there is no JSON in this text"
                    continue
                # Valid documents stay as they are, and that includes the space around them.
                assert boltjson.repair(longer).rstrip() == new.rstrip(), text
                assert repr(repaired(longer)) == repr(repaired(data)), text
    assert repaired(b'{"a": "z\xc5\n') == {"a": "z"}
    assert repaired(b'{"a": "\xff", "b": "z\xf0\x9f\r\n') == {"a": "\ufffd", "b": "z"}
    assert repaired('{"a": "one\ntwo\n') == {"a": "one\ntwo"}
    assert repaired('{"a": "one\n\n"}\n') == {"a": "one\n\n"}


def test_halves_of_characters():
    with pytest.raises(boltjson.JSONDecodeError):
        boltjson.loads('["\ud83d\ude00"]')
    assert repaired('["\ud83d\ude00"]') == ["😀"]
    assert repaired('["a\ud83d", "\ude00b"]') == ["a\ufffd", "\ufffdb"]
    assert boltjson.repair('["\ud83d\ude00", "\ud83d"') == '["😀", "\ufffd"]'


@pytest.mark.parametrize("job", [repaired, boltjson.repair])
@pytest.mark.parametrize("text", ["", " ", "no JSON here", "}", b"", b"\xff"])
def test_there_is_no_json(text, job):
    with pytest.raises(boltjson.JSONDecodeError) as info:
        job(text)
    assert info.value.msg == "there is no JSON in this text"
    assert info.value.pos == 0
    assert isinstance(info.value, ValueError)


def test_too_deep():
    for count in (1025, 5000, 200_000):
        with pytest.raises(boltjson.JSONDecodeError):
            repaired("[" * count)
        with pytest.raises(boltjson.JSONDecodeError):
            boltjson.repair('{"a":' * count)
    lists = repaired("[" * 1024)
    for _ in range(1023):
        (lists,) = lists
    assert lists == []


@pytest.mark.parametrize("row", [",]", ",}", "],", ",\n]", "},"])
def test_long_rows_of_brackets(row):
    """These once took a bit more of the stack for each bracket, until there was nothing left and Python was gone."""
    assert repaired('{"a": "b"' + row * 500_000) == {"a": "b"}


@pytest.mark.parametrize("job", [repaired, boltjson.repair])
@pytest.mark.parametrize("data", [None, 1, 1.5, [], {}, object()])
def test_other_types(data, job):
    with pytest.raises(boltjson.JSONDecodeError, match="the input must be bytes, bytearray, memoryview or str"):
        job(data)


def test_arguments():
    for job in (lambda: boltjson.loads("[", True), lambda: boltjson.loads("[", repairs=True), lambda: boltjson.repair(),
                lambda: boltjson.repair("[", repair=True), lambda: boltjson.repair(data="[")):
        with pytest.raises(TypeError):
            job()


def test_numbers_that_python_does_not_read():
    # There is a limit of 4300 digits.
    text = "[" + "1" * 5000
    with pytest.raises(boltjson.JSONDecodeError):
        repaired(text)
    assert boltjson.repair(text) == text + "]"
    # No float is that large.
    assert boltjson.repair("[1e999]") == '["1e999"]'
    assert repaired(b"[1e999]") == ["1e999"]


def test_large_documents():
    rows = [{"id": i, "name": f"name {i}", "tags": ["a", "b"], "price": i / 8} for i in range(20_000)]
    text = json.dumps(rows)
    assert repaired(text[:-1]) == rows
    assert repaired(text.replace('"tags": ["a", "b"]', "tags: ['a', 'b',]")) == rows
    assert repaired(f"Here it is:\n\n{text}\n\nIs this right?") == rows
    assert boltjson.repair(text[:-1]) == text


def test_memory_is_given_back():
    text = '{"a": "żółw", \'b\': ["\ud83d", 1.5, ' * 3
    objects = [None, True, "a", 1, 1.5]
    # Otherwise, what other tests have left behind could be collected in between.
    gc.collect()
    before = [sys.getrefcount(thing) for thing in objects]
    for _ in range(2000):
        repaired(text)
        boltjson.repair(text)
    gc.collect()
    assert all(abs(sys.getrefcount(thing) - count) < 50 for thing, count in zip(objects, before))
