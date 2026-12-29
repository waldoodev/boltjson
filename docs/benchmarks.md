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
| twitter.json, 632 KB | **509** | 607 | 709 | 888 | 926 | 983 | 1,153 | 1,467 | 1,648 | 2,716 | 2,884 |
| citm_catalog.json, 1.7 MB | **1,073** | 1,282 | 1,930 | 2,236 | 2,457 | 2,678 | 2,537 | 3,816 | 3,622 | 6,004 | 6,847 |
| github_events.json, 65 KB | **38.3** | 42.4 | 41.0 | 48.9 | 50.7 | 89.5 | 59.8 | 117.0 | 103.1 | 156.7 | 165.7 |
| twitter.json without spaces, 467 KB | **506** | 598 | 662 | 806 | 855 | 1,005 | 996 | 1,300 | 1,551 | 2,258 | 2,467 |
| canada.json, 2.3 MB | **2,596** | 3,510 | 4,588 | 5,228 | 5,067 | 4,192 | 6,052 | 10,500 | 5,759 | 24,843 | 39,439 |
| embeddings, 2.0 MB | **1,517** | 3,204 | 3,289 | 3,714 | 3,757 | 3,990 | 4,213 | 6,834 | 4,329 | 13,582 | 21,883 |
<!-- /all loads -->

Writing, in µs:

<!-- all dumps -->
| µs | boltjson | ssrjson | fastsimdjson | orjson | jiter | msgspec | yyjson | rapidjson | ujson | json |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **72.0** | 100.2 | 172.0 | 180.8 | 222.4 | 225.4 | 1,160.7 | 1,395.8 | 1,410.0 | 2,239.6 |
| citm_catalog.json, 1.7 MB | **197** | 250 | 275 | 337 | 531 | 374 | 1,491 | 2,106 | 2,141 | 3,259 |
| github_events.json, 65 KB | **7.13** | 10.66 | 13.50 | 16.06 | 22.05 | 24.32 | 61.05 | 95.30 | 104.60 | 183.10 |
| twitter.json without spaces, 467 KB | **71.5** | 106.0 | 171.5 | 180.8 | 228.9 | 231.6 | 1,203.9 | 1,403.8 | 1,442.1 | 2,288.2 |
| canada.json, 2.3 MB | **1,177** | 1,917 | 3,118 | 1,849 | 3,691 | 3,634 | 5,045 | 32,964 | 8,994 | 33,527 |
| embeddings, 2.0 MB | **1,047** | 1,982 | 2,929 | 3,775 | 4,162 | 6,445 | 5,260 | 33,045 | 9,402 | 30,795 |
<!-- /all dumps -->

With `OPT_SORT_KEYS`, with `OPT_INDENT_2`, and with both. A dash means that the library can't do that.

<!-- all styles -->
| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, names in order | **91.4** | 801.1 | - | 348.1 | 440.4 | 2,875.5 |
| twitter.json, indented | **83.6** | 260.1 | 210.1 | 214.0 | 585.6 | 7,459.0 |
| twitter.json, both | **106** | 851 | - | 395 | 797 | 8,272 |
| citm_catalog.json, names in order | **241** | 1,017 | - | 458 | 514 | 4,230 |
| citm_catalog.json, indented | **432** | 670 | 617 | 597 | 1,435 | 25,574 |
| citm_catalog.json, both | **478** | 1,331 | - | 719 | 1,582 | 27,154 |
| github_events.json, names in order | **9.18** | 52.90 | - | 25.70 | 36.02 | 235.90 |
| github_events.json, indented | **8.66** | 21.95 | 12.80 | 18.93 | 59.35 | 608.20 |
| github_events.json, both | **10.4** | 57.5 | - | 28.5 | 70.9 | 675.9 |
<!-- /all styles -->

### With the unsafe part switched off

