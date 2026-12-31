#!/usr/bin/env python3
"""Tests for packaging, catalog merging and publishing of extensions. Run with python3 -I."""

import copy
import io
import json
import runpy
import tempfile
import tomllib
import unittest
from unittest.mock import patch
import zipfile
from pathlib import Path


SCRIPTS = Path(__file__).resolve().parent
signer = runpy.run_path(str(SCRIPTS / "sign-addon-catalog.py"))
packager = runpy.run_path(str(SCRIPTS / "package-addon.py"))
publisher = runpy.run_path(str(SCRIPTS / "publish-extensions.py"))


def viewer(platform, digest, version="1.1.0"):
    return {
        "manifest": {
            "id": "creso.pdf-viewer",
            "name": "PDF Viewer",
            "description": "",
            "version": version,
            "api_version": 1,
            "kind": "paged-document",
            "platform": platform,
            "document_formats": ["pdf"],
        },
        "sha256": digest * 64,
    }


def canvas_viewer(platform, digest, version="2.0.0"):
    """PDF Viewer 2.0.0 and later: a regular extension with a canvas editor."""
    return {
        "manifest": {
            "id": "creso.pdf-viewer",
            "name": "PDF Viewer",
            "description": "",
            "version": version,
            "api_version": 1,
            "kind": "extension",
            "platform": platform,
            "editors": [
                {"id": "pdf", "title": "PDF Viewer", "extensions": ["pdf"], "default": True,
                 "surface": "canvas"},
            ],
        },
        "sha256": digest * 64,
    }


def language(version="1.0.0"):
    return {
        "manifest": {
            "id": "creso.language-rust",
            "name": "Rust",
            "description": "",
            "version": version,
            "api_version": 1,
            "kind": "language",
        },
        "sha256": "d" * 64,
    }


def hex_editor(version="1.0.0"):
    return {
        "manifest": {
            "id": "creso.hex-editor",
            "name": "Hex Editor",
            "description": "",
            "version": version,
            "api_version": 1,
            "kind": "hex-editor",
        },
        "sha256": "e" * 64,
    }


def tables(version="1.0.0"):
    return {
        "manifest": {
            "id": "creso.tables",
            "name": "Creso Tables",
            "description": "",
            "version": version,
            "api_version": 1,
            "kind": "tables",
        },
        "sha256": "f" * 64,
    }


def github_stars(version="1.0.0"):
    return {
        "manifest": {
            "id": "creso.github-stars",
            "name": "GitHub Stars",
            "description": "",
            "version": version,
            "api_version": 1,
            "kind": "github-stars",
        },
        "sha256": "a" * 64,
    }


def joplin(version, kind, credentials):
    manifest = {
        "id": "creso.joplin",
        "name": "Joplin",
        "description": "",
        "version": version,
        "api_version": 1,
        "kind": kind,
        "platform": "macos-aarch64",
    }
    if credentials:
        manifest.update(document_search="Search", credential_help="Copy the token.")
    return {"manifest": manifest, "sha256": "a" * 64}


def image_editor(version, kind):
    manifest = {
        "id": "creso.image-editor",
        "name": "Image Editor",
        "description": "",
        "version": version,
        "api_version": 3 if kind == "image-tool" else 1,
        "kind": kind,
        "platform": "macos-aarch64",
    }
    if kind == "image-tool":
        manifest.update(image_formats=["png", "jpeg"], commands=[{"id": "crop", "label": "Crop"}])
    else:
        manifest["editors"] = [{
            "id": "image", "title": "Image Editor", "extensions": ["png", "jpg"], "surface": "canvas",
        }]
    return {"manifest": manifest, "sha256": "b" * 64}


def color_picker(version):
    manifest = {
        "id": "creso.color-picker",
        "name": "Color Picker",
        "description": "",
        "version": version,
        "platform": "macos-aarch64",
    }
    if version.startswith("1."):
        manifest.update(api_version=2, kind="color-picker")
    else:
        manifest.update(
            api_version=1,
            kind="extension",
            language_tools=[{"id": "colors", "files": ["*"], "text": "full", "colors": True}],
        )
    return {"manifest": manifest, "sha256": "a" * 64}


def empty():
    return {"schema": 1, "releases": []}


