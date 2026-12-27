"""Lists of numbers that become an array of numpy. Nothing in here imports numpy: if there is no numpy, nobody can ask for an
array either."""
import sys
import typing


PACKS = {"float64": "double", "float32": "single", "int64": "whole", "int32": "short"}


class Numbers:
    """Stands for what is inside of an array: a number, or another list of them. All of them are of one kind, which is a letter
    of numpy, or nothing if any numbers are fine."""

    def __init__(self, kind):
        self.kind = kind

    def __eq__(self, other):
        return type(other) is Numbers and self.kind == other.kind

    def __hash__(self):
        return hash((Numbers, self.kind))


class Arrays:
    """Makes the arrays of one type. If the type says how many levels an array has, this is `levels`."""

    def __init__(self, dtype, levels):
        numpy = sys.modules["numpy"]
        self.dtype, self.levels, self.first = dtype, levels, None
        if dtype is not None and dtype.kind in "fiu":
            # The reader knows these four. Everything else is made of one of them.
            # Some have the same name but are not the same for numpy, like `longdouble` on Windows.
            self.first = numpy.dtype(dtype.name if dtype.name in PACKS else "float64" if dtype.kind == "f" else "int64")
        self.boltjson_pack = self.first and PACKS[self.first.name]

    def empty(self, shape):
        """The reader puts its numbers in here."""
        return sys.modules["numpy"].empty(shape, self.first)

    def finished(self, array):
        """And this is what becomes of it."""
        if self.dtype != self.first:
            array = self.checked(array, self.dtype)
        return self.shaped(array)

    def __call__(self, items):
        """The same for ordinary lists. This is much slower, but it also takes what the reader does not."""
        numpy = sys.modules["numpy"]
        try:
            array = numpy.array(items)
        except ValueError:
            array = None
        if array is None or array.dtype.kind == "O" and any(isinstance(item, list) for item in array.flat):
            raise ValueError("the lists in this array do not all have the same length")
        if self.dtype is not None:
            if self.dtype.kind in "iu" and array.size:
                # If some are very large, numpy makes floats of all of them, and then not all digits are there any more.
                array = numpy.array(items, dtype=object)
            array = self.checked(array, self.dtype)
        return self.shaped(array)

    @staticmethod
    def checked(array, dtype):
        """The same numbers in another type. Those of a float can get less exact, but nothing else can change."""
        numpy = sys.modules["numpy"]
        try:
            with numpy.errstate(all="ignore"):
                new = array.astype(dtype)
        except OverflowError:
            new = None
        if new is None or not (numpy.isfinite(new) if dtype.kind == "f" else new == array).all():
            raise ValueError(f"there is a number in it that does not fit into {dtype.name}")
        return new

    def shaped(self, array):
        if self.levels is None or array.ndim == self.levels:
            return array
        if array.size == 0 and array.ndim < self.levels:
            # Nobody can see how many levels an empty list has.
            return array.reshape(array.shape + (0,) * (self.levels - array.ndim))
        raise ValueError(f"the array should have {self.levels} dimensions, but it has {array.ndim}")


def array_of(args):
    """What makes the arrays of a type like `numpy.typing.NDArray[numpy.float32]`. There is nothing if its numbers are none that
    JSON has."""
    numpy = sys.modules["numpy"]
    shape, dtype = args or (typing.Any, typing.Any)
    sizes = typing.get_args(shape) if typing.get_origin(shape) is tuple else (..., )
    kind = (typing.get_args(dtype) or (typing.Any, ))[0]
    known = None
    if kind not in (typing.Any, numpy.generic, numpy.number) and not isinstance(kind, typing.TypeVar):
        # Those that stand for several others, like `numpy.floating`, do not say how large a number is.
        is_one = isinstance(kind, type) and issubclass(kind, numpy.generic) and not kind.__subclasses__()
        known = numpy.dtype(kind) if is_one or kind is numpy.float64 else None
        if known is None or known.kind not in "fiub" or known.itemsize > 8:
            return None
    return Arrays(known, None if ... in sizes else len(sizes))
