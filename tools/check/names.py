"""Looks for names in Python files that nobody defines, for functions and classes that are there twice, for attributes that hide
a function of their class, and for imports that nobody uses. If there are two tests with the same name, the first one never runs.

    python tools/check/names.py [FILE...]
"""
import ast
import builtins
import subprocess
import sys
import symtable
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# The last one is only something that Python itself makes.
KNOWN = {*dir(builtins), "__file__", "__name__", "__doc__", "__package__", "__path__", "__spec__", "__conditional_annotations__"}


def tables(table):
    yield table
    for child in table.get_children():
        yield from tables(child)


def is_meant(node):
    """Is this a function that is there twice on purpose?"""
    names = [ast.unparse(one).split("(")[0].split(".")[-1] for one in node.decorator_list]
    return any(name in ("overload", "setter", "getter", "deleter", "register") for name in names)


def functions_of(path, node, classes):
    """The names of all functions of a class, also of those in the classes that it is made of, if they are in one of the files."""
    names = {one.name for one in node.body if isinstance(one, (ast.FunctionDef, ast.AsyncFunctionDef)) and not one.decorator_list}
    for base in node.bases:
        found = classes.get(ast.unparse(base).split("[")[0].split(".")[-1], [])
        # There can be others with the same name, like in the tests.
        found = [one for one in found if one[0] == path] or found
        if len(found) == 1 and found[0][1] is not node:
            names |= functions_of(*found[0], classes)
    return names


def problems(path, tree, classes):
    text = path.read_text("utf-8")
    top = symtable.symtable(text, str(path), "exec")
    if any(isinstance(node, ast.ImportFrom) and node.names[0].name == "*" for node in ast.walk(tree)):
        return  # Nobody knows what is in there.
    defined = {symbol.get_name() for symbol in top.get_symbols() if symbol.is_assigned() or symbol.is_imported() or symbol.is_namespace()}
    defined |= {symbol.get_name() for table in tables(top) for symbol in table.get_symbols()
                if symbol.is_declared_global() and symbol.is_assigned()}
    for table in tables(top):
        for symbol in table.get_symbols():
            name = symbol.get_name()
            is_global = table is top or symbol.is_global()
            if is_global and symbol.is_referenced() and name not in defined and name not in KNOWN:
                yield table.get_lineno(), f"nobody defines `{name}`"
    for body in [tree.body, *(node.body for node in ast.walk(tree) if isinstance(node, ast.ClassDef))]:
        lines_of = {}
        for node in body:
            # With a decorator, there can be a reason for it, like in `@size.setter`.
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)) and not is_meant(node):
                first = lines_of.setdefault(node.name, node.lineno)
                if first != node.lineno:
                    yield node.lineno, f"`{node.name}` is also in line {first}"
    for node in ast.walk(tree):
        if isinstance(node, ast.ClassDef):
            names = functions_of(path, node, classes)
            for one in ast.walk(node):
                if isinstance(one, ast.Attribute) and isinstance(one.ctx, ast.Store) and one.attr in names and ast.unparse(one.value) == "self":
                    yield one.lineno, f"`self.{one.attr}` hides the function with this name"
    used = {node.id for node in ast.walk(tree) if isinstance(node, ast.Name)}
    used |= {node.value for node in ast.walk(tree) if isinstance(node, ast.Constant) and isinstance(node.value, str)}
    lines = text.splitlines()
    for node in tree.body:
        if isinstance(node, (ast.Import, ast.ImportFrom)) and path.name != "__init__.py" and getattr(node, "module", "") != "__future__":
            for one in node.names:
                name = (one.asname or one.name).split(".")[0]
                if name not in used and "noqa" not in lines[node.lineno - 1]:
                    yield node.lineno, f"nobody uses `{name}`"


def main():
    if len(sys.argv) > 1:
        files = [Path(name) for name in sys.argv[1:]]
    else:
        listed = subprocess.run(["git", "ls-files", "-co", "--exclude-standard", "*.py"], cwd=ROOT, capture_output=True, text=True, check=True)
        files = [ROOT / name for name in listed.stdout.splitlines()]
    trees, classes, count = {path: ast.parse(path.read_text("utf-8")) for path in files}, {}, 0
    for path, tree in trees.items():
        for node in ast.walk(tree):
            if isinstance(node, ast.ClassDef):
                classes.setdefault(node.name, []).append((path, node))
    for path, tree in trees.items():
        for line, problem in problems(path, tree, classes):
            count += 1
            print(f"{path}:{line}: {problem}")
    print(f"{len(files)} files, {count} problems")
    sys.exit(count > 0)


if __name__ == "__main__":
    main()
