#!/usr/bin/env python3
"""Tests for the releases of the phone app: version checks and the signing key. Run with python3 -I.

Java, keytool, jarsigner, and apksigner are stand-ins, so no key is made and nothing is signed for real.
"""

import hashlib
import importlib.util
import json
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
            "mobile/shared/src/iosTest/kotlin/C.kt", "mobile/store/en-US/description.txt", "mobile/iosApp/releases.txt",
            "mobile/iosApp/CresoEditShareTests/ShareTests.swift", "crates/creso-remote/src/lib.rs",
        ]
        iphone = ["mobile/shared/src/iosMain/kotlin/D.kt", "mobile/iosApp/Info.plist", "mobile/iosApp/CresoEditShare/ShareFolder.swift"]
        # Nobody has the iPhone app before its first release.
        self.assertEqual(mobile.app_files(app + other + iphone, iphone=False), app)
        self.assertEqual(mobile.app_files(app + other + iphone, iphone=True), app + iphone)
        licenses = ["LICENSE", "licenses/Lucide.txt", "licenses/Other.txt"]
        self.assertEqual(mobile.app_files(licenses, iphone=False), licenses[:2])
        native = ["crates/creso-smart/src/line.rs", "crates/creso-smart/tests/relay.rs", "crates/creso-core/src/lib.rs"]
        self.assertEqual(mobile.app_files(native, iphone=False), native[:1])

    def test_the_iphone_app_counts_from_its_first_release(self):
        self.assertEqual(mobile.iphone_releases("# none yet\n\n"), [])
        releases = mobile.iphone_releases("# sent\n1.10.0\n1.9.0\n")
        self.assertEqual(releases, ["1.9.0", "1.10.0"])
        self.assertTrue(mobile.iphone_is_behind(releases, "mobile-v1.11.0"))
        self.assertFalse(mobile.iphone_is_behind(releases, "mobile-v1.10.0"))
        self.assertFalse(mobile.iphone_is_behind([], "mobile-v1.10.0"))
        with self.assertRaisesRegex(mobile.Problem, "no version: soon"):
            mobile.iphone_releases("soon")

    def test_a_tag_alone_is_no_release(self):
        tag = "mobile-v1.2.0"
        self.assertEqual(mobile.release_state(tag, 0, '{"isDraft":false,"assets":[]}', ""), "published")
        self.assertEqual(mobile.release_state(tag, 1, "", "release not found\n"), "missing")
        with self.assertRaisesRegex(mobile.Problem, "could not ask GitHub"):
            mobile.release_state(tag, 4, "", "To get started with GitHub CLI, please run: gh auth login")

    def test_a_draft_is_only_done_with_all_signed_files(self):
        names = [f"CresoEdit-1.2.0-android.{end}" for end in ("apk", "apk.sha256", "aab", "aab.sha256")]

        def state(files):
            answer = json.dumps({"isDraft": True, "assets": [{"name": name} for name in files]})
            return mobile.release_state("mobile-v1.2.0", 0, answer, "")

        self.assertEqual(state(names), "draft")
        for missing in names:
            self.assertEqual(state([name for name in names if name != missing]), "incomplete")
        self.assertEqual(state([]), "incomplete")

    def test_the_repository_is_consistent(self):
        name, code = mobile.current_version()
        self.assertRegex(name, r"^\d+\.\d+\.\d+$")
        self.assertGreaterEqual(code, 1)
        mobile.iphone_releases((mobile.ROOT / mobile.IPHONE_RELEASES).read_text(encoding="utf-8"))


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


# Signs and verifies bundles. `jarsigner -verify` succeeds for an unsigned file, too: only its text tells.
FAKE_JARSIGNER = """#!/usr/bin/env bash
if [ "$2" = -verify ]; then
    if [ -n "$FAKE_CERTIFICATE" ]; then echo "jar verified."; else echo "jar is unsigned."; fi
    exit 0
fi
[ "$CRESO_ANDROID_SIGNING_PASSWORD" = "right password" ] || exit 1
echo "$@" >"$FAKE_ARGUMENTS"
while [ "$1" != -signedjar ]; do shift; done
cp "$3" "$2"
"""


