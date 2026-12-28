"""Shows where the time goes in the Python package.

Usage: python -I tools/speed/py_prof.py [JOB:FILE] [--who NAME] [--ms N] [--top N] [--by LIBRARY]
                                  [--hot N | --asm HEX-HEX] [--python 3.15t]
JOB is loads, dumps, dumps_sorted, dumps_indented, dumps_both, repair (the last bracket is missing), fresh (writing objects that are new each time), again
(writing them once more) or typed (reading into the classes of models.py: `typed:tweets:plain`).
FILE is a document, or `=KIND` for one of the kinds of values in py_items.py or py_types.py. LIBRARY makes
the objects that are written; that is json if nothing else is said. --hot shows the N instructions that take the
longest, --asm shows a part of the machine code. --python takes another version from tools/setup/get_pythons.py, and our
build for it from tools/build/pythons.py.
The sampler has to be built once: cargo build --release --manifest-path tools/speed/sampler/Cargo.toml
                                                       --target-dir target/sampler
"""
import ctypes
import os
import re
import struct
import subprocess
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BIN = ROOT / "bench" / "tools" / "gcc16" / "mingw64" / "bin"
SAMPLER = ROOT / "target" / "sampler" / "release" / "sampler.dll"
MODULES = ["python312.dll", "python313.dll", "python314.dll", "python315.dll", "python314t.dll", "python315t.dll", "ntdll.dll",
           "KERNEL32.DLL", "KERNELBASE.dll", "VCRUNTIME140.dll", "ucrtbase.dll"]


def child(who, job, file, ms, by):
    """Does the job for a while and prints what the sampler saw."""
    import gc
    import json
    import time
    sys.path += [str(ROOT / "bench"), str(ROOT / "bench/python"), str(ROOT / "tools/speed")]
    import contenders
    special = None
    if job == "typed":
        import functools

        import models
        # For those of pydantic.
        sys.path.append(str(ROOT / "bench/rivals/py_more/pydantic"))
        file, kind = models.model(*file.split(":"))
        special = functools.partial(contenders.get(who)[0], type=kind)
    if file.startswith("="):
        import random
        import py_items
        rng = random.Random(3)
        make = dict([*py_items.kinds(rng), *py_items.more_kinds(rng)]).get(file[1:])
        if make:
            values = [[make() for _ in range(2000)]]
        else:
            import py_types
            option, value = next((option, value) for name, option, value in py_types.kinds() if name == file[1:])
            values, special = [value], py_types.writer(who, option)
        texts = [json.dumps(v, ensure_ascii=False, separators=(",", ":"), default=str).encode() for v in values]
    else:
        place = ROOT / "bench" / "data" / file
        paths = sorted(place.glob("*.json")) if place.is_dir() else [place.with_name(place.name + ".json")]
        texts = [path.read_bytes() for path in paths]
        make = json.loads if by == "json" else contenders.get(by)[0]
        values = [make(text) for text in texts]
    loads, dumps = contenders.get(who)
    dumps = special or dumps
    if job.startswith("dumps_"):
        dumps = contenders.styled(who, job.partition("_")[2])
    work, each = (loads, texts) if job == "loads" else (dumps, values)
    if job == "typed":
        work, each = special, texts
    if job == "repair":
        work, each = sys.modules["boltjson"].repair, [text.rstrip()[:-1] for text in texts]
    if sum(map(len, texts)) < 4096:
        # So that most of the time is not spent on looking at the clock.
        each, texts = each * 500, texts * 500
    for _ in range(5):
        for data in each:
            work(data)
    sampler = ctypes.CDLL(str(SAMPLER))
    sampler.sampler_stop.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
    sampler.sampler_stop.restype = ctypes.c_size_t
    gc.collect()
    is_new, pause = job in ("fresh", "again"), sampler.sampler_pause
    if is_new:
        pause(1)
        gc.disable()
    sampler.sampler_start()
    end = time.perf_counter() + ms / 1000
    while time.perf_counter() < end:
        for data in texts if is_new else each:
            if is_new:
                data = make(data)
                if job == "again":
                    work(data)
                pause(0)
                work(data)
                pause(1)
            else:
                work(data)
    out = (ctypes.c_uint64 * 2_000_000)()
    count = sampler.sampler_stop(out, len(out))
    get = ctypes.WinDLL("kernel32").GetModuleHandleW
    get.restype, get.argtypes = ctypes.c_void_p, [ctypes.c_wchar_p]
    own = [Path(m.__file__).name for m in list(sys.modules.values())
           if str(getattr(m, "__file__", None) or "").endswith(".pyd")]
    for name in MODULES + own:
        base = get(name)
        if base:
            path = next((m.__file__ for m in sys.modules.values()
                         if str(getattr(m, "__file__", None) or "").endswith(name)), name)
            print(f"@{base:x}\t{path}")
    for i in range(0, count, 2):
        print(f"{out[i]:x}\t{out[i + 1]}")


