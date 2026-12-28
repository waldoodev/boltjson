"""Runs all tests on Linux, on a PC that only has Windows: with a processor from Intel, and with one from ARM.

Usage: python -I tools/check/linux.py [x86_64 aarch64] [--python 3.14 3.15t ...] [--engine] [--rounds N] [--seed N] [-k WHAT] [--parts 0 1 ...]

Without --python, only the engine is tested, and --engine tests both. For Python, WHAT is what pytest takes, and for the
engine it is a part of the name of a file with tests. QEMU does the work of the processor, so nothing here says how fast
something is: it all takes 10 to 100 times as long. Each part of the tests gets a computer of its own, and --at-once says
how many of them there are at the same time. Each one takes up to 1.5 GB of memory.

It needs `python -I tools/setup/get_std.py` first, 7-Zip, and about 3 GB on the disk. All the rest is downloaded into
bench/tools the first time: QEMU, Zig as the linker, a kernel, the base of Ubuntu, and Python with the packages that the
tests need. Nothing is installed.
"""
import argparse
import gzip
import hashlib
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import threading
import time
import urllib.request
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOOLS = ROOT / "bench/tools"
WHERE = TOOLS / "linux"
OUT = ROOT / "bench/out/linux"
SEVEN_ZIP = Path("C:/Program Files/7-Zip/7z.exe")
QEMU = "https://qemu.weilnetz.de/w64/2026/qemu-w64-setup-20261218"
UBUNTU = "https://cdimage.ubuntu.com/ubuntu-base/releases/24.04/release/"
UBUNTU_FILE = "ubuntu-base-24.04.5-base-{}.tar.gz"
KERNEL = "https://dl-cdn.alpinelinux.org/alpine/latest-stable/releases/{}/netboot/vmlinuz-virt"
PYTHONS = "https://api.github.com/repos/astral-sh/python-build-standalone/releases/tags/20261215"
PACKAGES = ["pytest", "numpy", "python-dateutil", "pytz", "tzdata"]
SYSTEMS = {
    # The name that Ubuntu has for it, the program of QEMU, how to start it, and where it writes.
    "x86_64": ("amd64", "qemu-system-x86_64.exe", ["-M", "q35", "-cpu", "Haswell-v4"], "ttyS0"),
    # This one is in many servers with ARM.
    "aarch64": ("arm64", "qemu-system-aarch64.exe", ["-M", "virt", "-cpu", "neoverse-n1"], "ttyAMA0"),
}
# The kernel hands over JOB, because it does not know what that is. The last line needs a moment before the restart.
INIT = """#!/bin/sh
export PATH=/usr/bin:/usr/sbin HOME=/tmp LANG=C.UTF-8 BOLTJSON_ROUNDS={rounds} BOLTJSON_SEED={seed} BOLTJSON_PATIENCE=100
mount -t proc proc /proc
mount -t sysfs sys /sys
mount -t devtmpfs dev /dev
mount -t tmpfs tmp /tmp
mkdir -p /dev/shm
mount -t tmpfs shm /dev/shm
cd /boltjson
sh -c "$(sed -n "${{JOB}}p" /jobs)" > /tmp/output 2>&1
echo "ended with $? on $(uname -sm)" >> /tmp/output
sed '/^test .*\\(ok\\|60 seconds\\)$/d; /^running/d; /^\\.*\\( *\\[.*\\]\\)$/d; /^$/d' /tmp/output | tail -{lines}
sync && sleep 2
echo b > /proc/sysrq-trigger
sleep 1000
"""
# Runs each n-th test, so that all parts take about the same time.
PART = """import os

def pytest_collection_modifyitems(items):
    number, count = map(int, os.environ["PART"].split("/"))
    items[:] = items[number::count]
"""
# So many parts are the tests of the Python package divided into.
PARTS = 8
# What is never needed there, and only takes up memory.
USELESS = re.compile(r"usr/share/(doc|man|locale|perl)|usr/lib/[^/]+/perl|usr/bin/perl|var/(lib|cache)/|python/(include|share)/|"
                     r".*/(ensurepip|idlelib|tkinter|turtledemo|pydoc_data|config-[^/]+)/|python/lib/(libt|t|it)(cl|k|hread)|"
                     r".*site-packages/(numpy/.*/tests|pip)/")