class BloodTests(unittest.TestCase):
    def test_fetch_pins_the_grammar_and_icon_and_only_caches_a_generated_parser(self):
        module = runpy.run_path(str(SCRIPTS / "package-language-addons.py"))
        fetch = module["fetch_sources"]
        base = f"https://raw.githubusercontent.com/anomalyco/blood/{module['BLOOD_REVISION']}/"

        def download(url, timeout):
            self.assertTrue(url.startswith(base), url)
            return io.BytesIO(url.removeprefix(base).encode())

        with tempfile.TemporaryDirectory() as folder, patch.dict(
            fetch.__globals__, urlopen=download
        ), patch("subprocess.run") as generate:
            root = Path(folder)
            generate.side_effect = OSError("no generator")
            with self.assertRaises(OSError):
                fetch("blood", root)
            self.assertFalse(list(root.iterdir()))
            generate.side_effect = None
            fetch("blood", root)
            fetch("blood", root)
            self.assertEqual(generate.call_count, 2)
            [source] = root.iterdir()
            for name in ("grammar.js", "tree-sitter.json", "src/scanner.c", "queries/highlights.scm"):
                self.assertEqual((source / name).read_text(), f"editors/tree-sitter/{name}")
            self.assertEqual((source / "favicon.svg").read_text(), "site/public/favicon.svg")
            self.assertEqual((source / "LICENSE").read_text(), "LICENSE")