# The key file holds its password. Without the right one, keytool lists nothing.
FAKE_KEYTOOL = """#!/usr/bin/env bash
echo "$@" >>"$FAKE_ARGUMENTS"
command="$1"
if [ "$2" = -printcert ]; then
    echo "	 SHA256: $(printf '%s' "$FAKE_CERTIFICATE" | tr '[:lower:]' '[:upper:]' | sed 's/../&:/g; s/:$//')"
    exit 0
fi
while [ "$1" != -keystore ]; do shift; done
if [ "$command" = -genkeypair ]; then
    printf '%s' "$CRESO_ANDROID_NEW_PASSWORD" >"$2"
elif [ "$(cat "$2")" = "$CRESO_ANDROID_READ_PASSWORD" ]; then
    echo "	 SHA256: $(printf '%s' "$FAKE_CERTIFICATE" | tr '[:lower:]' '[:upper:]' | sed 's/../&:/g; s/:$//')"
fi
"""

# A Keychain with one entry, the file $FAKE_KEYCHAIN.
FAKE_SECURITY = """#!/usr/bin/env bash
echo "$@" >>"$FAKE_ARGUMENTS"
case "$1" in
    find-generic-password)
        [ -z "$FAKE_KEYCHAIN_LOCKED" ] || exit 36
        [ -f "$FAKE_KEYCHAIN" ] || exit 44
        case " $* " in *" -w "*) cat "$FAKE_KEYCHAIN" ;; esac ;;
    delete-generic-password) rm "$FAKE_KEYCHAIN" ;;
    default-keychain) echo '    "/login.keychain-db"' ;;
    -i)
        [ -z "$FAKE_KEYCHAIN_READ_ONLY" ] || exit 1
        sed 's/.* -X \\([0-9a-f]*\\) .*/\\1/' | python3 -I -c "import sys; print(bytes.fromhex(sys.stdin.read()).decode(), end=str())" >"$FAKE_KEYCHAIN" ;;
esac
"""


@unittest.skipIf(os.name == "nt", "the key is only made on the Mac")
class KeyTests(unittest.TestCase):
    PASSWORD = 'a $long "pass" word'

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        (self.folder / "bin").mkdir()
        for name, text in {"java": FAKE_JAVA, "keytool": FAKE_KEYTOOL, "security": FAKE_SECURITY, "uname": "#!/bin/sh\necho Darwin\n"}.items():
            (self.folder / "bin" / name).write_text(text)
            (self.folder / "bin" / name).chmod(0o755)
        self.key = self.folder / "keys" / "android-release.jks"
        self.keychain = self.folder / "keychain"
        self.pin = self.folder / "pin"

    def run_script(self, command, answers="", **changes):
        env = {
            **{name: value for name, value in os.environ.items() if not name.startswith("CRESO_ANDROID_")},
            "PATH": f"{self.folder / 'bin'}:{os.environ['PATH']}",
            "JAVA_HOME": str(self.folder),
            "CRESO_ANDROID_KEY_DIR": str(self.key.parent),
            "CRESO_ANDROID_PIN_FILE": str(self.pin),
            "FAKE_CERTIFICATE": PINNED,
            "FAKE_ARGUMENTS": str(self.folder / "arguments"),
            "FAKE_KEYCHAIN": str(self.keychain),
            "FAKE_KEYCHAIN_LOCKED": "",
            "FAKE_KEYCHAIN_READ_ONLY": "",
            **changes,
        }
        return subprocess.run([SCRIPTS / "android-release-key.sh", command], input=answers, env=env, capture_output=True, text=True)

    def create(self, **changes):
        return self.run_script("create", f"{self.PASSWORD}\n{self.PASSWORD}\n", **changes)

    def test_makes_the_key_once(self):
        result = self.create()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.keychain.read_text(), self.PASSWORD)
        self.assertEqual(self.pin.read_text().splitlines()[1:], [PINNED])
        self.assertNotIn(self.PASSWORD, (self.folder / "arguments").read_text() + result.stdout + result.stderr)
        again = self.create()
        self.assertEqual(again.returncode, 1)
        self.assertIn("already exists", again.stderr)
        self.assertEqual(self.key.read_text(), self.PASSWORD)

    def test_never_touches_the_password_of_another_key(self):
        self.keychain.write_text("old password")
        for changes, message in (({}, "already exists"), ({"FAKE_KEYCHAIN_LOCKED": "1"}, "could not look into the Keychain")):
            result = self.create(**changes)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(message, result.stderr)
            self.assertEqual(self.keychain.read_text(), "old password")
            self.assertFalse(self.key.exists())

    def test_keeps_no_key_whose_password_was_not_stored(self):
        result = self.create(FAKE_KEYCHAIN_READ_ONLY="1")
        self.assertIn("Nothing was kept", result.stderr)
        self.assertFalse(self.key.exists())

    def test_the_fingerprint_can_be_written_later(self):
        result = self.create(CRESO_ANDROID_PIN_FILE=str(self.folder / "missing" / "pin"))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("could not be written", result.stderr)
        self.assertEqual(self.run_script("pin").returncode, 0)
        self.assertEqual(self.pin.read_text().splitlines()[1:], [PINNED])
        other = self.run_script("pin", FAKE_CERTIFICATE=OTHER)
        self.assertIn("names another certificate", other.stderr)
        self.assertEqual(self.pin.read_text().splitlines()[1:], [PINNED])


