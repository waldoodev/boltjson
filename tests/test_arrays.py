"""Reading numbers right into the arrays of numpy, with `loads(text, type=NDArray[...])`."""
import dataclasses
import json
import os
import random
import threading
import typing

import pytest

import boltjson
from things import ROUNDS, SEED

np = pytest.importorskip("numpy")
NDArray = pytest.importorskip("numpy.typing").NDArray

FLOATS, WHOLE = (np.float16, np.float32, np.float64), (np.int8, np.int16, np.int32, np.int64, np.uint8, np.uint16, np.uint32, np.uint64)


def check(got, right):
    """Every bit has to be the same, and nobody else may use this memory."""
    assert type(got) is np.ndarray
    assert (got.dtype, got.shape, got.tobytes()) == (right.dtype, right.shape, right.tobytes())
    assert got.flags.writeable and got.flags.c_contiguous


def nested(shape, number):
    return [nested(shape[1:], number) for _ in range(shape[0])] if shape else number()


@pytest.mark.parametrize("part", range(4))
def test_random_arrays(part):
    """Numpy makes the right ones from ordinary lists."""
    rng = random.Random(SEED * 10 + part)
    floats = [
        lambda: rng.uniform(-1, 1), lambda: rng.choice([0, -0.0, 1.5, 7, 1e-30, 1e-320]), lambda: rng.uniform(-1e4, 1e4), lambda: round(rng.uniform(-1, 1), 6),
        lambda: rng.randrange(-1000, 1000), lambda: rng.choice([1, 2.5]),
    ]
    for _ in range(150 * ROUNDS):
        shape = [rng.choice([0, 1, 2, 3, 4, 5, 9, 33]) for _ in range(rng.choice([1, 1, 2, 2, 2, 3, 4]))]
        if np.prod(shape) > 10000:
            continue
        is_float = rng.random() < 0.6
        dtype = rng.choice(FLOATS if is_float else WHOLE)
        limits = None if is_float else np.iinfo(dtype)
        number = rng.choice(floats) if is_float else lambda: rng.choice([0, 1, int(limits.min), int(limits.max), rng.randint(int(limits.min), int(limits.max))])
        value = nested(shape, number)
        right = np.array(value, dtype=dtype)
        text = json.dumps(value, indent=rng.choice([None, None, 1]), separators=rng.choice([None, (",", ":"), (" , ", ": ")]))
        for repair in False, True:
            check(boltjson.loads(text, type=NDArray[dtype], repair=repair), right)
        inside = boltjson.loads(f'{{"a": [{text}, {text}]}}', type=dict[str, list[NDArray[dtype]]])
        for one in inside["a"]:
            check(one, right)
        assert not np.shares_memory(*inside["a"])


def test_the_answer_of_an_api():
    @dataclasses.dataclass
    class Item:
        index: int
        embedding: NDArray[np.float32]

    @dataclasses.dataclass
    class Answer:
        data: list[Item]
        model: str
        mask: "NDArray[np.bool_] | None" = None

    Answer.__annotations__["mask"] = typing.Optional[NDArray[np.bool_]]
    vectors = [[i / 7, -i / 3, 1e-5 * i] * 100 for i in range(5)]
    value = {"object": "list", "data": [{"object": "embedding", "index": i, "embedding": one} for i, one in enumerate(vectors)], "model": "small", "mask": [True, False]}
    for repair in False, True:
        answer = boltjson.loads(json.dumps(value), type=Answer, repair=repair)
        for one, right in zip(answer.data, vectors):
            check(one.embedding, np.array(right, dtype=np.float32))
        check(answer.mask, np.array([True, False]))
    # Nobody has told this language model that numbers are not in quotes.
    broken = json.dumps(value).replace('"index": 1', '"Index": "1"').replace("[0.0, ", '["0.0", ')[:-1]
    answer = boltjson.loads(broken, type=Answer, repair=True)
    assert [one.index for one in answer.data] == [0, 1, 2, 3, 4]
    check(answer.data[0].embedding, np.array(vectors[0], dtype=np.float32))


def test_any_numbers():
    """Without a type for them, numpy decides."""
    for kind in np.ndarray, NDArray[typing.Any], NDArray[np.number], NDArray[np.generic]:
        for value in [1, 2], [1, 2.5], [[1], [2]], [True, False], [], [[], []], [2 ** 64 - 1]:
            check(boltjson.loads(json.dumps(value), type=kind), np.array(value))


