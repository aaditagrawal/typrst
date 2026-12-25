"""Shared by the tests: the complete engine must do without the official compiler and write the same documents."""
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent / "conform"))
from export import first_diff, pdf_objects

NOWHERE = "/nonexistent/typst"


def alone(env):
    """The environment without any way to the official compiler: starting it would fail."""
    return {**env, "TYPRST_TYPST": NOWHERE, "PATH": "/nonexistent"}


def assert_same_pdf(test, got, want):
    """Every object, with streams decoded, equals the one of official Typst. Ids and font subset tags aside."""
    a, b = pdf_objects(got), pdf_objects(want)
    test.assertTrue(b)
    for i in sorted(set(a) | set(b)):
        x, y = a.get(i, b""), b.get(i, b"")
        if x != y:
            test.fail(f"PDF object {i} differs\n{first_diff(y, x)}")
