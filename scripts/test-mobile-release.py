#!/usr/bin/env python3
"""Tests for the releases of the phone app: version checks and the signing key. Run with python3 -I.

Java, keytool, and apksigner are stand-ins, so no key is made and nothing is signed for real.
"""

import hashlib
import importlib.util
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("mobile_release", SCRIPTS / "mobile-release.py")
mobile = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mobile)

PINNED = "ab" * 32
OTHER = "cd" * 32


def gradle(name="1.2.0", code=3):
    return f'    defaultConfig {{\n        versionCode = {code}\n        versionName = "{name}"\n    }}\n'


def xcconfig(name="1.2.0", code=3):
    return f"// MARKETING_VERSION matches\nMARKETING_VERSION = {name}\nCURRENT_PROJECT_VERSION = {code}\n"


class VersionTests(unittest.TestCase):
    def test_both_apps_need_the_same_version(self):
        self.assertEqual(mobile.app_version(gradle(), xcconfig()), ("1.2.0", 3))
        for other in (xcconfig(name="1.1.0"), xcconfig(code=2)):
            with self.assertRaisesRegex(mobile.Problem, "keep them the same"):
                mobile.app_version(gradle(), other)

    def test_a_version_that_cannot_be_read_is_a_problem(self):
        for text in ("", gradle(name="1.2"), gradle() + gradle()):
            with self.assertRaises(mobile.Problem):
                mobile.android_version(text)

    def test_the_tag_has_to_match_the_version(self):
        mobile.check_release("mobile-v1.2.0", ("1.2.0", 3), {})
        for tag in ("mobile-v1.2.1", "v1.2.0", "mobile-v1.2", "mobile-v1.2.0-beta"):
            with self.assertRaises(mobile.Problem):
                mobile.check_release(tag, ("1.2.0", 3), {})

    def test_the_version_code_has_to_rise(self):
        earlier = {"mobile-v1.0.0": 1, "mobile-v1.1.0": 2}
        mobile.check_release("mobile-v1.2.0", ("1.2.0", 3), earlier)
        with self.assertRaisesRegex(mobile.Problem, "mobile-v1.1.0 already has versionCode 2"):
            mobile.check_release("mobile-v1.2.0", ("1.2.0", 2), earlier)
        with self.assertRaisesRegex(mobile.Problem, "raise versionName"):
            mobile.check_release("mobile-v1.0.1", ("1.0.1", 3), earlier)

    def test_versions_are_compared_as_numbers(self):
        mobile.check_release("mobile-v1.10.0", ("1.10.0", 10), {"mobile-v1.9.0": 9})

    def test_only_changes_to_the_app_need_a_release(self):
        app = ["mobile/shared/src/commonMain/kotlin/A.kt", "mobile/androidApp/build.gradle.kts", "mobile/gradle/libs.versions.toml"]
        other = [
            "mobile/README.md", "mobile/CHANGELOG.md", "mobile/release-certificate.sha256",
            "mobile/shared/src/commonTest/kotlin/ATest.kt", "mobile/shared/src/androidHostTest/kotlin/B.kt",
            "mobile/shared/src/iosMain/kotlin/C.kt", "mobile/iosApp/Config.xcconfig", "crates/creso-remote/src/lib.rs",
        ]
        self.assertEqual(mobile.app_files(app + other), app)

    def test_the_docs_link_to_the_releases_of_the_major_version(self):
        docs = "[here](https://github.com/cresohq/cresoedit/releases?q=mobile-v1)"
        mobile.check_download_link(docs, "1.4.0")
        for name in ("2.0.0", "10.0.0"):
            with self.assertRaisesRegex(mobile.Problem, "has to link"):
                mobile.check_download_link(docs, name)

    def test_the_repository_is_consistent(self):
        name, code = mobile.current_version()
        self.assertRegex(name, r"^\d+\.\d+\.\d+$")
        self.assertGreaterEqual(code, 1)


class LatestTests(unittest.TestCase):
    def test_the_newest_published_desktop_release_is_the_latest(self):
        def release(tag, draft=False, prerelease=False):
            return {"tag_name": tag, "draft": draft, "prerelease": prerelease}

        releases = [
            release("mobile-v9.0.0"), release("v4.10.0"), release("v4.9.0"),
            release("v5.0.0", draft=True), release("v4.11.0", prerelease=True),
        ]
        self.assertEqual(mobile.newest_desktop(releases)["tag_name"], "v4.10.0")
        self.assertIsNone(mobile.newest_desktop([release("mobile-v1.0.0")]))


