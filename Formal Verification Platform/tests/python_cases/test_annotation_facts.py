"""Fixtures for type facts that come from annotations, isinstance and scope.

Each function is a shape the benchmark repositories actually write (fastapi,
django and pandas). The safe half of a pair must keep its proof and the unsafe
half must stay a finding; where a fact only changes the *kind* of defect (a dict
subscript is a KeyError, not an index out of bounds) the comment names the kind.
The annotation-expression case asserts an absence instead: a `dict[str, int]`
annotation subscripts `dict` itself, it never indexes a sequence, so it must not
produce an IndexError obligation.

Note on the isinstance cases: the class of the defect is what they pin. Their
verdict is still vacuous, because a predicate the SMT emitter cannot lower (any
call other than len/abs/int/min/max) is rendered as the literal 0, so a guard
built from `isinstance(...)` asserts `0 != 0`. Path facts are only inherited in
the scanner when they can be encoded faithfully, but the guard encoding itself
is a separate, pre-existing gap.
"""
from typing import Optional


def early_return_narrows(value: Optional[str]) -> str:
    # The `if` body always returns, so the strip() below only ever runs for a
    # value that is not None.
    if value is None:
        return ""
    return value.strip()


def unguarded_none_deref(value: Optional[str]) -> str:
    return value.strip()


def isinstance_scalar_len(value: object) -> int:
    # isinstance proves `value` is an int, and len() on an int is a TypeError.
    if isinstance(value, int):
        return len(value)
    return 0


def isinstance_dict_subscript(value: object, key: str):
    # The same subscript is a KeyError, not an index out of bounds.
    if isinstance(value, dict):
        return value[key]
    return None


def annotated_local_scalar(value: int) -> int:
    # A local annotation is a type fact for the rest of the scope.
    count: int = value
    return len(count)


def annotated_locals_are_not_indexed() -> dict:
    table: dict[str, int] = {}
    items: list[int] = []
    for item in items:
        table[str(item)] = item
    return table


def percent_formatting_is_not_division(size: int) -> bytes:
    # `%` on bytes is interpolation and can never divide by zero.
    return b"%d bytes" % size


def tuple_percent_formatting(pattern: str, count: int) -> str:
    # A tuple on the right of `%` is a formatting argument list.
    return pattern % (count, count)


def real_division_without_guard(count: int, total: int) -> float:
    return count / total