def exports(path):
    """Where the exported functions of a library are."""
    text = subprocess.run([str(BIN / "objdump.exe"), "-p", path], capture_output=True, text=True,
                          errors="replace").stdout
    table = text[text.find("[Ordinal/Name Pointer] Table"):]
    rva = {int(o): int(r, 16) for o, r in re.findall(r"\[\s*(\d+)\] \+base\[\s*\d+\]\s+([0-9a-f]+) Export RVA", text)}
    names = re.findall(r"\[\s*(\d+)\] \+base\[\s*\d+\]\s+[0-9a-f]+ (\w+)", table)
    return sorted((rva[int(o)], n) for o, n in names if int(o) in rva)


class Symbol(ctypes.Structure):
    _fields_ = [("size_of_struct", ctypes.c_ulong), ("type", ctypes.c_ulong), ("reserved", ctypes.c_uint64 * 2),
                ("index", ctypes.c_ulong), ("size", ctypes.c_ulong), ("base", ctypes.c_uint64),
                ("flags", ctypes.c_ulong), ("value", ctypes.c_uint64), ("address", ctypes.c_uint64),
                ("register", ctypes.c_ulong), ("scope", ctypes.c_ulong), ("tag", ctypes.c_ulong),
                ("name_len", ctypes.c_ulong), ("max_name_len", ctypes.c_ulong), ("name", ctypes.c_char * 500)]


def python_names(path, places):
    """The functions at these places of Python itself, from the symbol file of python.org (`python312.pdb`)."""
    files = next((ROOT / "bench/tools/pysymbols").rglob(Path(path).stem + ".pdb"), Path()).parent
    if files == Path():
        return {}
    dbghelp, me = ctypes.WinDLL("dbghelp"), ctypes.c_void_p(-1)
    dbghelp.SymInitializeW.argtypes = [ctypes.c_void_p, ctypes.c_wchar_p, ctypes.c_int]
    dbghelp.SymLoadModuleExW.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_wchar_p, ctypes.c_wchar_p,
                                         ctypes.c_uint64, ctypes.c_ulong, ctypes.c_void_p, ctypes.c_ulong]
    dbghelp.SymLoadModuleExW.restype = ctypes.c_uint64
    dbghelp.SymFromAddr.argtypes = [ctypes.c_void_p, ctypes.c_uint64, ctypes.c_void_p, ctypes.c_void_p]
    dbghelp.SymInitializeW(me, str(files), 0)
    base = dbghelp.SymLoadModuleExW(me, None, path, None, 0x180000000, 0, None, 0)
    names, away = {}, ctypes.c_uint64()
    for place in places:
        symbol = Symbol(size_of_struct=88, max_name_len=499)
        if dbghelp.SymFromAddr(me, base + place, ctypes.byref(away), ctypes.byref(symbol)):
            names[place] = symbol.name.decode()
    return names


def image_base(path):
    data = Path(path).read_bytes()[:4096]
    at = struct.unpack_from("<I", data, 0x3C)[0]
    return struct.unpack_from("<Q", data, at + 24 + 24)[0]


