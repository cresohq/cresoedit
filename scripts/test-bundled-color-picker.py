#!/usr/bin/env python3
"""Tests for the Color Picker that the app packages ship. Run with python3 -I; needs no network."""

import hashlib
import io
from pathlib import Path
import runpy
import tempfile
import tomllib
import unittest
import zipfile

SCRIPT = runpy.run_path(str(Path(__file__).with_name("bundled-color-picker.py")))
BundleError = SCRIPT["BundleError"]
MAC, WINDOWS = SCRIPT["PLATFORMS"]
MANIFEST = 'id = "creso.color-picker"\nversion = "2.0.2"\nplatform = "macos-aarch64"\n'


def package(manifest=MANIFEST, names=("extension.toml", "plugin")):
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as archive:
        for name in names:
            archive.writestr(name, manifest if name == "extension.toml" else "program")
    return data.getvalue()


class Bundled(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.data = package()
        (self.root / "color-picker.toml").write_text(MANIFEST, encoding="utf-8")
        self.pin(self.data)
        self.urls = []

    def pin(self, data, version="2.0.2"):
        digest = hashlib.sha256(data).hexdigest()
        lines = "".join(f'{platform} = "{digest}"\n' for platform in SCRIPT["PLATFORMS"])
        (self.root / "packages.toml").write_text(f'# Why.\nversion = "{version}"\n\n[sha256]\n{lines}', encoding="utf-8")

    def fetch(self, platform=MAC, data=None):
        def download(url):
            self.urls.append(url)
            return self.data if data is None else data
        output = self.root / "out/creso.color-picker.zip"
        SCRIPT["fetch"](platform, output, self.root / "cache", self.root, download)
        return output.read_bytes()

    def test_the_repository_pins_a_matching_package(self):
        pin = SCRIPT["read_pin"]()
        manifest = tomllib.loads((SCRIPT["BUNDLED"] / "color-picker.toml").read_text(encoding="utf-8"))
        self.assertEqual((manifest["id"], manifest["version"]), (SCRIPT["ID"], pin["version"]))

    def test_downloads_once(self):
        self.assertEqual(self.fetch(), self.data)
        self.assertEqual(self.fetch(), self.data)
        self.assertEqual(len(self.urls), 1)
        self.assertTrue(self.urls[0].endswith("/addon-creso.color-picker-v2.0.2/creso.color-picker-2.0.2.zip"))

    def test_other_platforms_have_their_name_in_the_asset(self):
        self.assertTrue(SCRIPT["asset_url"]("2.0.2", WINDOWS).endswith("/creso.color-picker-2.0.2-windows-x86_64.zip"))

    def test_a_different_package_stops_the_build(self):
        with self.assertRaisesRegex(BundleError, "expected"):
            self.fetch(data=b"other")
        self.assertFalse((self.root / "out").exists())

    def test_a_damaged_cache_is_replaced(self):
        self.fetch()
        [cached] = (self.root / "cache").iterdir()
        cached.write_bytes(b"damaged")
        self.assertEqual(self.fetch(), self.data)

    def test_the_manifest_must_be_the_compiled_one(self):
        for data in (package(MANIFEST + 'name = "Other"\n'), package(names=("extension.toml", "plugin", "more"))):
            with self.subTest(len(data)):
                self.pin(data)
                with self.assertRaises(BundleError):
                    self.fetch(data=data)
        # The Windows package names Windows.
        self.pin(self.data)
        with self.assertRaisesRegex(BundleError, "differs"):
            self.fetch(WINDOWS)

    def test_update_takes_the_newest_version_for_all_platforms(self):
        new = package(MANIFEST.replace("2.0.2", "2.0.10"))
        digest = hashlib.sha256(new).hexdigest()

        def entry(version, *platforms):
            return {"manifest": {"id": SCRIPT["ID"], "version": version, "platform": MAC}, "sha256": digest,
                    "packages": {platform: {"sha256": "b" * 64} for platform in platforms}}
        catalog = {"language_tool_extensions": [entry("2.0.10", WINDOWS), entry("2.0.9", WINDOWS)]}
        before = (self.root / "packages.toml").read_bytes()
        with self.assertRaisesRegex(BundleError, "differs from the catalog"):
            SCRIPT["update"](catalog, self.root, lambda url: b"other")
        with self.assertRaisesRegex(BundleError, "not published for windows"):
            SCRIPT["update"]({"extensions": [entry("3.0.0")]}, self.root, lambda url: new)
        self.assertEqual((self.root / "packages.toml").read_bytes(), before, "a failed update writes nothing")

        self.assertEqual(SCRIPT["update"](catalog, self.root, lambda url: new), "2.0.10")
        pin = SCRIPT["read_pin"](self.root)
        self.assertEqual((pin["version"], pin["sha256"]), ("2.0.10", {MAC: digest, WINDOWS: "b" * 64}))
        self.assertIn('"2.0.10"', (self.root / "color-picker.toml").read_text(encoding="utf-8"))
        self.assertTrue((self.root / "packages.toml").read_text(encoding="utf-8").startswith("# Why.\n"))


if __name__ == "__main__":
    unittest.main()
