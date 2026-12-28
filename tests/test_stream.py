"""`Stream`: reading a document while it is still coming in.

There is a second reader in here that is slow, but simple. It says what the start of a document means, and the stream
has to agree with it after each piece.
"""
import bisect
import gc
import json
import math
import random
import re
import weakref

import boltjson
import pytest

from things import ROUNDS, SEED, document

NOTHING = object()
WORDS = {"true": True, "false": False, "null": None}


def so_far(text):
    """What a valid document says that is only there up to here."""
    found, _ = read_value(text, 0)
    return None if found is NOTHING else found


def skip(text, at):
    while text[at:at + 1] in (" ", "\n", "\r", "\t"):
        at += 1
    return at


def read_value(text, at):
    """Returns the value that starts here, and the place after it, or None if the text ends before that."""
    at = skip(text, at)
    first = text[at:at + 1]
    if first == "":
        return NOTHING, None
    if first == '"':
        return read_string(text, at)
    if first in "{[":
        return read_members(text, at) if first == "{" else read_items(text, at)
    for word, meaning in WORDS.items():
        if word.startswith(text[at:at + len(word)]):
            return meaning, at + len(word) if len(text) - at > len(word) else None
    whole, fraction, power = re.compile(r"(-?\d*)(\.\d*)?([eE][-+]?\d*)?").match(text, at).groups()
    end = at + len(whole + (fraction or "") + (power or ""))
    after = end if end < len(text) else None
    if whole in ("", "-"):
        return NOTHING, after
    power = power if power and power[-1].isdigit() else ""
    if not fraction and not power:
        return int(whole), after
    number = float(whole + (fraction or "") + power)
    return NOTHING if math.isinf(number) else number, after


def read_string(text, at):
    end = at + 1
    while end < len(text) and text[end] != '"':
        end += 2 if text[end] == "\\" else 1
    if end < len(text):
        return json.loads(text[at:end + 1]), end + 1
    # The text can end in the middle of an escape.
    for less in range(12):
        try:
            contents = json.loads(text[at:len(text) - less] + '"')
        except ValueError:
            continue
        if not re.search("[\ud800-\udbff]$", contents):
            return contents, None
    raise AssertionError(text)


def read_items(text, at):
    items = []
    at = skip(text, at + 1)
    while at < len(text) and text[at] != "]":
        item, at = read_value(text, at)
        if item is not NOTHING:
            items.append(item)
        if at is None:
            return items, None
        at = skip(text, at)
        if text[at:at + 1] == ",":
            at = skip(text, at + 1)
    return items, at + 1 if at < len(text) else None


def read_members(text, at):
    members = {}
    at = skip(text, at + 1)
    while at < len(text) and text[at] != "}":
        name, at = read_string(text, at)
        if at is None:
            return members, None
        at = skip(text, at)
        if at == len(text):
            return members, None
        member, at = read_value(text, at + 1)
        if member is not NOTHING:
            members[name] = member
        if at is None:
            return members, None
        at = skip(text, at)
        if text[at:at + 1] == ",":
            at = skip(text, at + 1)
    return members, at + 1 if at < len(text) else None


def pieces(rng, text, looks=5):
    """The text in pieces, how much of it is there after each one, and if somebody should look at the value then. The
    slow reader takes too long to look each time if the text is long."""
    longest = rng.choice([1, 4, 4, 30, 2000])
    chance = rng.choice([0, 1, 1]) * (1 if len(text) < 200 else looks * longest / 2 / len(text))
    at = 0
    while at < len(text):
        end = min(len(text), at + rng.randint(1, longest))
        yield text[at:end], end, rng.random() < chance
        at = end