def main():
    args, job, who, ms, top, by, asm = sys.argv[1:], "loads:twitter", "boltjson", 4000, 25, "json", None
    python, env = Path(sys.executable), dict(os.environ)
    hot = 0
    if args and args[0] == "--child":
        return child(args[1], args[2], args[3], int(args[4]), args[5])
    while args:
        a = args.pop(0)
        if a == "--who":
            who = args.pop(0)
        elif a == "--by":
            by = args.pop(0)
        elif a == "--ms":
            ms = int(args.pop(0))
        elif a == "--top":
            top = int(args.pop(0))
        elif a == "--hot":
            hot = int(args.pop(0))
        elif a == "--python":
            version = args.pop(0)
            python = ROOT / "bench/tools/python" / version / "tools/python.exe"
            env["BOLTJSON_PLACE"] = str(ROOT / "bench/out" / f"py_{version}")
        elif a == "--asm":
            asm = [int(x, 16) for x in args.pop(0).split("-")]
        else:
            job = a
    job, file = job.split(":", 1)
    p = subprocess.run([python, "-I", __file__, "--child", who, job, file, str(ms), by],
                       capture_output=True, text=True, timeout=120, env=env)
    if p.returncode:
        sys.exit(p.stderr)
    rows = [line.split("\t") for line in p.stdout.splitlines()]
    homes = sorted((int(a[1:], 16), path) for a, path in rows if a[0] == "@")
    hits = {int(a, 16): int(n) for a, n in rows if a[0] != "@"}
    total = sum(hits.values())
    places = {}
    for a, n in hits.items():
        home = [h for h in homes if h[0] <= a]
        base, path = home[-1] if home else (0, "?")
        places.setdefault(path, Counter())[a - base] += n

    print(f"{total} samples")
    for path, found in sorted(places.items(), key=lambda item: -sum(item[1].values())):
        print(f"{100 * sum(found.values()) / total:6.1f}%  {Path(path).name}")

    for path, found in places.items():
        if path.endswith(".pyd") or sum(found.values()) < total / 50:
            continue
        where = path if ":" in path else rf"C:\Windows\System32\{path}"
        if path.startswith("python3"):
            where = str((python.parent if "BOLTJSON_PLACE" in env else Path(sys.base_prefix)) / path)
        names, by_name = exports(where), Counter()
        known = python_names(where, found) if path.startswith("python3") else {}
        for rva, n in found.items():
            if rva in known:
                by_name[known[rva]] += n
                continue
            before = [(r, name) for r, name in names if r <= rva]
            r, name = before[-1] if before else (0, "?")
            # Functions that are not exported get the name of the one before them.
            by_name[f"{name}" if rva - r < 0x400 else f"{name} + {(rva - r) // 0x400}k"] += n
        print(f"\nin {path}")
        for name, n in by_name.most_common(top):
            print(f"{100 * n / total:6.1f}%  {name}")

    ours = [path for path in places if path.endswith("boltjson.pyd")]
    if not ours:
        return
    path, found = ours[0], places[ours[0]]
    base = image_base(path)
    if asm:
        text = subprocess.run([str(BIN / "objdump.exe"), "-d", "--no-show-raw-insn", "-M", "intel",
                               f"--start-address={asm[0]}", f"--stop-address={asm[1]}", path],
                              capture_output=True, text=True).stdout
        for line in text.splitlines():
            m = re.match(r"\s*([0-9a-f]+):\s*(.*)", line)
            if m:
                n = found.get(int(m[1], 16) - base, 0)
                print(f"{100 * n / total:6.2f}" if n else "      ", m[1][-5:], m[2][:100])
        return
    # Every address turns into a stack of inlined functions, innermost first.
    addresses = sorted(rva + base for rva in found)
    if hot:
        addresses = sorted(sorted(addresses, key=lambda a: -found[a - base])[:hot])
    p = subprocess.run([str(BIN / "addr2line.exe"), "-a", "-i", "-f", "-C", "-e", path],
                       input="\n".join(f"{a:x}" for a in addresses), capture_output=True, text=True)
    stacks, current, lines, i = {}, None, p.stdout.splitlines(), 0
    while i < len(lines):
        if lines[i].startswith("0x"):
            current = stacks.setdefault(int(lines[i], 16), [])
            i += 1
        else:
            where = lines[i + 1].replace("\\", "/")
            current.append((lines[i], where.split("/")[-1].split(" ")[0] if "/" in where else where,
                            re.search(r"(^|/)crates/(core|derive|peek|py)/", where) is not None))
            i += 2
    if hot:
        # An instruction that has to wait gets the hits, or the one after it.
        for a in sorted(addresses, key=lambda a: -found[a - base]):
            text = subprocess.run([str(BIN / "objdump.exe"), "-d", "--no-show-raw-insn", "-M", "intel",
                                   f"--start-address={a - 64}", f"--stop-address={a + 16}", path],
                                  capture_output=True, text=True).stdout
            rows = [m for m in (re.match(r"\s*([0-9a-f]+):\s*(.*)", line) for line in text.splitlines()) if m]
            here = next((i for i, m in enumerate(rows) if int(m[1], 16) == a), None)
            print(f"\n{100 * found[a - base] / total:.2f}% at {a:x}: "
                  + " < ".join(f"{s[1]}" for s in stacks.get(a, [])[:6]))
            for i, m in enumerate(rows[max(here - 4, 0):here + 2] if here is not None else []):
                print("   ", ">" if int(m[1], 16) == a else " ", m[2][:110])
        return
    by_line, by_function, chains = Counter(), Counter(), Counter()
    for a in addresses:
        n, stack = found[a - base], stacks.get(a, [])
        mine = [s for s in stack if s[2]]
        by_line[mine[0][1] if mine else (stack[0][0][:60] if stack else "?")] += n
        names = []
        for s in mine:
            short = re.sub(r"<.*?>|::h[0-9a-f]+$", "", s[0]).split("::")[-1][:22]
            if short and "closure" not in short and short not in names:
                names.append(short)
        by_function[names[0] if names else (stack[0][0][:60] if stack else "?")] += n
        chains[" < ".join(names[:4]) or (stack[0][0][:60] if stack else "?")] += n
    for title, counter in [("function of ours", by_function), ("line of ours", by_line), ("call chain", chains)]:
        print(f"\nby {title}")
        for where, n in counter.most_common(top):
            print(f"{100 * n / total:6.1f}%  {where}")
    symbols = []
    nm = subprocess.run([str(BIN / "nm.exe"), "-C", "-n", path], capture_output=True, text=True).stdout
    for line in nm.splitlines():
        m = re.match(r"([0-9a-f]+) [tT] (.*)", line)
        if m:
            symbols.append((int(m[1], 16), m[2]))
    by_symbol, j = Counter(), 0
    for a in addresses:
        while j + 1 < len(symbols) and symbols[j + 1][0] <= a:
            j += 1
        by_symbol[j] += found[a - base]
    print("\nby machine code function")
    for j, n in by_symbol.most_common(12):
        size = symbols[j + 1][0] - symbols[j][0] if j + 1 < len(symbols) else 0
        print(f"{100 * n / total:6.1f}%  {symbols[j][0]:x} {size:6} bytes  {symbols[j][1][:110]}")


main()
