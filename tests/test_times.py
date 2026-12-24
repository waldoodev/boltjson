"""Dates, times and zones. The usual ones are compared with those of orjson."""
import datetime
import json
import os
import random
import zoneinfo

import pytest

import boltjson
from things import OPTIONS, ROUNDS, SEED, needs_orjson, orjson

pytz = pytest.importorskip("pytz")
tz = pytest.importorskip("dateutil.tz")
if os.name == "nt":
    pytest.importorskip("tzdata")

NAMES = [
    "UTC", "Europe/Warsaw", "Europe/Amsterdam", "Asia/Shanghai", "America/New_York", "Asia/Kolkata", "Asia/Kathmandu",
    "Australia/Adelaide", "America/St_Johns", "Africa/Monrovia", "Pacific/Apia", "Pacific/Kiritimati", "Etc/GMT+12",
]
HOW_TIMES_LOOK = [0, *(OPTIONS[f"OPT_{name}"] for name in ("NAIVE_UTC", "UTC_Z", "OMIT_MICROSECONDS"))]
FIRST, LAST = datetime.datetime.min, datetime.datetime.max


def zones(name):
    yield pytz.timezone(name)
    yield tz.gettz(name)
    yield zoneinfo.ZoneInfo(name)


def times(rng, count):
    """Times that are not next to the first or the last one."""
    for _ in range(count):
        start = rng.choice([datetime.datetime(1970, 1, 1), datetime.datetime(1900, 1, 1), datetime.datetime(2, 1, 1)])
        yield start + datetime.timedelta(
            days=rng.randrange(365 * rng.choice([1, 60, 130, 7000])), seconds=rng.randrange(86_400),
            microseconds=rng.choice([0, 0, 1, 7, 1000, 120_000, 999_999]))


@needs_orjson
@pytest.mark.parametrize("name", NAMES)
def test_zones(name):
    rng = random.Random(f"{SEED} {name}")
    for zone in zones(name):
        for time in times(rng, 400 * ROUNDS):
            for when in (time.replace(tzinfo=zone), time.replace(tzinfo=zone, fold=1)):
                option = sum({rng.choice(HOW_TIMES_LOOK), rng.choice(HOW_TIMES_LOOK)})
                expected = orjson.dumps(when, option=option)
                assert boltjson.dumps(when, option=option) == expected, (when, zone, option)
        if hasattr(zone, "localize"):
            for time in times(rng, 100 * ROUNDS):
                when = zone.localize(time)
                assert boltjson.dumps([when, {"at": when}]) == orjson.dumps([when, {"at": when}]), (when, zone)


@pytest.mark.parametrize("name", NAMES)
def test_first_and_last_time(name):
    """Zones of pytz want to go to the next day here, and there is none. (This ends the process with orjson.)"""
    for zone in zones(name):
        for time in (FIRST, LAST, FIRST.replace(second=1), LAST.replace(microsecond=0)):
            text = boltjson.dumps(time.replace(tzinfo=zone)).decode()
            clock, offset = text[1:-7], text[-7:-1]
            assert clock == time.isoformat(), (text, zone)
            hours, minutes = map(int, offset[1:].split(":"))
            assert offset[0] in "+-" and hours < 24 and minutes < 60, (text, zone)


@needs_orjson
def test_as_names():
    times = [zone.localize(datetime.datetime(2020, month, 1, 5)) for zone in map(pytz.timezone, NAMES) for month in (1, 7)]
    times += [datetime.datetime(2020, 7, 1, tzinfo=pytz.timezone(name)) for name in NAMES]
    names = {when: i for i, when in enumerate(times)}
    option = boltjson.OPT_NON_STR_KEYS
    assert boltjson.dumps(names, option=option) == orjson.dumps(names, option=option)


class Zone(datetime.tzinfo):
    """A zone with a mind of its own."""

    def __init__(self, offset, normalize=None):
        self.offset = offset
        if normalize is not None:
            self.normalize = normalize

    def utcoffset(self, when):
        if isinstance(self.offset, BaseException):
            raise self.offset
        return self.offset


HOUR = datetime.timedelta(hours=1)