def start_of(text, repair):
    """What `value` should be if this is all that is there."""
    try:
        boltjson.loads(text)
        is_valid = True
    except boltjson.JSONDecodeError as error:
        is_valid = error.msg == "the text ends too early"
    if repair and text.startswith("<think>") and "</think>" not in text:
        return None
    # A word can also be the start of a sentence.
    if is_valid and not (repair and text.strip()[:1].isalpha()):
        return so_far(text)
    try:
        return boltjson.loads(text, repair=True)
    except boltjson.JSONDecodeError as error:
        assert error.msg == "there is no JSON in this text"
        return None


HAND_MADE = [
    '{"title": "Banana bread", "minutes": 65, "steps": ["Mash", "Mix\\nwell", "Bake"], "ok": true}',
    ' { "a" : { "b" : [ [ ] , { } , [ 1 , -2.5e-3 , 1E9 ] ] } , "a" : null , "" : "" } \n',
    '["\\ud83d\\ude00", "\\u00e9", "\\"\\\\\\/\\b\\f\\n\\r\\t", "żółw 名 😀"]',
    "[0, -0, 0.0, -0.0, 12345678901234567890123, 1e-999, 9223372036854775807, -9223372036854775809]",
    '"only a text"',
    "-12.5e+2",
    "true",
    "[" * 50 + "]" * 50,
    "{}",
]


@pytest.mark.parametrize("repair", [False, True])
@pytest.mark.parametrize("text", HAND_MADE)
def test_after_each_character(text, repair):
    stream = boltjson.Stream(repair=repair)
    assert stream.value is None
    for end, character in enumerate(text, 1):
        stream.feed(character)
        assert repr(stream.value) == repr(start_of(text[:end], repair)), text[:end]
    assert repr(stream.close()) == repr(json.loads(text))
    assert repr(stream.value) == repr(json.loads(text))


@pytest.mark.parametrize("repair", [False, True])
def test_random_documents(repair):
    rng = random.Random(SEED)
    for _ in range(100 * ROUNDS):
        text = document(rng)
        stream = boltjson.Stream(repair=repair)
        for piece, end, is_look in pieces(rng, text):
            stream.feed(piece)
            if is_look:
                assert repr(stream.value) == repr(start_of(text[:end], repair)), text[:end]
        assert repr(stream.close()) == repr(boltjson.loads(text)), text


def test_bytes_can_end_in_a_character():
    rng = random.Random(SEED)
    for _ in range(100 * ROUNDS):
        text = document(rng)
        data = text.encode()
        stream = boltjson.Stream()
        for piece, end, is_look in pieces(rng, data):
            kind = rng.choice([bytes, bytearray, memoryview])
            stream.feed(kind(piece))
            if is_look:
                assert repr(stream.value) == repr(so_far(data[:end].decode(errors="ignore")))
        assert repr(stream.close()) == repr(boltjson.loads(text)), text


def damaged(rng, text):
    signs = ["", "", '"', "'", ",", "}", "]", "{", "[", ":", "\\", "x", "1", "\n", "None"]
    for _ in range(rng.randint(1, 3)):
        place = rng.randrange(len(text) + 1)
        text = text[:place] + rng.choice(signs) + text[place + 1:]
    return text


def mistake_in(text):
    """The error of a text that is wrong no matter what comes after it."""
    try:
        boltjson.loads(text)
    except boltjson.JSONDecodeError as error:
        # Nobody knows if a number has ended before something else comes.
        is_number = re.fullmatch(r"[-+.eE\d]+", text[error.pos:]) and error.msg == "this number is too large"
        return None if is_number or error.msg in ("the text ends too early", "there is no text to read") else error


