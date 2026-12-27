# Benchmarks

All numbers in the README and on this page, how they were measured, and how to do it again. The tables are filled in by a script from the files in [bench/results](../bench/results), so nobody has to copy numbers by hand.

## How it was measured

- One fast core of an Intel i5-13600KF (AVX2, no AVX-512), 32 GB of memory, Windows 11, Python 3.12.10, in December 2026.
- Each library runs in a process of its own, always on the same core, with high priority. They take turns, seven rounds, and each round takes 0.3 seconds for one library and one file. The tables show the middle one of the seven.
- It's my normal PC, so other programs were running too. Repeat it, and the numbers move by some percent. Don't care about differences of 5 %.
- Every library gets its fastest way from `bytes` to Python objects and back to `bytes`. For fastsimdjson that's `dumpb`, for ssrjson `dumps_to_bytes`. If a library can only write a `str`, encoding it is part of its time.
- Every process holds 32 MB of other memory. In a process with almost none, Windows takes the memory of large results back each time and hands it out again page by page. This hits all libraries, but not all of them each time, so it would be luck who wins.
- Python's garbage collector is on, as it is in your program.

The versions: orjson 3.13.0, fastsimdjson 2.3.0, ssrjson 0.0.27, msgspec 0.23.0, pydantic 2.13.4, jiter 0.21.0, yyjson 4.0.6, pysimdjson 8.0.0, ujson 6.1.0, python-rapidjson 1.26, json_repair 0.64.10, jsonrepair 3.15.0.

## Python: whole files