@pytest.mark.parametrize("offset, text", [
    (None, ""), (HOUR, "+01:00"), (-HOUR, "-01:00"), (datetime.timedelta(0), "+00:00"),
    (datetime.timedelta(seconds=29), "+00:00"), (datetime.timedelta(seconds=-29), "+00:00"),
    (datetime.timedelta(seconds=30), "+00:01"), (datetime.timedelta(seconds=-30), "-00:01"),
    (datetime.timedelta(seconds=3599), "+01:00"), (datetime.timedelta(hours=24, microseconds=-1), "+23:59"),
    (datetime.timedelta(hours=-24, microseconds=1), "-23:59"),
])
def test_offsets(offset, text):
    when = datetime.datetime(2020, 1, 2, 3, 4, 5, tzinfo=Zone(offset))
    assert boltjson.dumps(when).decode() == f'"2020-01-02T03:04:05{text}"'


@pytest.mark.parametrize("zone, cause", [
    (Zone(ValueError("no")), ValueError), (Zone("1"), None), (Zone(datetime.timedelta(days=1)), ValueError),
    (Zone(5), None), (Zone(HOUR, lambda when: 1 / 0), ZeroDivisionError), (Zone(HOUR, lambda when: None), AttributeError),
    (Zone(HOUR, 5), None),
])
def test_zones_that_do_not_work(zone, cause):
    when = datetime.datetime(2020, 1, 2, 3, 4, 5, tzinfo=zone)
    for thing in (when, [when], {"a": when}):
        with pytest.raises(boltjson.JSONEncodeError) as error:
            boltjson.dumps(thing)
        assert type(error.value.__cause__) is (cause or type(None))
    assert boltjson.dumps([1]) == b"[1]"


def fixed(minutes):
    return datetime.timezone(datetime.timedelta(minutes=minutes))


def test_all_whole_offsets():
    """The offsets of some zones are remembered, so let them come in all kinds of orders. Some are the same object, and
    some are only equal."""
    rng = random.Random(SEED)
    when = datetime.datetime(2020, 1, 2, 3, 4, 5)
    times = [when.replace(tzinfo=fixed(minutes)) for minutes in range(-1439, 1440)]
    few = [when.replace(tzinfo=fixed(minutes)) for minutes in (0, 60, -60, 330, 345, -210, 840, -720, 5)]
    orders = [times, times[::-1], [time for time in times for _ in range(3)], few * 50, rng.choices(times + few * 100, k=9000)]
    for order in orders:
        assert json.loads(boltjson.dumps(order)) == [time.isoformat() for time in order]


def test_zones_that_nobody_has_any_more():
    """The next one can get the same place in the memory."""
    for i in range(20_000 * ROUNDS):
        when = datetime.datetime(2020, 1, 2, 3, 4, 5, tzinfo=fixed(i * 7 % 2879 - 1439))
        assert boltjson.dumps(when).decode() == f'"{when.isoformat()}"'
        if i % 5 == 0:
            again = when.replace(tzinfo=fixed(i % 1000))
            assert boltjson.dumps([when, again, when]) == f'["{when.isoformat()}","{again.isoformat()}","{when.isoformat()}"]'.encode()


class Other(zoneinfo.ZoneInfo):
    """Has its own idea of what time it is."""

    def utcoffset(self, when):
        return datetime.timedelta(minutes=7)


@pytest.mark.parametrize("name", NAMES)
def test_zones_by_name(name):
    """The same as `test_zones`, but without orjson: Python knows this as well."""
    rng = random.Random(f"{SEED} {name}")
    zone, again, other = zoneinfo.ZoneInfo(name), zoneinfo.ZoneInfo.no_cache(name), Other(name)
    for time in times(rng, 300 * ROUNDS):
        for fold in (0, 1):
            offset = time.replace(tzinfo=zone, fold=fold).utcoffset()
            # Only whole minutes can be written, so this is the nearest one.
            seconds = round(offset.total_seconds())
            minutes = (abs(seconds) + 30) // 60
            text = f"{time.isoformat()}{'-' if seconds < 0 else '+'}{minutes // 60:02}:{minutes % 60:02}"
            row = [time.replace(tzinfo=one, fold=fold) for one in (zone, again, other)]
            assert json.loads(boltjson.dumps(row)) == [text, text, time.isoformat() + "+00:07"]


def test_interrupts_are_no_errors_of_values():
    when = datetime.datetime(2020, 1, 2, tzinfo=Zone(KeyboardInterrupt()))
    with pytest.raises(KeyboardInterrupt):
        boltjson.dumps(when)
