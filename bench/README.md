# Benchmarks

Everything behind the numbers. The numbers themselves, and how to run it all yourself, are in [docs/benchmarks.md](../docs/benchmarks.md).

| | |
|---|---|
| `python` | the races between Python libraries. `py_race.py` is the main one, `contenders.py` has the libraries and `models.py` the classes. `orjson_suite.py` runs orjson's own tests with boltjson, and `crashes.py` has the values that end a process |
| `race.py`, `rust`, `cpp` | the race of the engine against Rust and C++ |
| `repair` | how often the original data of a broken text comes back. `damage.py` breaks it |
| `stream` | how long it takes to follow an answer that is still coming in |
| `results` | the results as JSON |
| `report.py` | draws the charts and fills in the tables of the docs from `results` |
| `all.sh` | runs all races for Python, one after the other |
| `get_data.py`, `make_small.py`, `make_vectors.py` | get or make the documents |
| `get_rivals.py`, `requirements.txt` | get the other libraries |
| `machine.py` | keeps a race on one core, so that its times mean something |
| `from_log.py` | takes the results out of the logs of GitHub's computers |

`data`, `rivals`, `tools` and `out` appear when you run something. Git ignores them.