@unittest.skipIf(os.name == "nt", "the key is only used on the Mac")
class SigningTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        for name, text in {"java": FAKE_JAVA, "keytool": FAKE_KEYTOOL, "jarsigner": FAKE_JARSIGNER}.items():
            self.write(f"jdk/bin/{name}", text).chmod(0o755)
        self.write("sdk/build-tools/36.0.0/lib/apksigner.jar", "")
        self.write("key.jks", "key")
        self.write("pin", f"# comment\n{PINNED}\n")
        self.apk = self.write("app-unsigned.apk", "app")
        self.signed = self.folder / "app.apk"
        self.bundle = self.write("app-unsigned.aab", "bundle")
        self.signed_bundle = self.folder / "app.aab"

    def write(self, path, text):
        file = self.folder / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)
        return file

    def sign_bundle(self, **changes):
        return self.sign(self.bundle, self.signed_bundle, **changes)

    def sign(self, source=None, target=None, **changes):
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
        command = [SCRIPTS / "android-release-key.sh", "sign", source or self.apk, target or self.signed]
        return subprocess.run(command, env=env, capture_output=True, text=True)

    def assert_refused(self, result, message):
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(message, result.stderr)
        self.assertEqual([path.name for path in self.folder.glob("app.a*")], [])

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

    def test_signs_the_bundle_for_google_play(self):
        result = self.sign_bundle()
        self.assertEqual(result.returncode, 0, result.stderr)
        digest = hashlib.sha256(b"bundle").hexdigest()
        self.assertEqual((self.folder / "app.aab.sha256").read_text().split(), [digest, "app.aab"])
        self.assertNotIn("right password", (self.folder / "arguments").read_text() + result.stdout + result.stderr)

    def test_a_bundle_needs_the_pinned_key_as_well(self):
        self.assert_refused(self.sign_bundle(FAKE_CERTIFICATE=OTHER), "not signed with the pinned certificate")
        self.assert_refused(self.sign_bundle(FAKE_CERTIFICATE=""), "but with: none")
        self.assert_refused(self.sign_bundle(CRESO_ANDROID_KEYSTORE_PASSWORD="wrong"), "could not sign")

    def test_an_apk_does_not_become_a_bundle(self):
        self.assert_refused(self.sign(self.apk, self.signed_bundle), "different kinds of files")
        self.assert_refused(self.sign(self.write("app.zip", "zip"), self.folder / "app.apk"), "expected an .apk or .aab")

    def test_refuses_to_sign_while_no_certificate_is_pinned(self):
        self.write("pin", "# nothing yet\n")
        self.assert_refused(self.sign(), "names no certificate yet")

    def test_refuses_without_the_key_or_its_password(self):
        self.assert_refused(self.sign(CRESO_ANDROID_KEYSTORE=str(self.folder / "gone.jks")), "no Android release key")
        self.assert_refused(self.sign(CRESO_ANDROID_KEYSTORE_PASSWORD=""), "PASSWORD is not set")
        self.assert_refused(self.sign(CRESO_ANDROID_KEYSTORE_PASSWORD="wrong"), "could not sign")


if __name__ == "__main__":
    unittest.main()
