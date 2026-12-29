#!/usr/bin/env python3
"""Tests for ordering the functions of a release build. Run with python3 -I."""

import contextlib
import importlib.util
import io
import shutil
import struct
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.dont_write_bytecode = True


def load(name):
    spec = importlib.util.spec_from_file_location(name.replace("-", "_"),
                                                  Path(__file__).with_name(f"{name}.py"))
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


record = load("record-function-order")
link = record.link


class OrderTests(unittest.TestCase):
    def test_symbols_follow_the_list(self):
        order = [link.name_key(name) for name in ("draw", "gone", "start")]
        symbols = ["_a", "_b1", "_c", "_b2"]
        names = ["start", "draw", "unlisted", "draw"]
        self.assertEqual(link.ordered_symbols(order, symbols, names), (["_b1", "_b2", "_a"], 2))

    @unittest.skipUnless(shutil.which("c++filt"), "needs c++filt")
    def test_a_name_stays_when_a_crate_changes(self):
        # One function from two builds.
        node = "_22accesskit_atspi_common4nodeNtB2_11NodeWrapper10cache_node"
        symbols = [f"_RNvMNtCsbd7Twn5qOVm{node}", f"_RNvMNtCscw4HIf2g4Cb{node}.llvm.12"]
        self.assertEqual(link.demangle(symbols), ["<accesskit_atspi_common::node::NodeWrapper>::cache_node"] * 2)
        self.assertEqual(link.CRATE_HASH.sub("", "a[1f0c]::b::<[u8; 4], &[u8]>"), "a::b::<[u8; 4], &[u8]>")

    def test_the_recorded_list_is_complete_and_has_no_doubles(self):
        order = link.read_order(link.ORDER.read_text())
        self.assertGreater(len(order), 5_000)
        self.assertEqual(len(order), len(set(order)))
        self.assertTrue(all(len(key) == len(link.name_key("")) for key in order))


class LinkerTests(unittest.TestCase):
    """`main` with a list and a build of its own, and a stub for every program it starts."""

    def link(self, args, listed=("draw", "start"), env=None, result=0):
        with tempfile.TemporaryDirectory() as folder:
            order = Path(folder) / "used.txt"
            order.write_text("# head\n" + "\n".join(map(link.name_key, listed)) + "\n")
            command = Path(folder) / "arguments"
            command.write_text("\n".join(args) + "\n")
            calls, errors = [], io.StringIO()

            def run(arguments, **_):
                file = next(arg.split("=", 1)[1] for arg in arguments if "symbol-ordering-file" in arg)
                calls.append((arguments, Path(file).read_text().split()))
                return SimpleNamespace(returncode=result)

            def execvp(_, arguments):
                calls.append((arguments, None))
                raise SystemExit(0)

            with patch.object(link, "ORDER", order), \
                    patch.object(link, "defined_functions", lambda _: ["_s", "_d"]), \
                    patch.object(link, "demangle", lambda _: ["start", "draw"]), \
                    patch.object(link.subprocess, "run", run), \
                    patch.object(link.os, "execvp", execvp), \
                    patch.dict(link.os.environ, {"CRESO_REQUIRE_FUNCTION_ORDER": "", **(env or {})}), \
                    contextlib.redirect_stderr(errors):
                try:
                    code = link.main([f"@{command}"])
                except SystemExit as done:
                    code = done.code
        return code, calls, errors.getvalue()

    def test_lld_gets_the_order_and_its_result_counts(self):
        code, calls, errors = self.link(["-fuse-ld=lld", "a.o"], result=7)
        self.assertEqual((code, calls[0][1], errors), (7, ["_d", "_s"], ""))

    def test_a_list_that_is_too_old_is_named_but_links(self):
        code, calls, errors = self.link(["-fuse-ld=lld"], listed=("draw", "gone", "lost"))
        self.assertEqual((code, calls[0][1]), (0, ["_d"]))
        self.assertIn("Only 1 of the 3", errors)

    def test_another_linker_links_unordered(self):
        code, calls, errors = self.link(["-fuse-ld=mold", "a.o"])
        self.assertEqual((code, len(calls), calls[0][1]), (0, 1, None))
        self.assertIn("not ordered", errors)

    def test_a_package_build_fails_instead(self):
        code, calls, errors = self.link(["a.o"], env={"CRESO_REQUIRE_FUNCTION_ORDER": "1"})
        self.assertEqual((code, calls), (1, []))
        self.assertIn("does not link with lld", errors)


class RecordingTests(unittest.TestCase):
    def test_only_functions_of_the_program_are_traced(self):
        listing = "\n".join((
            "   Num:    Value          Size Type    Bind   Vis      Ndx Name",
            "     1: 0000000000001000    16 FUNC    LOCAL  DEFAULT   14 one",
            "     2: 0000000000001000    16 FUNC    GLOBAL DEFAULT   14 same_code",
            "     3: 0000000000002000     8 OBJECT  LOCAL  DEFAULT   15 data",
            "     4: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND malloc",
            "     5: 0000000000003000     0 FUNC    LOCAL  DEFAULT   14 assembly_label",
        ))
        self.assertEqual(record.functions(listing), {0x1000: ["one", "same_code"]})

    def test_a_trace_ends_at_its_count(self):
        trace = struct.pack("<5I", 2, 30, 10, 0, 0)
        self.assertEqual(record.used_addresses(trace), [30, 10])

    def test_the_first_use_in_any_run_counts(self):
        self.assertEqual(record.merge([[3, 1], [1, 2, 3], [4]]), [3, 1, 2, 4])


if __name__ == "__main__":
    unittest.main()
