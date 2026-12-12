#!/usr/bin/env python3
"""Tests for scripts/aur-pkgbuild.py and the AUR template it fills. Run with python3 -I."""

import contextlib
import io
import runpy
import tempfile
import unittest
from pathlib import Path


SCRIPTS = Path(__file__).resolve().parent
AUR = runpy.run_path(str(SCRIPTS / "aur-pkgbuild.py"), run_name="aur_pkgbuild")
FillError = AUR["FillError"]
X86 = "a" * 64
ARM = "b" * 64


def write_sums(root, version, sums):
    for arch, digest in sums.items():
        folder = root / f"cresoedit-linux-{arch}"
        folder.mkdir(parents=True, exist_ok=True)
        name = f"cresoedit-{version}-linux-{arch}.tar.gz"
        (folder / f"{name}.sha256").write_text(f"{digest}  {name}\n", encoding="utf-8")


class TemplateTests(unittest.TestCase):
    def test_template_holds_placeholders_not_a_release(self):
        text = AUR["TEMPLATE"].read_text(encoding="utf-8")
        self.assertIn("pkgver=@VERSION@\n", text)
        self.assertIn("sha256sums_x86_64=('@SHA256_X86_64@')", text)
        self.assertIn("sha256sums_aarch64=('@SHA256_AARCH64@')", text)


class FillTests(unittest.TestCase):
    def run_main(self, *args):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = AUR["main"](list(args))
        return code, out.getvalue(), err.getvalue()

    def test_fills_version_and_checksums(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_sums(root, "2.7.0", {"x86_64": X86, "aarch64": ARM})
            code, out, err = self.run_main("2.7.0", str(root))
        self.assertEqual(code, 0, err)
        self.assertIn("pkgver=2.7.0\n", out)
        self.assertIn(f"sha256sums_x86_64=('{X86}')", out)
        self.assertIn(f"sha256sums_aarch64=('{ARM}')", out)
        self.assertNotRegex(out, r"@[A-Z0-9_]+@")

    def test_writes_to_out(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_sums(root, "2.7.0", {"x86_64": X86, "aarch64": ARM})
            target = root / "PKGBUILD"
            code, out, err = self.run_main("2.7.0", str(root), "--out", str(target))
            self.assertEqual(code, 0, err)
            self.assertEqual(out, "")
            self.assertIn("pkgver=2.7.0\n", target.read_text(encoding="utf-8"))

    def test_missing_architecture_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_sums(root, "2.7.0", {"x86_64": X86})
            code, out, err = self.run_main("2.7.0", str(root))
        self.assertEqual(code, 1)
        self.assertEqual(out, "")
        self.assertIn("aarch64", err)

    def test_sums_of_another_version_do_not_count(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_sums(root, "2.6.0", {"x86_64": X86, "aarch64": ARM})
            code, _, err = self.run_main("2.7.0", str(root))
        self.assertEqual(code, 1)
        self.assertIn("found 0", err)

    def test_rejects_malformed_sha256_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_sums(root, "2.7.0", {"x86_64": "not-a-sum", "aarch64": ARM})
            with self.assertRaises(FillError):
                AUR["read_sha256"](root, "2.7.0", "x86_64")

    def test_rejects_sha256_file_for_another_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            name = "cresoedit-2.7.0-linux-x86_64.tar.gz.sha256"
            (root / name).write_text(f"{X86}  other.tar.gz\n", encoding="utf-8")
            with self.assertRaises(FillError):
                AUR["read_sha256"](root, "2.7.0", "x86_64")

    def test_rejects_bad_version(self):
        sums = {"x86_64": X86, "aarch64": ARM}
        for version in ("v2.7.0", "2.7", "2.7.0-beta"):
            with self.subTest(version=version), self.assertRaises(FillError):
                AUR["fill"]("pkgver=@VERSION@", version, sums)

    def test_template_without_placeholder_fails(self):
        sums = {"x86_64": X86, "aarch64": ARM}
        with self.assertRaises(FillError):
            AUR["fill"]("pkgver=2.2.0\n@SHA256_X86_64@ @SHA256_AARCH64@", "2.7.0", sums)

    def test_unknown_placeholder_fails(self):
        sums = {"x86_64": X86, "aarch64": ARM}
        template = "@VERSION@ @SHA256_X86_64@ @SHA256_AARCH64@ @PKGREL@"
        with self.assertRaises(FillError):
            AUR["fill"](template, "2.7.0", sums)


if __name__ == "__main__":
    unittest.main()
