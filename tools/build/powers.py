"""Writes crates/core/src/read/powers.rs: the powers of ten that `floats.rs` needs.

Usage: python tools/build/powers.py
"""
from pathlib import Path

LEAST, MOST = -342, 308

HEAD = f"""\
//! Powers of five for `floats.rs`. Written by tools/build/powers.py.

/// The power of ten that the table starts with.
pub(crate) const LEAST: i32 = {LEAST};

/// The first 128 bits of 5 to the power of n, for n from {LEAST} to {MOST}: the
/// higher 64 bits, then the lower ones. Rounded down, or up if n is negative.
#[rustfmt::skip]
pub(crate) static POWERS: [[u64; 2]; {MOST - LEAST + 1}] = [
"""


def first_bits(n):
    """The first 128 bits of 5 ** n as a whole number."""
    if n >= 0:
        power = 5**n
        bits = power.bit_length()
        return power << 128 - bits if bits <= 128 else power >> bits - 128
    power = 5**-n
    # One over it, with enough bits to have 128 left in the end.
    size = power.bit_length()
    inverse = 2 ** (size + 127 if n >= -27 else 2 * size + 128) // power + 1
    return inverse >> max(inverse.bit_length() - 128, 0)


lines = []
for n in range(LEAST, MOST + 1):
    bits = first_bits(n)
    assert bits.bit_length() == 128, n
    lines.append(f"    [{bits >> 64:#018x}, {bits & 2**64 - 1:#018x}],\n")
path = Path(__file__).resolve().parents[2] / "crates/core/src/read/powers.rs"
path.write_text(HEAD + "".join(lines) + "];\n", encoding="utf-8", newline="\n")
print(f"{len(lines)} powers written to {path.name}")
