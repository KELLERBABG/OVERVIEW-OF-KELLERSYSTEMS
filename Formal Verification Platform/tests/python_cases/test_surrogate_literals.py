"""Regression fixture: string constants written as lone surrogate escapes.

pandas' own tests write an emoji as one surrogate half each (the first code
point of the pair, then the second), and Python keeps each half as its own
surrogate code point instead of combining them. `json.dumps` therefore emits a
lone surrogate escape, which strict JSON parsers reject, so scanning
`pandas/pandas` failed with "unexpected end of hex escape" and nothing in that
repository was verified. The scan must finish here and still report the real
unguarded division.
"""


def guarded_surrogate_lookup(cfg: dict, key: str):
    smiley = "\ud83d"
    if key in cfg:
        return cfg[key]
    return smiley


def surrogate_marker_division(numerator: int, denominator: int) -> float:
    marker = "\ud83d\udc0d"
    return numerator / denominator
