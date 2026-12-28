"""Makes the page where people can try the repair. It is one file, with the engine inside of it as WebAssembly.

Usage: python -I web/build.py            (the page is web/out/index.html then, and can just be opened)

It needs Rust's library for wasm32-wasip1: either `rustup target add wasm32-wasip1`, or
`python -I tools/setup/get_std.py wasm32-wasip1`, which leaves the installation of Rust as it is.
"""
import base64
import gzip
import os
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
TARGET = "wasm32-wasip1"


def build():
    env = dict(os.environ)
    own = ROOT / "bench/tools/std" / TARGET
    if own.exists():
        toolchain = Path(subprocess.check_output(["rustc", "--print", "sysroot"], encoding="utf-8").strip())
        linker = next(toolchain.glob("lib/rustlib/*/bin/rust-lld*"))
        env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(["--sysroot", str(own), "-C", f"linker={linker}"])
    subprocess.run(["cargo", "build", "--release", "--locked", "--quiet", "--target", TARGET, "--manifest-path",
                    HERE / "Cargo.toml", "--target-dir", ROOT / "target/web"], env=env, check=True)
    return (ROOT / "target/web" / TARGET / "release/repair.wasm").read_bytes()


def main():
    program = build()
    page = (HERE / "index.html").read_text(encoding="utf-8")
    assert page.count("@PROGRAM@") == 1
    page = page.replace("@PROGRAM@", base64.b64encode(program).decode())
    out = HERE / "out"
    out.mkdir(exist_ok=True)
    (out / "index.html").write_text(page, encoding="utf-8", newline="\n")
    print(f"the engine has {len(program):,} bytes, the page {len(page):,}, "
          f"and {len(gzip.compress(page.encode())):,} when it is sent")


main()