`dumps` gets much of its speed from [reading Python's objects right from memory](how-it-works.md#where-the-unsafe-code-is). With `BOLTJSON_SAFE=1` it doesn't do that, and writing takes this long, in µs. Reading is the same with and without it.

<!-- safe -->
| µs | boltjson | with `BOLTJSON_SAFE=1` | fastsimdjson | ssrjson | orjson |
|---|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **71.2** | 151.5 | 172.4 | 100.6 | 180.7 |
| citm_catalog.json, 1.7 MB | **200** | 328 | 276 | 250 | 338 |
| github_events.json, 65 KB | **7.24** | 14.24 | 13.49 | 10.60 | 16.07 |
| twitter.json without spaces, 467 KB | **70.8** | 150.1 | 171.0 | 104.7 | 180.5 |
| canada.json, 2.3 MB | **1,192** | 1,209 | 3,129 | 1,913 | 1,845 |
| embeddings, 2.0 MB | **1,004** | 1,010 | 2,923 | 1,985 | 3,766 |
<!-- /safe -->

### What these numbers don't show

Benchmarks like this one use the same file again and again, and boltjson remembers what documents look like. So I also measured what happens when that doesn't help as much:

- **20 different files.** That's twitter.json with the tweets in another order and with other texts and numbers in each file, written in turns: boltjson 82 µs, ssrjson 112 µs, fastsimdjson 189 µs, orjson 190 µs, msgspec 254 µs.
- **Objects that are new each time.** Python keeps the UTF-8 of a text like `é` once a library has asked for it, so writing the same objects again is faster than writing them the first time. For the objects of twitter.json that `json` has just made, the first `dumps` takes 122 µs with boltjson, 183 µs with ssrjson, 222 µs with fastsimdjson and 268 µs with orjson. For github_events.json it's 14.6 µs with boltjson and 11.9 µs with ssrjson, so ssrjson wins that one. That's because `json` makes new strings for the names in each document. boltjson and orjson use the same ones again, and with objects from them boltjson is ahead there too: 9.7 against 12.4 µs, and 8.7 against 11.7 µs.
- **Results that are kept.** If a program keeps the last eight results instead of dropping each one, reading twitter.json takes 545 µs with boltjson, 609 µs with fastsimdjson, 710 µs with ssrjson and 958 µs with orjson.

## Where others are ahead

- On some of GitHub's computers, ssrjson or fastsimdjson is faster with github_events.json or citm_catalog.json, by up to <!-- ahead by -->11 %<!-- /ahead by -->. [These are all the cases](#python-other-computers).
- For a single number or a text of a few bytes, almost all of the time goes into the call itself. ssrjson and msgspec need up to 18 nanoseconds less there.
- ssrjson reads one of [the small documents](#python-small-documents) faster, a list of people with 1.6 KB, by about 8 %.
- ssrjson is faster if you write the same short texts with letters like `é` or `漢` again and again. It keeps a second copy of each such text inside your strings, orjson does that too, and the next time that copy is there already. boltjson leaves your strings as they are, and is faster the first time.
- For objects that Python's own `json` has just read, ssrjson writes github_events.json faster, 12 against 15 µs. If boltjson has read them, it doesn't.
- orjson writes lists and dicts faster that hold little more than another one, like `[[1]]`. That is a few nanoseconds for each of them. With real data in them, it is only ahead from about 50 to 100 levels on, by up to a half.
- On Python without the global lock, fastsimdjson reads github_events.json 8 % faster and citm_catalog.json 4 %.
- If an object can be for one of two small models of Pydantic and no member says which one, Pydantic itself is faster, 1.6 against 2.1 µs.

## Python: other computers

The same files on computers that GitHub lends out, with Python 3.14 and nine rounds (five on the Xeon 6973P-C). They are virtual machines, and others use the same hardware at the same time, so these numbers move more than the ones above, most of all on the Mac. Only compare what is in the same line. A dash means that this library has no package for that system.

This is twitter.json on all of them, in µs:

<!-- computers -->
| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| reading, AMD EPYC 7763, Linux | **937** | 1,034 | 1,266 | 1,332 | 1,744 | 5,278 |
| reading, AMD EPYC 9V74, Linux | **722** | 770 | 1,017 | 1,045 | 1,290 | 3,796 |
| reading, AMD EPYC 9V45, Linux | **506** | 516 | 749 | 763 | 964 | 3,151 |
| reading, Intel Xeon Platinum 8573C, Linux | **883** | 935 | 1,334 | 1,254 | 1,589 | 4,703 |
| reading, Intel Xeon 6973P-C, Linux | **693** | 756 | 1,063 | 989 | 1,219 | 3,593 |
| reading, Intel Xeon 6975P-C, Linux | **670** | 716 | 1,025 | 965 | 1,197 | 3,495 |
| reading, ARM Neoverse N2, Linux | **936** | 1,062 | 1,232 | 1,218 | 1,484 | 4,251 |
| reading, Apple M1, macOS | **746** | 853 | 1,105 | 1,049 | 1,313 | 4,220 |
| reading, AMD EPYC 7763, Windows | **962** | 1,172 | 1,249 | 1,579 | 1,767 | 5,217 |
| reading, AMD EPYC 9V45, Windows | **499** | 551 | 725 | 917 | 967 | 3,035 |
| reading, ARM Cobalt 100, Windows | **985** | - | - | 1,215 | 1,567 | 3,814 |
| writing, AMD EPYC 7763, Linux | **152** | 326 | 179 | 270 | 363 | 3,122 |
| writing, AMD EPYC 9V74, Linux | **113** | 230 | 133 | 164 | 292 | 2,327 |
| writing, AMD EPYC 9V45, Linux | **76.8** | 156.9 | 90.6 | 111.0 | 189.0 | 1,700.2 |
| writing, Intel Xeon Platinum 8573C, Linux | **122** | 314 | 152 | 195 | 337 | 2,906 |
| writing, Intel Xeon 6973P-C, Linux | **95.0** | 248.7 | 122.7 | 154.0 | 257.3 | 2,457.7 |
| writing, Intel Xeon 6975P-C, Linux | **97.2** | 245.1 | 117.8 | 149.2 | 252.4 | 2,401.9 |
| writing, ARM Neoverse N2, Linux | **165** | 303 | 178 | 263 | 342 | 2,682 |
| writing, Apple M1, macOS | **107** | 196 | 124 | 210 | 279 | 2,116 |
| writing, AMD EPYC 7763, Windows | **163** | 357 | 194 | 324 | 447 | 3,983 |
| writing, AMD EPYC 9V45, Windows | **85.0** | 186.6 | 103.6 | 137.8 | 250.4 | 2,401.4 |
| writing, ARM Cobalt 100, Windows | **164** | - | - | 292 | 416 | 3,176 |
<!-- /computers -->

Of all files on all of these computers, these are the ones where another library was faster:

<!-- ahead -->
| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | jiter |
|---|--:|--:|--:|--:|--:|--:|
| writing citm_catalog.json, AMD EPYC 7763, Windows | 483 | 697 | **436** | 577 | 770 | 1,228 |
| reading github_events.json, AMD EPYC 7763, Windows | 88.4 | 94.2 | **80.5** | 112.5 | 122.3 | 102.7 |
| reading github_events.json, AMD EPYC 7763, Linux | 88.3 | 90.5 | **83.3** | 105.9 | 122.1 | 90.5 |
| reading github_events.json, AMD EPYC 9V45, Windows | 48.4 | **45.8** | 47.9 | 56.1 | 62.0 | 58.2 |
| reading github_events.json, AMD EPYC 9V74, Linux | 67.7 | 65.6 | **64.3** | 76.6 | 85.9 | 65.8 |
| reading github_events.json, AMD EPYC 9V45, Linux | 46.3 | **44.4** | 48.6 | 55.8 | 63.8 | 50.1 |
| reading github_events.json, ARM Neoverse N2, Linux | 84.5 | 91.6 | **82.7** | 91.9 | 106.5 | 99.7 |
| reading citm_catalog.json, AMD EPYC 9V74, Linux | 2,396 | **2,352** | 3,057 | 2,889 | 3,881 | 3,671 |
<!-- /ahead -->

And these are all files, for each computer:

<!-- each computer -->
<details>

<summary>AMD EPYC 7763, Linux</summary>

Reading, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **937** | 1,034 | 1,266 | 1,332 | 1,744 | 5,278 |
| citm_catalog.json, 1.7 MB | **2,996** | 3,234 | 3,698 | 3,796 | 4,810 | 11,569 |
| github_events.json, 65 KB | 88.3 | 90.5 | **83.3** | 105.9 | 122.1 | 303.0 |
| twitter.json without spaces, 467 KB | **945** | 1,028 | 1,205 | 1,290 | 1,509 | 4,618 |
| canada.json, 2.3 MB | **8,421** | 9,884 | 10,677 | 11,144 | 11,710 | 46,396 |
| embeddings, 2.0 MB | **6,075** | 8,061 | 6,674 | 7,365 | 7,755 | 19,779 |

Writing, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **152** | 326 | 179 | 270 | 363 | 3,122 |
| citm_catalog.json, 1.7 MB | **404** | 517 | 439 | 521 | 616 | 4,846 |
| github_events.json, 65 KB | **14.2** | 22.7 | 17.0 | 25.0 | 41.3 | 246.6 |
| twitter.json without spaces, 467 KB | **152** | 326 | 178 | 270 | 363 | 4,181 |
| canada.json, 2.3 MB | **1,635** | 3,655 | 2,751 | 3,517 | 4,365 | 61,234 |
| embeddings, 2.0 MB | **1,601** | 4,022 | 3,908 | 5,254 | 8,219 | 57,234 |

</details>

<details>

<summary>AMD EPYC 9V74, Linux</summary>

Reading, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **722** | 770 | 1,017 | 1,045 | 1,290 | 3,796 |
| citm_catalog.json, 1.7 MB | 2,396 | **2,352** | 3,057 | 2,889 | 3,881 | 8,637 |
| github_events.json, 65 KB | 67.7 | 65.6 | **64.3** | 76.6 | 85.9 | 229.2 |
| twitter.json without spaces, 467 KB | **716** | 758 | 946 | 1,013 | 1,158 | 3,345 |
| canada.json, 2.3 MB | **6,346** | 7,760 | 8,267 | 8,762 | 9,642 | 37,537 |
| embeddings, 2.0 MB | **4,617** | 6,350 | 5,446 | 5,910 | 6,054 | 14,790 |

Writing, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **113** | 230 | 133 | 164 | 292 | 2,327 |
| citm_catalog.json, 1.7 MB | **310** | 398 | 334 | 388 | 501 | 3,549 |
| github_events.json, 65 KB | **10.2** | 16.8 | 12.9 | 15.1 | 29.3 | 193.3 |
| twitter.json without spaces, 467 KB | **113** | 232 | 134 | 164 | 293 | 3,252 |
| canada.json, 2.3 MB | **1,112** | 2,639 | 1,923 | 2,641 | 3,783 | 46,404 |
| embeddings, 2.0 MB | **1,064** | 2,855 | 2,675 | 4,249 | 7,183 | 42,502 |

</details>

<details>

<summary>AMD EPYC 9V45, Linux</summary>

Reading, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **506** | 516 | 749 | 763 | 964 | 3,151 |
| citm_catalog.json, 1.7 MB | **1,599** | 1,626 | 2,291 | 2,174 | 2,708 | 6,373 |
| github_events.json, 65 KB | 46.3 | **44.4** | 48.6 | 55.8 | 63.8 | 166.6 |
| twitter.json without spaces, 467 KB | **500** | 505 | 689 | 747 | 850 | 2,755 |
| canada.json, 2.3 MB | **4,272** | 5,465 | 5,902 | 6,354 | 6,884 | 38,069 |
| embeddings, 2.0 MB | **3,415** | 5,088 | 4,138 | 4,791 | 4,842 | 28,305 |

Writing, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **76.8** | 156.9 | 90.6 | 111.0 | 189.0 | 1,700.2 |
| citm_catalog.json, 1.7 MB | **226** | 286 | 240 | 273 | 356 | 2,654 |
| github_events.json, 65 KB | **7.36** | 12.06 | 8.76 | 10.70 | 19.90 | 149.34 |
| twitter.json without spaces, 467 KB | **76.3** | 156.6 | 90.1 | 110.3 | 188.6 | 2,566.8 |
| canada.json, 2.3 MB | **813** | 1,894 | 1,473 | 1,857 | 2,908 | 34,784 |
| embeddings, 2.0 MB | **743** | 2,135 | 2,276 | 3,272 | 6,292 | 31,595 |

</details>

<details>

<summary>Intel Xeon Platinum 8573C, Linux</summary>

Reading, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **883** | 935 | 1,334 | 1,254 | 1,589 | 4,703 |
| citm_catalog.json, 1.7 MB | **2,695** | 3,024 | 4,045 | 3,802 | 4,687 | 10,853 |
| github_events.json, 65 KB | **71.9** | 72.7 | 81.3 | 88.4 | 101.4 | 286.2 |
| twitter.json without spaces, 467 KB | **865** | 920 | 1,212 | 1,194 | 1,396 | 4,077 |
| canada.json, 2.3 MB | **8,061** | 9,961 | 10,413 | 10,953 | 11,871 | 43,828 |
| embeddings, 2.0 MB | **5,348** | 8,018 | 6,702 | 7,787 | 8,117 | 19,292 |

Writing, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **122** | 314 | 152 | 195 | 337 | 2,906 |
| citm_catalog.json, 1.7 MB | **379** | 486 | 454 | 495 | 577 | 4,842 |
| github_events.json, 65 KB | **11.8** | 27.5 | 15.5 | 20.6 | 35.5 | 258.6 |
| twitter.json without spaces, 467 KB | **121** | 313 | 153 | 195 | 337 | 3,606 |
| canada.json, 2.3 MB | **1,427** | 3,075 | 2,554 | 2,663 | 5,138 | 58,549 |
| embeddings, 2.0 MB | **1,285** | 3,289 | 3,374 | 4,804 | 8,645 | 51,033 |

</details>

<details>

<summary>Intel Xeon 6973P-C, Linux</summary>

Reading, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **693** | 756 | 1,063 | 989 | 1,219 | 3,593 |
| citm_catalog.json, 1.7 MB | **1,988** | 2,257 | 3,262 | 2,955 | 3,949 | 8,196 |
| github_events.json, 65 KB | **54.6** | 56.6 | 64.9 | 67.9 | 77.8 | 208.7 |
| twitter.json without spaces, 467 KB | **672** | 748 | 921 | 923 | 1,072 | 3,076 |
| canada.json, 2.3 MB | **5,581** | 6,843 | 7,634 | 7,969 | 8,655 | 32,171 |
| embeddings, 2.0 MB | **3,841** | 5,731 | 5,029 | 5,775 | 5,867 | 14,394 |

Writing, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **95.0** | 248.7 | 122.7 | 154.0 | 257.3 | 2,457.7 |
| citm_catalog.json, 1.7 MB | **339** | 417 | 376 | 430 | 469 | 3,696 |
| github_events.json, 65 KB | **9.52** | 21.73 | 12.29 | 15.87 | 26.76 | 193.66 |
| twitter.json without spaces, 467 KB | **95.6** | 252.0 | 123.5 | 154.4 | 257.1 | 2,982.9 |
| canada.json, 2.3 MB | **1,187** | 2,335 | 1,978 | 2,116 | 3,254 | 43,707 |
| embeddings, 2.0 MB | **1,060** | 2,583 | 2,556 | 4,122 | 6,837 | 38,703 |

</details>

<details>

<summary>Intel Xeon 6975P-C, Linux</summary>

Reading, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **670** | 716 | 1,025 | 965 | 1,197 | 3,495 |
| citm_catalog.json, 1.7 MB | **1,928** | 2,210 | 3,142 | 2,934 | 3,679 | 8,041 |
| github_events.json, 65 KB | **53.6** | 54.2 | 62.2 | 65.4 | 74.7 | 204.2 |
| twitter.json without spaces, 467 KB | **661** | 702 | 919 | 923 | 1,050 | 3,018 |
| canada.json, 2.3 MB | **5,468** | 6,689 | 7,510 | 7,794 | 8,450 | 31,502 |
| embeddings, 2.0 MB | **3,757** | 5,659 | 4,918 | 5,649 | 5,773 | 14,058 |

Writing, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **97.2** | 245.1 | 117.8 | 149.2 | 252.4 | 2,401.9 |
| citm_catalog.json, 1.7 MB | **329** | 407 | 372 | 430 | 470 | 3,598 |
| github_events.json, 65 KB | **9.16** | 21.29 | 11.74 | 15.61 | 26.08 | 190.79 |
| twitter.json without spaces, 467 KB | **97.1** | 244.4 | 118.5 | 148.7 | 251.7 | 2,906.6 |
| canada.json, 2.3 MB | **1,151** | 2,275 | 1,898 | 2,082 | 3,185 | 42,947 |
| embeddings, 2.0 MB | **961** | 2,512 | 2,481 | 4,003 | 6,647 | 37,161 |

</details>

<details>

<summary>ARM Neoverse N2, Linux</summary>

Reading, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **936** | 1,062 | 1,232 | 1,218 | 1,484 | 4,251 |
| citm_catalog.json, 1.7 MB | **2,530** | 2,795 | 3,555 | 3,393 | 4,372 | 8,388 |
| github_events.json, 65 KB | 84.5 | 91.6 | **82.7** | 91.9 | 106.5 | 254.7 |
| twitter.json without spaces, 467 KB | **919** | 1,023 | 1,131 | 1,166 | 1,334 | 3,806 |
| canada.json, 2.3 MB | **6,691** | 7,439 | 8,796 | 8,338 | 9,837 | 34,754 |
| embeddings, 2.0 MB | **4,631** | 6,173 | 5,587 | 5,170 | 6,723 | 16,827 |

Writing, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **165** | 303 | 178 | 263 | 342 | 2,682 |
| citm_catalog.json, 1.7 MB | **358** | 491 | 406 | 538 | 614 | 4,716 |
| github_events.json, 65 KB | **13.0** | 19.3 | 17.3 | 24.5 | 34.8 | 283.7 |
| twitter.json without spaces, 467 KB | **166** | 300 | 179 | 263 | 342 | 3,330 |
| canada.json, 2.3 MB | **1,855** | 2,648 | 2,295 | 3,194 | 3,557 | 47,851 |
| embeddings, 2.0 MB | **1,784** | 2,990 | 3,250 | 3,946 | 6,553 | 43,160 |

</details>

<details>

<summary>Apple M1, macOS</summary>

Reading, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **746** | 853 | 1,105 | 1,049 | 1,313 | 4,220 |
| citm_catalog.json, 1.7 MB | **2,178** | 2,233 | 2,835 | 2,959 | 3,395 | 7,917 |
| github_events.json, 65 KB | **69.1** | 71.6 | 69.2 | 79.1 | 90.3 | 239.5 |
| twitter.json without spaces, 467 KB | **663** | 849 | 981 | 887 | 1,200 | 3,253 |
| canada.json, 2.3 MB | **5,001** | 6,277 | 7,208 | 6,744 | 8,468 | 29,641 |
| embeddings, 2.0 MB | **3,257** | 4,344 | 4,642 | 4,213 | 5,468 | 13,719 |

Writing, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **107** | 196 | 124 | 210 | 279 | 2,116 |
| citm_catalog.json, 1.7 MB | **298** | 397 | 319 | 458 | 513 | 3,975 |
| github_events.json, 65 KB | **10.1** | 16.8 | 13.2 | 22.8 | 31.9 | 245.9 |
| twitter.json without spaces, 467 KB | **110** | 214 | 138 | 208 | 292 | 2,430 |
| canada.json, 2.3 MB | **1,250** | 1,859 | 1,490 | 3,176 | 3,322 | 38,793 |
| embeddings, 2.0 MB | **1,210** | 1,904 | 1,633 | 5,748 | 7,117 | 34,878 |

</details>

<details>

<summary>AMD EPYC 7763, Windows</summary>

Reading, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **962** | 1,172 | 1,249 | 1,579 | 1,767 | 5,217 |
| citm_catalog.json, 1.7 MB | **2,428** | 2,682 | 3,535 | 3,744 | 4,157 | 10,799 |
| github_events.json, 65 KB | 88.4 | 94.2 | **80.5** | 112.5 | 122.3 | 302.5 |
| twitter.json without spaces, 467 KB | **966** | 1,144 | 1,199 | 1,500 | 1,602 | 4,577 |
| canada.json, 2.3 MB | **6,080** | 7,669 | 8,089 | 9,291 | 10,240 | 48,695 |
| embeddings, 2.0 MB | **4,149** | 6,175 | 5,592 | 6,912 | 7,807 | 24,120 |

Writing, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **163** | 357 | 194 | 324 | 447 | 3,983 |
| citm_catalog.json, 1.7 MB | 483 | 697 | **436** | 577 | 770 | 5,741 |
| github_events.json, 65 KB | **16.0** | 28.1 | 18.4 | 27.6 | 49.2 | 362.9 |
| twitter.json without spaces, 467 KB | **164** | 358 | 196 | 318 | 457 | 3,998 |
| canada.json, 2.3 MB | **2,127** | 6,103 | 4,046 | 4,012 | 6,226 | 76,993 |
| embeddings, 2.0 MB | **1,922** | 5,910 | 4,541 | 6,574 | 10,729 | 59,270 |

</details>

<details>

<summary>AMD EPYC 9V45, Windows</summary>

Reading, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **499** | 551 | 725 | 917 | 967 | 3,035 |
| citm_catalog.json, 1.7 MB | **1,403** | 1,499 | 2,403 | 2,528 | 2,330 | 6,809 |
| github_events.json, 65 KB | 48.4 | **45.8** | 47.9 | 56.1 | 62.0 | 156.8 |
| twitter.json without spaces, 467 KB | **494** | 538 | 649 | 881 | 878 | 2,562 |
| canada.json, 2.3 MB | **3,292** | 4,414 | 5,125 | 6,449 | 6,530 | 31,254 |
| embeddings, 2.0 MB | **2,033** | 3,739 | 3,778 | 4,535 | 4,919 | 13,424 |

Writing, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **85.0** | 186.6 | 103.6 | 137.8 | 250.4 | 2,401.4 |
| citm_catalog.json, 1.7 MB | **260** | 358 | 261 | 305 | 436 | 3,510 |
| github_events.json, 65 KB | **8.37** | 15.05 | 9.97 | 13.46 | 25.04 | 199.00 |
| twitter.json without spaces, 467 KB | **84.6** | 190.2 | 109.7 | 144.1 | 258.2 | 2,450.3 |
| canada.json, 2.3 MB | **1,308** | 3,689 | 2,350 | 2,492 | 4,763 | 41,971 |
| embeddings, 2.0 MB | **1,086** | 3,558 | 2,266 | 4,346 | 7,900 | 34,927 |

</details>

<details>

<summary>ARM Cobalt 100, Windows</summary>

Reading, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **985** | - | - | 1,215 | 1,567 | 3,814 |
| citm_catalog.json, 1.7 MB | **2,507** | - | - | 3,569 | 4,038 | 9,315 |
| github_events.json, 65 KB | **86.9** | - | - | 93.8 | 114.1 | 293.4 |
| twitter.json without spaces, 467 KB | **962** | - | - | 1,171 | 1,428 | 3,453 |
| canada.json, 2.3 MB | **6,822** | - | - | 8,856 | 10,276 | 41,952 |
| embeddings, 2.0 MB | **4,614** | - | - | 5,685 | 7,583 | 23,637 |

Writing, in µs:

| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **164** | - | - | 292 | 416 | 3,176 |
| citm_catalog.json, 1.7 MB | **354** | - | - | 567 | 686 | 5,548 |
| github_events.json, 65 KB | **14.5** | - | - | 27.0 | 40.4 | 352.4 |
| twitter.json without spaces, 467 KB | **165** | - | - | 293 | 417 | 3,192 |
| canada.json, 2.3 MB | **1,880** | - | - | 3,416 | 4,303 | 52,835 |
| embeddings, 2.0 MB | **1,908** | - | - | 4,731 | 7,764 | 46,586 |

</details>
<!-- /each computer -->

## Python: small documents

In ns. Here the call itself takes most of the time, and that's where ssrjson and msgspec are better.

Reading:

<!-- tiny loads -->
| ns | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| null, 4 bytes | 32.3 | 31.6 | **20.2** | 54.6 | 27.0 | 887.8 |
| number, 5 bytes | 45.4 | 93.9 | **27.8** | 61.6 | 37.3 | 930.9 |
| short text, 13 bytes | 34.7 | 38.9 | **31.2** | 69.0 | 35.7 | 913.9 |
| empty dict, 2 bytes | 37.5 | 41.6 | 27.1 | **22.5** | 36.2 | 903.4 |
| message, 27 bytes | 59.1 | 65.7 | **52.2** | 97.8 | 69.3 | 997.1 |
| answer, 74 bytes | **111** | 218 | 192 | 291 | 261 | 1,571 |
| chat, 348 bytes | **395** | 477 | 443 | 564 | 567 | 2,375 |
| people, 1,638 bytes | 2,515 | 2,772 | **2,306** | 2,952 | 3,016 | 8,304 |
<!-- /tiny loads -->

Writing:

<!-- tiny dumps -->
| ns | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| null, 4 bytes | 37.0 | 78.4 | **21.5** | 39.2 | 25.6 | 995.9 |
| number, 5 bytes | 38.5 | 80.5 | **23.1** | 40.4 | 26.1 | 1,040.1 |
| short text, 13 bytes | 38.6 | 82.6 | 74.2 | 46.2 | **27.2** | 524.8 |
| empty dict, 2 bytes | 37.4 | 81.9 | 76.5 | 39.3 | **24.3** | 1,006.8 |
| message, 27 bytes | 42.5 | 96.9 | 82.5 | 58.3 | **42.2** | 1,235.0 |
| answer, 74 bytes | **68.7** | 159.1 | 137.5 | 113.1 | 157.1 | 1,830.2 |
| chat, 348 bytes | **134** | 258 | 208 | 236 | 377 | 3,118 |
| people, 1,638 bytes | **461** | 1,014 | 811 | 1,068 | 1,576 | 9,715 |
<!-- /tiny dumps -->

## Python: other types

Writing 1,000 values of each kind, in µs. A dash means that the library can't write them without a `default` function. `json` always gets such a function.

<!-- types -->
| µs for 1,000 | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| dicts, to compare | **36.6** | 73.6 | 58.6 | 71.5 | 119.2 | 571.9 |
| dataclasses | **56.1** | - | - | 92.3 | 151.8 | 736.0 |
| dataclasses with `slots` | **94.2** | - | - | 374.4 | 240.4 | 1,573.2 |
| tuples | **35.0** | 50.7 | 36.6 | 35.2 | 77.7 | 409.7 |
| `datetime` in UTC | **9.40** | - | - | 62.80 | 10.76 | 950.40 |
| `datetime` with +02:00 | **10.3** | - | - | 65.7 | 20.4 | 951.3 |
| `datetime`, each with a time zone of its own | **16.3** | - | - | 63.6 | 20.9 | 950.8 |
| `datetime` with a `ZoneInfo` | **41.8** | - | - | 495.0 | 60.2 | 997.7 |
| `datetime` without a time zone | **8.63** | - | - | 16.43 | 10.30 | 694.80 |
| `date` | **4.89** | - | - | 9.31 | 5.89 | 435.60 |
| UUIDs | **13.1** | - | - | 32.4 | 49.0 | 770.0 |
| enums | **17.6** | 90.8 | - | 64.7 | 25.1 | 457.1 |
| enums that are also a `str` | **9.29** | 15.41 | 9.91 | 11.07 | 16.90 | 30.23 |
| whole numbers as names | **12.3** | 19.6 | - | 24.6 | 13.8 | 65.8 |
| objects that go through `default` | 27.8 | **27.6** | - | 30.4 | 45.0 | 339.8 |
| an array of numpy: `float64` | **2.84** | - | 8.83 | 10.89 | - | 279.70 |
| `float32` | **1.99** | - | 8.02 | 15.97 | - | 304.20 |
| `float64`, rounded to two places | **2.55** | - | 8.49 | 10.72 | - | 134.00 |
| `float64`, 500 rows of 2 | **2.94** | - | 10.51 | 21.52 | - | 331.50 |
| `int64` | **2.26** | - | 2.96 | 5.03 | - | 48.48 |
| `int32`, 0 to 255 | **0.85** | - | 1.35 | 2.06 | - | 37.95 |
| `bool` | **0.46** | - | 0.67 | 1.20 | - | 16.40 |
| `datetime64` | **20.9** | - | - | 22.6 | - | 193.5 |
| 1,000 arrays with 3 `float64` each | **68.0** | - | 108.5 | 152.1 | - | 1,492.4 |
| 1,000 single `numpy.float64` | **12.4** | - | 14.6 | 20.8 | - | 274.0 |
| 1,000 single `numpy.int64` | **7.98** | - | 11.22 | 16.36 | - | 763.50 |
<!-- /types -->

## Python: your own classes

[Reading into classes](types.md) with `loads(text, type=...)`, in µs. The classes are in [bench/python/models.py](../bench/python/models.py). What you don't have in your class is only checked, and nothing is made of it. So it's a lot faster than making dicts of everything first.

<!-- classes -->
| µs | boltjson | fastsimdjson | ssrjson | msgspec | msgspec, its own classes | Pydantic |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 13 of about 90 members of each tweet | **187** | 244 | 330 | 376 | 335 | 938 |
| citm_catalog.json, all of it | 1,524 | **1,451** | 3,167 | 3,514 | 2,100 | 8,392 |
| github_events.json, 10 members of each event | 26.4 | **24.0** | 34.7 | 38.5 | 30.0 | 87.2 |
| embeddings, all of it | **1,542** | 3,608 | 3,457 | 4,164 | 4,125 | 6,489 |
| 5,000 people with 4 members each, 267 KB | 933 | 920 | 1,026 | 1,474 | **669** | 2,933 |
| an answer, 113 bytes | 0.45 | 0.46 | 0.44 | 0.51 | **0.31** | 1.67 |
| a user, 62 bytes | 0.22 | 0.26 | 0.24 | 0.24 | **0.15** | 0.64 |
<!-- /classes -->

These are dataclasses. msgspec also has classes of its own, `msgspec.Struct`, and Python makes those faster than any other class. If you have many small objects and don't mind to depend on it, they are the best choice.

The same with models of Pydantic:

<!-- models -->
| µs | boltjson | Pydantic | orjson, then Pydantic |
|---|--:|--:|--:|
| twitter.json, 13 of about 90 members of each tweet | **244** | 851 | 1,062 |
| citm_catalog.json, all of it | **3,912** | 10,277 | 8,896 |
| github_events.json, 10 members of each event | **49.0** | 89.0 | 91.2 |
| embeddings, all of it | **1,589** | 6,543 | 5,066 |
| 5,000 people with 4 members each, 267 KB | **1,709** | 3,386 | 3,914 |
| an answer, 113 bytes | **1.22** | 1.74 | 1.93 |
| a user, 62 bytes | **0.48** | 0.70 | 0.87 |
<!-- /models -->

"Pydantic" is `validate_json` of a `TypeAdapter`. The last column reads the text with orjson and lets Pydantic check the dicts.

If an object can be for one of several classes, somebody has to find out which one it is. These are the calls that an agent makes with 12 tools, and a filter with `and`, `or` and `not`, which has more filters inside:

<!-- unions -->
| µs | boltjson, dataclasses | msgspec, its own classes | boltjson, models | Pydantic | Pydantic, `discriminator` |
|---|--:|--:|--:|--:|--:|
| a call of one of 12 tools, 69 bytes | 0.54 | **0.14** | 1.08 | 16.94 | 0.89 |
| 240 of these calls, 19,281 bytes | 74.3 | **30.9** | 139.9 | 3,386.4 | 156.5 |
| a filter with nothing inside, 38 bytes | 0.47 | **0.13** | 0.83 | 2.58 | 0.80 |
| a filter with 2 levels, 101 bytes | 0.98 | **0.31** | 1.90 | 13.94 | 2.10 |
| a filter with 4 levels, 186 bytes | 1.59 | **0.56** | 3.21 | 48.67 | 4.02 |
| a filter with 8 levels, 399 bytes | 2.96 | **1.28** | 6.28 | 524.80 | 8.44 |
| an answer or a question, without a tag, 118 bytes | **0.75** | - | 2.07 | 1.61 | - |
<!-- /unions -->

Here, one of the members says which class it is, like `tool: Literal["search"]`. Only the last row has nothing like that. msgspec needs such a tag, and it only takes its own classes then. Pydantic tries all of the models one after the other, so its time doubles with each level of the filter. The last column is Pydantic with `Field(discriminator="tool")`, which you have to add yourself. boltjson finds it without that.

## Python: arrays of numpy

With `type=NDArray[numpy.float32]`, the numbers go right into the array:

<!-- arrays -->
| µs | boltjson | pysimdjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|--:|
| an answer with 100 embeddings, `float32` | **667** | 2,956 | 5,739 | 5,723 | 6,220 | 6,714 | 16,108 |
| a matrix of 100 × 1,536, `float32` | **566** | 2,992 | 5,550 | 5,573 | 5,999 | 6,472 | 15,830 |
| 20,000 points with 3 numbers, `float64` | **263** | 1,426 | 4,308 | 4,222 | 4,600 | 4,900 | 8,173 |
| 100,000 ids of tokens, `int64` | **281** | 1,391 | 3,216 | 3,133 | 3,181 | 3,443 | 5,637 |
| the same as `int32` | **267** | 1,385 | 3,196 | 3,139 | 3,177 | 3,434 | 5,586 |
<!-- /arrays -->

pysimdjson has a way of its own for this too, `as_buffer`. It gives 64 bits and all numbers in one row, so making another type or shape of them is part of its time, and so is the copy that the array needs to live longer than the document. All others make lists first, and numpy makes arrays of these. In the end, all of the arrays are the same to the last bit.

## Python without the global lock

This is Python 3.15t. orjson has no version for it.

One thread, reading, in µs:

<!-- free loads -->
| µs | boltjson | fastsimdjson | ssrjson | msgspec | jiter | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **527** | 572 | 576 | 985 | 838 | 2,465 |
| citm_catalog.json, 1.7 MB | 2,299 | **2,220** | 2,522 | 3,785 | 2,910 | 6,410 |
| github_events.json, 65 KB | 46.5 | **43.1** | 75.2 | 77.7 | 61.9 | 167.2 |
| twitter.json without spaces, 467 KB | **517** | 558 | 598 | 920 | 768 | 2,106 |
| canada.json, 2.3 MB | **3,871** | 4,807 | 4,862 | 6,676 | 5,473 | 27,706 |
| embeddings, 2.0 MB | **1,520** | 3,183 | 3,108 | 3,955 | 3,558 | 12,401 |
<!-- /free loads -->

Writing:

<!-- free dumps -->
| µs | boltjson | fastsimdjson | ssrjson | msgspec | jiter | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **94.9** | 201.2 | 149.2 | 281.6 | 332.2 | 1,441.7 |
| citm_catalog.json, 1.7 MB | **300** | 414 | 438 | 545 | 856 | 2,840 |
| github_events.json, 65 KB | **9.55** | 14.41 | 12.94 | 26.65 | 29.43 | 155.30 |
| twitter.json without spaces, 467 KB | **96.0** | 200.9 | 149.3 | 282.0 | 330.6 | 1,441.8 |
| canada.json, 2.3 MB | **998** | 3,411 | 2,625 | 3,287 | 4,860 | 37,358 |
| embeddings, 2.0 MB | **620** | 2,849 | 1,651 | 5,951 | 4,431 | 31,905 |
<!-- /free dumps -->

And now several threads with twitter.json. Each of them reads the same text or writes its own objects. The processor has 6 fast and 8 slow cores, so nobody gets 16 times as much done with 16 threads.

<!-- threads -->
| documents per second | 1 thread | 2 threads | 4 threads | 8 threads | 16 threads |
|---|--:|--:|--:|--:|--:|
| loads, boltjson | 1,927 | 3,721 | 7,438 | 12,386 | 17,169 |
| loads, fastsimdjson | 1,755 | 3,513 | 7,005 | 11,247 | 14,505 |
| loads, ssrjson | 1,750 | 3,416 | 6,583 | 8,536 | 8,707 |
| loads, msgspec | 1,018 | 2,005 | 4,002 | 6,434 | 7,444 |
| loads, jiter | 1,191 | 2,140 | 3,956 | 6,455 | 8,549 |
| loads, json | 404 | 791 | 1,557 | 2,572 | 3,671 |
| dumps, boltjson | 10,546 | 19,791 | 39,259 | 63,627 | 75,635 |
| dumps, fastsimdjson | 4,801 | 9,359 | 18,452 | 29,201 | 35,443 |
| dumps, ssrjson | 6,742 | 13,102 | 26,323 | 41,202 | 44,224 |
| dumps, msgspec | 3,563 | 7,024 | 13,754 | 20,766 | 23,305 |
| dumps, jiter | 3,032 | 5,945 | 11,828 | 17,951 | 21,238 |
| dumps, json | 694 | 1,352 | 2,510 | 3,950 | 4,817 |
<!-- /threads -->

Without the global lock, other threads can also change the data while it is being written. [bench/python/changing.py](../bench/python/changing.py) does that all the time: four threads write a value and four others change it. boltjson writes each dict and each short list as it was at one moment, and long lists in several pieces. There is never an error because of it. [How that works](how-it-works.md#python-without-the-global-lock).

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

On [the computers of GitHub](#python-other-computers), I only measured the libraries in Rust. This is twitter.json, in µs:

<!-- engine computers -->
| µs | boltjson | Serde | sonic-rs |
|---|--:|--:|--:|
| reading, AMD EPYC 7763, Linux | **96.4** | 471.0 | 378.9 |
| reading, AMD EPYC 9V74, Linux | **66.5** | 362.2 | 288.4 |
| reading, AMD EPYC 9V45, Linux | **52.1** | 289.4 | 245.1 |
| reading, Intel Xeon Platinum 8573C, Linux | **85.4** | 420.9 | 377.1 |
| reading, Intel Xeon 6973P-C, Linux | **66.9** | 325.8 | 302.8 |
| reading, Intel Xeon 6975P-C, Linux | **64.5** | 318.9 | 293.9 |
| reading, ARM Neoverse N2, Linux | **154** | 439 | 494 |
| reading, Apple M1, macOS | **106** | 449 | 444 |
| reading, AMD EPYC 7763, Windows | **115** | 519 | 410 |
| reading, AMD EPYC 9V45, Windows | **63.6** | 318.7 | 263.3 |
| reading, ARM Cobalt 100, Windows | **158** | 448 | 508 |
| writing, AMD EPYC 7763, Linux | **5.59** | 71.38 | 32.90 |
| writing, AMD EPYC 9V74, Linux | **4.42** | 41.37 | 23.84 |
| writing, AMD EPYC 9V45, Linux | **2.87** | 49.03 | 16.24 |
| writing, Intel Xeon Platinum 8573C, Linux | **5.26** | 67.37 | 22.85 |
| writing, Intel Xeon 6973P-C, Linux | **3.91** | 44.20 | 19.38 |
| writing, Intel Xeon 6975P-C, Linux | **3.75** | 42.82 | 17.25 |
| writing, ARM Neoverse N2, Linux | **7.50** | 47.52 | 29.47 |
| writing, Apple M1, macOS | **5.91** | 51.50 | 24.31 |
| writing, AMD EPYC 7763, Windows | **5.55** | 72.30 | 46.60 |
| writing, AMD EPYC 9V45, Windows | **2.86** | 49.60 | 28.93 |
| writing, ARM Cobalt 100, Windows | **7.66** | 48.05 | 38.70 |
<!-- /engine computers -->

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

json_repair cuts spaces at the end of texts, which counts as wrong here.

All of the damage was made by a script, and I wrote both, the script and the library. So the documents for this table are not the ones I used while writing the rules, and I only looked at the totals. That worked with one exception: one of the texts sent my code into an endless loop, so I had to look at it, and one rule came out of that.

To be fair to the others: jsonrepair is made for a text that is JSON and nothing else, not for finding it in an answer with words around it, and it keeps the look of the document while boltjson gives you data. json_repair has more options, like following a schema.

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

I didn't use any of these files while writing the rules. [The script](../tools/check/real_files.py) takes any folder, so you can try it with your own.

## Answers that are still coming in

The time for looking at the value after every piece of about four characters, all pieces together:

<!-- stream -->
| | boltjson | jiter | partial-json-parser | LangChain | json_repair |
|---|--:|--:|--:|--:|--:|
| 1,169 characters, many small values | **0.04 ms** | 0.30 ms | 7.6 ms | 17.4 ms | 36.4 ms |
| 14,033 characters, many small values | **0.46 ms** | 31.2 ms | 786 ms | 2.2 s | 4.2 s |
| 139,748 characters, many small values | **4.9 ms** | 3.5 s | 142 s | 262 s | 419 s |
| 1,168 characters, one long text | **0.06 ms** | 0.14 ms | 10.3 ms | 13.5 ms | 38.9 ms |
| 10,248 characters, one long text | **0.72 ms** | 5.0 ms | 775 ms | 914 ms | 2.8 s |
| 100,513 characters, one long text | **7.2 ms** | 409 ms | 117 s | 97 s | 273 s |
| 1,170 characters, with a mistake | **0.08 ms** | - | - | - | 36.4 ms |
| 14,034 characters, with a mistake | **0.68 ms** | - | - | - | 4.1 s |
| 139,749 characters, with a mistake | **7.5 ms** | - | - | - | 411 s |
<!-- /stream -->

The boltjson times in this table are the median of five runs of the streaming benchmark. The mistake is a trailing comma in a list near the start. The reader can skip that comma and keep going. More complicated mistakes can still require repairing the whole answer at every look.

For the long answers, the times of the others are calculated from 60 pieces spread over the answer. Measuring all of them would take hours.

## Values that end the process

I also tried some odd values on orjson. These are results of [bench/python/crashes.py](../bench/python/crashes.py):

| What gets written | orjson 3.13.0 | boltjson |
|---|---|---|
| An enum whose `value` is itself | the program ends | an error |
| An enum whose `value` raises an error | the program ends | that error |
| A dataclass with slots and a deleted field | the program ends | written without the field |
| A time zone whose `utcoffset` raises | the program ends | that error |
| `datetime(1, 1, 1)` in the pytz zone of Shanghai | the program ends | written |
| `time(1, 2, 3, 48725)` | `"01:02:03.48725"`, which is wrong | `"01:02:03.048725"` |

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
python bench/python/py_race.py                              # whole files
python bench/python/py_race.py dumps_sorted:twitter dumps_indented:twitter
python bench/python/py_small.py                             # small documents
python bench/python/py_types.py                             # dataclasses, dates, numpy ...
python bench/python/py_typed.py                             # reading into dataclasses
python bench/python/py_typed.py tweets:model catalog:model  # and into models of pydantic
python bench/python/py_unions.py                            # objects for one of several classes
python bench/python/py_arrays.py                            # numbers into arrays of numpy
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
