#!/usr/bin/env python3
"""Tests for the scripts that build and check the `cresocli` packages. Run with python3 -I.

The packages here hold a small shell script instead of the program, and Apple's tools are stand-ins,
so nothing is compiled, signed, or sent anywhere.
"""

import hashlib
import io
import os
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
PLATFORMS = ("linux-x86_64", "linux-aarch64", "macos-arm64")
PROVIDERS = """claude       Claude Code  not installed  (Not installed)
  profiles: claude-default* (Default)
grok         Grok         not installed [disabled]  (Not installed)"""


def program(version="1.2.3", providers=PROVIDERS):
    return f"""#!/bin/sh
case "$1" in
    --version) echo "cresocli {version}" ;;
    --list-providers) cat <<'END'
{providers}
END
    ;;
esac
"""


def package_files(platform, cresocli):
    files = {
        "cresocli/LICENSE.txt": "GPL",
        "cresocli/README.txt": "how to install",
        "cresocli/Third-Party-Notices/Cargo.txt": "notices",
        "cresocli/cresocli": cresocli,
    }
    if platform.startswith("linux-"):
        files["cresocli/Third-Party-Notices/musl.txt"] = "MIT"
    return files


def write_zip(folder, files, version="1.2.3"):
    path = Path(folder) / f"cresocli-{version}-windows-x86_64.zip"
    with zipfile.ZipFile(path, "w") as archive:
        for name, text in files.items():
            archive.writestr(name, text)
    return with_checksum(path)


def with_checksum(path):
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    Path(f"{path}.sha256").write_text(f"{digest}  {path.name}\n", encoding="utf-8")
    return path


def write_package(folder, files, platform="linux-x86_64", version="1.2.3", mode=0o755):
    path = Path(folder) / f"cresocli-{version}-{platform}.tar.gz"
    with tarfile.open(path, "w:gz") as archive:
        for name, text in files.items():
            info = tarfile.TarInfo(name)
            info.size = len(text.encode())
            info.mode = mode if name == "cresocli/cresocli" else 0o644
            archive.addfile(info, io.BytesIO(text.encode()))
    return with_checksum(path)


@unittest.skipIf(os.name == "nt", "cresocli packages are built on Linux and macOS")
class CheckPackageTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = folder.name

    def check(self, path, tag=None):
        env = {key: value for key, value in os.environ.items() if key != "CRESO_RELEASE_TAG"}
        if tag:
            env["CRESO_RELEASE_TAG"] = tag
        return subprocess.run(
            ["bash", str(SCRIPTS / "check-cli-package.sh"), str(path)],
            capture_output=True, text=True, env=env, check=False,
        )

    def assert_refused(self, result, message):
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn(message, result.stderr)

    def test_accepts_a_good_package_of_every_platform(self):
        for platform in PLATFORMS:
            with self.subTest(platform=platform):
                path = write_package(self.folder, package_files(platform, program()), platform)
                result = self.check(path, "v1.2.3")
                self.assertEqual(result.returncode, 0, result.stderr)

    def test_the_files_of_the_windows_package_are_checked(self):
        # Its program only starts on Windows; cli-packages.yml checks that there.
        files = {
            "cresocli/LICENSE.txt": "GPL",
            "cresocli/README.txt": "how to install",
            "cresocli/Third-Party-Notices/Cargo.txt": "notices",
            "cresocli/cresocli.exe": "",
        }
        self.assert_refused(self.check(write_zip(self.folder, files)), "cresocli.exe in")
        del files["cresocli/cresocli.exe"]
        self.assert_refused(self.check(write_zip(self.folder, files)), "instead of")

    def test_refuses_another_version_than_the_release(self):
        path = write_package(self.folder, package_files("linux-x86_64", program()))
        self.assert_refused(self.check(path, "v1.2.4"), "does not belong to v1.2.4")
        path = write_package(self.folder, package_files("linux-x86_64", program("1.2.2")))
        self.assert_refused(self.check(path), "reports 'cresocli 1.2.2'")

    def test_refuses_a_program_that_does_not_start(self):
        path = write_package(self.folder, package_files("linux-x86_64", "#!/bin/sh\nexit 1\n"))
        self.assert_refused(self.check(path), "cresocli --version failed")

    def test_refuses_a_system_with_an_agent(self):
        listed = PROVIDERS.replace("Claude Code  not installed", "Claude Code  installed")
        path = write_package(self.folder, package_files("linux-x86_64", program(providers=listed)))
        self.assert_refused(self.check(path), "An agent is installed here")

    def test_refuses_missing_extra_and_empty_files(self):
        for name, text in (("cresocli/LICENSE.txt", None), ("cresocli/README.txt", None), ("cresocli/._cresocli", "x")):
            files = package_files("linux-x86_64", program())
            if text is None:
                del files[name]
            else:
                files[name] = text
            with self.subTest(name=name):
                self.assert_refused(self.check(write_package(self.folder, files)), "instead of")
        files = package_files("linux-x86_64", program()) | {"cresocli/LICENSE.txt": ""}
        self.assert_refused(self.check(write_package(self.folder, files)), "LICENSE.txt in")

    def test_refuses_a_program_without_the_executable_bit(self):
        path = write_package(self.folder, package_files("linux-x86_64", program()), mode=0o644)
        self.assert_refused(self.check(path), "not executable")

    def test_refuses_a_wrong_or_missing_checksum(self):
        path = write_package(self.folder, package_files("linux-x86_64", program()))
        checksum = Path(f"{path}.sha256")
        checksum.write_text(f"{'0' * 64}  {path.name}\n", encoding="utf-8")
        self.assert_refused(self.check(path), "does not match")
        checksum.unlink()
        self.assert_refused(self.check(path), "Missing")


