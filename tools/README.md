# Tools

What I use while working on boltjson. You don't need any of it to build or test the package, [CONTRIBUTING.md](../CONTRIBUTING.md) has all you need for that. Most of it only runs on Windows, because that's what I have. Each file says at the top what it does and how to start it.

Downloads and results end up in `bench/tools` and `bench/out`. Git ignores both.

## setup

Gets what the other tools need. Nothing gets installed.

| | |
|---|---|
| `get_llvm.py` | the linker, and the library for fuzzing |
| `get_pythons.py` | other versions of Python |
| `get_std.py` | Rust's own library for other systems |

## build

| | |
|---|---|
| `py_build.sh` | builds the Python package for trying it out, and can keep a version for later |
| `pythons.py` | builds it for other versions of Python and runs all tests with them |
| `wheel.sh` | builds a package like the one for release and tests it in an empty environment |
| `powers.py` | writes `crates/core/src/read/powers.rs` |
| `third_party.py` | writes `THIRD-PARTY.md` |
| `absolute_links.py` | makes the links in the README work on PyPI and crates.io |
| `where.py` | finds each version of Python on GitHub's computers |
| `shot.py` | takes pictures of the charts, to look at them |

## check

Is the code right?

| | |
|---|---|
| `test.sh`, `seeds.sh`, `py_seeds.py` | the tests, also with other random numbers |
| `mutants.py` | plants mistakes in a copy of the code and looks if a test notices |
| `fuzz.sh`, `fuzz_all.sh`, `fuzz_sections.c` | the fuzz targets on Windows |
| `linux.py` | all tests on Linux in an emulator, for Intel and ARM |
| `other_systems.py` | does it compile for all systems? |
| `other_processors.py`, `py_other_processors.py`, `wasi.mjs` | the tests on processors that can do less than mine |
| `outside.py` | finds vector code that is not compiled for vectors |
| `recursion.py`, `py_stack.py`, `py_memory.py` | functions that call themselves, the stack for deep documents, and what happens without enough memory |
| `same_code.py`, `same_repair.py`, `same_stream.py` | compare the machine code, the repair or the stream of two builds |
| `real_files.py` | breaks real files and repairs them again |
| `names.py`, `clippy.py` | look for mistakes without running the code |
| `holes.py` | known security holes in the libraries underneath |
| `limited.py` | runs a program with a limit for memory and time |
| `packages.py` | starts each package that was built for the release, with the Python that it is for |
| `explain.py` | puts the reason on the page of the run if something fails on GitHub |

## speed

Where does the time go? For comparing with other libraries, see [bench](../bench).

| | |
|---|---|
| `duel.py`, `py_duel.py` | compare two versions of boltjson much more exactly than a race |
| `prof.py`, `py_prof.py`, `sampler` | show which lines the time goes to |
| `py_items.py` | the time for one value of each kind |
| `py_faults.py`, `frames.py` | how much memory is asked for, and how much stack each function takes |
| `make_varied.py` | variants of each document, so that nobody can learn one by heart |
