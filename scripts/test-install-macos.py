#!/usr/bin/env python3
"""Tests for scripts/install-macos.sh. Run with python3 -I.

The script runs in a throwaway checkout with stub signing and bundling scripts, so nothing is
built or signed and the installed app is a fixture.
"""

import os
import plistlib
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "install-macos.sh"
BUNDLE = """#!/bin/bash
set -eu
[ -z "${FAIL_BUILD:-}" ] || exit 7
mkdir -p "$CRESO_BUNDLE_DIR/Contents"
echo "new $CRESO_CODESIGN_IDENTITY ${CRESO_SPARKLE_PUBLIC_KEY:-none} ${CRESO_SPARKLE_FEED_URL:-none}" \\
    > "$CRESO_BUNDLE_DIR/Contents/build"
if [ -n "${CRESO_SPARKLE_APP:-}" ]; then
    test -s "$(dirname "$CRESO_SPARKLE_APP")/Sparkle-LICENSE.txt"
    mkdir "$CRESO_BUNDLE_DIR/Contents/Helpers"
    cp -R "$CRESO_SPARKLE_APP" "$CRESO_BUNDLE_DIR/Contents/Helpers/sparkle.app"
fi
"""

# Prints what it reads. A copy of /bin/cat does not do: macOS 15 kills Apple's programs when they
# are signed again.
ECHO = """#include <unistd.h>
int main(void) {
    char text[64];
    ssize_t size;
    while ((size = read(0, text, sizeof text)) > 0)
        if (write(1, text, size) != size) return 1;
    return size != 0;
}
"""


@unittest.skipUnless(sys.platform == "darwin", "installs a macOS app")
class InstallMacosTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        scripts = self.root / "scripts"
        scripts.mkdir()
        shutil.copy(SCRIPT, scripts / SCRIPT.name)
        (scripts / "macos-signing.sh").write_text(
            'resolve_codesign_identity() { [ -n "${IDENTITY:-}" ] || return 1; echo "$IDENTITY"; }\n'
        )
        (scripts / "bundle-macos.sh").write_text(BUNDLE)
        (scripts / "bundle-macos.sh").chmod(0o755)
        self.apps = self.root / "Applications"
        self.apps.mkdir()
        self.app = self.apps / "CresoEdit.app"

    def install_fixture(self):
        contents = self.app / "Contents"
        (contents / "Helpers/sparkle.app").mkdir(parents=True)
        (contents / "Helpers/sparkle.app/tool").write_text("sparkle")
        notices = contents / "Resources/Third-Party-Notices"
        notices.mkdir(parents=True)
        (notices / "Sparkle.txt").write_text("license")
        (contents / "build").write_text("old")
        with (contents / "Info.plist").open("wb") as plist:
            plistlib.dump({"SUPublicEDKey": "KEY", "SUFeedURL": "https://feed"}, plist)

    def run_script(self, **extra):
        env = {k: v for k, v in os.environ.items() if not k.startswith("CRESO_")}
        env.update(CRESO_INSTALL_APP=str(self.app), **extra)
        return subprocess.run(
            ["bash", str(self.root / "scripts" / SCRIPT.name)],
            env=env, capture_output=True, text=True, timeout=60, check=False,
        )

    def build(self):
        return (self.app / "Contents/build").read_text().strip()

    def assert_clean(self):
        self.assertEqual([p.name for p in self.apps.iterdir()], ["CresoEdit.app"])
        self.assertEqual(list((self.root / "target").glob("*")), [])

    def test_replaces_the_app_and_keeps_its_updater(self):
        self.install_fixture()
        result = self.run_script(IDENTITY="ID")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.build(), "new ID KEY https://feed")
        self.assertTrue((self.app / "Contents/Helpers/sparkle.app/tool").is_file())
        self.assert_clean()

    def test_replaces_the_app_while_it_runs(self):
        self.install_fixture()
        program = self.app / "Contents/program"
        subprocess.run(["cc", "-x", "c", "-", "-o", str(program)], input=ECHO, text=True, check=True)
        with subprocess.Popen([str(program)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as running:
            # macOS kills a program whose file is gone before it has started completely.
            running.stdin.write("up")
            running.stdin.flush()
            self.assertEqual(running.stdout.read(2), "up")
            result = self.run_script(IDENTITY="ID")
            self.assertIsNone(running.poll())
            output, _ = running.communicate("still here", timeout=10)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((output, running.returncode), ("still here", 0))
        self.assertEqual(self.build(), "new ID KEY https://feed")
        self.assert_clean()

    def test_first_install_has_no_updater(self):
        result = self.run_script(IDENTITY="ID")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.build(), "new ID none none")
        self.assert_clean()

    def test_failed_build_keeps_the_installed_app(self):
        self.install_fixture()
        self.assertEqual(self.run_script(IDENTITY="ID", FAIL_BUILD="1").returncode, 7)
        self.assertEqual(self.build(), "old")
        self.assert_clean()

    def test_needs_a_real_certificate(self):
        self.install_fixture()
        for identity in ("", "-"):
            self.assertNotEqual(self.run_script(IDENTITY=identity).returncode, 0)
            self.assertEqual(self.build(), "old")


if __name__ == "__main__":
    unittest.main()