def test_mistakes_are_the_same_as_for_the_whole_text():
    rng = random.Random(SEED)
    for _ in range(500 * ROUNDS):
        text = damaged(rng, document(rng))
        parts = [(piece, end) for piece, end, _ in pieces(rng, text)]
        # A mistake does not go away if there is more text, so not every beginning has to be tried.
        is_wrong = [mistake_in(text[:end]) is not None for _, end in parts[:100]]
        assert is_wrong == sorted(is_wrong), text
        wrong = bisect.bisect_left(parts, True, key=lambda part: mistake_in(text[:part[1]]) is not None)
        stream = boltjson.Stream()
        looks = rng.choice([0, 0.1])
        for piece, _ in parts[:wrong]:
            stream.feed(piece)
            if rng.random() < looks:
                assert stream.value is stream.value
        if wrong < len(parts):
            piece, end = parts[wrong]
            expected = mistake_in(text[:end])
            # It stays like this.
            for job in [lambda: stream.feed(piece), lambda: stream.feed(" "), stream.close]:
                with pytest.raises(boltjson.JSONDecodeError) as caught:
                    job()
                error = caught.value
                for name in ["msg", "doc", "pos", "lineno", "colno"]:
                    assert getattr(error, name) == getattr(expected, name), (name, text[:end])
            whole = boltjson.Stream()
            with pytest.raises(boltjson.JSONDecodeError):
                whole.feed(text)
            assert repr(stream.value) == repr(whole.value), text[:end]
            continue
        try:
            expected = boltjson.loads(text)
        except boltjson.JSONDecodeError as error:
            with pytest.raises(boltjson.JSONDecodeError, match=re.escape(str(error))):
                stream.close()
        else:
            assert repr(stream.close()) == repr(expected)


def test_repair_after_each_piece():
    rng = random.Random(SEED)
    for _ in range(300 * ROUNDS):
        text = document(rng)
        if rng.random() < 0.8:
            text = damaged(rng, text)
        if rng.random() < 0.3:
            before = ["Sure! Here it is:\n\n```json\n", "```\n", "Here you go: ", "<think>Is it [1]?</think>\n", "\ufeff"]
            text = rng.choice(before) + text + rng.choice(["", "\n```", "\n```\n\nAnything else?", " I hope this helps!"])
        stream = boltjson.Stream(repair=True)
        for piece, end, is_look in pieces(rng, text):
            stream.feed(piece)
            if is_look:
                found, expected = stream.value, start_of(text[:end], True)
                if repr(found) != repr(expected):
                    # It can be something else as long as the document is valid from its start on, because the end of a
                    # text is sometimes taken for the end of the document.
                    assert is_start_of_valid(text[:end], found), text[:end]
        check_repaired_close(stream, text)


def check_repaired_close(stream, text):
    try:
        expected = boltjson.loads(text, repair=True)
    except boltjson.JSONDecodeError as error:
        with pytest.raises(boltjson.JSONDecodeError, match=re.escape(str(error))):
            stream.close()
    else:
        assert repr(stream.close()) == repr(expected), text


@pytest.mark.parametrize("text", ['"ok"\n```', ' 42\n```\n', '```json\n"ok"\n```', '```json\n{"ok": true}\n```'])
def test_closing_fence_in_another_piece(text):
    for split in range(len(text) + 1):
        for look in [False, True]:
            stream = boltjson.Stream(repair=True)
            stream.feed(text[:split])
            if look:
                _ = stream.value
            stream.feed(text[split:])
            if look:
                assert stream.value == start_of(text, True)
            check_repaired_close(stream, text)


def is_start_of_valid(text, found):
    for start in re.finditer(r"[\[{\"]", text):
        try:
            boltjson.loads(text[start.start():])
        except boltjson.JSONDecodeError as error:
            if error.msg != "the text ends too early":
                continue
        if repr(so_far(text[start.start():])) == repr(found):
            return True
    return False


def test_the_value_grows():
    stream = boltjson.Stream()
    stream.feed('{"a": [1, {"b": "x')
    root = stream.value
    items = root["a"]
    assert stream.value is root
    stream.feed('yz"}, 3')
    assert root == {"a": [1, {"b": "xyz"}]}
    assert stream.value is root
    assert root == {"a": [1, {"b": "xyz"}, 3]}
    assert root["a"] is items
    stream.feed("], ")
    stream.feed('"c": null}')
    assert stream.close() is root
    assert root == {"a": [1, {"b": "xyz"}, 3], "c": None}


