"""Arrays and numbers of numpy."""
import copy
import json
import pickle
import random
import threading

import pytest

import boltjson
from things import OPTIONS, ROUNDS, SEED, needs_orjson, orjson, outcome

np = pytest.importorskip("numpy")

NUMBERS = ["f8", "f4", "f2", "i8", "i4", "i2", "i1", "u8", "u4", "u2", "u1", "?"]
TIMES = ["M8[Y]", "M8[M]", "M8[D]", "M8[h]", "M8[m]", "M8[s]", "M8[ms]", "M8[us]", "M8[ns]"]
SHAPES = [(0,), (1,), (2,), (3,), (7,), (8,), (9,), (100,), (1023,), (1024,), (1025,), (3000,), (0, 3), (3, 0), (1, 1),
          (5, 2), (5, 3), (5, 4), (5, 5), (700, 2), (400, 3), (300, 4), (2, 1000), (3, 1, 2), (2, 3, 4), (2, 2, 2, 2),
          (1, 0, 2), (2, 1, 0)]
NUMPY = boltjson.OPT_SERIALIZE_NUMPY
# All that can be written without asking numpy for anything, by their letters.
DIRECT = "?bBhHiIlLqQfd"


def array(rng, dtype, shape):
    size = int(np.prod(shape))
    kind = np.dtype(dtype)
    if dtype == "?":
        return np.array([rng.random() < 0.5 for _ in range(size)], "?").reshape(shape)
    if kind.kind in "iu":
        info = np.iinfo(kind)
        few = [0, 1, 9, 10, 99, 100, info.min, info.max, info.max - 1]
        shift = rng.randrange(kind.itemsize * 8)
        numbers = [rng.choice(few) if rng.random() < 0.2 else rng.randrange(info.min, info.max + 1) >> shift
                   for _ in range(size)]
        return np.array(numbers, kind).reshape(shape)
    style = rng.randrange(4)
    if style == 0:
        # All floats there are.
        numbers = np.frombuffer(rng.randbytes(size * kind.itemsize), kind).copy()
        return numbers.reshape(shape)
    if style == 1:
        numbers = [rng.gauss(0, 0.05) for _ in range(size)]
    elif style == 2:
        numbers = [round(rng.uniform(-1000, 1000), 2) for _ in range(size)]
    else:
        numbers = [rng.choice([0.0, -0.0, 1.0, 1e-3, 5e-5, 1e-7, 1e15, 1e16, 1e17, 65504.0, float("nan"), float("inf"), -2.5])
                   for _ in range(size)]
    with np.errstate(over="ignore"):
        return np.array(numbers, kind).reshape(shape)


@needs_orjson
@pytest.mark.parametrize("dtype", NUMBERS)
def test_arrays(dtype):
    rng = random.Random(SEED)
    for _ in range(3 * ROUNDS):
        for shape in SHAPES:
            numbers = array(rng, dtype, shape)
            for option in (NUMPY, NUMPY | orjson.OPT_INDENT_2, NUMPY | orjson.OPT_STRICT_INTEGER):
                for thing in (numbers, [numbers, 1], {"a": numbers, "b": [numbers[:1]]}):
                    expected = outcome(orjson.dumps, thing, option=option)
                    if option & orjson.OPT_STRICT_INTEGER and expected == "TypeError":
                        # The range is not checked in arrays there either, but only for some types.
                        continue
                    found = outcome(boltjson.dumps, thing, option=option)
                    assert found == expected, (dtype, shape, option)


