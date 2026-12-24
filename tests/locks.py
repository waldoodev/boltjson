"""Used by test_locks.py: several threads that try to get each other stuck.

Usage: python locks.py references|rows SECONDS
"""
import collections
import itertools
import operator
import os
import sys
import threading
import time
from functools import partial

import boltjson

# How many documents each of the threads has written.
done = [0, 0]


def drop_references(writer):
    """A reference must not be dropped while a list is locked. If the object is from another thread and that one is not
    running, Python takes care of all objects that this thread should have had a look at. Here are some whose code needs
    the same list once more, so this thread would wait for itself."""
    option = [None, boltjson.OPT_SORT_KEYS][writer]
    count, me, current, batch = 20_000, threading.get_ident(), [], {}
    position, is_over, all_three = [-1], [0], threading.Barrier(3)

    class Careless:
        def __del__(self):
            if threading.get_ident() == me:
                current.append(None)

    def make():
        """All objects are from this thread. After that, it only does things that do not let it look at them again."""
        while True:
            values = [object() for _ in range(count)]
            batch["things"] = [{"a": value} for value in values]
            batch["references"], batch["careless"] = values, [Careless() for _ in range(count // 4)]
            del values
            is_over[0], position[0] = 0, -1
            all_three.wait()
            steps, zeros = itertools.cycle([partial(sum, range(1500)), time.sleep]), iter(partial(operator.getitem, is_over, 0), 1)
            collections.deque(map(operator.call, steps, zeros), 0)
            all_three.wait()

    def drop():
        while True:
            all_three.wait()
            references, careless = batch["references"], batch["careless"]
            for i in range(count):
                while position[0] < i:
                    pass
                for _ in range(i % 12):
                    pass
                references[i] = None
                if i % 4 == 3:
                    careless.pop()
            all_three.wait()

    for job in make, drop:
        threading.Thread(target=job, daemon=True).start()
    while True:
        all_three.wait()
        for i, thing in enumerate(batch["things"]):
            # If the last one was short, the next one is written while the list around it is still locked.
            boltjson.dumps([{"a": 1}], option=option)
            current = [thing]
            position[0] = i
            boltjson.dumps(current, default=lambda value: 1, option=option)
            done[writer] += 1
        is_over[0] = 1
        all_three.wait()


short, long = [1.5, 2.5], [1.5] + [0] * 1100
row = long.copy()
rows = [row] + [0] * 70


def change_rows(writer):
    """The first row says how long the others are going to be. If it gets another length just then, this must not matter."""
    def change():
        while True:
            for _ in range(200):
                row.clear()
                row.extend(short)
            for _ in range(200):
                row[:] = long
                del row[2:]

    if writer == 0:
        threading.Thread(target=change, daemon=True).start()
    while True:
        boltjson.dumps(rows)
        done[writer] += 1


def work(writer):
    try:
        {"references": drop_references, "rows": change_rows}[sys.argv[1]](writer)
    except BaseException as error:
        print(f"{type(error).__name__} after {done} documents: {error}", flush=True)
        os._exit(1)


for writer in range(2):
    threading.Thread(target=work, args=(writer,), daemon=True).start()
now = time.monotonic()
end, before, since = now + float(sys.argv[2]), done.copy(), [now, now]
# After the end, each of them has to come up with one more document.
while now < end or any(map(operator.eq, done, before)):
    time.sleep(0.05)
    now = time.monotonic()
    for writer in range(2):
        if done[writer] != before[writer] and now < end:
            before[writer], since[writer] = done[writer], now
        elif done[writer] == before[writer] and now - since[writer] > 15:
            print(f"stuck after {done} documents", flush=True)
            os._exit(1)
print("fine", flush=True)
os._exit(0)