def test_values_that_others_change():
    stream = boltjson.Stream()
    stream.feed('{"a": [1, 2')
    stream.value["a"].clear()
    stream.feed("3, 4")
    assert stream.value == {"a": [23, 4]}
    stream.value.clear()
    stream.feed('5], "b": 1}')
    assert stream.close() == {"b": 1}


@pytest.mark.parametrize("letters", ["abc", "aé", "aé名", "a😀", 'a\n"'])
@pytest.mark.parametrize("start", ['["', '{"a": 1, "b": "', '"'])
def test_long_strings(start, letters):
    rng = random.Random(SEED)
    text = "".join(rng.choices(letters, k=20_000))
    document = start + json.dumps(text, ensure_ascii=rng.random() < 0.5)[1:]
    end = {"[": "]", "{": "}"}.get(start[0], "")
    stream = boltjson.Stream()
    seen = []
    for at in range(0, len(document), 50):
        stream.feed(document[at:at + 50])
        if at % 100 == 0:
            value = stream.value
            assert repr(value) == repr(so_far(document[:at + 50]))
        if at % 5000 == 0 and at:
            # What somebody has got already must never change.
            string = value if start == '"' else value[-1] if start == '["' else value["b"]
            seen.append((string, hash(string), string[:-1] + string[-1:]))
    for string, old_hash, copy in seen:
        assert string == copy
        assert old_hash == hash(copy)
    stream.feed(end)
    assert stream.close() == json.loads(document + end)


def test_long_strings_that_others_change():
    for change in [lambda value: value.clear(), lambda value: value.update(b=1), lambda value: value.update(a=1),
                   lambda value: value.update(a="b" * 5000), lambda value: value.pop("a")]:
        stream = boltjson.Stream()
        stream.feed('{"a": "' + "a" * 5000)
        change(stream.value)
        stream.feed("aa")
        assert stream.value["a"] == "a" * 5002
        change(stream.value)
        stream.feed('a", "c": 1}')
        assert stream.close()["a"] == "a" * 5003
    for change in [lambda value: value.clear(), lambda value: value.append(1), lambda value: value.insert(0, 1)]:
        stream = boltjson.Stream()
        stream.feed('["' + "a" * 5000)
        change(stream.value)
        stream.feed("aa")
        assert stream.value[-1] == "a" * 5002


def test_only_the_repair_waits_for_the_document():
    stream = boltjson.Stream(repair=True)
    values = []
    for piece in ["Sure", "! Here:\n", "```", "json\n", '{"a"', ": tr", 'ue, "b": "say ', '"hi" to', ' her"', "}\n`", "``\nBye"]:
        stream.feed(piece)
        values.append(json.dumps(stream.value))
    assert values == ["null", "null", "null", "null", "{}", '{"a": true}', '{"a": true, "b": "say "}',
                      '{"a": true, "b": "say \\"hi\\" to"}', '{"a": true, "b": "say \\"hi\\" to her"}',
                      '{"a": true, "b": "say \\"hi\\" to her"}', '{"a": true, "b": "say \\"hi\\" to her"}']
    assert stream.close() == {"a": True, "b": 'say "hi" to her'}
    with pytest.raises(boltjson.JSONDecodeError, match="there should be a value here"):
        boltjson.Stream().feed("Sure")


def test_thoughts_are_not_the_answer():
    stream = boltjson.Stream(repair=True)
    stream.feed('<think>Maybe {"a": 0}? No')
    assert stream.value is None
    stream.feed('.</think>\n{"a": 1')
    assert stream.value == {"a": 1}
    assert stream.close() == {"a": 1}
    stream = boltjson.Stream(repair=True)
    for character in "<reasoning>Żółw </think> [1]</reasonin":
        stream.feed(character)
        assert stream.value is None
    stream.feed("g>[2")
    assert stream.value == [2]
    # But this is better than nothing.
    stream = boltjson.Stream(repair=True)
    stream.feed('<think>Maybe {"a": 0}? No')
    assert stream.close() == {"a": 0}