@pytest.mark.parametrize("dtype", ["f8", "f4", "i8", "i4", "u1", "?"])
def test_other_layouts(dtype):
    """orjson refuses most of these, so they are compared with the lists of numpy itself."""
    rng = random.Random(SEED)
    numbers = array(rng, dtype, (6, 4, 5))
    if dtype in ("f8", "f4"):
        numbers = np.nan_to_num(numbers, nan=1.5, posinf=2.5, neginf=-2.5)
    swapped = numbers.astype(numbers.dtype.newbyteorder(">"))
    read_only = numbers.copy()
    read_only.flags.writeable = False
    for other in (numbers.T, numbers[::2], numbers[:, ::-1], numbers[..., 1], np.asfortranarray(numbers), swapped, read_only,
                  numbers[:, 1:3, 2:], numbers.reshape(-1)[3:77:5], numbers[0, 0, 0:0]):
        written = boltjson.dumps(other, option=NUMPY)
        if dtype == "f4":
            # These are written as short as possible for 32 bits.
            assert (np.array(json.loads(written), "f4").reshape(other.shape) == other).all()
        else:
            assert json.loads(written) == other.tolist()


def check(numbers, option=0):
    """Compares an array with the lists that numpy makes of it, alone and next to others."""
    numbers = np.asarray(numbers)
    kind = np.dtype("d") if numbers.dtype.kind == "f" else numbers.dtype.newbyteorder("=")
    # A list says nothing about how long the next one inside of it would be.
    expected = np.array(numbers.tolist(), kind).reshape(numbers.shape)
    written = [boltjson.dumps(numbers, option=NUMPY | option) for _ in range(2)]
    assert written[0] == written[1]
    found = np.array(json.loads(written[0]), kind).reshape(numbers.shape)
    if numbers.dtype.kind == "f":
        # These are written as short as possible, so there are fewer digits than in the lists.
        found, expected = found.astype(numbers.dtype.newbyteorder("=")), expected.astype(numbers.dtype.newbyteorder("="))
    assert found.tolist() == expected.tolist()
    if not option:
        both = b'{"a":%b,"b":[%b,1]}' % (written[0], written[0])
        assert boltjson.dumps({"a": numbers, "b": [numbers, 1]}, option=NUMPY) == both


@pytest.mark.parametrize("letter", DIRECT)
def test_kinds_of_arrays(letter):
    """The same numbers in arrays that are made in many ways."""
    rng = random.Random(f"{SEED} {letter}")
    for shape in [*SHAPES, (1,) * 8, (2, 1, 2, 1, 2, 1, 2, 1), (1,) * 9, (2,) * 9, (1,) * 30, (0,) * 8, (3, 0) * 5]:
        numbers = np.nan_to_num(array(rng, letter, shape), nan=0.5, posinf=1.5, neginf=-1.5).astype(letter)
        kind = numbers.dtype
        data = b"x" + numbers.tobytes()
        frozen = numbers.copy()
        frozen.setflags(write=False)
        check(numbers)
        check(numbers, boltjson.OPT_INDENT_2)
        ways = [
            frozen, pickle.loads(pickle.dumps(numbers)), copy.deepcopy(numbers), numbers.astype(kind.newbyteorder("S")),
            numbers.astype(np.dtype(kind, metadata={"a": 1})), numbers.T, np.asfortranarray(numbers), numbers[::-1],
            numbers.reshape(-1), numbers.reshape(-1)[3:], numbers[None], numbers[..., None], memoryview(numbers),
            np.broadcast_to(numbers, (2, *shape)), numbers.reshape(-1).repeat(3)[::3].reshape(shape),
        ]
        if numbers.size:
            ways.append(np.frombuffer(data, kind, offset=1).reshape(shape))
        for way in ways:
            check(way)
        text = boltjson.dumps(numbers, option=NUMPY)
        for way in ways[:5]:
            assert boltjson.dumps(way, option=NUMPY) == text


@pytest.mark.parametrize("letter", [*DIRECT, "e", "M8[s]"])
def test_empty_arrays_at_odd_addresses(letter):
    """For numpy, an array without any items is aligned wherever it is."""
    for shape in [(0,), (3, 0), (0, 3), (0,) * 9, (3, 0) * 5]:
        numbers = np.ndarray(shape, letter, bytearray(20), offset=1)
        assert numbers.flags.aligned
        written = json.dumps(numbers.tolist(), separators=(",", ":")).encode()
        assert boltjson.dumps(numbers, option=NUMPY) == written
        assert boltjson.dumps([numbers, 1], option=NUMPY) == b"[%b,1]" % written


