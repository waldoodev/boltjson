"""Used by test_classes.py: a program where somebody replaces classes of the standard library for a while.

Usage: python replaced_classes.py first|later      when something is written for the first time
"""
import datetime
import sys
import uuid

import boltjson

REAL = datetime.datetime, datetime.date, datetime.time, uuid.UUID
FAKE = [type(f"Fake{real.__name__}", (real,), {}) for real in REAL]
VALUES = [((2020, 1, 2, 3), "2020-01-02T03:00:00"), ((2020, 1, 2), "2020-01-02"), ((1, 2), "01:02:00"),
          (("12345678-9abc-def0-1234-56789abcdef0",), "12345678-9abc-def0-1234-56789abcdef0")]


def check():
    for real, fake, (arguments, text) in zip(REAL, FAKE, VALUES, strict=True):
        thing, other = real(*arguments), fake(*arguments)
        for option in (None, boltjson.OPT_INDENT_2):
            assert boltjson.dumps(thing, option=option) == f'"{text}"'.encode()
            assert boltjson.dumps(other, lambda _: "other", option) == b'"other"'
        assert boltjson.dumps({thing: 1}, option=boltjson.OPT_NON_STR_KEYS) == f'{{"{text}":1}}'.encode()
        for wrong in (other, [other]):
            try:
                boltjson.dumps(wrong)
            except boltjson.JSONEncodeError as error:
                assert str(error) == f"Type is not JSON serializable: {fake.__name__}"
            else:
                raise AssertionError("orjson does not write this either")


def replace(classes):
    datetime.datetime, datetime.date, datetime.time, uuid.UUID = classes


if sys.argv[1] == "later":
    check()
replace(FAKE)
check()
replace(REAL)
check()