def test_how_many_levels():
    row, table = (np.ndarray[shape, np.dtype[np.float32]] for shape in (tuple[int], tuple[int, int]))
    any_shape = np.ndarray[tuple[int, ...], np.dtype[np.float32]]
    for text, shape in ("[1, 2]", (2,)), ("[[1, 2, 5], [3, 4, 5]]", (2, 3)), ("[[[1]]]", (1, 1, 1)):
        assert boltjson.loads(text, type=any_shape).shape == shape
        for kind, levels in (row, 1), (table, 2):
            if len(shape) == levels:
                assert boltjson.loads(text, type=kind).shape == shape
            else:
                with pytest.raises(boltjson.ValidationError, match=f"should have {levels} dimensions?, but it has {len(shape)}"):
                    boltjson.loads(text, type=kind)
    # Nobody can see here how many there would be.
    assert boltjson.loads("[]", type=table).shape == (0, 0)


@pytest.mark.parametrize("text, says", [
    ("[1, null]", r"\[1\] should be a"), ('[[1], ["a"]]', r"\[1\]\[0\] should be a"), ("[[1], [{}]]", r"\[1\]\[0\] should be a"), ("[true]", r"\[0\] should be a"),
    ("[[1, 2], [3]]", "same length"), ("[1, [2]]", "same length"), ("[[1], 2]", "same length"), ("[[[1]], [2]]", "same length"), ("[[], [1]]", "same length"),
    ("5", "should be a list of numbers"), ("{}", "should be a list of numbers"), ("null", "should be a list of numbers"),
])
def test_what_is_no_array(text, says):
    for kind in NDArray[np.float32], NDArray[np.int64], NDArray[np.int32]:
        with pytest.raises(boltjson.ValidationError, match=says):
            boltjson.loads(text, type=kind)


@pytest.mark.parametrize("text", ["[1,]", "[1 2]", "[[1,2],[3,4]", "[[1,2] [3,4]]", "[[1,2],]", "[1}", "[01]", "[1.]", "[NaN]", "[1e999]", "[1,2]]", "[-]", "[[1,2],[3,4 5]]"])
def test_broken_text(text):
    """The error is the same as for ordinary lists."""
    with pytest.raises(boltjson.JSONDecodeError) as right:
        boltjson.loads(text)
    for kind in NDArray[np.float32], NDArray[np.float64], NDArray[np.int64], NDArray[np.int32], np.ndarray:
        with pytest.raises(boltjson.JSONDecodeError) as error:
            boltjson.loads(text, type=kind)
        assert str(error.value) == str(right.value)


def test_damaged_arrays():
    """With an array as the type, a text is fine or broken in exactly the same way as without one."""
    rng = random.Random(SEED)
    counts = [0, 0]
    for _ in range(3000 * ROUNDS):
        shape = [rng.choice([1, 2, 3, 4, 5, 20]) for _ in range(rng.choice([1, 2, 2, 3]))]
        is_float = rng.random() < 0.5
        value = nested(shape, lambda: round(rng.uniform(-99, 99), rng.randrange(6)) if is_float else rng.randrange(-999, 999))
        text = json.dumps(value, separators=rng.choice([None, (",", ":")]))
        for _ in range(rng.choice([1, 1, 2])):
            at = rng.randrange(len(text))
            text = text[:at] + rng.choice(["", "", *"[],.-+e0 \n1:{}\"x", "[1]", "null", "],["]) + text[at + rng.randrange(2):]
        try:
            items = boltjson.loads(text)
        except boltjson.JSONDecodeError as error:
            right = str(error)
        else:
            right = None
        # If there is something else as well, then it does not matter which one the error is about.
        is_too_large = right is not None and "too large" in right
        for dtype in np.float64, np.float32, np.int64, np.int32:
            try:
                array = boltjson.loads(text, type=NDArray[dtype])
            except boltjson.ValidationError:
                # This is JSON, but no array of such numbers. So numpy does not make one of exactly these either.
                assert right is None or is_too_large, text
                if is_too_large:
                    continue
                try:
                    other = np.array(items)
                except ValueError:
                    continue
                allowed = "iuf" if dtype in FLOATS else "iu"
                assert other.ndim == 0 or other.dtype.kind not in allowed or not np.can_cast(np.min_scalar_type(other), dtype) or other.size == 0, text
            except boltjson.JSONDecodeError as error:
                assert str(error) == right or is_too_large, text
                counts[0] += 1
            else:
                assert right is None, text
                check(array, np.array(items, dtype=dtype))
                counts[1] += 1
    assert min(counts) > 100