twitter.json, citm_catalog.json, github_events.json and canada.json are the files that everybody uses for this. They come from the [simdjson](https://github.com/simdjson/simdjson) repository. The embeddings are 100 vectors with 1,536 numbers each, made by [a script](../bench/make_vectors.py).

Reading, in µs:

<!-- all loads -->
| µs | boltjson | fastsimdjson | ssrjson | jiter | orjson | yyjson | msgspec | ujson | pysimdjson | json | rapidjson |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **523** | 601 | 712 | 889 | 929 | 977 | 1,150 | 1,460 | 1,621 | 2,697 | 2,834 |
| citm_catalog.json, 1.7 MB | **1,062** | 1,256 | 1,896 | 2,193 | 2,230 | 2,665 | 2,493 | 3,807 | 3,571 | 5,984 | 6,899 |
| github_events.json, 65 KB | **40.1** | 42.4 | 41.4 | 49.2 | 50.5 | 88.8 | 60.1 | 115.8 | 98.1 | 158.9 | 161.4 |
| twitter.json without spaces, 467 KB | **522** | 597 | 668 | 818 | 911 | 1,037 | 994 | 1,314 | 1,620 | 2,348 | 2,936 |
| canada.json, 2.3 MB | **2,497** | 3,390 | 4,599 | 5,098 | 5,259 | 4,461 | 5,826 | 10,654 | 5,975 | 25,085 | 40,944 |
| embeddings, 2.0 MB | **1,432** | 3,092 | 3,193 | 3,647 | 3,575 | 3,886 | 4,124 | 6,785 | 4,205 | 13,411 | 22,194 |
<!-- /all loads -->

Writing, in µs:

<!-- all dumps -->
| µs | boltjson | ssrjson | fastsimdjson | orjson | jiter | msgspec | yyjson | rapidjson | ujson | json |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **71.5** | 101.0 | 167.0 | 177.9 | 218.0 | 222.3 | 1,172.8 | 1,379.3 | 1,410.2 | 2,254.5 |
| citm_catalog.json, 1.7 MB | **194** | 254 | 270 | 333 | 533 | 358 | 1,566 | 2,341 | 2,127 | 3,258 |
| github_events.json, 65 KB | **7.37** | 10.58 | 13.09 | 15.72 | 21.69 | 23.35 | 58.00 | 90.05 | 103.10 | 182.90 |
| twitter.json without spaces, 467 KB | **73.3** | 104.6 | 173.2 | 178.9 | 223.7 | 226.2 | 1,242.9 | 1,296.2 | 1,402.8 | 2,224.4 |
| canada.json, 2.3 MB | **1,110** | 1,893 | 3,097 | 1,827 | 3,652 | 3,581 | 4,760 | 33,135 | 8,954 | 33,645 |
| embeddings, 2.0 MB | **993** | 1,987 | 2,938 | 3,783 | 4,127 | 6,522 | 5,031 | 33,342 | 9,490 | 31,620 |
<!-- /all dumps -->

With `OPT_SORT_KEYS`, with `OPT_INDENT_2`, and with both. A dash means that the library can't do that.

<!-- all styles -->
| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, names in order | **91.5** | 802.4 | - | 352.0 | 436.2 | 3,031.6 |
| twitter.json, indented | **80.6** | 271.2 | 218.4 | 213.7 | 581.6 | 7,518.4 |
| twitter.json, both | **111** | 839 | - | 390 | 796 | 8,336 |
| citm_catalog.json, names in order | **239** | 1,009 | - | 439 | 481 | 4,360 |
| citm_catalog.json, indented | **467** | 709 | 723 | 640 | 1,553 | 27,081 |
| citm_catalog.json, both | **476** | 1,313 | - | 705 | 1,566 | 27,522 |
| github_events.json, names in order | **9.09** | 52.80 | - | 25.30 | 35.48 | 235.30 |
| github_events.json, indented | **8.60** | 20.00 | 12.90 | 18.86 | 60.80 | 617.85 |
| github_events.json, both | **10.5** | 56.5 | - | 28.1 | 70.8 | 681.7 |
<!-- /all styles -->

### With the unsafe part switched off

`dumps` gets much of its speed from [reading Python's objects right from memory](how-it-works.md#where-the-unsafe-code-is). With `BOLTJSON_SAFE=1` it doesn't do that, and writing takes this long, in µs. Reading is the same with and without it.

<!-- safe -->
| µs | boltjson | with `BOLTJSON_SAFE=1` | fastsimdjson | ssrjson | orjson |
|---|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **71.3** | 146.8 | 164.9 | 100.6 | 174.8 |
| citm_catalog.json, 1.7 MB | **194** | 329 | 271 | 250 | 329 |
| github_events.json, 65 KB | **7.14** | 14.20 | 13.32 | 10.65 | 16.18 |
| twitter.json without spaces, 467 KB | **71.5** | 146.5 | 167.0 | 104.6 | 179.3 |
| canada.json, 2.3 MB | 1,134 | **1,122** | 3,097 | 1,881 | 1,812 |
| embeddings, 2.0 MB | 1,060 | **1,007** | 2,925 | 2,052 | 3,801 |
<!-- /safe -->

### What these numbers don't show

Benchmarks like this one use the same file again and again, and boltjson remembers what documents look like. So I also measured what happens when that doesn't help as much:

- **20 different files.** That's twitter.json with the tweets in another order and with other texts and numbers in each file, written in turns: boltjson 82 µs, ssrjson 112 µs, fastsimdjson 189 µs, orjson 190 µs, msgspec 254 µs.
- **Objects that are new each time.** Python keeps the UTF-8 of a text like `é` once a library has asked for it, so writing the same objects again is faster than writing them the first time. For the objects of twitter.json that `json` has just made, the first `dumps` takes 122 µs with boltjson, 183 µs with ssrjson, 222 µs with fastsimdjson and 268 µs with orjson. For github_events.json it's 14.6 µs with boltjson and 11.9 µs with ssrjson, so ssrjson wins that one. That's because `json` makes new strings for the names in each document. boltjson and orjson use the same ones again, and with objects from them boltjson is ahead there too: 9.7 against 12.4 µs, and 8.7 against 11.7 µs.
- **Results that are kept.** If a program keeps the last eight results instead of dropping each one, reading twitter.json takes 545 µs with boltjson, 609 µs with fastsimdjson, 710 µs with ssrjson and 958 µs with orjson.

## Python: other computers

The same files on three computers that GitHub lends out, with Python 3.14. They are virtual machines, and others use the same hardware at the same time, so these numbers move more than the ones above. Only compare what is in the same table.

### AMD EPYC 9V74, Linux

Reading, in µs:

<!-- AMD loads -->
| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **954** | 1,105 | 1,268 | 1,373 | 1,712 | 4,945 |
| citm_catalog.json, 1.7 MB | 3,156 | **3,086** | 3,801 | 3,738 | 4,797 | 11,061 |
| github_events.json, 65 KB | 92.6 | **81.3** | 81.7 | 97.6 | 113.0 | 297.9 |
| twitter.json without spaces, 467 KB | **948** | 1,028 | 1,191 | 1,324 | 1,521 | 4,417 |
| canada.json, 2.3 MB | **8,213** | 10,507 | 10,674 | 11,101 | 12,064 | 46,668 |
| embeddings, 2.0 MB | **5,313** | 8,551 | 7,030 | 7,682 | 7,871 | 20,079 |
<!-- /AMD loads -->

Writing, in µs:

<!-- AMD dumps -->
| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **143** | 299 | 176 | 274 | 375 | 2,985 |
| citm_catalog.json, 1.7 MB | **406** | 516 | 441 | 591 | 647 | 4,528 |
| github_events.json, 65 KB | **13.2** | 21.0 | 16.9 | 24.2 | 37.7 | 249.3 |
| twitter.json without spaces, 467 KB | **141** | 292 | 177 | 274 | 377 | 4,230 |
| canada.json, 2.3 MB | **1,455** | 3,400 | 2,495 | 3,400 | 4,825 | 61,582 |
| embeddings, 2.0 MB | **1,350** | 3,684 | 4,056 | 5,676 | 9,207 | 55,248 |
<!-- /AMD dumps -->

### ARM Neoverse N2, Linux

Reading, in µs:

<!-- ARM loads -->
| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **1,012** | 1,063 | 1,230 | 1,210 | 1,479 | 4,236 |
| citm_catalog.json, 1.7 MB | **2,571** | 2,793 | 3,560 | 3,381 | 4,376 | 8,330 |
| github_events.json, 65 KB | 93.1 | 91.7 | **82.8** | 92.3 | 105.0 | 254.9 |
| twitter.json without spaces, 467 KB | **990** | 1,025 | 1,142 | 1,170 | 1,335 | 3,784 |
| canada.json, 2.3 MB | 9,437 | **7,509** | 8,772 | 8,345 | 9,799 | 34,598 |
| embeddings, 2.0 MB | 8,149 | 6,164 | 5,584 | **5,159** | 6,729 | 16,806 |
<!-- /ARM loads -->

Writing, in µs:

<!-- ARM dumps -->
| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **168** | 306 | 179 | 264 | 343 | 2,666 |
| citm_catalog.json, 1.7 MB | **363** | 484 | 408 | 539 | 613 | 4,711 |
| github_events.json, 65 KB | **13.3** | 19.6 | 17.2 | 24.5 | 34.9 | 279.3 |
| twitter.json without spaces, 467 KB | **168** | 297 | 178 | 263 | 343 | 3,311 |
| canada.json, 2.3 MB | **2,035** | 2,647 | 2,296 | 3,190 | 3,554 | 47,795 |
| embeddings, 2.0 MB | **2,094** | 2,991 | 3,234 | 3,945 | 6,549 | 43,088 |
<!-- /ARM dumps -->

### Apple M2 Pro, macOS

Reading, in µs:

<!-- Apple loads -->
| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **715** | 760 | 952 | 902 | 1,174 | 3,705 |
| citm_catalog.json, 1.7 MB | **1,942** | 2,013 | 2,581 | 2,445 | 3,311 | 8,103 |
| github_events.json, 65 KB | 72.5 | **68.9** | 70.4 | 73.2 | 89.0 | 248.4 |
| twitter.json without spaces, 467 KB | 684 | **665** | 797 | 863 | 1,052 | 2,905 |
| canada.json, 2.3 MB | 7,725 | **5,856** | 7,023 | 6,824 | 8,006 | 29,564 |
| embeddings, 2.0 MB | 6,647 | 4,359 | 4,713 | **4,131** | 5,555 | 14,393 |
<!-- /Apple loads -->

Writing, in µs:

<!-- Apple dumps -->
| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **127** | 230 | 139 | 216 | 302 | 2,332 |
| citm_catalog.json, 1.7 MB | **278** | 377 | 320 | 438 | 498 | 3,610 |
| github_events.json, 65 KB | **11.0** | 18.2 | 14.3 | 24.2 | 35.4 | 275.5 |
| twitter.json without spaces, 467 KB | **122** | 202 | 140 | 215 | 299 | 2,307 |
| canada.json, 2.3 MB | **1,531** | 1,825 | 1,548 | 2,867 | 3,105 | 41,435 |
| embeddings, 2.0 MB | 1,569 | 1,846 | **1,554** | 5,805 | 6,947 | 36,723 |
<!-- /Apple dumps -->

## Python: small documents

In ns. Here the call itself takes most of the time, and that's where ssrjson and msgspec are better.

Reading:

<!-- tiny loads -->
| ns | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| null, 4 bytes | 31.5 | 31.2 | **20.4** | 54.5 | 25.2 | 888.6 |
| number, 5 bytes | 44.4 | 68.7 | **27.5** | 61.1 | 35.2 | 934.6 |
| short text, 13 bytes | 35.2 | 39.3 | **30.2** | 68.7 | 34.4 | 914.5 |
| empty dict, 2 bytes | 36.4 | 41.7 | 26.6 | **21.7** | 33.5 | 907.8 |
| message, 27 bytes | 56.7 | 65.9 | **51.6** | 97.8 | 66.4 | 996.9 |
| answer, 74 bytes | **110** | 216 | 192 | 294 | 261 | 1,528 |
| chat, 348 bytes | **382** | 477 | 437 | 566 | 562 | 2,352 |
| people, 1,638 bytes | 2,467 | 2,706 | **2,249** | 2,987 | 2,936 | 8,258 |
<!-- /tiny loads -->

Writing:

<!-- tiny dumps -->
| ns | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| null, 4 bytes | 35.8 | 77.5 | **20.6** | 38.5 | 24.7 | 1,007.7 |
| number, 5 bytes | 36.5 | 79.8 | **22.0** | 39.9 | 25.5 | 1,058.5 |
| short text, 13 bytes | 37.0 | 82.0 | 73.4 | 44.7 | **26.2** | 532.9 |
| empty dict, 2 bytes | 35.5 | 81.0 | 76.6 | 38.9 | **23.4** | 1,027.8 |
| message, 27 bytes | 40.6 | 95.5 | 82.5 | 56.3 | **40.1** | 1,251.6 |
| answer, 74 bytes | **67.3** | 153.7 | 137.7 | 110.8 | 153.5 | 1,850.0 |
| chat, 348 bytes | **138** | 250 | 211 | 232 | 381 | 3,146 |
| people, 1,638 bytes | **470** | 979 | 812 | 1,028 | 1,531 | 9,745 |
<!-- /tiny dumps -->

## Python: other types

Writing 1,000 values of each kind, in µs. A dash means that the library can't write them without a `default` function. `json` always gets such a function.

<!-- types -->
| µs for 1,000 | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| dicts, to compare | **37.4** | 72.2 | 58.0 | 69.4 | 117.8 | 580.5 |
| dataclasses | **57.1** | - | - | 87.8 | 148.2 | 740.1 |
| dataclasses with `slots` | **93.7** | - | - | 372.7 | 236.3 | 1,582.6 |
| tuples | **31.4** | 50.9 | 37.1 | 35.1 | 76.6 | 413.3 |
| `datetime` in UTC | **9.43** | - | - | 62.50 | 9.89 | 954.80 |
| `datetime` with +02:00 | **10.3** | - | - | 65.7 | 20.1 | 955.8 |
| `datetime`, each with a time zone of its own | **16.1** | - | - | 63.6 | 20.4 | 955.0 |
| `datetime` with a `ZoneInfo` | **42.2** | - | - | 491.5 | 60.2 | 1,007.0 |
| `datetime` without a time zone | **8.69** | - | - | 16.65 | 10.22 | 699.60 |
| `date` | **5.11** | - | - | 9.29 | 5.90 | 438.20 |
| UUIDs | **13.0** | - | - | 32.0 | 48.3 | 781.2 |
| enums | **17.6** | 91.5 | - | 64.8 | 24.4 | 459.3 |
| enums that are also a `str` | **9.22** | 15.43 | 9.89 | 10.81 | 16.49 | 30.38 |
| whole numbers as names | **12.0** | 19.3 | - | 24.1 | 13.4 | 65.7 |
| objects that go through `default` | 27.9 | **27.6** | - | 30.5 | 42.6 | 341.4 |
| an array of numpy: `float64` | **3.16** | - | 8.66 | 10.91 | - | 282.65 |
| `float32` | **1.86** | - | 8.03 | 15.94 | - | 307.20 |
| `float64`, rounded to two places | **2.82** | - | 8.53 | 10.70 | - | 135.20 |
| `float64`, 500 rows of 2 | **2.96** | - | 10.41 | 21.16 | - | 333.40 |
| `int64` | **2.26** | - | 2.98 | 5.03 | - | 49.00 |
| `int32`, 0 to 255 | **0.83** | - | 1.35 | 2.06 | - | 38.00 |
| `bool` | **0.45** | - | 0.66 | 1.20 | - | 16.14 |
| `datetime64` | **20.9** | - | - | 22.6 | - | 192.7 |
| 1,000 arrays with 3 `float64` each | **68.4** | - | 112.5 | 148.7 | - | 1,495.6 |
| 1,000 single `numpy.float64` | **12.6** | - | 14.7 | 20.6 | - | 273.6 |
| 1,000 single `numpy.int64` | **8.13** | - | 11.27 | 16.04 | - | 754.60 |
<!-- /types -->

## Python: your own classes

[Reading into classes](types.md) with `loads(text, type=...)`, in µs. The classes are in [bench/models.py](../bench/models.py). What you don't have in your class is only checked, and nothing is made of it. So it's a lot faster than making dicts of everything first.

<!-- classes -->
| µs | boltjson | fastsimdjson | ssrjson | msgspec | msgspec, its own classes | Pydantic |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 13 of about 90 members of each tweet | **180** | 243 | 322 | 372 | 333 | 922 |
| citm_catalog.json, all of it | 1,474 | **1,396** | 2,995 | 3,323 | 2,044 | 7,565 |
| github_events.json, 10 members of each event | 25.4 | **23.6** | 34.0 | 38.0 | 29.7 | 86.7 |
| embeddings, all of it | **1,486** | 3,525 | 3,316 | 4,001 | 3,969 | 6,259 |
| 5,000 people with 4 members each, 267 KB | 869 | 917 | 1,009 | 1,423 | **646** | 2,668 |
| an answer, 113 bytes | 0.44 | 0.46 | 0.43 | 0.51 | **0.30** | 1.49 |
| a user, 62 bytes | 0.22 | 0.26 | 0.24 | 0.24 | **0.15** | 0.63 |
<!-- /classes -->

These are dataclasses. msgspec also has classes of its own, `msgspec.Struct`, and Python makes those faster than any other class. If you have many small objects and don't mind to depend on it, they are the best choice.

The same with models of Pydantic:

<!-- models -->
| µs | boltjson | Pydantic | orjson, then Pydantic |
|---|--:|--:|--:|
| twitter.json, 13 of about 90 members of each tweet | **240** | 846 | 1,064 |
| citm_catalog.json, all of it | **3,688** | 9,745 | 8,482 |
| github_events.json, 10 members of each event | **49.6** | 89.8 | 91.6 |
| embeddings, all of it | **1,566** | 6,168 | 4,843 |
| 5,000 people with 4 members each, 267 KB | **1,696** | 3,172 | 3,845 |
| an answer, 113 bytes | **1.24** | 1.77 | 1.99 |
| a user, 62 bytes | **0.49** | 0.76 | 0.90 |
<!-- /models -->

"Pydantic" is `validate_json` of a `TypeAdapter`. The last column reads the text with orjson and lets Pydantic check the dicts.

If an object can be for one of several classes, somebody has to find out which one it is. These are the calls that an agent makes with 12 tools, and a filter with `and`, `or` and `not`, which has more filters inside:

<!-- unions -->
| µs | boltjson, dataclasses | msgspec, its own classes | boltjson, models | Pydantic | Pydantic, `discriminator` |
|---|--:|--:|--:|--:|--:|
| a call of one of 12 tools, 69 bytes | 0.55 | **0.14** | 0.88 | 15.57 | 0.73 |
| 240 of these calls, 19,281 bytes | 71.6 | **30.7** | 127.0 | 3,378.0 | 159.8 |
| a filter with nothing inside, 38 bytes | 0.46 | **0.13** | 0.71 | 2.74 | 0.81 |
| a filter with 2 levels, 101 bytes | 0.92 | **0.30** | 1.84 | 13.83 | 2.12 |
| a filter with 4 levels, 186 bytes | 1.41 | **0.51** | 3.07 | 48.46 | 4.03 |
| a filter with 8 levels, 399 bytes | 2.68 | **1.10** | 5.71 | 528.05 | 8.49 |
| an answer or a question, without a tag, 118 bytes | **0.74** | - | 2.00 | 1.61 | - |
<!-- /unions -->

Here, one of the members says which class it is, like `tool: Literal["search"]`. Only the last row has nothing like that. msgspec needs such a tag, and it only takes its own classes then. Pydantic tries all of the models one after the other, so its time doubles with each level of the filter. The last column is Pydantic with `Field(discriminator="tool")`, which you have to add yourself. boltjson finds it without that.

## Python: arrays of numpy

With `type=NDArray[numpy.float32]`, the numbers go right into the array:

<!-- arrays -->
| µs | boltjson | pysimdjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|--:|
| an answer with 100 embeddings, `float32` | **671** | 2,996 | 5,748 | 5,763 | 6,329 | 6,643 | 16,267 |
| a matrix of 100 × 1,536, `float32` | **571** | 3,009 | 5,604 | 5,607 | 6,014 | 6,488 | 16,012 |
| 20,000 points with 3 numbers, `float64` | **258** | 1,453 | 4,205 | 4,093 | 4,679 | 4,850 | 8,166 |
| 100,000 ids of tokens, `int64` | **286** | 1,416 | 3,200 | 3,151 | 3,142 | 3,628 | 5,606 |
| the same as `int32` | **271** | 1,413 | 3,125 | 3,112 | 3,111 | 3,359 | 5,538 |
<!-- /arrays -->

pysimdjson has a way of its own for this too, `as_buffer`. It gives 64 bits and all numbers in one row, so making another type or shape of them is part of its time, and so is the copy that the array needs to live longer than the document. All others make lists first, and numpy makes arrays of these. In the end, all of the arrays are the same to the last bit.

## Python without the global lock

This is Python 3.15t. orjson has no version for it.

One thread, reading, in µs:

<!-- free loads -->
| µs | boltjson | fastsimdjson | ssrjson | msgspec | jiter | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **542** | 568 | 576 | 983 | 840 | 2,441 |
| citm_catalog.json, 1.7 MB | 1,987 | **1,949** | 2,320 | 3,279 | 2,587 | 6,009 |
| github_events.json, 65 KB | 47.7 | **43.8** | 75.1 | 77.5 | 62.1 | 166.9 |
| twitter.json without spaces, 467 KB | **529** | 554 | 599 | 921 | 769 | 2,094 |
| canada.json, 2.3 MB | **3,367** | 4,489 | 4,470 | 6,264 | 5,053 | 27,392 |
| embeddings, 2.0 MB | **1,440** | 3,014 | 2,973 | 3,787 | 3,421 | 12,086 |
<!-- /free loads -->

Writing:

<!-- free dumps -->
| µs | boltjson | fastsimdjson | ssrjson | msgspec | jiter | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **95.9** | 205.6 | 148.3 | 280.5 | 329.0 | 1,408.0 |
| citm_catalog.json, 1.7 MB | **310** | 413 | 436 | 542 | 851 | 2,788 |
| github_events.json, 65 KB | **9.50** | 14.51 | 12.96 | 26.70 | 29.60 | 159.90 |
| twitter.json without spaces, 467 KB | **98.1** | 203.3 | 149.0 | 280.9 | 327.8 | 1,405.6 |
| canada.json, 2.3 MB | **954** | 3,106 | 2,352 | 3,105 | 4,505 | 37,531 |
| embeddings, 2.0 MB | **570** | 2,808 | 1,612 | 5,857 | 4,267 | 31,770 |
<!-- /free dumps -->

And now several threads with twitter.json. Each of them reads the same text or writes its own objects. The processor has 6 fast and 8 slow cores, so nobody gets 16 times as much done with 16 threads.

<!-- threads -->
| documents per second | 1 thread | 2 threads | 4 threads | 8 threads | 16 threads |
|---|--:|--:|--:|--:|--:|
| loads, boltjson | 1,827 | 3,659 | 7,266 | 12,672 | 17,910 |
| loads, fastsimdjson | 1,769 | 3,515 | 6,993 | 12,267 | 15,633 |
| loads, ssrjson | 1,745 | 3,439 | 5,919 | 9,151 | 9,860 |
| loads, msgspec | 1,009 | 1,995 | 3,998 | 6,991 | 8,931 |
| loads, jiter | 1,196 | 1,993 | 3,986 | 6,930 | 9,872 |
| loads, json | 408 | 813 | 1,622 | 2,844 | 4,017 |
| dumps, boltjson | 10,135 | 19,899 | 39,823 | 68,163 | 81,956 |
| dumps, fastsimdjson | 4,572 | 9,239 | 17,590 | 31,603 | 37,316 |
| dumps, ssrjson | 6,576 | 13,308 | 26,036 | 44,738 | 47,719 |
| dumps, msgspec | 3,540 | 7,037 | 13,054 | 23,210 | 24,802 |
| dumps, jiter | 3,045 | 6,003 | 11,998 | 19,814 | 23,254 |
| dumps, json | 710 | 1,400 | 2,642 | 4,046 | 4,561 |
<!-- /threads -->

Without the global lock, other threads can also change the data while it is being written. [bench/changing.py](../bench/changing.py) does that all the time: four threads write a value and four others change it. boltjson writes each dict and each short list as it was at one moment, and long lists in several pieces. There is never an error because of it. [How that works](how-it-works.md#python-without-the-global-lock).

## The engine: Rust against C++

The same structs in every language, those from the benchmark of simdjson itself. simdjson reads them with its reflection, Glaze with its own. The C++ libraries are built with GCC 16.2, `-O3 -march=native -std=c++26`, the Rust ones with `target-cpu=native`, fat LTO and one codegen unit. boltjson, simdjson and Glaze get bytes and check them for UTF-8. Serde and sonic-rs get a `&str` that is known to be valid, which is their fastest way. Serde also runs without `float_roundtrip`, so it is faster with floats but doesn't always find the closest one.

Reading, in µs:

<!-- engine reading -->
| µs | boltjson | simdjson | Glaze | Serde | sonic-rs | yyjson | RapidJSON | nlohmann |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| twitter.json into structs | **65.4** | 96.7 | 196.6 | 258.6 | 241.7 | 221.2 | 569.0 | 3,300.7 |
| the same, strings stay in the text | **44.6** | 72.8 | - | 242.7 | 225.3 | - | - | - |
| canada.json | **668** | 1,354 | 1,524 | 2,158 | 2,704 | 2,263 | - | - |
| embeddings (`f32`) | **492** | 1,735 | 2,438 | 2,693 | 3,329 | 2,917 | - | - |
<!-- /engine reading -->

Writing, in µs:

<!-- engine writing -->
| µs | boltjson | simdjson | Glaze | Serde | sonic-rs | yyjson | RapidJSON | nlohmann |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| twitter.json, the buffer is used again | **3.11** | 3.35 | 6.52 | 29.53 | 23.52 | - | - | - |
| the same, tweets in random order | **4.24** | 4.79 | 7.34 | 29.93 | 23.60 | - | - | - |
| the same, new memory each time | **3.50** | 3.54 | 8.80 | 32.07 | 25.70 | 37.75 | 91.00 | 421.60 |
| canada.json | **274** | 1,294 | 1,266 | 1,436 | 1,433 | 2,714 | - | - |
| embeddings (`f32`) | **234** | 1,554 | 2,098 | 2,441 | 2,521 | 2,826 | - | - |
<!-- /engine writing -->

Small documents, in ns. Reading:

<!-- small reading -->
| ns | boltjson | simdjson | Glaze | Serde | sonic-rs |
|---|--:|--:|--:|--:|--:|
| a user, 62 bytes | 100.1 | 34.8 | **33.3** | 112.4 | 122.4 |
| the same, strings stay in the text | 45.4 | **41.7** | - | 55.0 | 75.6 |
| a chat request, 348 bytes | 412 | 321 | **286** | 552 | 570 |
| the same, strings stay in the text | 224 | **156** | - | 372 | 420 |
<!-- /small reading -->

Writing:

<!-- small writing -->
| ns | boltjson | simdjson | Glaze | Serde | sonic-rs |
|---|--:|--:|--:|--:|--:|
| a user | **5.50** | 9.20 | 11.80 | 37.50 | 59.90 |
| a chat request | **31.7** | 32.8 | 71.1 | 162.2 | 239.9 |
<!-- /small writing -->

Where the C++ libraries are ahead, and why:

- **Small documents with short texts.** A `std::string` has room for 15 characters inside of itself. A Rust `String` has to ask for memory for each text and give it back later, and on Windows that takes about 25 ns. If the texts stay in the document (`&str`), that goes away. For these two rows, the C++ code that looks for the fields was written by hand in the order they come in, which is the best case for simdjson.
- Glaze isn't in the rows with borrowed texts because it leaves the escapes in there.

Two more things about the rows above. If the text goes into new memory each time, boltjson and simdjson are level: which one is first changes from one run to the next. And simdjson writes the embeddings with more digits than needed, because it turns each `f32` into an `f64` first: 3,266,641 bytes against 1,923,711 of all others. That's a part of why it's slower there.

The chart in the README shows the best run of each library in GB/s, like the charts of simdjson do. The tables here show the middle one. How fast Serde writes depends on where the compiler puts its code: 30 or 40 µs for the same file, from one build to the next. I took the faster build.

## Broken JSON

How often the original data comes back, for each kind of damage. The texts are made by [a script](../bench/repair/damage.py) from documents that I didn't use while writing the rules.

<!-- repair kinds -->
| | boltjson | json_repair | jsonrepair |
|---|--:|--:|--:|
| text ends too early | **100.0 %** | 97.0 % | 96.3 % |
| text around it | **100.0 %** | 76.4 % | 6.6 % |
| extra commas | **100.0 %** | 95.7 % | **100.0 %** |
| missing comma | **100.0 %** | 97.8 % | 98.9 % |
| missing colon | **100.0 %** | 40.6 % | 96.0 % |
| quotes in one string | **94.3 %** | 73.6 % | 45.3 % |
| quotes in all strings | **95.2 %** | 64.3 % | 38.1 % |
| JSON in a string | **100.0 %** | 0.0 % | 0.0 % |
| missing quote at the end | **96.4 %** | 51.6 % | 80.0 % |
| missing quote at the start | **94.3 %** | 85.1 % | 53.9 % |
| string without quotes | **100.0 %** | **100.0 %** | **100.0 %** |
| missing closing bracket | **96.3 %** | 70.2 % | 63.8 % |
| extra closing bracket | **99.5 %** | 88.2 % | 38.5 % |
| wrong closing bracket | **100.0 %** | 79.3 % | 38.3 % |
| Python | **98.4 %** | 83.6 % | 88.5 % |
| JavaScript | **100.0 %** | 91.4 % | **100.0 %** |
| comments | **100.0 %** | 90.1 % | 66.7 % |
| line ends in strings | **100.0 %** | 66.7 % | **100.0 %** |
| single backslashes | **100.0 %** | 0.0 % | 0.0 % |
| backslashes everywhere | **100.0 %** | 14.3 % | 11.4 % |
| curly quotes | **100.0 %** | 77.8 % | **100.0 %** |
| dots for the rest | **100.0 %** | 84.3 % | **100.0 %** |
| all texts | **99.0 %** | 79.1 % | 67.5 % |
<!-- /repair kinds -->

jsonrepair is made for a text that is JSON and nothing else, so some of these rows are not fair to it. json_repair cuts spaces at the end of texts, which counts as wrong here.

### Real files

Those texts are made up. So I also took real files, source code and other texts that came with programs on my PC, and put them into JSON as a model would: `{"path": ..., "content": ...}`, most of them in a code block with a sentence before and after it. This is how often the file comes out as it was:

<!-- real files -->
| | texts | boltjson | json_repair |
|---|--:|--:|--:|
| nothing is wrong, there are only words and a code block around it | 2,000 | **100.0 %** | **100.0 %** |
| the answer stops somewhere in the file | 2,000 | **100.0 %** | 72.6 % |
| single backslashes where JSON doesn't know them, like `\d` | 2,000 | **97.8 %** | 26.3 % |
| single backslashes everywhere | 2,088 | **95.6 %** | 75.0 % |
| single backslashes in the paths of the files | 2,000 | **98.2 %** | 23.9 % |
<!-- /real files -->

In the first two rows nobody has to guess, so everything below 100 % is a bug. In the others it can't always be known: `\new` can be a name or a line break and `ew`. For `single backslashes everywhere`, I took parts of files instead of whole ones, and no parts with a real `\n`, `\t` and so on in the code, because nobody can tell that from the end of a line or a tab. Spaces missing at the end don't count here, since json_repair cuts them on purpose.

I didn't use any of these files while writing the rules. [The script](../tools/real_files.py) takes any folder, so you can try it with your own.

## Answers that are still coming in

The time for looking at the value after every piece of about four characters, all pieces together:

<!-- stream -->
| | boltjson | jiter | partial-json-parser | LangChain | json_repair |
|---|--:|--:|--:|--:|--:|
| 1,169 characters, many small values | **0.04 ms** | 0.30 ms | 10.4 ms | 18.0 ms | 38.8 ms |
| 14,033 characters, many small values | **0.48 ms** | 32.6 ms | 815 ms | 2.5 s | 4.6 s |
| 139,748 characters, many small values | **4.9 ms** | 3.5 s | 145 s | 264 s | 425 s |
| 1,168 characters, one long text | **0.06 ms** | 0.14 ms | 10.3 ms | 13.4 ms | 40.0 ms |
| 10,248 characters, one long text | **0.75 ms** | 5.0 ms | 766 ms | 894 ms | 2.8 s |
| 100,513 characters, one long text | **7.5 ms** | 405 ms | 116 s | 91 s | 272 s |
| 1,170 characters, with a mistake | **1.2 ms** | - | - | - | 36.7 ms |
| 14,034 characters, with a mistake | **149 ms** | - | - | - | 4.2 s |
| 139,749 characters, with a mistake | **15 s** | - | - | - | 409 s |
<!-- /stream -->

For the long answers, the times of the others are calculated from 60 pieces spread over the answer. Measuring all of them would take hours.

## orjson's own tests

I run the tests from orjson's repository with boltjson in its place: 1,620 of 1,633 pass. The other 13:

| Test | Why |
|---|---|
| `test_dumps_normalize_exception`, `test_dict_keys_int_range_invalid`, `test_int_128` | boltjson writes whole numbers of any size, orjson refuses them |
| `test_dumps_recursion_limit` | boltjson writes everything that it can read, 1,024 levels |
| `test_numpy_array_d1_datetime64_picoseconds`, `test_numpy_datetime_nat` | times of numpy in all units, and `NaT` is `null` |
| `test_numpy_array_dimension_zero`, `test_numpy_array_fortran`, `test_numpy_array_non_contiguous_message` | arrays of any shape and layout |
| `test_dumps_module_str`, `test_loads_module_str`, `test_fragment_repr` | the module has another name |
| `test_empty` | another error message for an empty text |

## Do it again

You need Rust and Python 3.11 or newer. The scripts for Python work on Windows, Linux and macOS:

```sh
pip install . -r bench/requirements.txt
python bench/get_data.py                                    # downloads the documents, 5 MB
python bench/py_race.py                                     # whole files
python bench/py_race.py dumps_sorted:twitter dumps_indented:twitter
python bench/py_small.py                                    # small documents
python bench/py_types.py                                    # dataclasses, dates, numpy ...
python bench/py_typed.py                                    # reading into dataclasses
python bench/py_typed.py tweets:model catalog:model         # and into models of pydantic
python bench/py_unions.py                                   # objects for one of several classes
python bench/py_arrays.py                                   # numbers into arrays of numpy
python bench/stream/compare.py                              # answers that are still coming in
python bench/get_rivals.py                                  # the C++ libraries, and jsonrepair
python bench/repair/compare.py --held-out --rounds 20       # broken JSON, needs Node
```

The race against C++ needs GCC 16, because simdjson and Glaze use the reflection of C++26 there. I've only run it on Windows, but nothing in it needs that:

```sh
CXX=g++-16 CC=gcc-16 sh bench/cpp/build.sh
python bench/race.py
```

The workflow [speed](../.github/workflows/speed.yml) does this on GitHub's computers. If you get numbers from another one, I'd like to see them.
