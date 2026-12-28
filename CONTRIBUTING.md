# Contributing

Bug reports, ideas and pull requests are welcome. For anything bigger than a small fix, open an issue first, so we can agree on the direction before you spend time on it.

## Getting started

You need a recent stable Rust and Python 3.10 or newer. In a virtual environment:

```sh
git clone https://github.com/waldoodev/boltjson
cd boltjson
pip install . -r tests/requirements.txt orjson pydantic attrs
python -m pytest tests -q       # the Python package
cargo test -p boltjson          # the engine
```

Many tests compare with orjson. Without it, they are skipped.

## Before you open a pull request

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p boltjson-python --no-default-features -- -D warnings
```

CI runs the same checks and all tests, on Windows, macOS and Linux and on every version of Python.

## What a change should look like

- A change in behavior comes with a test. If it fixes a bug, the test fails without the fix.
- No `unsafe` outside of `crates/peek`. The compiler refuses it there anyway. The rules for `peek` are at the top of its `lib.rs`, and a change that weakens one of them won't be merged, no matter how much faster it is.
- What was remembered from other documents may only change the speed, never the result.
- If a change is meant to make something faster, say what you measured, and with what. `bench/python/py_race.py` compares libraries.
- The repair has two sets of documents. Look at failures in the first one as much as you want (`bench/repair/compare.py --show KIND`). The held-out ones are only for the totals. Otherwise the number in the README would mean nothing. `tools/check/real_files.py` puts any files of yours into answers, breaks them, and shows what comes out in another way than it went in.
- Comments say why, not what.
- No new dependency without a good reason.

[docs/how-it-works.md](docs/how-it-works.md) has a map of the code.

## More random tests

```sh
BOLTJSON_SEED=7 BOLTJSON_ROUNDS=5 python -m pytest tests -q
cargo +nightly fuzz run read -- -dict=fuzz/json.dict      # or: repair, stream, write
```

## The page to try it

`web` has the page where people can try the repair. The first command makes it, and the second one uses it in Chrome or Edge like a visitor would:

```sh
python web/build.py
node web/test.mjs
```

## My tools

`tools` has what I use while working on the code. Most of it only runs on Windows, because that's what I have. This one is good to know, and it also has a part for Linux and macOS:

```sh
python tools/check/mutants.py numbers      # without a word: all of them, and that takes about half an hour
```

It plants mistakes in a copy of the code, one at a time, and runs the tests with each. If there's a mistake that no test notices, a test is missing.

If you change code with vectors, your computer probably only tests the version for AVX2. These two test the others. The second one needs [Node](https://nodejs.org) and `rustup target add wasm32-wasip1`:

```sh
python tools/check/py_other_processors.py old_intel   # the Python package without AVX2, on Windows and Linux
python tools/check/other_processors.py                # the engine as WebAssembly, with and without vectors
```

If you only have Windows, like me: `tools/check/linux.py` runs all tests on Linux in an emulator, for Intel and for ARM, and `tools/check/other_systems.py` checks that everything compiles for all systems.

## Reporting a bug

The document that goes wrong is worth more than anything else, as short as you can get it. If you can't share it, change the texts in it and check that it still goes wrong.

If a document from outside makes the process crash, please don't open an issue. Report it [in private](https://github.com/waldoodev/boltjson/security/advisories/new) instead.