def test_thoughts_do_not_end_in_a_string_of_the_answer():
    text = 'Answer: {"note": "close </think> then {\\"b\\": 2}", "a": 1}'
    whole = {"note": 'close </think> then {"b": 2}', "a": 1}
    assert boltjson.loads(text, repair=True) == whole
    stream = boltjson.Stream(repair=True)
    for character in text:
        stream.feed(character)
        value = stream.value
        assert not value or whole["note"].startswith(value.get("note", "")), value
    assert stream.close() == whole


def test_escapes_that_were_not_meant():
    text = 'Here:\n```json\n{"a": "\\frac{1}{2} \\times 2"}\n```\n'
    stream = boltjson.Stream(repair=True)
    for character in text:
        stream.feed(character)
    assert stream.value == boltjson.loads(text, repair=True) == {"a": "\\frac{1}{2} \\times 2"}
    # Valid documents are left alone.
    stream = boltjson.Stream(repair=True)
    stream.feed('{"a": "\\frac{1}{2}"}')
    assert stream.close() == {"a": "\frac{1}{2}"}


def test_halves_of_characters():
    for repair in [False, True]:
        stream = boltjson.Stream(repair=repair)
        for piece in ['["a', "\ud83d", "", "\ude00b", "\ud83d", '\ude00"', "]"]:
            stream.feed(piece)
        assert stream.close() == ["a😀b😀"]
        stream = boltjson.Stream(repair=repair)
        for byte in '["a😀"'.encode():
            stream.feed(bytes([byte]))
            assert "\ufffd" not in repr(stream.value)
        assert stream.value == ["a😀"]
    wrong = [("\ude00",), ("\ud83d", "x"), ("\ud83d", b"x"), (b"\xf0\x9f", "x"), (b"\xff",), (b"\xf0\x9f", b"x"),
             (b"\xf0\x9f", "\ud83d\ude00"), ("a\ud83db",)]
    for halves in wrong:
        with pytest.raises(boltjson.JSONDecodeError, match="the text is not valid UTF-8"):
            stream = boltjson.Stream()
            for piece in ['["', *halves]:
                stream.feed(piece)
        stream = boltjson.Stream(repair=True)
        for piece in ['["', *halves, '"]']:
            stream.feed(piece)
        assert stream.close() == ["".join(h.decode(errors="replace") if type(h) is bytes else
                                          h.encode("utf-16-le", "surrogatepass").decode("utf-16-le", "replace")
                                          for h in halves)]
    for half in ["\ud83d", b"\xf0\x9f\x98"]:
        stream = boltjson.Stream()
        stream.feed('"a')
        stream.feed(half)
        with pytest.raises(boltjson.JSONDecodeError, match="the text is not valid UTF-8"):
            stream.close()
        stream = boltjson.Stream(repair=True)
        stream.feed('"a')
        stream.feed(half)
        assert stream.close() == "a"


def test_when_it_is_over():
    stream = boltjson.Stream()
    with pytest.raises(boltjson.JSONDecodeError, match="there is no text to read"):
        stream.close()
    stream.feed("12")
    assert stream.close() == 12
    assert stream.close() == 12
    assert stream.value == 12
    with pytest.raises(ValueError, match="this stream is closed"):
        stream.feed("3")
    stream = boltjson.Stream()
    stream.feed('{"a": 1')
    with pytest.raises(boltjson.JSONDecodeError, match="the text ends too early"):
        stream.close()
    # Maybe there was more.
    root = stream.value
    assert root == {"a": 1}
    stream.feed('2, "b": "')
    stream.feed("\ud83d")
    with pytest.raises(boltjson.JSONDecodeError, match="the text is not valid UTF-8"):
        stream.close()
    stream.feed('\ude00"}')
    assert stream.close() is root
    assert root == {"a": 12, "b": "😀"}
    stream = boltjson.Stream(repair=True)
    stream.feed("no")
    with pytest.raises(boltjson.JSONDecodeError, match="there is no JSON in this text"):
        stream.close()


