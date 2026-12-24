"""The functions for `repair=True` that make a value of something else. They never leave anything out: 5.5 does not
become an int."""
import datetime
import re

# The functions for `repair=True`. They never leave anything out: 5.5 does not become an int.
NUMBER = re.compile(r"[+-]?(\d+(\.\d*)?|\.\d+)([eE][+-]?\d+)?", re.ASCII)
WHOLE = re.compile(r"[+-]?\d+", re.ASCII)
NOTHING = ("", "null", "none", "nil", "n/a", "undefined")
YES, NO = ("true", "yes", "y", "t", "on", "1"), ("false", "no", "n", "f", "off", "0")
DAYS = ("%Y-%m-%d", "%Y/%m/%d", "%B %d, %Y", "%b %d, %Y", "%d %B %Y", "%d %b %Y")
HOURS = ("%H:%M", "%H:%M:%S", "%I:%M %p", "%I:%M:%S %p", "%I %p")


def as_null(text):
    return None if text.strip().lower() in NOTHING else NotImplemented


def as_bool(value):
    word = value.strip().lower() if isinstance(value, str) else {1: "1", 0: "0"}.get(value)
    return True if word in YES else False if word in NO else NotImplemented


def as_float(text):
    number = float(text) if NUMBER.fullmatch(text.strip()) else None
    return NotImplemented if number is None or abs(number) == float("inf") else number


def as_int(value):
    if isinstance(value, str):
        if WHOLE.fullmatch(value.strip()):
            return int(value)
        value = as_float(value)
    # In larger ones, not all digits are there any more.
    is_exact = value is not NotImplemented and value.is_integer() and abs(value) <= 2 ** 53
    return int(value) if is_exact else NotImplemented


def as_moment(text, forms=DAYS):
    for form in forms:
        try:
            return datetime.datetime.strptime(text.strip(), form)
        except ValueError:
            pass
    return NotImplemented


def as_day(text):
    moment = as_moment(text)
    return moment if moment is NotImplemented else moment.date()


def as_time(text):
    moment = as_moment(text, HOURS)
    return moment if moment is NotImplemented else moment.time()


def day_of(moment):
    """The day alone, if nothing else is said."""
    return NotImplemented if moment.time() != datetime.time() else moment.date()


def without_errors(function):
    def safe(value):
        try:
            return function(value)
        except ValueError:
            return NotImplemented
    return safe


def plain(text):
    """Without anything that is only about the style: `In progress` and `IN_PROGRESS` are the same."""
    return "".join(c for c in text.lower() if c.isalnum())


def by_text(options):
    """Finds one of a few values if it is written in another way. The first ones are the best names for them."""
    words, numbers = {}, {}
    for name, result in options:
        is_number = NUMBER.fullmatch(name.strip())
        known, key = (numbers, float(name)) if is_number else (words, plain(name))
        if key != "" and known.setdefault(key, result) is not result:
            known[key] = NotImplemented  # Nobody can tell which one is meant.

    def find(value):
        name = str(value) if not isinstance(value, bool) else "true" if value else "false"
        if NUMBER.fullmatch(name.strip()):
            return numbers.get(float(name), NotImplemented)
        return words.get(plain(name), NotImplemented)
    return find
