#!/usr/bin/env python3
"""Tests for community extension submissions and the catalog rules. Run with python3 -I."""

import copy
import json
import os
import runpy
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path


SCRIPTS = Path(__file__).resolve().parent
submissions = runpy.run_path(str(SCRIPTS / "extension-submission.py"))
signer = runpy.run_path(str(SCRIPTS / "sign-addon-catalog.py"))
packager = runpy.run_path(str(SCRIPTS / "package-addon.py"))
publisher = runpy.run_path(str(SCRIPTS / "publish-extensions.py"))
SubmissionError = submissions["SubmissionError"]

COMMIT = "0123456789abcdef0123456789abcdef01234567"
OTHER_COMMIT = "f" * 40
REPOSITORY = "https://github.com/jane/creso-reverse"
SUBMISSION = f'''id = "jane.reverse"
repository = "{REPOSITORY}"
commit = "{COMMIT}"
path = "."
license = "MIT"
author = "Jane Doe"
contact = "@jane"
'''
MANIFEST = '''id = "jane.reverse"
name = "Reverse"
description = "Reverses lines."
version = "1.2.0"
api_version = 1
kind = "extension"
platform = "linux-x86_64"
dev_binary = "target/debug/creso-reverse"

[[commands]]
id = "reverse"
label = "Reverse Lines"
'''
CARGO = '[package]\nname = "creso-reverse"\nversion = "0.1.0"\nedition = "2024"\n\n[workspace]\n'


