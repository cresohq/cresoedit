"""Exercise the release commands with a real, local Git history."""

from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().with_name("extensions-to-release.py")
PROTOCOLS = ("extension", "session", "protocol")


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
        self.sdk = self.root / "crates/creso-extension-api/src/lib.rs"
        self.sdk.parent.mkdir(parents=True)
        self.sdk.write_text("original")
        for name in PROTOCOLS:
            self.protocol(name).write_text("//! Docs.\npub const VERSION: u32 = 1;\n")
        self.git("add", ".")
        tree = self.git("write-tree")
        # A tree object works as a diff base without a Git identity.
        self.ledger = self.root / "extensions/released.toml"
        self.ledger.write_text(f'sample = {{ version = "1.0.9", commit = "{tree}" }}\n')

    def protocol(self, name):
        return self.sdk.parent / f"{name}.rs"

    def command(self, *args, status=0):
        result = subprocess.run([sys.executable, "-X", "utf8", "-I", SCRIPT, *args], cwd=self.root,
                                text=True, capture_output=True)
        self.assertEqual(result.returncode, status, result.stderr)
        return result

    def test_unchanged(self):
        self.command("--check")
        self.assertEqual(self.command().stdout, "")

    def test_crlf_protocols(self):
        for name in PROTOCOLS:
            self.protocol(name).write_bytes(b"pub const VERSION: u32 = 1;\r\n")
        self.command("--check")
        self.protocol("session").write_bytes(b"pub const VERSION: u32 = 2;\r\n")
        self.assertIn("sample: bump", self.command("--check", status=1).stderr)

    def test_source_and_bump(self):
        (self.manifest.parent / "new.rs").touch()
        self.assertIn("sample: bump", self.command("--check", status=1).stderr)
        self.manifest.write_text('version = "1.0.10"\n')
        self.command("--check")
        self.assertEqual(self.command().stdout, "sample: 1.0.9 → 1.0.10\n")

    def test_additive_sdk_change_does_not_require_bump(self):
        self.sdk.write_text("changed")
        example = self.root / "crates/creso-extension-api/examples/demo.rs"
        example.parent.mkdir(parents=True)
        example.write_text("fn main() {}")
        self.git("add", "crates")
        self.command("--check")
        self.assertEqual(self.command().stdout, "")

    def test_template_change_does_not_require_bump(self):
        template = self.root / "crates/creso-extension-api/template/Cargo.toml"
        template.parent.mkdir(parents=True)
        template.write_text('tag = "v3.2.0"\n')
        self.git("add", "crates")
        self.command("--check")
        self.assertEqual(self.command().stdout, "")

    def test_protocol_bump_requires_bump(self):
        for name in PROTOCOLS:
            with self.subTest(name=name):
                self.protocol(name).write_text("pub const VERSION: u32 = 2;\n")
                self.assertIn("sample: bump", self.command("--check", status=1).stderr)
                self.manifest.write_text('version = "1.0.10"\n')
                self.command("--check")
                self.protocol(name).write_text("pub const VERSION: u32 = 1;\n")
                self.manifest.write_text('version = "1.0.9"\n')

    def test_unreadable_protocol_version_fails(self):
        self.protocol("session").write_text("pub const VERSION: u32 = TWO;\n")
        self.assertIn("error: Cannot read `pub const VERSION: u32`",
                      self.command("--check", status=2).stderr)

    def test_lower_version_fails(self):
        self.manifest.write_text('version = "1.0.8"\n')
        self.assertIn("sample: bump", self.command("--check", status=1).stderr)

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
        # Keep Git's read-only objects under the temporary directory's cleanup.
        (self.root / ".git").rename(self.root / "detached-history")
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