@unittest.skipIf(os.name == "nt", "cresocli packages are built on Linux and macOS")
class PackageScriptTests(unittest.TestCase):
    def test_a_zip_has_one_top_folder_and_the_same_bytes_again(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "cresocli/notices").mkdir(parents=True)
            (root / "cresocli/cresocli.exe").write_text("program", encoding="utf-8")
            (root / "cresocli/notices/Cargo.txt").write_text("notices", encoding="utf-8")
            packed = []
            for name in ("one.zip", "two.zip"):
                subprocess.run(
                    [sys.executable, "-I", str(SCRIPTS / "pack-zip.py"), directory, "cresocli", str(root / name)],
                    check=True, env={**os.environ, "SOURCE_DATE_EPOCH": "1800000000"},
                )
                packed.append((root / name).read_bytes())
            self.assertEqual(packed[0], packed[1])
            names = zipfile.ZipFile(root / "one.zip").namelist()
            self.assertEqual(names, ["cresocli/cresocli.exe", "cresocli/notices/Cargo.txt"])

    def test_a_release_is_never_built_unsigned(self):
        # Both refusals come before any build.
        result = subprocess.run(
            ["bash", str(SCRIPTS / "package-cli.sh"), "--unsigned"],
            capture_output=True, text=True, check=False,
            env={**os.environ, "CRESO_RELEASE_TAG": "v1.2.3"},
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertRegex(result.stderr, "unsigned")
        self.assertNotIn("Building", result.stdout)


@unittest.skipIf(os.name == "nt", "signing runs on macOS")
class NotarizationTests(unittest.TestCase):
    """`macos-signing.sh` with stand-ins for Apple's tools that log how they are called."""

    def run_helper(self, call, status="Accepted", lookups=1):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "bin").mkdir()
            (root / "tmp").mkdir()
            (root / "cresocli").write_text("program", encoding="utf-8")
            (root / "Creso.app").mkdir()
            tools = {
                "ditto": 'for last; do :; done; echo zip > "$last"',
                "xcrun": 'if [ "$2" = submit ]; then'
                f' echo \'{{"id": "some-id", "status": "{status}"}}\'; fi',
                "spctl": "",
                # Finds the ticket only at the given attempt.
                "codesign": f'[ "$(grep -c ^codesign "$LOG")" -ge {lookups} ]',
            }
            for name, body in tools.items():
                tool = root / "bin" / name
                tool.write_text(f'#!/bin/sh\necho "{name} $*" >> "$LOG"\n{body}\n', encoding="utf-8")
                tool.chmod(0o755)
            log = root / "log"
            log.touch()
            result = subprocess.run(
                ["bash", "-euo", "pipefail", "-c", f'source "$1"; cd "$2"; {call}', "bash",
                 str(SCRIPTS / "macos-signing.sh"), directory],
                capture_output=True, text=True, check=False,
                env={**os.environ, "PATH": f"{root / 'bin'}:{os.environ['PATH']}", "LOG": str(log),
                     "TMPDIR": str(root / "tmp"), "CRESO_NOTARY_LOOKUP_DELAY": "0"},
            )
            self.assertEqual(list((root / "tmp").iterdir()), [], "temporary files are left behind")
            return result, log.read_text(encoding="utf-8")

    def test_a_program_is_submitted_and_its_ticket_looked_up(self):
        result, log = self.run_helper("notarize_binary cresocli profile", lookups=3)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertRegex(log, r"xcrun notarytool submit \S+/cresocli\.zip --keychain-profile profile --wait")
        self.assertEqual(log.count("codesign --verify --strict --check-notarization"), 3)
        self.assertNotIn("stapler", log)

    def test_a_rejected_program_fails(self):
        result, log = self.run_helper("notarize_binary cresocli profile; echo reached", status="Invalid")
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("reached", result.stdout)
        self.assertIn("status: Invalid", result.stderr)
        self.assertIn("notarytool log some-id", log)
        self.assertNotIn("codesign", log)

    def test_a_missing_ticket_fails(self):
        result, _ = self.run_helper("notarize_binary cresocli profile", lookups=99)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("does not find its notarization ticket", result.stderr)

    def test_an_app_is_stapled_only_when_accepted(self):
        result, log = self.run_helper("notarize_and_staple_app Creso.app profile")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("xcrun stapler staple Creso.app", log)
        self.assertIn("spctl --assess", log)
        result, log = self.run_helper("notarize_and_staple_app Creso.app profile", status="Invalid")
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("stapler", log)


if __name__ == "__main__":
    unittest.main()