class MergeTests(unittest.TestCase):
    def test_language_description_survives_packaging_and_is_immutable(self):
        languages = runpy.run_path(str(SCRIPTS / "package-language-addons.py"))
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            recipe = root / "example.toml"
            recipe.write_text(
                'repository = "https://github.com/example/tree-sitter-example"\n'
                f'revision = "{"a" * 40}"\n'
                '[language]\nname = "Example"\nextensions = ["exm"]\nline_comment = "--"\n',
                encoding="utf-8",
            )
            definition = languages["register_recipe"](recipe)
            manifest = {"schema": 1, "id": "example", "version": "1.0.0", "language": definition}
            archive = root / "example.zip"
            with zipfile.ZipFile(archive, "w") as package:
                package.writestr("manifest.json", json.dumps(manifest))
            languages["extension_entry"]("example", "1.0.0", archive, root)
            entry = publisher["read_entry"](root / "creso.language-example-1.0.0.json").entry
        catalog = signer["merge"](empty(), [entry])
        [release] = catalog["releases"]
        self.assertEqual(release["language"], definition)
        self.assertNotIn("language", release["manifest"])
        changed = copy.deepcopy(entry)
        changed["language"]["extensions"] = ["other"]
        with self.assertRaisesRegex(ValueError, "language definition"):
            signer["merge"](catalog, [changed])

    def test_one_version_ships_every_platform_with_macos_as_its_own_package(self):
        catalog = signer["merge"](empty(), [
            viewer("linux-x86_64", "b"),
            viewer("macos-aarch64", "a"),
            viewer("linux-aarch64", "c"),
        ])
        [entry] = catalog["paged_documents"]
        self.assertEqual(entry["manifest"]["platform"], "macos-aarch64")
        self.assertEqual(entry["sha256"], "a" * 64)
        self.assertEqual(entry["packages"], {
            "linux-x86_64": {"sha256": "b" * 64},
            "linux-aarch64": {"sha256": "c" * 64},
        })
        self.assertEqual(catalog["releases"], [])

    def test_linux_packages_join_an_already_published_macos_version(self):
        previous = signer["merge"](empty(), [viewer("macos-aarch64", "a"), language()])
        catalog = signer["merge"](copy.deepcopy(previous), [viewer("linux-x86_64", "b")])
        [entry] = catalog["paged_documents"]
        self.assertEqual(entry["sha256"], "a" * 64)
        self.assertEqual(entry["packages"], {"linux-x86_64": {"sha256": "b" * 64}})
        self.assertEqual(catalog["releases"], previous["releases"])

    def test_old_entries_without_packages_are_kept_unchanged(self):
        previous = signer["merge"](empty(), [viewer("macos-aarch64", "a", "1.0.0")])
        catalog = signer["merge"](copy.deepcopy(previous), [viewer("linux-x86_64", "b", "1.1.0")])
        old, new = catalog["paged_documents"]
        self.assertEqual(old, previous["paged_documents"][0])
        self.assertNotIn("packages", old)
        self.assertEqual(new["manifest"]["platform"], "linux-x86_64")
        self.assertNotIn("packages", new)

    def test_republishing_the_same_packages_changes_nothing(self):
        packages = [viewer("macos-aarch64", "a"), viewer("linux-x86_64", "b")]
        previous = signer["merge"](empty(), copy.deepcopy(packages))
        catalog = signer["merge"](copy.deepcopy(previous), copy.deepcopy(packages))
        self.assertEqual(catalog, previous)

    def test_rejects_a_different_archive_for_a_published_package(self):
        previous = signer["merge"](empty(), [viewer("macos-aarch64", "a"), viewer("linux-x86_64", "b")])
        for changed in (viewer("macos-aarch64", "e"), viewer("linux-x86_64", "e")):
            with self.assertRaisesRegex(ValueError, "different archive"):
                signer["merge"](copy.deepcopy(previous), [changed])

    def test_rejects_platform_packages_with_another_manifest(self):
        renamed = viewer("linux-x86_64", "b")
        renamed["manifest"]["name"] = "Other viewer"
        with self.assertRaisesRegex(ValueError, "share their manifest"):
            signer["merge"](empty(), [viewer("macos-aarch64", "a"), renamed])

    def test_hex_editor_lives_in_its_own_list(self):
        catalog = signer["merge"](empty(), [hex_editor(), language()])
        [entry] = catalog["hex_editors"]
        self.assertEqual(entry["manifest"]["kind"], "hex-editor")
        self.assertEqual([item["manifest"]["id"] for item in catalog["releases"]], ["creso.language-rust"])
        again = signer["merge"](copy.deepcopy(catalog), [hex_editor("1.0.1")])
        self.assertEqual(len(again["hex_editors"]), 2)
        self.assertEqual(signer["asset_name"](again, hex_editor("1.0.1")), "creso.hex-editor-1.0.1.zip")

    def test_tables_live_in_their_own_list(self):
        catalog = signer["merge"](empty(), [tables(), hex_editor(), language()])
        [entry] = catalog["tables"]
        self.assertEqual(entry["manifest"]["kind"], "tables")
        self.assertEqual([item["manifest"]["id"] for item in catalog["releases"]], ["creso.language-rust"])
        again = signer["merge"](copy.deepcopy(catalog), [tables("1.0.1")])
        self.assertEqual(len(again["tables"]), 2)
        self.assertEqual(len(again["hex_editors"]), 1)
        self.assertEqual(signer["asset_name"](again, tables("1.0.1")), "creso.tables-1.0.1.zip")

    def test_multi_purpose_extension_packages(self):
        manifest = SCRIPTS.parent / "crates/creso-extension-api/examples/text_tools/extension.toml"
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder)
            executable = path / "text_tools"
            executable.write_bytes(b"sample executable")
            package = packager["package"]
            with self.assertRaises(ValueError):
                package(manifest, None, None, path)
            archive = package(manifest, None, executable, path)
            with zipfile.ZipFile(archive) as content:
                self.assertEqual(content.read("plugin"), executable.read_bytes())
            entry = json.loads(archive.with_suffix(".json").read_text())
            merged = signer["merge"](empty(), [entry, language()])
            self.assertEqual(merged["extensions"], [entry])
            self.assertEqual(merged["releases"], [language()])
            self.assertEqual(signer["asset_name"](merged, entry), "example.text-tools-1.0.0.zip")
            self.assertEqual(signer["merge"](copy.deepcopy(merged), []), merged)

    def test_first_party_native_extensions_merge_all_platforms(self):
        for folder, expected_id in (
            ("project_stats", "creso.project-stats"),
            ("byte_editor", "creso.byte-editor"),
            ("csv_table", "creso.csv-table"),
        ):
            with self.subTest(extension=expected_id), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                example = SCRIPTS.parent / "crates/creso-extension-api/examples" / folder / "extension.toml"
                manifest = root / "extension.toml"
                manifest.write_text(example.read_text().replace('id = "example.', 'id = "creso.', 1))
                native = root / "plugin"
                native.write_bytes(b"\x7fELF")
                archive = packager["package"](manifest, None, native, root / "out")
                base = json.loads(archive.with_suffix(".json").read_text(encoding="utf-8"))
                self.assertEqual(base["manifest"]["id"], expected_id)
                version = tomllib.loads(manifest.read_text())["version"]
                self.assertEqual(base["manifest"]["version"], version)
                self.assertEqual(base["manifest"]["kind"], "extension")

                entries = []
                for platform_name, digest in (
                    ("linux-x86_64", "b"),
                    ("macos-aarch64", "a"),
                    ("linux-aarch64", "c"),
                ):
                    item = copy.deepcopy(base)
                    item["manifest"]["platform"] = platform_name
                    item["sha256"] = digest * 64
                    entries.append(item)

                catalog = signer["merge"](empty(), entries)
                self.assertEqual(catalog["releases"], [])
                [published] = catalog["extensions"]
                self.assertEqual(published["manifest"]["platform"], "macos-aarch64")
                self.assertEqual(published["sha256"], "a" * 64)
                self.assertEqual(
                    published["packages"],
                    {
                        "linux-x86_64": {"sha256": "b" * 64},
                        "linux-aarch64": {"sha256": "c" * 64},
                    },
                )
                self.assertEqual(signer["asset_name"](catalog, entries[1]), f"{expected_id}-{version}.zip")
                self.assertEqual(
                    signer["asset_name"](catalog, entries[0]), f"{expected_id}-{version}-linux-x86_64.zip"
                )
                self.assertEqual(
                    signer["asset_name"](catalog, entries[2]), f"{expected_id}-{version}-linux-aarch64.zip"
                )

    def test_github_stars_live_in_their_own_list(self):
        catalog = signer["merge"](empty(), [github_stars(), tables(), language()])
        [entry] = catalog["github_stars"]
        self.assertEqual(entry["manifest"]["kind"], "github-stars")
        self.assertEqual([item["manifest"]["id"] for item in catalog["releases"]], ["creso.language-rust"])
        again = signer["merge"](copy.deepcopy(catalog), [github_stars("1.0.1")])
        self.assertEqual(len(again["github_stars"]), 2)
        self.assertEqual(len(again["tables"]), 1)
        self.assertEqual(
            signer["asset_name"](again, github_stars("1.0.1")), "creso.github-stars-1.0.1.zip"
        )

    def test_color_themes_live_in_their_own_list(self):
        theme = {
            "manifest": {
                "id": "acme.night-themes",
                "name": "Night Themes",
                "description": "",
                "version": "1.0.0",
                "api_version": 1,
                "kind": "theme",
                "themes": [{"file": "themes/night.json"}],
            },
            "sha256": "a" * 64,
        }
        catalog = signer["merge"](empty(), [theme, language()])
        [entry] = catalog["themes"]
        self.assertEqual(entry["manifest"]["id"], "acme.night-themes")
        self.assertEqual([item["manifest"]["id"] for item in catalog["releases"]], ["creso.language-rust"])
        self.assertEqual(signer["asset_name"](catalog, theme), "acme.night-themes-1.0.0.zip")

    def test_extensions_that_ask_for_credentials_are_hidden_from_older_clients(self):
        old = joplin("1.0.0", "document-provider", False)
        new = joplin("2.0.0", "extension", True)
        catalog = signer["merge"](empty(), [old, new, language()])
        self.assertEqual(catalog["credential_extensions"], [new])
        self.assertNotIn(new, catalog.get("extensions", []))
        self.assertIn(old, catalog["releases"])
        again = signer["merge"](copy.deepcopy(catalog), [])
        self.assertEqual(again, catalog)
        self.assertEqual(signer["asset_name"](again, new), "creso.joplin-2.0.0.zip")

    def test_canvas_extensions_are_hidden_from_older_clients(self):
        old = image_editor("1.0.0", "image-tool")
        new = image_editor("2.0.0", "extension")
        catalog = signer["merge"](empty(), [old, new, language()])
        self.assertEqual(catalog["canvas_extensions"], [new])
        self.assertNotIn(new, catalog.get("extensions", []))
        self.assertNotIn("credential_extensions", catalog)
        self.assertEqual(catalog["image_tools"], [old])
        again = signer["merge"](copy.deepcopy(catalog), [])
        self.assertEqual(again, catalog)
        self.assertIn(new, signer["catalog_entries"](again))
        self.assertEqual(signer["asset_name"](again, new), "creso.image-editor-2.0.0.zip")
        # An extension that asks for a credential and draws a canvas goes to one list only.
        both = copy.deepcopy(new)
        both["manifest"].update(version="2.1.0", document_search="Search", credential_help="Token")
        merged = signer["merge"](copy.deepcopy(catalog), [both])
        self.assertEqual(merged["credential_extensions"], [both])
        self.assertNotIn(both, merged["canvas_extensions"])

    def test_canvas_pdf_viewer_is_hidden_from_older_clients(self):
        old = viewer("macos-aarch64", "a", "1.0.1")
        previous = signer["merge"](empty(), [old, language()])
        catalog = signer["merge"](copy.deepcopy(previous), [
            canvas_viewer("linux-x86_64", "c"), canvas_viewer("macos-aarch64", "b"),
        ])
        # 1.0.1 stays where CresoEdit 3.0 finds it; 2.0.0 only where newer clients look.
        self.assertEqual(catalog["paged_documents"], [old])
        [new] = catalog["canvas_extensions"]
        self.assertEqual(new["manifest"]["version"], "2.0.0")
        self.assertEqual(new["manifest"]["platform"], "macos-aarch64")
        self.assertEqual(new["packages"], {"linux-x86_64": {"sha256": "c" * 64}})
        self.assertNotIn("extensions", catalog)
        self.assertEqual(signer["merge"](copy.deepcopy(catalog), []), catalog)
        name = signer["asset_name"]
        self.assertEqual(name(catalog, canvas_viewer("macos-aarch64", "b")), "creso.pdf-viewer-2.0.0.zip")
        self.assertEqual(
            name(catalog, canvas_viewer("linux-x86_64", "c")), "creso.pdf-viewer-2.0.0-linux-x86_64.zip"
        )

    def test_grid_editors_stay_in_the_extensions_list(self):
        grid = canvas_viewer("macos-aarch64", "b")
        grid["manifest"]["editors"][0]["surface"] = "grid"
        catalog = signer["merge"](empty(), [grid])
        self.assertEqual(catalog["extensions"], [grid])
        self.assertNotIn("canvas_extensions", catalog)

    def test_extensions_with_language_tools_are_hidden_from_older_clients(self):
        old = color_picker("1.1.0")
        new = color_picker("2.0.0")
        catalog = signer["merge"](empty(), [old, new, language()])
        self.assertEqual(catalog["language_tool_extensions"], [new])
        self.assertNotIn(new, catalog.get("extensions", []))
        self.assertNotIn("credential_extensions", catalog)
        self.assertIn(old, catalog["releases"])
        again = signer["merge"](copy.deepcopy(catalog), [])
        self.assertEqual(again, catalog)
        self.assertEqual(signer["asset_name"](again, new), "creso.color-picker-2.0.0.zip")
        # A credential prompt wins: such a package needs the newest host anyway.
        both = joplin("2.1.0", "extension", True)
        both["manifest"]["language_tools"] = new["manifest"]["language_tools"]
        catalog = signer["merge"](catalog, [both])
        self.assertEqual(catalog["credential_extensions"], [both])
        self.assertEqual(catalog["language_tool_extensions"], [new])

    def test_asset_names(self):
        catalog = signer["merge"](empty(), [
            viewer("macos-aarch64", "a"), viewer("linux-x86_64", "b"), language(),
        ])
        name = signer["asset_name"]
        self.assertEqual(name(catalog, viewer("macos-aarch64", "a")), "creso.pdf-viewer-1.1.0.zip")
        self.assertEqual(
            name(catalog, viewer("linux-x86_64", "b")), "creso.pdf-viewer-1.1.0-linux-x86_64.zip"
        )
        self.assertEqual(name(catalog, language()), "creso.language-rust-1.0.0.zip")


