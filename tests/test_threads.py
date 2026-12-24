"""Many threads at once. On a Python without the global lock, they really run at the same time."""
import json
import random
import sys
import threading
import time

import pytest

import boltjson
from test_types import Cat, Circle, Dog, Movie, Square, User
from things import HAS_LOCK, SEED, difference, outcome, swap, value

THREADS = 8
SECONDS = 0.6


@pytest.fixture(autouse=True)
def switch_often():
    before = sys.getswitchinterval()
    sys.setswitchinterval(1e-5)
    yield
    sys.setswitchinterval(before)


def run(*jobs):
    """Runs each job again and again in some threads at once, and shows the first thing that went wrong."""
    start = threading.Barrier(THREADS)
    problems = []

    def work(number):
        job, rng = jobs[number % len(jobs)], random.Random(SEED * 100 + number)
        start.wait()
        end = time.monotonic() + SECONDS
        try:
            while time.monotonic() < end and not problems:
                job(rng)
        except BaseException as error:
            problems.append(error)

    threads = [threading.Thread(target=work, args=(number,)) for number in range(THREADS)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    if problems:
        raise problems[0]


def document(rng, count=30):
    names = ["id", "name", "é", "漢字", "a rather long name of a member", f"name {rng.randrange(50)}"]
    leaves = [None, True, 1.5, "text", "déjà vu", [1, {}]]
    # `json` writes very small floats in another way.
    return [{name: rng.choice([*leaves, rng.uniform(1, 9), rng.randrange(10**6)]) for name in names}
            for _ in range(rng.randrange(count))]


def test_everybody_has_their_own():
    def there_and_back(rng):
        thing = document(rng)
        text = boltjson.dumps(thing)
        assert text == json.dumps(thing, ensure_ascii=False, separators=(",", ":")).encode()
        assert boltjson.loads(text) == thing
        assert boltjson.loads(b"Here: " + text, repair=True) == thing
        stream = boltjson.Stream()
        for i in range(0, len(text), 100):
            stream.feed(text[i:i + 100])
            stream.value
        assert stream.close() == thing

    run(there_and_back)


def test_the_same_classes_for_all():
    """All of them learn from the documents of the others."""
    names = ["Ann", "Bo", "żółw", "漢字"]

    def user(rng, depth=0):
        return User(rng.randrange(5), rng.choice(names), rng.choice([[], ["a"], ["a", "b"]]), rng.choice([None, user(rng, depth + 1)]) if depth < 3 else None)

    def pet(rng, depth=0):
        if depth > 2 or rng.random() < 0.5:
            return Cat("cat", rng.randrange(9))
        return Dog(rng.choice(["dog", "puppy"]), 5, [pet(rng, depth + 1) for _ in range(rng.randrange(4))])

    kinds = [(User, user), (Cat | Dog, pet), (Circle | Square, lambda rng: rng.choice([Circle(1.5), Square(2.0, "blue")])),
             (Movie, lambda rng: rng.choice([{"title": "Up"}, {"title": "Up", "year": 2009}]))]

    def there_and_back(rng):
        kind, make = rng.choice(kinds)
        value = [make(rng) for _ in range(rng.randrange(20))]
        text = boltjson.dumps(value)
        assert difference(boltjson.loads(text, type=list[kind]), value) is None
        assert difference(boltjson.loads(text[:-1], type=list[kind], repair=True), value) is None
        assert outcome(boltjson.loads, b"[5," + text[1:], type=list[kind]) in ("ValidationError", "JSONDecodeError")

    run(there_and_back)


def test_the_same_things_for_all():
    rng = random.Random(SEED)
    things = swap([value(rng) for _ in range(60)], boltjson)
    options = [0, boltjson.OPT_INDENT_2, boltjson.OPT_SORT_KEYS | boltjson.OPT_NON_STR_KEYS]
    right = [[outcome(boltjson.dumps, thing, option=option) for option in options] for thing in things]

    def write(rng):
        i, j = rng.randrange(len(things)), rng.randrange(len(options))
        assert outcome(boltjson.dumps, things[i], option=options[j]) == right[i][j]

    run(write)


def test_things_that_others_change():
    """Nobody knows what comes out, but it has to be a document, or the right kind of error."""
    shared = {"list": [], "dict": {}, "both": [{"a": i, "b": [i]} for i in range(50)]}

    def change(rng):
        kind = rng.randrange(8)
        if kind == 0:
            shared["list"].append({"text": "é" * rng.randrange(50), "number": rng.randrange(10**12)})
        elif kind == 1 and len(shared["list"]) > 100:
            shared["list"].clear()
        elif kind == 2:
            shared["list"][:1] = []
        elif kind == 3:
            shared["dict"][f"name {rng.randrange(200)}"] = [rng.random(), "text"]
        elif kind == 4:
            shared["dict"].pop(f"name {rng.randrange(200)}", None)
        elif kind == 5:
            shared["both"][rng.randrange(50)] = {"a": 1, f"b {rng.randrange(9)}": [1, 2, 3]}
        elif kind == 6:
            shared["both"][rng.randrange(50)]["c"] = rng.randrange(1000)
        else:
            shared["both"][rng.randrange(50)].pop("c", None)

    def write(rng):
        thing = shared[rng.choice(list(shared))]
        option = rng.choice([0, boltjson.OPT_INDENT_2, boltjson.OPT_SORT_KEYS])
        try:
            json.loads(boltjson.dumps(thing, option=option))
        except TypeError as error:
            # Without the global lock, everything is taken out of a dict before anything else happens.
            assert HAS_LOCK and str(error) == "dictionary changed size during iteration"

    run(change, write)


class Thing:
    """All objects of a class share the table with the names of their attributes."""


Thing.__dataclass_fields__ = {}


def any_text(rng):
    return rng.choice(["short", "a text that is longer than some others", "é" * 20, "漢" * 300, "x" * 5000])


def test_each_dict_is_from_one_moment():
    """Each dict has a thread that counts up its numbers, one after the other. So whenever somebody looks at all of them
    at once, none is larger than the one before it. It would be if they were read one by one."""
    names = ["first", "second", "third", "1", "last"]
    shared = [{"first": 0, "text": "", "second": 0, "inside": {}, "third": 0, "list": [], "1": 0, "last": 0} for _ in range(4)]

    def counter(thing):
        def count(rng):
            for name in names:
                thing[name] += 1
                thing["text"], thing["inside"], thing["list"] = "é" * rng.randrange(300), {"a": 1.5}, [[1], "text"]
        return count

    def write(rng):
        option = rng.choice([0, boltjson.OPT_INDENT_2, boltjson.OPT_SORT_KEYS])
        for thing in json.loads(boltjson.dumps(shared, option=option)):
            numbers = [thing[name] for name in names]
            assert numbers == sorted(numbers, reverse=True) and numbers[0] - numbers[-1] <= 1

    run(*map(counter, shared), *[write] * 4)


def test_small_things_are_from_one_moment_too():
    """The same for dicts and lists that are inside of others, for rows of numbers, and for all lists with up to 64
    items, no matter what else is in them."""
    names = [f"n{i}" for i in range(24)]
    long, deep = "é" * 200, [0] * 24
    shared = {
        "dicts": [dict.fromkeys(names, 0), dict.fromkeys(names, 0)],
        "pairs": [[0.0] * 2 for _ in range(4)],
        "rows": [[0.0] * 24, [0.0] * 24],
        "lists": [[0] * 24, [0.0] * 64, [0.0] * 20 + ["text"] + [0.0] * 20, [0.0, "text", 0.0, None, 0], [[1, "text"], 0.0, 0.0],
                  [0, {"a": 1}, 0.0, [long], 0, long, 0.0, (1.5, 2), 0], ["x", 0.0, *[[1.5, 2.5]] * 9, 0.0]],
        "longer than the room for it": [[long, 0] * 32, [0, "x" * 300] * 32],
        "deep": [deep],
    }
    # Everything that is 0 now gets counted up.
    counted = [(kind, i, [place for place in (thing if type(thing) is dict else range(len(thing))) if thing[place] == 0])
               for kind, things in shared.items() for i, thing in enumerate(things)]
    for _ in range(40):
        shared["deep"] = [shared["deep"]]

    def find(things, kind, i):
        things = things[kind]
        for _ in range(40 if kind == "deep" else 0):
            things = things[0]
        return things[i]

    def counter(number):
        mine = [(find(shared, kind, i), places) for kind, i, places in counted[number::4]]

        def count(rng):
            for thing, places in mine:
                for place in places:
                    thing[place] += 1
        return count

    def write(rng):
        found = json.loads(boltjson.dumps(shared, option=rng.choice([0, boltjson.OPT_INDENT_2, boltjson.OPT_SORT_KEYS])))
        for kind, i, places in counted:
            numbers = [find(found, kind, i)[place] for place in places]
            assert numbers == sorted(numbers, reverse=True) and numbers[0] - numbers[-1] <= 1, kind

    run(*map(counter, range(4)), *[write] * 4)


def test_changes_of_everything_at_once():
    """`update` and `reverse` change all values in one go. So whoever looks at them finds all of the old ones or all of
    the new ones, but never some of both."""
    names, whole, floats = [f"n{i}" for i in range(40)], list(range(40)), [i + 0.5 for i in range(32)]
    mixed = [0, "text", 1.5, None, "é" * 30, [1], {"a": 2}, "x" * 300, *range(20), "last"]
    # Always four of a kind. The names of the last eight are all different.
    before = [dict(zip(names, whole))] * 8 + [dict(zip(names, mixed))] * 4 + [whole] * 4 + [mixed] * 4
    before += [floats] * 4 + [[*floats[:12], "text", None, *floats[12:]]] * 4
    before += [dict(zip([f"{i} {name}" for name in names], whole)) for i in range(8)]
    after = [dict(zip(thing, reversed(thing.values()))) if type(thing) is dict else thing[::-1] for thing in before]
    things = [thing.copy() for thing in before]
    objects = [Thing() for _ in range(4)]
    for i, thing in enumerate(objects):
        vars(thing).update(things[i])
        things[i] = vars(thing)

    def changer(number):
        def change(rng):
            for new in after, before:
                for i in range(number, len(things), 4):
                    if type(things[i]) is list:
                        # A short list is read so fast that this has to happen often.
                        for _ in range(15):
                            things[i].reverse()
                    else:
                        things[i].update(new[i])
        return change

    def write(rng):
        option = rng.choice([0, boltjson.OPT_INDENT_2, boltjson.OPT_SORT_KEYS])
        i = rng.randrange(0, len(things), 4)
        some = objects if i == 0 else things[i:i + 4]
        # In a list, or in a dict.
        around = some if rng.random() < 0.5 else dict(zip("abcd", some))
        found = json.loads(boltjson.dumps({f"from {i} on": around}, option=option))[f"from {i} on"]
        found = found if type(found) is list else list(found.values())
        if i < len(things) - 8:
            found[0] = json.loads(boltjson.dumps(some[0], option=option))
        for i, thing in enumerate(found, i):
            assert thing in (before[i], after[i])

    run(*map(changer, range(4)), *[write] * 4)


def test_orders_that_others_change():
    """The order of the names is known from another dict, or from an earlier moment. It must still be the right one when
    the dict is written."""
    names = [f"name {i}" for i in range(12)]
    shared = [{name: name for name in names} for _ in range(6)]

    def change(rng):
        thing, name = rng.choice(shared), rng.choice(names)
        if rng.random() < 0.05:
            shared[rng.randrange(6)] = {name: name for name in rng.sample(names, rng.randrange(13))}
        elif thing.pop(name, None) is None:
            thing[name] = rng.choice([name, [name], {"b": 1, "a": name}, {"b": "x" * 2000, "a": name}])

    def write(rng):
        option = boltjson.OPT_SORT_KEYS | rng.choice([0, boltjson.OPT_INDENT_2])
        for thing in json.loads(boltjson.dumps(shared, option=option)):
            assert list(thing) == sorted(thing)
            for name, value in thing.items():
                value = value[0] if type(value) is list else value
                if type(value) is dict:
                    assert list(value) == ["a", "b"]
                    value = value["a"]
                assert value == name

    run(change, write)


def test_objects_that_others_change():
    """New names come into the table that all of them share, and others leave the objects."""
    names = [f"name_{i}" for i in range(20)]
    shared = [Thing() for _ in range(20)]

    def change(rng):
        thing = rng.choice(shared)
        for name in rng.sample(names, 4):
            setattr(thing, name, rng.choice([[name], name, {name: name}]))
        thing.__dict__.pop(rng.choice(names), None)
        if rng.random() < 0.1:
            shared[rng.randrange(20)] = Thing()

    def write(rng):
        option = rng.choice([0, boltjson.OPT_INDENT_2])
        for thing in json.loads(boltjson.dumps(shared, option=option)):
            for name, value in thing.items():
                assert value in ([name], name, {name: name})

    run(change, write)


def test_numbers_that_others_change():
    """Lists of numbers and rows of them are written many at a time."""
    shared = {"numbers": [1.5] * 100, "rows": [[1.5, 2.5]] * 100, "wide": [[0.5] * 7 for _ in range(50)]}

    def change(rng):
        numbers, rows, wide = shared.values()
        kind = rng.randrange(8)
        if kind == 0:
            numbers.extend(rng.choice([[1.5, 2], [2.5] * 3000, ["text"], [None, 0.5]]))
        elif kind == 1 and len(numbers) > 5000:
            numbers.clear()
        elif kind == 2:
            rows.append([rng.random(), rng.randrange(1000)])
        elif kind == 3 and len(rows) > 3000:
            del rows[10:]
        elif kind == 4:
            # There are always at least ten of them.
            rows[rng.randrange(10)].append(1.5)
        elif kind == 5:
            rows[rng.randrange(10)].clear()
        elif kind == 6:
            rng.choice(wide)[rng.randrange(7)] = rng.choice([1.5, 10**20, "text", 7])
        else:
            wide[rng.randrange(50)] = [rng.random() for _ in range(7)]

    def write(rng):
        found = json.loads(boltjson.dumps(shared, option=rng.choice([0, boltjson.OPT_INDENT_2])))
        assert all(type(number) in (int, float, str, type(None)) for number in found["numbers"])
        assert all(type(number) in (int, float) for row in found["rows"] for number in row)
        assert len(found["wide"]) == 50 and all(len(row) == 7 for row in found["wide"])

    run(change, write)


def test_texts_that_others_change():
    """The last reference to a text can go away at any time."""
    shared = {"dict": {str(i): "text" for i in range(20)}, "list": ["text"] * 20, "new": {}}

    def change(rng):
        shared["dict"][str(rng.randrange(20))] = any_text(rng) + str(rng.random())
        shared["list"][rng.randrange(20)] = any_text(rng) + str(rng.random())
        shared["new"] = {f"{i}{rng.randrange(3)}": any_text(rng) + "!" for i in range(rng.randrange(20))}

    def write(rng):
        found = json.loads(boltjson.dumps(shared, option=rng.choice([0, boltjson.OPT_SORT_KEYS])))
        for text in [*found["dict"].values(), *found["list"], *found["new"].values()]:
            assert text.rstrip("0123456789.e-!") in ("text", "short", "a text that is longer than some others", "é" * 20,
                                                     "漢" * 300, "x" * 5000)

    run(change, write)


def test_one_stream_for_all():
    """This makes no sense, but it must not end the program."""
    streams = [boltjson.Stream(repair=repair) for repair in (False, True)]
    piece = b'{"a": [1, 2, {"b": "some text", "c": null}], "d": 1.5}, '

    def use(rng):
        stream = rng.choice(streams)
        try:
            kind = rng.randrange(10)
            if kind < 6:
                stream.feed(rng.choice([b"[", b"[1, 2, ", piece, b'"text", ', b"]", "é"]))
            elif kind < 9:
                stream.value
            else:
                stream.close()
                streams[streams.index(stream)] = boltjson.Stream(repair=rng.random() < 0.5)
        except (ValueError, RuntimeError):
            # Now there is a mistake in it, or somebody else is using it.
            streams[rng.randrange(2)] = boltjson.Stream(repair=rng.random() < 0.5)

    run(use)


def test_threads_that_come_and_go():
    text = boltjson.dumps(document(random.Random(SEED), 100))
    results = []
    for _ in range(20):
        threads = [threading.Thread(target=lambda: results.append(boltjson.dumps(boltjson.loads(text)))) for _ in range(12)]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()
    assert len(results) == 240 and set(results) == {text}


def test_threads_that_stay():
    """After many calls, a thread gets some memory for itself, but only the first few threads do."""
    rng = random.Random(SEED)
    things = [document(rng, 4) for _ in range(20)]
    texts = [boltjson.dumps(thing) for thing in things]
    problems = []

    class Unknown:
        pass

    def inside(_):
        # This call needs some other memory than the one around it.
        assert boltjson.loads(boltjson.dumps(things)) == things
        return things[0]

    def work():
        try:
            for i in range(2500):
                thing, text = things[i % 20], texts[i % 20]
                assert boltjson.dumps(thing) == text
                assert boltjson.loads(text) == thing
                if i % 100 == 0 or 990 < i < 1010:
                    written = boltjson.dumps([thing, Unknown(), thing], default=inside)
                    assert written == b"[%b,%b,%b]" % (text, texts[0], text)
                    with pytest.raises(boltjson.JSONDecodeError):
                        boltjson.loads(text[:-1])
                    with pytest.raises(boltjson.JSONEncodeError):
                        boltjson.dumps([thing, Unknown()])
                    with pytest.raises(ZeroDivisionError):
                        try:
                            boltjson.dumps([thing, Unknown()], default=lambda _: 1 / 0)
                        except boltjson.JSONEncodeError as error:
                            raise error.__cause__
        except BaseException as error:
            problems.append(error)

    for _ in range(4):
        threads = [threading.Thread(target=work) for _ in range(6)]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()
    if problems:
        raise problems[0]
