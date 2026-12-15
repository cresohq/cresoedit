"""Exercise the release commands with a real, local Git history."""

from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().with_name("extensions-to-release.py")


class Releases(unittest.TestCase):
    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.root, text=True).strip()

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.git("init", "--quiet")
        self.manifest = self.root / "extensions/sample/extension.toml"
        self.manifest.parent.mkdir(parents=True)
        self.manifest.write_text('version = "1.0.9"\n')
        self.sdk = self.root / "crates/creso-extension-api/lib.rs"
        self.sdk.parent.mkdir(parents=True)
        self.sdk.write_text("original")
        self.git("add", ".")
        tree = self.git("write-tree")
        # A tree object works as a diff base without a Git identity.
        self.ledger = self.root / "extensions/released.toml"
        self.ledger.write_text(f'sample = {{ version = "1.0.9", commit = "{tree}" }}\n')

    def command(self, *args, status=0):
        result = subprocess.run([sys.executable, "-I", SCRIPT, *args], cwd=self.root,
                                text=True, capture_output=True)
        self.assertEqual(result.returncode, status, result.stderr)
        return result

    def test_unchanged(self):
        self.command("--check")
        self.assertEqual(self.command().stdout, "")

    def test_source_and_bump(self):
        (self.manifest.parent / "new.rs").touch()
        self.assertIn("sample: bump", self.command("--check", status=1).stderr)
        self.manifest.write_text('version = "1.0.10"\n')
        self.command("--check")
        self.assertEqual(self.command().stdout, "sample: 1.0.9 → 1.0.10\n")

    def test_sdk(self):
        self.sdk.write_text("changed")
        self.git("add", "crates")
        self.assertIn("sample: bump", self.command("--check", status=1).stderr)

    def test_template_change_does_not_require_bump(self):
        template = self.root / "crates/creso-extension-api/template/Cargo.toml"
        template.parent.mkdir(parents=True)
        template.write_text('tag = "v3.2.0"\n')
        self.git("add", "crates")
        self.command("--check")
        self.assertEqual(self.command().stdout, "")

    def test_require_published(self):
        self.command("--require-published")
        self.manifest.write_text('version = "1.0.10"\n')
        other = self.root / "extensions/other/extension.toml"
        other.parent.mkdir()
        other.write_text('version = "0.1.0"\n')
        stderr = self.command("--require-published", status=1).stderr
        self.assertIn("  other: unpublished → 0.1.0\n  sample: 1.0.9 → 1.0.10\n", stderr)
        self.assertIn("Publish extensions before each app release", stderr)

    def test_require_published_needs_no_history(self):
        # A shallow checkout or source snapshot has no ledger commits to diff against.
        shutil.rmtree(self.root / ".git")
        (self.manifest.parent / "new.rs").touch()
        self.command("--require-published")

    def test_require_published_before_the_ledger(self):
        self.ledger.unlink()
        self.assertIn("predates", self.command("--require-published").stdout)

    def test_record_uses_published_source(self):
        source = self.root / "source/extensions"
        shutil.copytree(self.root / "extensions", source)
        (source / "sample/extension.toml").write_text('version = "1.1.0"\n')
        self.command("--record", "sample", "a" * 40)
        self.command("--record", "sample", "b" * 40)
        self.assertEqual(self.ledger.read_text(),
                         'sample = { version = "1.1.0", commit = "' + "a" * 40 + '" }\n')


if __name__ == "__main__":
    unittest.main()
