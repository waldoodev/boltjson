"""Large documents are read without Python's garbage collector. Nobody must be able to notice that, except for the time."""
import gc
import json
import sys
import threading

import pytest

import boltjson
from things import outcome

SMALL = b'{"a": [1, {}]}'
LARGE = json.dumps([{"id": i, "tags": [[], {}]} for i in range(20_000)]).encode()
BROKEN = LARGE[:-1]
WRONG = LARGE.replace(b"19000", b"19000x")


def is_locked():
    return getattr(sys, "_is_gil_enabled", lambda: True)()


@pytest.fixture(autouse=True)
def leave_it_as_it_was():
    yield
    gc.enable()


@pytest.mark.parametrize("is_enabled", [True, False])
def test_it_is_on_or_off_as_before(is_enabled):
    gc.enable() if is_enabled else gc.disable()
    for document in (SMALL, LARGE, BROKEN, WRONG, b"", LARGE.decode(), bytearray(LARGE)):
        outcome(boltjson.loads, document)
        assert gc.isenabled() == is_enabled
        outcome(boltjson.loads, document, repair=True)
        assert gc.isenabled() == is_enabled
    stream = boltjson.Stream()
    for i in range(0, len(LARGE), 50_000):
        stream.feed(LARGE[i:i + 50_000])
        assert gc.isenabled() == is_enabled
    assert stream.close() == json.loads(LARGE)
    assert gc.isenabled() == is_enabled


def test_there_are_no_collections_meanwhile():
    if not is_locked():
        pytest.skip("others could need it meanwhile")
    kept = boltjson.loads(LARGE)
    gc.collect()
    phases = []
    gc.callbacks.append(lambda phase, info: phases.append(phase))
    try:
        for _ in range(5):
            kept = boltjson.loads(LARGE)
            # From 3.12 on, a collection that is due runs a bit later.
            during = len(phases)
        assert during == 0
    finally:
        gc.callbacks.pop()
    assert len(kept) == 20_000


def test_garbage_goes_away_later():
    """What others leave behind does not stay forever."""
    if not is_locked():
        pytest.skip("this Python waits until it needs a lot more memory than before")

    class Loop:
        alive = 0

        def __init__(self):
            self.me = self
            Loop.alive += 1

        def __del__(self):
            Loop.alive -= 1

    document = LARGE[:LARGE.index(b"}, {", 40_000) + 1] + b"]"
    most = 0
    for _ in range(4000):
        Loop()
        boltjson.loads(document)
        most = max(most, Loop.alive)
    # Python collects them after some hundred new objects. From 3.13 on, that can be 2000.
    assert most < 3000


def test_other_threads_do_not_see_it():
    if not is_locked():
        pytest.skip("it stays on in this Python")
    seen, stop = set(), threading.Event()

    def watch():
        while not stop.is_set():
            seen.add(gc.isenabled())

    def work():
        for _ in range(20):
            boltjson.loads(LARGE)

    threads = [threading.Thread(target=work) for _ in range(4)]
    watcher = threading.Thread(target=watch)
    for thread in (watcher, *threads):
        thread.start()
    for thread in threads:
        thread.join()
    stop.set()
    watcher.join()
    assert seen == {True}
    assert gc.isenabled()