@pytest.mark.parametrize("pieces, right", [
    (['{"a": [1, 2', "}"], {"a": [1, 2]}),
    (['{"a": [1, 2}'], {"a": [1, 2]}),
    (['["a', "b\n"], ["ab"]),
    ([b'["a', b'b\xff"]'], ["ab"]),
    (['["a', "b\ude00"], ["ab"]),
    (['["\ud83d', "b"], [""]),
    ([b"[1, x, \xff"], [1]),
    (["[1, tru", "x"], [1]),
    (["[1, trux"], [1]),
    (["[-", "x"], []),
    ("x", None),
])
def test_what_is_there_before_a_mistake(pieces, right):
    for is_look in [False, True]:
        stream = boltjson.Stream()
        for piece in pieces[:-1]:
            stream.feed(piece)
            if is_look:
                assert stream.value is not None
        with pytest.raises(boltjson.JSONDecodeError):
            stream.feed(pieces[-1])
        assert stream.value == right
        with pytest.raises(boltjson.JSONDecodeError):
            stream.close()
        assert stream.value == right


@pytest.mark.parametrize("data", [None, 1, [], {}, object()])
def test_other_types(data):
    stream = boltjson.Stream()
    stream.feed("[1")
    with pytest.raises(boltjson.JSONDecodeError, match="the input must be bytes, bytearray, memoryview or str"):
        stream.feed(data)
    stream.feed("2]")
    assert stream.close() == [12]


def test_arguments():
    with pytest.raises(TypeError):
        boltjson.Stream(True)
    with pytest.raises(TypeError):
        boltjson.Stream().feed()
    with pytest.raises(TypeError):
        boltjson.Stream().feed(data="1")
    with pytest.raises(AttributeError):
        boltjson.Stream().value = 1


def test_numbers_that_python_does_not_read():
    digits = "1" * 5000
    for repair in [False, True]:
        stream = boltjson.Stream(repair=repair)
        stream.feed("[1, " + digits)
        assert stream.value in ([1], [1, int(digits[:19])])
        with pytest.raises(boltjson.JSONDecodeError, match="4300"):
            stream.feed("]")
    stream = boltjson.Stream()
    with pytest.raises(boltjson.JSONDecodeError, match="this number is too large"):
        stream.feed("[1e999]")
    stream = boltjson.Stream(repair=True)
    stream.feed("[1e999]")
    assert stream.close() == ["1e999"]


def test_too_deep():
    stream = boltjson.Stream()
    stream.feed("[" * 1024)
    with pytest.raises(boltjson.JSONDecodeError, match="too many values inside of each other"):
        stream.feed("[")


def test_the_garbage_collector_knows_the_values():
    class Watched(dict):
        pass

    stream = boltjson.Stream()
    stream.feed('{"a": [{"b": 1')
    watched = Watched()
    watched["stream"] = stream
    stream.value["a"][0]["me"] = watched
    gone = weakref.ref(watched)
    del stream, watched
    gc.collect()
    assert gone() is None


def test_small_pieces_do_not_take_longer_for_long_texts():
    # If everything was read again each time, this would take minutes.
    count = 200_000
    stream = boltjson.Stream()
    stream.feed("[")
    for i in range(count):
        stream.feed("1, ")
        if i % 100 == 0:
            assert len(stream.value) == i + 1
    stream.feed("2]")
    assert stream.close() == [1] * count + [2]
    # The same for long thoughts.
    stream = boltjson.Stream(repair=True)
    stream.feed("<think>")
    for i in range(count):
        stream.feed("Hm, [1] ")
        assert stream.value is None
    stream.feed("</think>[2]")
    assert stream.close() == [2]
