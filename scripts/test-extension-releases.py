"""Exercise the comparison of our extensions with the catalog, without the network."""

import contextlib
import hashlib
import io
from pathlib import Path
import runpy
import tempfile
import unittest

RELEASES = runpy.run_path(str(Path(__file__).resolve().with_name("extensions-to-release.py")))


def entry(ident, version, **packages):
    return {
        "manifest": {"id": ident, "version": version, "platform": "macos-aarch64"},
        "sha256": hashlib.sha256(b"macos").hexdigest(),
        "packages": {
            platform.replace("__", "-"): {"sha256": hashlib.sha256(data).hexdigest()}
            for platform, data in packages.items()
        },
    }


class Releases(unittest.TestCase):
    def folder(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        return Path(temp.name)

    def test_only_versions_above_the_catalog_wait(self):
        # Extensions are spread over several lists of the catalog, with their old versions.
        catalog = {
            "schema": 1,
            "releases": [entry("creso.same", "1.0.9"), entry("creso.same", "1.0.10")],
            "extensions": [entry("creso.newer", "1.0.9")],
            "canvas_extensions": [entry("creso.older", "2.0.0"), entry("jane.other", "0.1.0")],
        }
        versions = {
            "creso.first": "0.1.0", "creso.newer": "1.0.10", "creso.older": "1.9.0", "creso.same": "1.0.10",
        }
        self.assertEqual(RELEASES["pending"](versions, catalog),
                         ["creso.first: unpublished → 0.1.0", "creso.newer: 1.0.9 → 1.0.10"])

    def test_versions_come_from_the_manifests(self):
        root = self.folder()
        with self.assertRaisesRegex(ValueError, "No extensions"):
            RELEASES["source_versions"](root)
        manifest = root / "extensions/sample/extension.toml"
        manifest.parent.mkdir(parents=True)
        manifest.write_text('id = "creso.sample"\nversion = "1.2.3"\n')
        self.assertEqual(RELEASES["source_versions"](root), {"creso.sample": "1.2.3"})

    def test_a_release_stops_only_while_something_waits(self):
        for lines, required, status in ((["a: 1 → 2"], True, 1), (["a: 1 → 2"], False, 0), ([], True, 0)):
            with self.subTest(lines=lines, required=required):
                out, err = io.StringIO(), io.StringIO()
                with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                    self.assertEqual(RELEASES["report"](lines, required), status)
                shown = err if status else out
                self.assertEqual("a: 1 → 2" in shown.getvalue(), bool(lines))

    def test_downloads_are_compared_with_the_catalog(self):
        entries = {"creso.sample": entry("creso.sample", "1.0.0", linux__x86_64=b"linux")}
        folder = self.folder() / "packages"
        asked = []

        def fetch(url):
            asked.append(url.rsplit("/", 1)[1])
            return b"linux"

        RELEASES["download"](entries, "linux-x86_64", folder, fetch)
        self.assertEqual(asked, ["creso.sample-1.0.0-linux-x86_64.zip"])
        self.assertEqual((folder / "creso.sample.zip").read_bytes(), b"linux")
        with self.assertRaisesRegex(ValueError, "differs from the catalog"):
            RELEASES["download"](entries, "macos-aarch64", folder, fetch)
        with self.assertRaisesRegex(ValueError, "not published for windows-x86_64"):
            RELEASES["download"](entries, "windows-x86_64", folder, fetch)


if __name__ == "__main__":
    unittest.main()
