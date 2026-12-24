"""Says what JSON has to look like to become some type. `loads(..., type=...)` asks this once for each of them.

A type becomes a list of nodes. Each node says what to do with each kind of value. The values in lists and objects have
nodes of their own, so a type can also be inside of itself. The first node takes everything as it is.

All this only happens the first time. The documents are read by the part in Rust, and that only looks at the nodes, see
crates/py/src/typed.

`plan.py` makes the nodes, and `nodes.py` says what can be in them. `hints.py` finds out what classes look like, and
`models.py` does the same for those of pydantic. With `repair=True`, there is another plan, see `loose.py`, with the
functions in `values.py`.
"""
# Rust also needs the two names that are not used in here.
from .hints import ordered  # noqa: F401
from .loose import Loose, Within
from .models import explain  # noqa: F401
from .nodes import Unknown
from .plan import Plan


def describe(kind, mode="strict", is_raw=False):
    """Returns the nodes of a type, and which one of them is about the type itself. The `mode` is one of those in
    `plan.rs`. If this `is_raw`, no model of pydantic is made here. Then there is if no code of the user runs while a
    document is read, and if there are models that are made here. The last things are what the models are like now, and if
    the order of the types in unions matters."""
    if isinstance(kind, str):
        raise TypeError(f"the type has to be a class, not only its name: {kind!r}")
    plan = Plan(mode, is_raw)
    try:
        number = plan.within().add(kind.kind) if type(kind) is Within else plan.add(kind)
    except Unknown as error:
        raise TypeError(str(error)) from None
    for node in plan.nodes:
        if node.object and node.object[0] == "same":
            node.object = plan.nodes[node.object[1]].object
    plan.make_together()
    # How to choose between classes can only be said when all of their members are known.
    for node, kind in zip(plan.nodes, plan.kinds):
        how = node.object and node.object[0]
        if mode == "careful" and type(kind) is Within and how in ("open", "several"):
            # Nobody makes anything of these. This is only about the names.
            node.object = ("raw", None, *plan.names_of([node.object]))
        elif how == "several":
            node.object = plan.choice(*node.object[1:])
        elif how == "tagged":
            node.object = ("several", [], None, node.object[1:], None)
    models = list(plan.models.values())
    if mode == "loose":
        return [node.all() for node in Loose(plan).nodes], number, False, False, models, plan.is_ordered
    return [node.all() for node in plan.nodes], number, plan.is_quiet, plan.makes_models, models, plan.is_ordered
