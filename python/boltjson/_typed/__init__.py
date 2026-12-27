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
from .hints import has_order, ordered, Within  # noqa: F401
from .loose import Loose
from .models import explain  # noqa: F401
from .nodes import Unknown
from .plan import Plan


def planned(kind, mode, is_raw):
    """The plan for a type, and the number of its node."""
    plan = Plan(mode, is_raw)
    try:
        if type(kind) is not Within:
            number = plan.add(kind)
        elif mode == "loose":
            number = plan.within(kind.around).add(kind.kind)
        else:
            # This is only to find out if a value is fine as it is, and only pydantic knows that.
            number = plan.put(plan.asked(kind.kind, kind.around), kind.kind)
    except Unknown as error:
        raise TypeError(str(error)) from None
    for node in plan.nodes:
        if node.object and node.object[0] == "same":
            node.object = plan.nodes[node.object[1]].object
    plan.make_together()
    if mode == "careful":
        plan.only_names()
    return plan, number


def describe(kind, mode="strict", is_raw=False):
    """Returns the nodes of a type, and which one of them is about the type itself. The `mode` is one of those in
    `plan.rs`. If this `is_raw`, no model of pydantic is made here. Then there is if no code of the user runs while a
    document is read, and if there are models that are made here. The last things are what the models are like now, if the
    order of the types in unions matters, and what is known about classes that are in no union, if there is one somewhere."""
    if isinstance(kind, str):
        raise TypeError(f"the type has to be a class, not only its name: {kind!r}")
    plan, number = planned(kind, mode, is_raw)
    if mode == "strict" and plan.hides_names():
        # This is the same plan, but it also has the names in everything that pydantic reads.
        plan, number = planned(kind, "careful", is_raw)
    # How to choose between classes can only be said when all of their members are known.
    unions = [node for node in plan.nodes if node.object and node.object[0] == "several"]
    classes = {number for number, node in enumerate(plan.nodes) if node.object and node.object[0] in ("class", "named", "typed dict")}
    for node in unions:
        classes.difference_update(node.object[1])
    # What is inside of a member can also tell which class an object is for, but only if it fits there.
    alone = [plan.option(number) for number in sorted(classes)] if any(len(node.object[1]) > 1 for node in unions) else []
    for node in unions:
        node.object = plan.choice(*node.object[1:])
    for node in plan.nodes:
        if node.object and node.object[0] == "tagged":
            node.object = ("several", [], None, node.object[1:], *[None] * 4)
    models = list(plan.models.values())
    nodes = [node.all() for node in (Loose(plan) if mode == "loose" else plan).nodes]
    is_ordered = plan.is_ordered and has_order(kind)
    if mode == "loose":
        return nodes, number, False, False, models, is_ordered, []
    return nodes, number, plan.is_quiet, plan.makes_models, models, is_ordered, alone