lock = threading.Lock()


def load(url):
    with urllib.request.urlopen(url, timeout=300) as answer:
        return answer.read()


def get(url, place, right=None, kind="sha256"):
    """Downloads a file if it is not there yet, and compares its checksum if there is one."""
    if not place.exists():
        print("getting", url, flush=True)
        data = load(url)
        if right and hashlib.new(kind, data).hexdigest() != right:
            sys.exit(f"{url}: this is not the right file")
        place.parent.mkdir(parents=True, exist_ok=True)
        place.write_bytes(data)
    return place


def get_programs():
    """QEMU and Zig."""
    if not (TOOLS / "qemu").exists():
        right = load(QEMU + ".sha512").decode().split()[0]
        setup = get(QEMU + ".exe", TOOLS / "qemu_download/setup.exe", right, "sha512")
        # Only unpacked. It does not have to be installed.
        subprocess.run([SEVEN_ZIP, "x", "-y", f"-o{TOOLS / 'qemu'}", setup], check=True, stdout=subprocess.DEVNULL)
        shutil.rmtree(setup.parent)
    if not (TOOLS / "zig").exists():
        subprocess.run([sys.executable, "-I", "-m", "pip", "install", "-q", "--disable-pip-version-check", "--no-deps",
                        "--target", TOOLS / "zig", "ziglang==0.17.1"], check=True)


def get_python(arch, version):
    """Python for Linux, and what the tests need."""
    name, kind = version.rstrip("t"), "-freethreaded" if version.endswith("t") else ""
    form = rf"cpython-{re.escape(name)}\.\d+\+\d+-{arch}-unknown-linux-gnu{kind}-install_only_stripped\.tar\.gz"
    assets = json.loads(get(PYTHONS, WHERE / "pythons.json").read_text(encoding="utf-8"))["assets"]
    asset = next(asset for asset in assets if re.fullmatch(form, asset["name"]))
    python = get(asset["browser_download_url"], WHERE / arch / f"python-{version}.tar.gz",
                 asset["digest"].removeprefix("sha256:"))
    packages = WHERE / arch / f"packages-{version}"
    if not packages.exists():
        # There is no orjson for free-threaded Python.
        names = PACKAGES + ["orjson"] * (not kind)
        kinds = [f"manylinux_2_{number}_{arch}" for number in (28, 27, 17)] + [f"manylinux2014_{arch}"]
        subprocess.run([sys.executable, "-I", "-m", "pip", "download", "-q", "--disable-pip-version-check", "--only-binary",
                        ":all:", "--python-version", name, "--implementation", "cp",
                        "--abi", f"cp{version.replace('.', '')}", "--abi", "none",
                        *(part for kind in kinds for part in ("--platform", kind)), "-d", packages, *names], check=True)
    return python, packages


def flags(target):
    return ["--sysroot", str(TOOLS / "std" / target)]


def run(command, **env):
    done = subprocess.run(command, cwd=ROOT, env={**os.environ, **env}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                          encoding="utf-8", errors="replace")
    if done.returncode:
        sys.exit(f"{' '.join(map(str, command))[:200]}\n{done.stdout[-5000:]}")
    return done.stdout


def build_package(arch, version):
    """The same package that PyPI would get."""
    target, place = f"{arch}-unknown-linux-gnu", OUT / arch / f"package-{version}"
    shutil.rmtree(place, ignore_errors=True)
    run([sys.executable, "-I", "-m", "maturin", "build", "--release", "--strip", "--locked", "--zig", "--target", target,
         "--target-dir", ROOT / "target/linux", "-i", f"python{version}", "--out", place],
        CARGO_ENCODED_RUSTFLAGS="\x1f".join(flags(target)), CARGO_ZIGBUILD_ZIG_PATH=str(TOOLS / "zig/ziglang/zig.exe"))
    return next(place.glob("*.whl"))


