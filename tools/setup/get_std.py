"""Gets Rust's own library for other systems, without changing the installation of Rust.

Usage: python -I tools/setup/get_std.py [aarch64-unknown-linux-gnu ...]     without any: all that there are wheels for

They end up in bench/tools/std, for tools/check/other_systems.py and tools/check/other_processors.py. The files come from Rust's own
server, and each one is compared with its checksum.
"""
import hashlib
import io
import re
import shutil
import subprocess
import sys
import tarfile
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

WHERE = Path(__file__).resolve().parents[2] / "bench/tools/std"
SERVER = "https://static.rust-lang.org/dist/"
WHEELS = ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu", "x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl",
          "x86_64-apple-darwin", "aarch64-apple-darwin", "x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"]


def load(url):
    with urllib.request.urlopen(url, timeout=120) as answer:
        return answer.read()


def get(target, version):
    place = WHERE / target
    if (place / "version.txt").exists() and (place / "version.txt").read_text(encoding="utf-8") == version:
        return print(target, "is there already", flush=True)
    name = f"rust-std-{version}-{target}"
    data = load(f"{SERVER}{name}.tar.gz")
    right = load(f"{SERVER}{name}.tar.gz.sha256").decode().split()[0]
    if hashlib.sha256(data).hexdigest() != right:
        sys.exit(f"{target}: this is not the right file")
    shutil.rmtree(place, ignore_errors=True)
    place.mkdir(parents=True)
    # Only the library itself, and nothing outside of its folder.
    start = f"{name}/rust-std-{target}/"
    with tarfile.open(fileobj=io.BytesIO(data)) as files:
        for file in files:
            if file.isfile() and file.name.startswith(start + "lib/"):
                file.name = file.name.removeprefix(start)
                files.extract(file, place, filter="data")
    (place / "version.txt").write_text(version, encoding="utf-8")
    print(target, f"{len(data) / 1e6:.0f} MB", flush=True)


def main():
    version = re.search(r"rustc (\S+)", subprocess.check_output(["rustc", "-V"], encoding="utf-8"))[1]
    with ThreadPoolExecutor(3) as pool:
        list(pool.map(lambda target: get(target, version), sys.argv[1:] or WHEELS))


main()