@pytest.mark.filterwarnings("ignore::DeprecationWarning")
def test_arrays_that_change():
    """An array can become another one at any time: other numbers, another shape, another type."""
    numbers = np.arange(24)
    assert boltjson.dumps(numbers, option=NUMPY) == b"[%b]" % b",".join(b"%d" % n for n in range(24))
    numbers.shape = (4, 6)
    check(numbers)
    numbers[1] = 1000
    check(numbers)
    numbers.dtype = "i2"
    check(numbers)
    numbers.dtype = ">i4"
    check(numbers)
    numbers.dtype = "?"
    check(numbers)
    numbers = np.arange(10)
    numbers.resize((1000,), refcheck=False)
    check(numbers)
    numbers.resize((2, 2), refcheck=False)
    check(numbers)
    numbers.dtype = "i4,i4"
    with pytest.raises(boltjson.JSONEncodeError):
        boltjson.dumps(numbers, option=NUMPY)


@pytest.mark.parametrize("letter", "?hqfd")
def test_arrays_that_others_change_meanwhile(letter):
    """Numpy lets other threads run while it calculates, so the numbers can change while they are written. Each of them has
    to be a whole one, either from before or from after that."""
    numbers = np.zeros(200_000, letter)
    few = {json.dumps(np.array(n, letter).item()).encode() for n in (0, 1, 77)}
    stop = threading.Event()

    def change():
        while not stop.is_set():
            for n in (77, 1, 0):
                np.multiply(0, 1, out=numbers, casting="unsafe") if n == 0 else np.add(n, 0, out=numbers, casting="unsafe")

    thread = threading.Thread(target=change)
    thread.start()
    try:
        for _ in range(30 * ROUNDS):
            written = boltjson.dumps(numbers, option=NUMPY)
            assert set(written[1:-1].split(b",")) <= few
    finally:
        stop.set()
        thread.join()


@needs_orjson
@pytest.mark.filterwarnings("ignore::PendingDeprecationWarning")
def test_what_is_made_from_numpy():
    class Array(np.ndarray):
        pass

    class Real(np.float64):
        pass

    class Whole(np.int64):
        pass

    things = [np.matrix([[1, 2]]), np.ma.masked_array([1, 2], [True, False]), np.zeros(2).view(Array), Real(1.5), Whole(5),
              np.zeros(2, "i4,i4").view(np.recarray), np.longdouble(1.5), np.zeros((2, 3), "g"), np.zeros(3, "i4,i4"),
              np.zeros(3, "(2,)i4"), np.zeros(3, "i4,i4")["f0"].copy(), np.array([1, 2], "O"), np.array(["2020"], "M8[Y]")]
    for thing in things:
        for option in (NUMPY, 0, NUMPY | boltjson.OPT_INDENT_2, NUMPY | boltjson.OPT_PASSTHROUGH_SUBCLASS):
            for wrapped in (thing, [thing], {"a": thing}):
                found = outcome(boltjson.dumps, wrapped, lambda _: "other", option)
                assert found == outcome(orjson.dumps, wrapped, lambda _: "other", option), (type(thing), option)
                assert outcome(boltjson.dumps, wrapped, option=option) == outcome(orjson.dumps, wrapped, option=option)


def test_deep_arrays():
    """Together with the lists around it, there can be as many levels as without numpy."""
    for depth in (1, 2, 3, 8, 9):
        numbers = np.ones((1,) * depth, "i4")
        for around in range(1024 - depth - 2, 1024 - depth + 3):
            thing, plain = numbers, numbers.tolist()
            for _ in range(around):
                thing, plain = [thing], [plain]
            for option in (NUMPY, NUMPY | boltjson.OPT_INDENT_2):
                expected = outcome(boltjson.dumps, plain, option=option)
                assert outcome(boltjson.dumps, thing, option=option) == expected
                assert (expected == "TypeError") == (around + depth > 1024)