def build_engine(arch):
    """All tests of the engine, as programs that need nothing else."""
    target = f"{arch}-unknown-linux-musl"
    toolchain = Path(run(["rustc", "--print", "sysroot"]).strip())
    linker = next(toolchain.glob("lib/rustlib/*/bin/rust-lld*"))
    lines = run(["cargo", "test", "--locked", "-p", "boltjson", "--lib", "--tests", "--no-run", "--target", target,
                 "--target-dir", ROOT / "target/linux", "--message-format", "json"],
                CARGO_ENCODED_RUSTFLAGS="\x1f".join([*flags(target), "-C", f"linker={linker}", "-C", "linker-flavor=ld.lld"]))
    found = [json.loads(line) for line in lines.splitlines() if line.startswith("{")]
    return {part["target"]["name"]: Path(part["executable"]) for part in found if part.get("executable")}


class Files:
    """The files of the other system, in the format that Linux unpacks when it starts."""

    def __init__(self, place):
        self.file, self.number, self.folders = gzip.open(place, "wb", compresslevel=1), 0, {""}

    def pad(self):
        self.file.write(b"\0" * (-self.file.tell() % 4))

    def add(self, name, data=b"", mode=0o755 | stat.S_IFREG):
        name = name.strip("/")
        if USELESS.match(name):
            return
        folder = name.rpartition("/")[0]
        if folder not in self.folders:
            self.add(folder, mode=0o755 | stat.S_IFDIR)
        if stat.S_ISDIR(mode):
            self.folders.add(name)
        self.number += 1
        path = name.encode() + b"\0"
        values = self.number, mode, 0, 0, 1, 0, len(data), 0, 0, 0, 0, len(path), 0
        self.file.write(b"070701" + b"".join(b"%08X" % value for value in values) + path)
        self.pad()
        self.file.write(data)
        self.pad()

    def add_tar(self, place, start, new_start):
        with tarfile.open(place) as files:
            for file in files:
                name = new_start + file.name.removeprefix("./").removeprefix(start)
                if file.isdir():
                    self.add(name, mode=file.mode | stat.S_IFDIR)
                elif file.issym():
                    # A link can be where others want a folder.
                    self.folders.add(name.strip("/"))
                    self.add(name, file.linkname.encode(), 0o777 | stat.S_IFLNK)
                elif file.isfile() or file.islnk():
                    self.add(name, files.extractfile(file).read(), file.mode | stat.S_IFREG)

    def add_wheel(self, place, start):
        with zipfile.ZipFile(place) as files:
            for name in files.namelist():
                if not name.endswith("/"):
                    self.add(f"{start}/{name}", files.read(name))

    def finish(self):
        self.add("TRAILER!!!", mode=0)
        self.file.close()


def pack(arch, args, version, jobs, engine=(), package=None):
    """Everything that is there when it starts."""
    place = OUT / arch / f"{version}.cpio"
    place.parent.mkdir(parents=True, exist_ok=True)
    files, ubuntu = Files(place), UBUNTU_FILE.format(SYSTEMS[arch][0])
    if not (WHERE / arch / ubuntu).exists():
        right = re.search(rf"(\w+) \*{re.escape(ubuntu)}", load(UBUNTU + "SHA256SUMS").decode())[1]
        get(UBUNTU + ubuntu, WHERE / arch / ubuntu, right)
    files.add_tar(WHERE / arch / ubuntu, "", "")
    for folder in ("proc", "sys", "dev", "tmp", "boltjson"):
        files.add(folder, mode=0o755 | stat.S_IFDIR)
    for program in engine:
        files.add(f"engine/{program}", engine[program].read_bytes())
    if package:
        for name in ("README.md", "CONTRIBUTING.md", "LICENSE-MIT", "LICENSE-APACHE", "crates", "docs", "tests", "python/boltjson/__main__.py",
                     "bench/data"):
            for file in [ROOT / name] if (ROOT / name).is_file() else sorted((ROOT / name).rglob("*")):
                if file.is_file() and "__pycache__" not in file.parts:
                    files.add("boltjson/" + file.relative_to(ROOT).as_posix(), file.read_bytes())
        python, packages = get_python(arch, version)
        files.add_tar(python, "python/", "python/")
        for wheel in [package, *packages.glob("*.whl")]:
            files.add_wheel(wheel, f"python/lib/python{version}/site-packages")
        files.add(f"python/lib/python{version}/site-packages/part.py", PART.encode())
    files.add("jobs", "".join(job + "\n" for job in jobs).encode())
    files.add("init", INIT.format(rounds=args.rounds, seed=args.seed, lines=args.lines).encode())
    files.finish()
    return place


