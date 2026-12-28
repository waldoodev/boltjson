"""`loads_info` also says if a text had to be repaired, and if it ended too early."""
import dataclasses
import json

import pytest

import boltjson

WHOLE = {"approved": True, "limit": 50000, "tags": ["a", {"b": None}], "note": "a \\ \"text\" with [brackets}"}


@pytest.mark.parametrize("text", [json.dumps(WHOLE), json.dumps(WHOLE, indent=2) + "\n", "5", ' "a"', "null", "[]"])
def test_valid_documents(text):
    for data in text, text.encode(), bytearray(text.encode()), memoryview(text.encode()):
        assert boltjson.loads_info(data) == (json.loads(text), False, False)


@pytest.mark.parametrize("text, value", [
    ("{'a': 1}", {"a": 1}), ('{"a": 1,}', {"a": 1}), ('Here it is: {"a": 1} Done.', {"a": 1}), ('```json\n{"a": [1, 2,]}\n```', {"a": [1, 2]}),
    ('{"a": 1}\n{"a": 2}', [{"a": 1}, {"a": 2}]), ('<think>{"a": [</think>{"a": 1}', {"a": 1}), ("None", None), ('```\n"a"\n```', "a"),
    # There is no bracket at the start either, so this says nothing about the end.
    ('"a": 1, "b": 2', {"a": 1, "b": 2}), ('"a": 1}', {"a": 1}), ('{"a": "x}', {"a": "x"}), ('{\\"a\\": 1}', {"a": 1}),
])
def test_mistakes(text, value):
    assert boltjson.loads_info(text) == (value, True, False)


@pytest.mark.parametrize("text, value", [
    ('{"approved": true, "limit": 5000', {"approved": True, "limit": 5000}), ('{"a": 1', {"a": 1}), ('{"a": 1, "b', {"a": 1}), ('{"a": 1, "b":', {"a": 1}),
    ('{"a": "tex', {"a": "tex"}), ('[1, 2', [1, 2]), ('[[1], [2]', [[1], [2]]), ('Here it is:\n```json\n{"a": [1, 2', {"a": [1, 2]}), ('"tex', "tex"),
    ('```json\n{"a": {"b": 1}\n```', {"a": {"b": 1}}), ('{"a": 1} {"a": [2', [{"a": 1}, {"a": [2]}]), ('{\\"a\\": [1', {"a": [1]}),
])
def test_texts_that_end_too_early(text, value):
    assert boltjson.loads_info(text) == (value, True, True)


@pytest.mark.parametrize("before", ["", "Sure! Here it is:\n", "```json\n", "<think>[1]</think>"])
@pytest.mark.parametrize("indent", [None, 2])
def test_each_place_where_an_answer_can_be_cut(before, indent):
    text = json.dumps(WHOLE, indent=indent)
    for end in range(1, len(text)):
        found = boltjson.loads_info(before + text[:end])
        assert found.repaired and found.incomplete, text[:end]
        assert found.value == boltjson.loads(before + text[:end], repair=True)
    assert boltjson.loads_info(before + text) == (WHOLE, bool(before), False)


def test_types():
    @dataclasses.dataclass
    class Loan:
        approved: bool
        limit: int

    info = boltjson.loads_info('{"approved": true, "limit": 5000', type=Loan)
    assert type(info) is boltjson.Loaded and info == (Loan(True, 5000), True, True)
    # The text is fine. Only a value is of another type.
    assert boltjson.loads_info('{"approved": true, "limit": "5000"}', type=Loan) == (Loan(True, 5000), False, False)
    with pytest.raises(boltjson.ValidationError, match="limit is missing"):
        boltjson.loads_info('{"approved": true', type=Loan)


def test_characters_that_are_none():
    assert boltjson.loads_info(b'{"a": "\xff"}') == ({"a": "\ufffd"}, True, False)
    assert boltjson.loads_info('{"a": "\ud800"}').repaired
    for text in "", "Sorry, I can't do that.":
        with pytest.raises(boltjson.JSONDecodeError, match="there is no JSON in this text"):
            boltjson.loads_info(text)
    with pytest.raises(boltjson.JSONDecodeError, match="the input must be bytes"):
        boltjson.loads_info(5)