def test_numbers_that_do_not_fit():
    for dtype in WHOLE:
        limits = np.iinfo(dtype)
        for number in int(limits.min) - 1, int(limits.max) + 1:
            for form in "[{}]", "[[1, 2], [3, {}]]", "[[1, 2, 3, 4, 5], [1, 2, 3, 4, {}]]":
                with pytest.raises(boltjson.ValidationError, match=f"does not fit into {dtype.__name__}"):
                    boltjson.loads(form.format(number), type=NDArray[dtype])
    for dtype, number in (np.float16, "1e6"), (np.float32, "1e39"), (np.float32, "-1e39"):
        with pytest.raises(boltjson.ValidationError, match=f"does not fit into {dtype.__name__}"):
            boltjson.loads(f"[1, {number}]", type=NDArray[dtype])
    with pytest.raises(boltjson.ValidationError, match=r"\[1\] should be an int, but this is 1.5"):
        boltjson.loads("[1, 1.5]", type=NDArray[np.int32])


def test_types_that_json_does_not_have():
    for kind in NDArray[np.complex128], NDArray[np.str_], NDArray[np.datetime64], NDArray[np.object_], NDArray[np.floating], NDArray[np.integer]:
        with pytest.raises(TypeError, match="because JSON has no such numbers"):
            boltjson.loads("[1]", type=kind)


def test_other_names_of_the_same_kinds():
    """How large these are depends on the computer."""
    for kind in np.intc, np.uintc, np.longlong, np.ulonglong, np.intp, np.half, np.longdouble:
        dtype = np.dtype(kind)
        if dtype.itemsize > 8:
            with pytest.raises(TypeError, match="because JSON has no such numbers"):
                boltjson.loads("[1]", type=NDArray[kind])
        else:
            for value in [1, 2, 3], [[1, 2], [3, 4], [5, 6]]:
                check(boltjson.loads(json.dumps(value), type=NDArray[kind]), np.array(value, dtype=dtype))


def test_zero_with_a_sign():
    """`-0` is a whole number, and there is only one zero of those. `-0.0` keeps its sign."""
    for dtype in FLOATS:
        for text in "[-0]", "[-0, 1.5]", "[1, 2, -0.0, -0]", "[[-0, 1], [-0.0, 2]]", "[-0e1, -0.0]", "[1e-05, 0.0, -0.0]", "[0]":
            check(boltjson.loads(text, type=NDArray[dtype]), np.array(json.loads(text), dtype=dtype))


def test_many_small_arrays():
    """What comes after an array does not belong to it."""
    value = [[[i, i + 0.5], [i / 3, -i]] for i in range(5000)]
    arrays = boltjson.loads(json.dumps(value), type=list[NDArray[np.float64]])
    assert len(arrays) == 5000
    check(np.stack(arrays), np.array(value))


def test_many_levels():
    """Numpy has a limit, and nothing bad happens at any depth."""
    for levels in 1, 5, 30, 31, 32, 33, 34, 64, 65, 200, 1023:
        text = "[" * levels + "1" + "]" * levels
        try:
            right = np.array(boltjson.loads(text), dtype=np.float64)
        except ValueError:
            right = None
        if right is not None and right.ndim == levels:
            check(boltjson.loads(text, type=NDArray[np.float64]), right)
        else:
            with pytest.raises(boltjson.ValidationError):
                boltjson.loads(text, type=NDArray[np.float64])


def test_from_many_threads():
    value = [[i * j / 3 for i in range(50)] for j in range(40)]
    text, right, failed = json.dumps(value), np.array(value), []

    def work():
        for _ in range(50):
            if boltjson.loads(text, type=NDArray[np.float64]).tobytes() != right.tobytes():
                failed.append(1)

    threads = [threading.Thread(target=work) for _ in range(min(4, os.cpu_count() or 1))]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    assert not failed