def start(arch, files, number, name):
    """Starts a computer for one of the jobs, and prints what comes out of it. Returns if it is fine, and how many passed."""
    _, program, options, console = SYSTEMS[arch]
    command = [TOOLS / "qemu" / program, *options, "-accel", "tcg,thread=multi", "-smp", "2", "-m", "1500M", "-nodefaults",
               "-display", "none", "-serial", "stdio", "-no-reboot", "-kernel", WHERE / arch / "kernel", "-initrd", files,
               "-append", f"console={console} quiet loglevel=3 panic=-1 rdinit=/init JOB={number}"]
    begin = time.time()
    # The PC should still be of use for something else.
    done = subprocess.run(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                          encoding="utf-8", errors="replace", creationflags=getattr(subprocess, "BELOW_NORMAL_PRIORITY_CLASS", 0))
    # The kernel has something to say as well when it restarts.
    lines = [line.strip() for line in done.stdout.splitlines() if line.strip() and "sysrq: " not in line]
    # Number 5: none of the tests in this part was chosen.
    is_fine = bool(lines) and re.match("ended with [05] ", lines[-1]) is not None
    with lock:
        if is_fine:
            print(f"{name}: {lines[-2]} ({time.time() - begin:.0f} s)", flush=True)
        else:
            print(f"{name} HAS PROBLEMS ({time.time() - begin:.0f} s)", *lines, sep="\n    ", flush=True)
    return is_fine, sum(map(int, re.findall(r"(\d+) passed", "\n".join(lines[-3:]))))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("systems", nargs="*", default=list(SYSTEMS))
    parser.add_argument("--python", nargs="*", default=[])
    parser.add_argument("--engine", action="store_true")
    parser.add_argument("--rounds", default="1")
    parser.add_argument("--seed", default="1")
    parser.add_argument("--at-once", type=int, default=4)
    parser.add_argument("--lines", type=int, default=60)
    parser.add_argument("-k", default="")
    parser.add_argument("--parts", type=int, nargs="*", default=range(PARTS), help="only these parts of the Python tests")
    args = parser.parse_args()
    sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace")
    get_programs()
    results = []
    for arch in args.systems:
        get(KERNEL.format(arch), WHERE / arch / "kernel")
        for version in ["engine"] * (args.engine or not args.python) + args.python:
            if version == "engine":
                engine, package = build_engine(arch), None
                names = [name for name in engine if args.k in name]
                jobs = [f"/engine/{name}" for name in names]
            else:
                engine, package = {}, build_package(arch, version)
                command = f"/python/bin/python3 -m pytest -p part tests -q -p no:cacheprovider -k '{args.k}'"
                jobs = [f"PART={number}/{PARTS} {command}" for number in args.parts]
                names = [f"part {number}" for number in args.parts]
            files = pack(arch, args, version, jobs, engine, package)
            with ThreadPoolExecutor(args.at_once) as pool:
                found = list(pool.map(lambda i: start(arch, files, i + 1, f"{arch} {version} {names[i]}"), range(len(jobs))))
            files.unlink()
            results += [is_fine for is_fine, _ in found]
            print(f"{arch} {version}: {sum(passed for _, passed in found)} tests passed, "
                  f"{sum(not is_fine for is_fine, _ in found)} of {len(jobs)} parts have problems", flush=True)
    sys.exit(not all(results))


main()