class SerialTests(unittest.TestCase):
    def test_every_signed_catalog_gets_a_higher_serial(self):
        catalog = signer["next_serial"](empty())
        self.assertEqual(catalog["serial"], 1)
        self.assertEqual(signer["next_serial"](catalog)["serial"], 2)

    def test_merging_keeps_the_previous_serial(self):
        previous = signer["next_serial"](signer["next_serial"](empty()))
        catalog = signer["merge"](copy.deepcopy(previous), [language()])
        self.assertEqual(catalog["serial"], 2)

    def test_rejects_an_invalid_serial(self):
        for serial in (-1, "3", 1.5, True, None):
            with self.assertRaisesRegex(ValueError, "serial"):
                signer["next_serial"]({"schema": 1, "releases": [], "serial": serial})


class PackageTests(unittest.TestCase):
    def test_native_packages_carry_their_platform_and_publish_licenses(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            manifest = root / "extension.toml"
            manifest.write_text(
                'id = "creso.pdf-viewer"\nname = "PDF Viewer"\ndescription = ""\n'
                'version = "2.0.0"\napi_version = 1\nkind = "extension"\n'
                'platform = "macos-aarch64"\n\n[[editors]]\nid = "pdf"\ntitle = "PDF Viewer"\n'
                'extensions = ["pdf"]\nsurface = "canvas"\n',
                encoding="utf-8",
            )
            native = root / "viewer"
            native.write_bytes(b"\x7fELF")
            archive = packager["package"](manifest, None, native, root / "out")
            entry = json.loads(archive.with_suffix(".json").read_text(encoding="utf-8"))
            platform = entry["manifest"]["platform"]
            self.assertEqual(archive.name, f"creso.pdf-viewer-2.0.0-{platform}.zip")
            self.assertEqual(signer["newer_list"](entry), "canvas_extensions")

            archive.with_name(f"{archive.stem}-NOTICES.txt").write_text("notices", encoding="utf-8")
            package = publisher["read_entry"](archive.with_suffix(".json"))
            self.assertEqual(package.tag, "addon-creso.pdf-viewer-v2.0.0")
            # The published tag must be the one the app downloads from.
            catalog_rs = SCRIPTS.parent / "crates/creso-extensions/src/addons/catalog.rs"
            self.assertIn("releases/download/addon-{id}-v{version}/", catalog_rs.read_text(encoding="utf-8"))
            names = [asset.name for asset in package.extra_assets(root / "extra")]
            self.assertEqual(
                names, ["creso.pdf-viewer-2.0.0-NOTICES.txt", "creso.pdf-viewer-2.0.0-LICENSE.txt"]
            )
            license_text = (root / "extra" / "creso.pdf-viewer-2.0.0-LICENSE.txt").read_text()
            self.assertIn("GNU GENERAL PUBLIC LICENSE", license_text)

    def test_wasm_packages_keep_their_plain_name_and_no_license_asset(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            manifest = root / "extension.toml"
            manifest.write_text(
                'id = "test.upper"\nname = "Upper"\ndescription = ""\nversion = "1.0.0"\n'
                'api_version = 1\nkind = "editor"\n'
                '[[commands]]\nid = "upper"\nlabel = "Upper"\n',
                encoding="utf-8",
            )
            module = root / "plugin.wasm"
            module.write_bytes(b"\0asm")
            archive = packager["package"](manifest, module, None, root / "out")
            self.assertEqual(archive.name, "test.upper-1.0.0.zip")
            package = publisher["read_entry"](archive.with_suffix(".json"))
            self.assertEqual(package.extra_assets(root / "extra"), [])

    def test_native_packages_need_their_executable(self):
        for name in ("tables", "github-stars", "hex-editor"):
            with self.subTest(name), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                manifest = SCRIPTS.parent / f"crates/creso-extensions/tests/fixtures/manifests/{name}.toml"
                with self.assertRaises(ValueError):
                    packager["package"](manifest, None, None, root / "out")
                native = root / "plugin"
                native.write_bytes(b"\x7fELF")
                archive = packager["package"](manifest, None, native, root / "out")
                self.assertTrue(archive.name.startswith(f"creso.{name}-{tomllib.loads(manifest.read_text())['version']}-"))
                with zipfile.ZipFile(archive) as package_file:
                    self.assertEqual(sorted(package_file.namelist()), ["extension.toml", "plugin"])


if __name__ == "__main__":
    unittest.main()