@needs_orjson
@pytest.mark.parametrize("letter", DIRECT)
def test_single_numbers_with_all_options(letter):
    rng = random.Random(f"{SEED} {letter}")
    numbers = array(rng, letter, (200 * ROUNDS,))
    # There can be two classes for the same numbers, and orjson only knows one of them.
    usual = np.dtype(numbers.dtype.str).type
    for other in OPTIONS.values():
        option = NUMPY | other
        for number in numbers[:: 1 if other == boltjson.OPT_STRICT_INTEGER else 20]:
            for wrap in (lambda x: x, lambda x: [x, 1], lambda x: {"a": x}):
                expected = outcome(orjson.dumps, wrap(usual(number)), option=option)
                assert outcome(boltjson.dumps, wrap(number), option=option) == expected, (number, option)


@needs_orjson
@pytest.mark.parametrize("dtype", TIMES)
def test_times(dtype):
    rng = random.Random(SEED)
    # What fits into the years from 1970 to 9999 or, for nanoseconds, to 2262.
    most = {"Y": 8029, "M": 8029 * 12, "D": 8029 * 365, "h": 8029 * 8760, "m": 8029 * 525600, "s": 8029 * 31536000,
            "ms": 8029 * 31536000 * 10**3, "us": 8029 * 31536000 * 10**6, "ns": 2**63 - 1}[dtype[3:-1]]
    options = [NUMPY, NUMPY | orjson.OPT_NAIVE_UTC, NUMPY | orjson.OPT_UTC_Z | orjson.OPT_NAIVE_UTC,
               NUMPY | orjson.OPT_OMIT_MICROSECONDS, NUMPY | orjson.OPT_INDENT_2]
    for _ in range(30 * ROUNDS):
        times = np.array([rng.randrange(most) >> rng.randrange(20) for _ in range(rng.randrange(1, 20))], "i8").view(dtype)
        for option in options:
            assert boltjson.dumps(times, option=option) == orjson.dumps(times, option=option)
            assert boltjson.dumps(times[0], option=option) == orjson.dumps(times[0], option=option)


def test_no_time():
    """orjson writes something from the year 1677 for those in arrays."""
    times = np.array(["2020-01-02", "NaT"], "M8[D]")
    assert boltjson.dumps(times, option=NUMPY) == b'["2020-01-02T00:00:00",null]'
    assert boltjson.dumps(times[1], option=NUMPY) == b"null"


@needs_orjson
@pytest.mark.parametrize("dtype", NUMBERS)
def test_single_numbers(dtype):
    rng = random.Random(SEED)
    for number in array(rng, dtype, (300 * ROUNDS,)):
        for option in (NUMPY, None, *OPTIONS.values()):
            for thing in (number, [number], {"a": number}):
                expected = outcome(orjson.dumps, thing, option=option)
                assert outcome(boltjson.dumps, thing, option=option) == expected, (thing, option)
            # orjson refuses arrays without any dimension.
            assert outcome(boltjson.dumps, np.array(number), option=option) == outcome(boltjson.dumps, number, option=option)


def test_what_cannot_be_written():
    things = [np.array(["a"]), np.array([b"a"]), np.array([1j]), np.array([None]), np.array([(1, 2)], "i4,i4"),
              np.timedelta64(5, "s"), np.array([5], "m8[s]"), np.datetime64("20000-01-01"), np.array(["20000-01-01"], "M8[D]"),
              np.complex128(1), np.bytes_(b"a")]
    for thing in things:
        for option in (NUMPY, None):
            with pytest.raises(boltjson.JSONEncodeError):
                boltjson.dumps(thing, option=option)
            if thing.dtype.kind != "M":
                assert boltjson.dumps([thing], lambda x: "other", option) == b'["other"]'


@needs_orjson
@pytest.mark.parametrize("dtype", ["f8", "f4", "i8", "i4", "u2", "?"])
def test_all_places(dtype):
    """The text is written in parts, so let the array end at each place of one."""
    rng = random.Random(SEED)
    for count in (1, 5, 40):
        numbers = array(rng, dtype, (count,))
        for length in range(7400, 8200):
            thing = ["x" * length, numbers, numbers]
            assert boltjson.dumps(thing, option=NUMPY) == orjson.dumps(thing, option=NUMPY)