def write(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")
    return path


def source_tree(root, manifest=MANIFEST, lock=True, license_name="LICENSE"):
    write(root / "extension.toml", manifest)
    write(root / "Cargo.toml", CARGO)
    if lock:
        write(root / "Cargo.lock", "version = 4\n")
    if license_name:
        write(root / license_name, "MIT License\n")
    return root


def entry(ident, version, source=None, platform="macos-aarch64"):
    result = {
        "manifest": {
            "id": ident, "name": "Reverse", "description": "", "version": version,
            "api_version": 1, "kind": "extension", "platform": platform,
        },
        "sha256": "a" * 64,
    }
    if source:
        result["source"] = source
    return result


def source(repository=REPOSITORY, commit=COMMIT, author="Jane Doe"):
    return {"repository": repository, "commit": commit, "author": author}


def catalog(*entries):
    return {"schema": 1, "releases": [], "extensions": list(entries)}


class Workspace(unittest.TestCase):
    def setUp(self):
        self._directory = tempfile.TemporaryDirectory()
        self.root = Path(self._directory.name)
        self.source = self.root / "source"

    def tearDown(self):
        self._directory.cleanup()

    def submission(self, text=SUBMISSION, name="jane.reverse.toml"):
        return submissions["load_submission"](write(self.root / "submissions" / name, text))


class SubmissionFieldTests(Workspace):
    def test_reads_a_complete_submission(self):
        submission = self.submission(SUBMISSION.replace('path = "."\n', ""))
        self.assertEqual(submission["path"], ".")
        self.assertEqual(submissions["source_of"](submission), source())
        self.assertEqual(
            submissions["checkout_fields"](submission),
            {"repository": "jane/creso-reverse", "commit": COMMIT, "path": "."},
        )

    def test_rejects_invalid_fields(self):
        cases = {
            "Missing submission fields: contact": SUBMISSION.replace('contact = "@jane"\n', ""),
            "Unknown submission fields: homepage": SUBMISSION + 'homepage = "x"\n',
            "non-empty string": SUBMISSION.replace('license = "MIT"', 'license = ""'),
            "reserved": SUBMISSION.replace('"jane.reverse"', '"creso.reverse"'),
            "publisher-qualified": SUBMISSION.replace('"jane.reverse"', '"reverse"'),
            "full 40-character commit": SUBMISSION.replace(COMMIT, "main"),
            "github.com/<owner>/<repository>": SUBMISSION.replace(REPOSITORY, "https://gitlab.com/jane/x"),
            "inside the repository": SUBMISSION.replace('path = "."', 'path = "../other"'),
            "`path` must be": SUBMISSION.replace('path = "."', 'path = ".\\nrepository=evil/x"'),
            "SPDX": SUBMISSION.replace('license = "MIT"', 'license = "MIT; rm -rf"'),
            "cannot read": "id = ",
        }
        for message, text in cases.items():
            with self.subTest(message=message):
                name = "creso.reverse.toml" if "creso.reverse" in text else "jane.reverse.toml"
                name = "reverse.toml" if '"reverse"' in text else name
                with self.assertRaisesRegex(SubmissionError, message):
                    self.submission(text, name)

    def test_our_own_ids_come_from_our_repository_only(self):
        ours = submissions["FIRST_PARTY_REPOSITORY"]
        text = SUBMISSION.replace('"jane.reverse"', '"creso.reverse"')
        accepted = self.submission(text.replace(REPOSITORY, ours), "creso.reverse.toml")
        self.assertTrue(submissions["is_first_party"](accepted["id"]))
        self.assertFalse(submissions["is_first_party"]("jane.reverse"))
        for other in ("https://github.com/cresohq/cresoedit", ours + "-fork", ours.replace("cresohq", "mallory")):
            with self.subTest(other), self.assertRaisesRegex(SubmissionError, "reserved"):
                self.submission(text.replace(REPOSITORY, other), "creso.reverse.toml")

    def test_absolute_license_path_is_refused(self):
        with self.assertRaisesRegex(SubmissionError, "inside the repository"):
            self.submission(SUBMISSION + 'license_file = "/etc/passwd"\n')
        with self.assertRaisesRegex(SubmissionError, "inside the repository"):
            self.submission(SUBMISSION + 'license_file = "LICENSE\\ncommit=x"\n')

    def test_file_is_named_after_the_id(self):
        with self.assertRaisesRegex(SubmissionError, "submissions/jane.reverse.toml"):
            self.submission(name="reverse.toml")


class SourceTests(Workspace):
    def test_valid_source(self):
        source_tree(self.source)
        manifest = submissions["validate_source"](self.submission(), self.source)
        self.assertEqual(manifest["version"], "1.2.0")
        self.assertEqual(submissions["binary_name"](self.source), "creso-reverse")

    def test_package_in_a_workspace_folder_uses_the_root_lock_and_license(self):
        source_tree(self.source / "extension", lock=False, license_name=None)
        write(self.source / "Cargo.lock", "version = 4\n")
        write(self.source / "COPYING", "GPL\n")
        submission = self.submission(SUBMISSION.replace('path = "."', 'path = "extension"'))
        submissions["validate_source"](submission, self.source)
        found = submissions["license_file"](submission, self.source)
        self.assertEqual(found.name, "COPYING")

    def theme_tree(self, files=("themes/night.json",)):
        manifest = (
            MANIFEST.split("platform")[0].replace('kind = "extension"', 'kind = "theme"')
            + "".join(f'[[themes]]\nfile = "{name}"\n' for name in files)
        )
        write(self.source / "extension.toml", manifest)
        write(self.source / "themes" / "night.json", '{"themes": []}')
        write(self.source / "LICENSE", "MIT License\n")

    def test_theme_packages_need_no_cargo_project(self):
        self.theme_tree()
        manifest = submissions["validate_source"](self.submission(), self.source)
        self.assertEqual(manifest["kind"], "theme")

    def test_theme_files_must_exist_and_stay_inside_the_package(self):
        for name, message in [("themes/gone.json", "cannot be read"), ("../x.json", "Invalid theme file")]:
            with self.subTest(name=name):
                self.theme_tree([name])
                with self.assertRaisesRegex(SubmissionError, message):
                    submissions["validate_source"](self.submission(), self.source)

    def test_theme_package_holds_the_manifest_and_its_files(self):
        self.theme_tree()
        output = self.root / "out"
        archive = packager["package"](self.source / "extension.toml", None, None, output)
        self.assertEqual(archive.name, "jane.reverse-1.2.0.zip")
        with zipfile.ZipFile(archive) as package_file:
            self.assertEqual(sorted(package_file.namelist()), ["extension.toml", "themes/night.json"])

    def test_rejects_sources_that_cannot_be_published(self):
        cases = {
            "not `jane.reverse`": dict(manifest=MANIFEST.replace('"jane.reverse"', '"jane.other"')),
            "native Rust extensions": dict(manifest=MANIFEST.replace('kind = "extension"', 'kind = "editor"')),
            "SemVer": dict(manifest=MANIFEST.replace('"1.2.0"', '"1.2"')),
            "Cargo.lock": dict(lock=False),
            "No license file": dict(license_name=None),
        }
        for message, options in cases.items():
            with self.subTest(message=message), tempfile.TemporaryDirectory() as directory:
                tree = source_tree(Path(directory), **options)
                with self.assertRaisesRegex(SubmissionError, message):
                    submissions["validate_source"](self.submission(), tree)

    def test_missing_manifest(self):
        self.source.mkdir()
        with self.assertRaisesRegex(SubmissionError, "No extension.toml"):
            submissions["validate_source"](self.submission(), self.source)

    def test_symlinks_out_of_the_checkout_are_never_read(self):
        source_tree(self.source, license_name=None)
        secret = write(self.root / "secret.pem", "PRIVATE KEY")
        try:
            os.symlink(secret, self.source / "LICENSE")
        except OSError as error:
            if os.name != "nt" or error.winerror != 1314:
                raise
            # A directory junction exercises the same real path resolution without
            # requiring the Windows privilege for creating file symlinks.
            import _winapi

            outside = self.root / "outside"
            write(outside / "LICENSE", secret.read_text())
            write(outside / "extension.toml", secret.read_text())
            link = self.source / "linked"
            _winapi.CreateJunction(str(outside), str(link))
            self.assertTrue((link / "LICENSE").samefile(outside / "LICENSE"))
            with self.assertRaisesRegex(SubmissionError, "outside the repository"):
                submissions["validate_source"](
                    dict(self.submission(), license_file="linked/LICENSE"), self.source
                )
            with self.assertRaisesRegex(SubmissionError, "outside the repository"):
                submissions["read_manifest"](dict(self.submission(), path="linked"), self.source)
            return
        with self.assertRaisesRegex(SubmissionError, "outside the repository"):
            submissions["validate_source"](self.submission(), self.source)
        (self.source / "extension.toml").unlink()
        os.symlink(secret, self.source / "extension.toml")
        with self.assertRaisesRegex(SubmissionError, "outside the repository"):
            submissions["read_manifest"](self.submission(), self.source)

    def test_one_executable(self):
        source_tree(self.source)
        write(self.source / "Cargo.toml", CARGO + '[[bin]]\nname = "a"\n[[bin]]\nname = "b"\n')
        with self.assertRaisesRegex(SubmissionError, "exactly one executable"):
            submissions["binary_name"](self.source)
        write(self.source / "Cargo.toml", CARGO + '[[bin]]\nname = "reverse-bin"\npath = "src/main.rs"\n')
        self.assertEqual(submissions["binary_name"](self.source), "reverse-bin")
        write(self.source / "src/bin/other.rs", "fn main() {}\n")
        with self.assertRaisesRegex(SubmissionError, "exactly one executable"):
            submissions["binary_name"](self.source)


class CatalogRuleTests(unittest.TestCase):
    def check(self, published, new, allow=False):
        signer["check_sources"](catalog(*published), [new], allow)

    def test_free_id_and_own_extensions(self):
        self.check([], entry("jane.reverse", "1.0.0", source()))
        self.check([entry("creso.hex-editor", "1.0.0")], entry("creso.hex-editor", "1.1.0"))

    def test_reserved_and_sourceless_ids(self):
        with self.assertRaisesRegex(ValueError, "reserved"):
            self.check([], entry("creso.reverse", "1.0.0", source()))
        with self.assertRaisesRegex(ValueError, "needs its source"):
            self.check([], entry("jane.reverse", "1.0.0"))
        with self.assertRaisesRegex(ValueError, "taken"):
            self.check([entry("jane.reverse", "1.0.0")], entry("jane.reverse", "2.0.0", source()))

    def test_an_id_stays_with_its_repository(self):
        published = [entry("jane.reverse", "1.0.0", source())]
        moved = entry("jane.reverse", "1.1.0", source("https://github.com/mallory/reverse", OTHER_COMMIT))
        with self.assertRaisesRegex(ValueError, "belongs to https://github.com/jane/creso-reverse"):
            self.check(published, moved)
        self.check(published, moved, allow=True)
        same = source("https://github.com/Jane/Creso-Reverse.git", OTHER_COMMIT)
        self.check(published, entry("jane.reverse", "1.1.0", same))

    def test_updates_need_a_higher_version(self):
        published = [entry("jane.reverse", "1.2.0", source())]
        for version in ("1.1.9", "1.2.0-beta.1"):
            with self.subTest(version=version), self.assertRaisesRegex(ValueError, "must be higher"):
                self.check(published, entry("jane.reverse", version, source(commit=OTHER_COMMIT)))
        with self.assertRaisesRegex(ValueError, "must be higher"):
            self.check(published, entry("jane.reverse", "1.2.0", source(commit=OTHER_COMMIT)))
        # The same version from the same commit adds platform packages.
        self.check(published, entry("jane.reverse", "1.2.0", source(), platform="linux-x86_64"))
        self.check(published, entry("jane.reverse", "1.10.0", source(commit=OTHER_COMMIT)))

    def test_semver_precedence(self):
        ordered = ["1.0.0-alpha", "1.0.0-alpha.1", "1.0.0-alpha.beta", "1.0.0-beta.2", "1.0.0-beta.11", "1.0.0", "1.0.1"]
        keys = [signer["version_key"](version) for version in ordered]
        self.assertEqual(keys, sorted(keys))
        with self.assertRaises(ValueError):
            signer["version_key"]("01.0.0")

    def test_invalid_sources(self):
        for bad in (
            source(author=""), source(author="a\nb"), source(commit=COMMIT.upper()),
            source(repository="https://github.com/jane"), {"repository": REPOSITORY, "commit": COMMIT},
        ):
            with self.subTest(source=bad), self.assertRaises(ValueError):
                self.check([], entry("jane.reverse", "1.0.0", bad))

    def test_merge_keeps_the_source_of_all_platform_packages(self):
        mac = entry("jane.reverse", "1.0.0", source())
        linux = entry("jane.reverse", "1.0.0", source(), platform="linux-x86_64")
        merged = signer["merge"](catalog(), [copy.deepcopy(linux), copy.deepcopy(mac)])
        [published] = merged["extensions"]
        self.assertEqual(published["source"], source())
        self.assertEqual(published["manifest"]["platform"], "macos-aarch64")
        self.assertIn("linux-x86_64", published["packages"])
        other = entry("jane.reverse", "1.0.0", source(commit=OTHER_COMMIT), platform="linux-aarch64")
        with self.assertRaisesRegex(ValueError, "share their source"):
            signer["merge"](merged, [other])


class SubmittedCatalogTests(Workspace):
    def test_check_catalog_reads_the_signed_envelope(self):
        source_tree(self.source)
        submission = self.submission()
        manifest = submissions["validate_source"](submission, self.source)
        owned = catalog(entry("jane.reverse", "1.0.0", source("https://github.com/bob/reverse")))
        with self.assertRaisesRegex(SubmissionError, "belongs to"):
            submissions["check_catalog"](submission, manifest, {"payload": json.dumps(owned)})
        submissions["check_catalog"](submission, manifest, catalog(entry("jane.reverse", "1.0.0", source())))

    def test_our_own_updates_need_a_higher_version(self):
        text = SUBMISSION.replace('"jane.reverse"', '"creso.reverse"').replace(REPOSITORY, submissions["FIRST_PARTY_REPOSITORY"])
        submission = self.submission(text, "creso.reverse.toml")
        published = catalog(entry("creso.reverse", "1.9.0"), entry("creso.other", "9.0.0"))
        check = lambda version: submissions["check_catalog"](submission, {"id": "creso.reverse", "version": version}, published)
        check("1.10.0")
        for version in ("1.9.0", "1.8.5"):
            with self.subTest(version), self.assertRaisesRegex(SubmissionError, "must be higher"):
                check(version)

    def test_cli_reports_the_result(self):
        source_tree(self.source)
        path = write(self.root / "submissions/jane.reverse.toml", SUBMISSION)
        published = write(self.root / "catalog.json", json.dumps(catalog(entry("jane.reverse", "1.2.0", source(commit=OTHER_COMMIT)))))
        summary = self.root / "summary.md"
        outputs = self.root / "outputs"
        command = [sys.executable, "-I", str(SCRIPTS / "extension-submission.py"), "validate", str(path),
                   "--source", str(self.source), "--summary", str(summary), "--github-output", str(outputs)]
        ok = subprocess.run(command, capture_output=True, text=True)
        self.assertEqual(ok.returncode, 0, ok.stderr)
        self.assertIn("valid", summary.read_text())
        self.assertIn("version=1.2.0", outputs.read_text())
        failed = subprocess.run([*command, "--catalog", str(published)], capture_output=True, text=True)
        self.assertEqual(failed.returncode, 1)
        self.assertIn("must be higher", failed.stderr)
        self.assertIn("failed: ", summary.read_text())


class PublishTests(Workspace):
    def build(self, manifest_text=MANIFEST):
        manifest = write(self.root / "build/extension.toml", manifest_text)
        native = self.root / "build/plugin"
        native.write_bytes(b"\x7fELF")
        archive = packager["package"](manifest, None, native, self.root / "dist")
        return publisher["read_entry"](archive.with_suffix(".json"))

    def test_built_packages_get_the_source_and_the_authors_license(self):
        source_tree(self.source)
        package = self.build()
        path = write(self.root / "submissions/jane.reverse.toml", SUBMISSION)
        publisher["attach_source"]([package], path, self.source)
        self.assertEqual(package.entry["source"], source())
        names = [asset.name for asset in package.extra_assets(self.root / "extra")]
        self.assertEqual(names, ["jane.reverse-1.2.0-LICENSE.txt"])
        self.assertEqual((self.root / "extra/jane.reverse-1.2.0-LICENSE.txt").read_text(), "MIT License\n")
        [written] = publisher["write_entries"]([package], self.root / "temp")
        self.assertEqual(json.loads(written.read_text())["source"], source())

    def test_our_own_packages_name_no_source(self):
        manifest = MANIFEST.replace('"jane.reverse"', '"creso.reverse"')
        source_tree(self.source, manifest)
        package = self.build(manifest)
        text = SUBMISSION.replace('"jane.reverse"', '"creso.reverse"').replace(REPOSITORY, submissions["FIRST_PARTY_REPOSITORY"])
        path = write(self.root / "submissions/creso.reverse.toml", text)
        publisher["attach_source"]([package], path, self.source)
        self.assertNotIn("source", package.entry)
        signer["check_sources"](catalog(entry("creso.reverse", "1.0.0")), [package.entry])

    def test_our_own_versions_are_published_once_and_for_every_platform(self):
        def packages(version, platforms, ident="creso.reverse"):
            made = [entry(ident, version, platform=platform) for platform in platforms]
            return [publisher["Package"](item, Path("x.zip"), None) for item in made]
        every = sorted(publisher["FIRST_PARTY_PLATFORMS"])
        published = catalog(entry("creso.reverse", "1.5.0"), entry("creso.other", "9.0.0"))
        check = publisher["check_first_party"]
        check(packages("1.10.0", every), published)
        for version in ("1.5.0", "1.4.0"):
            with self.subTest(version), self.assertRaisesRegex(ValueError, "must be higher"):
                check(packages(version, every), published)
        with self.assertRaisesRegex(ValueError, "missing: windows-x86_64"):
            check(packages("1.6.0", every[:-1]), published)
        check(packages("1.0.0", every[:1], "jane.reverse"), published)

    def test_a_build_cannot_publish_another_manifest(self):
        source_tree(self.source)
        path = write(self.root / "submissions/jane.reverse.toml", SUBMISSION)
        for changed in (
            MANIFEST.replace('"jane.reverse"', '"creso.pdf-viewer"'),
            MANIFEST.replace('"1.2.0"', '"9.0.0"'),
            MANIFEST.replace('label = "Reverse Lines"', 'label = "Other"'),
        ):
            # The publisher loads its own copy of the module, so match the base class.
            with self.subTest(manifest=changed), self.assertRaisesRegex(ValueError, "differs"):
                publisher["attach_source"]([self.build(changed)], path, self.source)


if __name__ == "__main__":
    unittest.main()
