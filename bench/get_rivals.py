"""Gets what boltjson is compared with and what neither pip nor Cargo can get: the C++ libraries for bench/race.py, and
jsonrepair for bench/repair/compare.py. They end up in bench/rivals, in the versions from docs/benchmarks.md.

Usage: python bench/get_rivals.py

After that, bench/cpp/build.sh builds the racers.
"""
import hashlib
import io
import sys
import tarfile
import urllib.request
from pathlib import Path

RIVALS = Path(__file__).resolve().parent / "rivals"
GITHUB, RAW = "https://github.com", "https://raw.githubusercontent.com"
SIMDJSON = f"{GITHUB}/simdjson/simdjson/releases/download/v5.5.0"
# The structs for twitter.json are those from the benchmark of simdjson.
STRUCTS = f"{RAW}/simdjson/simdjson/v5.5.0/benchmark/static_reflect/twitter_benchmark"
FILES = {
    "simdjson/simdjson.h": (SIMDJSON, "32ace8e818e47a9202539fbd7768c93ca9228f84c64ce0e6e7983f831181de4a"),
    "simdjson/simdjson.cpp": (SIMDJSON, "cbc8e29213bcc634a137667cdb1b50cf51ce4708334a6db9aec5e69f92f007fe"),
    "simdjson_bench/twitter_data.h": (STRUCTS, "1512b315dcbffedeba7ea5924552e962ac5cf44a13c09100f7da4df96cd058aa"),
    "simdjson_bench/yyjson_twitter_data.h": (STRUCTS, "28930314e29ed5189c20d500b6a80c6d372367cec71357484a0baa6cfce98ff7"),
    "simdjson_bench/rapidjson_twitter_data.h": (STRUCTS, "283ba0b78ccd2ff24056e20614564e6b714f9c32958f0133df2bf9f5711eac07"),
    "simdjson_bench/nlohmann_twitter_data.h": (STRUCTS, "92945b127e9780a032105b5ac620fc8bcc3e15689b5d006a827e389b3dd5c211"),
    "yyjson/yyjson.h": (f"{RAW}/ibireme/yyjson/0.13.0/src", "ef803cda5c06b8962face6dfa39c3284b3bcf3e73f4d7317664690cc779679ca"),
    "yyjson/yyjson.c": (f"{RAW}/ibireme/yyjson/0.13.0/src", "d2d58ef0a3b2267862dc363832c4f3185fd375aea933d5d3419d1a940d6ece2e"),
    "nlohmann/nlohmann/json.hpp": (
        f"{GITHUB}/nlohmann/json/releases/download/v3.12.0",
        "aaf127c04cb31c406e5b04a63f1ae89369fccde6d8fa7cdda1ed4f32dfc5de63"),
}
# From these, only the files whose paths start like this. The sum is that of all of them, because GitHub can pack them in
# another way.
ARCHIVES = {
    "glaze": (f"{GITHUB}/stephenberry/glaze/archive/refs/tags/v9.1.0.tar.gz", ("include/",),
              "a2542a1385cb1de75ff75f879a401f8be93a856968c0e2dd2666f551a0279c07"),
    # Its last release is from 2016, so everybody uses the newest state. This is the one of my race.
    "rapidjson": (f"{GITHUB}/Tencent/rapidjson/archive/297637bc0a0f00dc504dbc1a47ebdaa577f8ae19.tar.gz", ("include/",),
                  "3d4fbd87f8a9c7724523e12d6e4c3137da09cf0c485cff067f3b915b69ea831d"),
    "jsonrepair": ("https://registry.npmjs.org/jsonrepair/-/jsonrepair-3.15.0.tgz", ("lib/esm/", "package.json"),
                   "54b7bceeb187764246ea787d7b2a58a510b40c1c924b2d32c331bb95e9f12b07"),
}


def download(address):
    with urllib.request.urlopen(address, timeout=120) as answer:
        return answer.read()


def check(name, found, right):
    if found.hexdigest() != right:
        sys.exit(f"{name} is not the same any more, so the numbers could not be compared: {found.hexdigest()}")
    print(name)


def main():
    for name, (source, right) in FILES.items():
        content = download(f"{source}/{Path(name).name}")
        check(name, hashlib.sha256(content), right)
        path = RIVALS / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)
    for name, (address, wanted, right) in ARCHIVES.items():
        files = {}
        with tarfile.open(fileobj=io.BytesIO(download(address))) as archive:
            for member in archive:
                # The first folder is only there to have one.
                path = member.name.partition("/")[2]
                if member.isfile() and path.startswith(wanted) and ".." not in path.split("/"):
                    files[path] = archive.extractfile(member).read()
        found = hashlib.sha256()
        for path, content in sorted(files.items()):
            found.update(path.encode() + b"\0" + content)
        check(name, found, right)
        for path, content in files.items():
            place = RIVALS / name / path
            place.parent.mkdir(parents=True, exist_ok=True)
            place.write_bytes(content)


main()