# Called as `java -version` and `java -jar <apksigner.jar> sign|verify …`. Signing copies the APK and
# fails without the password; verifying names the certificate in $FAKE_CERTIFICATE.
FAKE_JAVA = """#!/usr/bin/env bash
[ "$1" = -jar ] || exit 0
shift 2
command="$1"; shift
if [ "$command" = verify ]; then
    [ -n "$FAKE_CERTIFICATE" ] || exit 1
    echo "Signer #1 certificate DN: CN=Test"
    echo "Signer #1 certificate SHA-256 digest: $FAKE_CERTIFICATE"
    echo "Signer #1 certificate SHA-1 digest: 00"
    exit 0
fi
[ "$CRESO_ANDROID_SIGNING_PASSWORD" = "right password" ] || exit 1
echo "$@" >"$FAKE_ARGUMENTS"
while [ "$1" != --out ]; do shift; done
cp "$3" "$2"
"""


@unittest.skipIf(os.name == "nt", "the key is only used on the Mac")
class SigningTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        for path in ("jdk/bin/java", "jdk/bin/keytool"):
            self.write(path, FAKE_JAVA).chmod(0o755)
        self.write("sdk/build-tools/36.0.0/lib/apksigner.jar", "")
        self.write("key.jks", "key")
        self.write("pin", f"# comment\n{PINNED}\n")
        self.apk = self.write("app-unsigned.apk", "app")
        self.signed = self.folder / "app.apk"

    def write(self, path, text):
        file = self.folder / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)
        return file

    def sign(self, **changes):
        env = {
            **os.environ,
            "JAVA_HOME": str(self.folder / "jdk"),
            "ANDROID_HOME": str(self.folder / "sdk"),
            "CRESO_ANDROID_KEYSTORE": str(self.folder / "key.jks"),
            "CRESO_ANDROID_KEYSTORE_PASSWORD": "right password",
            "CRESO_ANDROID_PIN_FILE": str(self.folder / "pin"),
            "FAKE_CERTIFICATE": PINNED,
            "FAKE_ARGUMENTS": str(self.folder / "arguments"),
            **changes,
        }
        command = [SCRIPTS / "android-release-key.sh", "sign", self.apk, self.signed]
        return subprocess.run(command, env=env, capture_output=True, text=True)

    def assert_refused(self, result, message):
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(message, result.stderr)
        self.assertEqual([path.name for path in self.folder.glob("app.apk*")], [])

    def test_signs_and_writes_the_checksum(self):
        result = self.sign()
        self.assertEqual(result.returncode, 0, result.stderr)
        digest = hashlib.sha256(b"app").hexdigest()
        self.assertEqual((self.folder / "app.apk.sha256").read_text().split(), [digest, "app.apk"])
        # The password must not be visible in the process list or in the log.
        self.assertNotIn("right password", (self.folder / "arguments").read_text() + result.stdout + result.stderr)

    def test_refuses_another_key_than_the_pinned_one(self):
        self.signed.write_text("from an earlier run")
        self.assert_refused(self.sign(FAKE_CERTIFICATE=OTHER), "not signed with the pinned certificate")

    def test_refuses_an_apk_that_does_not_verify(self):
        self.assert_refused(self.sign(FAKE_CERTIFICATE=""), "but with: none")

    def test_refuses_to_sign_while_no_certificate_is_pinned(self):
        self.write("pin", "# nothing yet\n")
        self.assert_refused(self.sign(), "names no certificate yet")

    def test_refuses_without_the_key_or_its_password(self):
        self.assert_refused(self.sign(CRESO_ANDROID_KEYSTORE=str(self.folder / "gone.jks")), "no Android release key")
        self.assert_refused(self.sign(CRESO_ANDROID_KEYSTORE_PASSWORD=""), "PASSWORD is not set")
        self.assert_refused(self.sign(CRESO_ANDROID_KEYSTORE_PASSWORD="wrong"), "could not sign")


if __name__ == "__main__":
    unittest.main()
