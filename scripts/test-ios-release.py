#!/usr/bin/env python3
"""Tests for building, checking, and uploading the iPhone app. Run with python3 -I.

Xcode, altool, and the signing tools are stand-ins, so nothing is built, signed, or sent to Apple.
"""

import importlib.util
import os
import plistlib
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
ROOT = SCRIPTS.parent
STORE = ROOT / "mobile" / "store"
spec = importlib.util.spec_from_file_location("check_ios_app", SCRIPTS / "check-ios-app.py")
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)

VERSION, CODE = check.mobile.current_version()
TIMESTAMPS = "NSPrivacyAccessedAPICategoryFileTimestamp"
BOOT_TIME = "NSPrivacyAccessedAPICategorySystemBootTime"
KEY_ID, ISSUER, TEAM = "KEY4567890", "12345678-abcd-abcd-abcd-1234567890ab", "TEAM567890"
OWNER = "Jane Example"
GROUP = "group.dev.creso.edit"


def info(**changes):
    source = plistlib.loads((ROOT / "mobile/iosApp/Info.plist").read_bytes())
    built = {
        "CFBundleExecutable": "CresoEdit", "CFBundleIdentifier": "dev.creso.edit",
        "CFBundleShortVersionString": VERSION, "CFBundleVersion": str(CODE), "DTSDKName": "iphoneos27.3",
        "CFBundleIcons": {"CFBundlePrimaryIcon": {"CFBundleIconName": "AppIcon"}},
        "CFBundleIcons~ipad": {"CFBundlePrimaryIcon": {"CFBundleIconName": "AppIcon"}}, "UIDeviceFamily": [1, 2],
        "CresoAppGroup": GROUP, "CFBundleURLTypes": [{"CFBundleURLSchemes": ["dev.creso.edit"]}],
    }
    return {key: value for key, value in {**source, **built, **changes}.items() if value is not None}


def extension_info(name, **changes):
    source = plistlib.loads((ROOT / f"mobile/iosApp/{name}-Info.plist").read_bytes())
    built = {
        "CFBundleExecutable": "CresoNotifications" if name == "Notifications" else f"CresoEdit{name}", "CFBundleIdentifier": f"dev.creso.edit.{name.lower()}",
        "CFBundleShortVersionString": VERSION, "CFBundleVersion": str(CODE), "DTSDKName": "iphoneos27.3",
        "UIDeviceFamily": [1, 2], **({"CresoAppScheme": "dev.creso.edit"} if name != "Notifications" else {}),
        **({"CresoAppGroup": GROUP} if name != "Call" else {}),
    }
    return {key: value for key, value in {**source, **built, **changes}.items() if value is not None}


def manifest(*categories, **changes):
    entries = [{"NSPrivacyAccessedAPIType": category, "NSPrivacyAccessedAPITypeReasons": ["C617.1"]} for category in categories]
    return {
        "NSPrivacyTracking": False, "NSPrivacyTrackingDomains": [], "NSPrivacyCollectedDataTypes": [],
        "NSPrivacyAccessedAPITypes": entries, **changes,
    }


class AppCheckTests(unittest.TestCase):
    def refuses(self, message, function, *arguments):
        with self.assertRaisesRegex(check.Problem, message):
            function(*arguments)

    def test_finds_the_apis_that_need_a_reason(self):
        imports = "_fstat\n_stat$INODE64\n_open\n_OBJC_CLASS_$_NSUserDefaults\n_clock_gettime\n"
        methods = "app:\nContents of (__TEXT,__objc_methname) section\n0000000101b89e50  systemUptime\n0000000101b89e60  statistics\n"
        self.assertEqual(
            check.used_categories(check.used_names(imports, methods)),
            {TIMESTAMPS: ["fstat", "stat"], BOOT_TIME: ["systemUptime"], "NSPrivacyAccessedAPICategoryUserDefaults": ["NSUserDefaults"]},
        )

    def test_the_manifest_says_what_the_app_uses(self):
        used = {TIMESTAMPS: ["stat"]}
        check.check_privacy(manifest(TIMESTAMPS), used)
        self.refuses("uses stat, but", check.check_privacy, manifest(), used)
        self.refuses("does not use it", check.check_privacy, manifest(TIMESTAMPS, BOOT_TIME), used)
        self.refuses("tracks", check.check_privacy, manifest(TIMESTAMPS, NSPrivacyTracking=True), used)
        self.refuses("collects data", check.check_privacy, manifest(TIMESTAMPS, NSPrivacyCollectedDataTypes=[{}]), used)

    def test_the_manifests_in_the_repository_are_readable(self):
        for target, used in (("CresoEdit", {TIMESTAMPS: ["stat"]}), ("CresoEditShare", {}), ("Notifications", {}), ("CresoEditCall", {})):
            with self.subTest(target=target):
                check.check_privacy(plistlib.loads((ROOT / f"mobile/iosApp/{target}/PrivacyInfo.xcprivacy").read_bytes()), used)

    def test_info_plist_is_ready_for_an_upload(self):
        version = (VERSION, CODE)
        check.check_info(info(), version)
        for changes, message in (
            ({"CFBundleVersion": "999"}, "expected dev.creso.edit"),
            ({"CFBundleIdentifier": "dev.creso.edit.debug"}, "expected dev.creso.edit"),
            ({"ITSAppUsesNonExemptEncryption": None}, "encryption"),
            ({"NSCameraUsageDescription": " "}, "NSCameraUsageDescription"),
            ({"DTSDKName": "iphoneos18.5"}, "update Xcode"),
            ({"DTSDKName": "iphonesimulator27.3"}, "update Xcode"),
            ({"CFBundleIcons": None}, "no icon for the iPhone"),
            ({"CFBundleIcons~ipad": None}, "no icon for the iPad"),
            ({"UIDeviceFamily": [1]}, "TARGETED_DEVICE_FAMILY"),
            ({"UISupportedInterfaceOrientations~ipad": None}, "turn every way"),
            ({"UISupportedInterfaceOrientations~ipad": ["UIInterfaceOrientationPortrait"]}, "turn every way"),
            ({"UIRequiresFullScreen": True}, "turn every way"),
            ({"CresoAppGroup": "group.dev.creso.edit.debug"}, "app group"),
            ({"NSSupportsLiveActivities": None}, "lock screen"),
        ):
            with self.subTest(changes=changes):
                self.refuses(message, check.check_info, info(**changes), version)

    def test_the_share_extension_is_for_the_share_sheet_and_opens_the_app(self):
        version = (VERSION, CODE)
        check.check_share_info(extension_info("Share"), info(), version)
        point = {"NSExtensionPointIdentifier": "com.apple.share-services"}
        for changes, message in (
            ({"CFBundleVersion": "999"}, "expected dev.creso.edit.share"),
            ({"CresoAppGroup": None}, "app group"),
            ({"UIDeviceFamily": [1]}, "TARGETED_DEVICE_FAMILY"),
            ({"NSExtension": {}}, "none for the share sheet"),
            ({"NSExtension": {**point, "NSExtensionAttributes": {"NSExtensionActivationRule": "TRUEPREDICATE"}}}, "what it takes"),
            ({"CresoAppScheme": "dev.creso.edit.debug"}, "cannot open the app"),
        ):
            with self.subTest(changes=changes):
                self.refuses(message, check.check_share_info, extension_info("Share", **changes), info(), version)

    def test_the_display_of_a_call_is_a_widget_and_opens_the_app(self):
        version = (VERSION, CODE)
        check.check_call_info(extension_info("Call"), info(), version)
        for changes, message in (
            ({"CFBundleIdentifier": "dev.creso.edit.share"}, "expected dev.creso.edit.call"),
            ({"NSExtension": {"NSExtensionPointIdentifier": "com.apple.share-services"}}, "no widget"),
            ({"CresoAppScheme": None}, "cannot open the app"),
        ):
            with self.subTest(changes=changes):
                self.refuses(message, check.check_call_info, extension_info("Call", **changes), info(), version)

    def test_the_other_extension_is_for_notifications(self):
        version = (VERSION, CODE)
        check.check_notifications_info(extension_info("Notifications"), info(), version)
        for changes, message in (
            ({"CFBundleIdentifier": "dev.creso.edit"}, "expected dev.creso.edit.notifications"),
            ({"CFBundleVersion": "999"}, "expected dev.creso.edit.notifications"),
            ({"UIDeviceFamily": [1]}, "TARGETED_DEVICE_FAMILY"),
            ({"CresoAppGroup": "group.other"}, "app group"),
            ({"NSExtension": extension_info("Share")["NSExtension"]}, "none for notifications"),
        ):
            with self.subTest(changes=changes):
                self.refuses(message, check.check_notifications_info, extension_info("Notifications", **changes), info(), version)

    def test_an_extension_shares_the_app_group_but_not_the_keychain(self):
        right = {"com.apple.security.application-groups": [GROUP]}
        own = f"{TEAM}.dev.creso.edit"
        check.check_rights(right, "app")
        check.check_rights({**right, "application-identifier": own, "keychain-access-groups": [own]}, "app")
        self.refuses("app group", check.check_rights, {}, "app")
        self.refuses("app group", check.check_rights, {"com.apple.security.application-groups": [GROUP, "group.other"]}, "app")
        shared = {**right, "application-identifier": f"{own}.share", "keychain-access-groups": [own]}
        self.refuses("Keychain", check.check_rights, shared, "extension")
        check.check_rights({**right, "aps-environment": "development"}, "dev.creso.edit")
        self.refuses("may not get notifications", check.check_rights, right, "dev.creso.edit")
        check.check_rights({}, check.CALL_ID)
        self.refuses("needs no app group", check.check_rights, right, check.CALL_ID)

    def test_only_a_store_signature_is_accepted(self):
        rights = {"application-identifier": f"{TEAM}.dev.creso.edit", "get-task-allow": False, "aps-environment": "production"}
        profile = {"Entitlements": rights}
        store = [f"Apple Distribution: {OWNER} ({TEAM})"]
        check.check_signature(rights, profile, store, TEAM)
        for arguments, message in (
            ((rights, profile, [], TEAM), "distribution certificate"),
            ((rights, profile, ["Apple Development: x"], TEAM), "distribution certificate"),
            (({}, profile, store, TEAM), "application-identifier"),
            (({**rights, "get-task-allow": True}, profile, store, TEAM), "for development"),
            ((rights, {**profile, "ProvisionedDevices": ["phone"]}, store, TEAM), "not one for App Store Connect"),
            ((rights, {}, store, TEAM), "another app or team"),
            (({**rights, "aps-environment": "development"}, profile, store, TEAM), "through the App Store"),
        ):
            with self.subTest(message=message):
                self.refuses(message, check.check_signature, *arguments)


class StoreTextTests(unittest.TestCase):
    """https://developer.apple.com/help/app-store-connect/reference/app-information/platform-version-information"""

    LIMITS = {
        "name": 30, "subtitle": 30, "promotional_text": 170, "description": 4000, "keywords": 100,
        "review_notes": 4000, "support_url": 255, "marketing_url": 255, "privacy_url": 255, "copyright": 100,
    }

    def text(self, name):
        return (STORE / "en-US" / f"{name}.txt").read_text(encoding="utf-8").strip()

    def test_every_text_fits(self):
        self.assertEqual({path.stem for path in (STORE / "en-US").glob("*.txt")}, set(self.LIMITS))
        for name, limit in self.LIMITS.items():
            with self.subTest(name=name):
                self.assertTrue(0 < len(self.text(name).encode()) <= limit, len(self.text(name).encode()))

    def test_the_listing_says_where_the_source_code_is(self):
        # A condition of mobile/LICENSE for app stores.
        self.assertIn("https://github.com/cresohq/cresoedit", self.text("description"))

    def test_the_addresses_are_complete(self):
        for name in ("support_url", "marketing_url", "privacy_url"):
            self.assertRegex(self.text(name), r"^https://\S+$")




def signed_as(bundle_id):
    notified = {"aps-environment": "production"} if bundle_id == "dev.creso.edit" else {}
    group = {} if bundle_id == "dev.creso.edit.call" else {"com.apple.security.application-groups": [GROUP]}
    return {"application-identifier": f"{TEAM}.{bundle_id}", **group, **notified}


BUNDLES = {
    "CresoEditCall.appex": "dev.creso.edit.call", "CresoEditShare.appex": "dev.creso.edit.share",
    "CresoNotifications.appex": "dev.creso.edit.notifications",
}
RIGHTS = {name: plistlib.dumps(signed_as(name)).decode() for name in ("dev.creso.edit", *BUNDLES.values())}
PROFILES = {name: plistlib.dumps({"Entitlements": signed_as(name)}).decode() for name in RIGHTS}

# Every stand-in is this program under another name. It notes its arguments, so a test sees who got
# the credentials, and prints what the real one would print about the account.
TOOL = f'''#!{sys.executable} -IS
import os, sys
name, arguments = sys.argv[0].rsplit("/", 1)[1], sys.argv[1:]
with open(os.environ["FAKE_CALLS"], "a") as calls:
    print(name, *arguments, file=calls)
after = lambda option: arguments[arguments.index(option) + 1]
fails = os.environ.get("FAKE_FAILURE", "")
bundle = next((id for name, id in {BUNDLES}.items() if arguments and name in arguments[-1]), "dev.creso.edit")
# Loading these takes longer than everything else here, and most calls do not need them.
if name in ("plutil", "ditto") or name == "xcodebuild" and arguments[0] != "-version":
    import plistlib, zipfile
    from pathlib import Path
if name == "uname":
    print("Darwin")
elif name == "xcodebuild" and arguments[0] == "archive":
    if fails == "archive":
        sys.exit("e: file.kt: error: broken")
    app = Path(after("-archivePath")) / "Products/Applications/CresoEdit.app"
    source = Path(os.environ["FAKE_APP"])
    for file in source.rglob("*.*"):
        if file.is_file():
            (app / file.relative_to(source)).parent.mkdir(parents=True, exist_ok=True)
            (app / file.relative_to(source)).write_bytes(file.read_bytes())
elif name == "xcodebuild" and arguments[0] == "-exportArchive":
    print("Signing with Apple Distribution: {OWNER} ({TEAM}), key", after("-authenticationKeyID"))
    if fails == "export":
        sys.exit('error: exportArchive Team "{OWNER}" ({TEAM}) does not have permission, key {KEY_ID} of {ISSUER}')
    options = plistlib.loads(Path(after("-exportOptionsPlist")).read_bytes())
    assert options["teamID"] == "{TEAM}" and options["destination"] == "export", options
    folder = Path(after("-exportPath"))
    folder.mkdir(parents=True)
    with zipfile.ZipFile(folder / "CresoEdit.ipa", "w") as ipa:
        app = Path(after("-archivePath")) / "Products/Applications/CresoEdit.app"
        for file in app.rglob("*"):
            ipa.write(file, f"Payload/CresoEdit.app/{{file.relative_to(app)}}")
elif name == "xcrun":
    print("Uploading for {OWNER}")
    if fails == "altool":
        print("ERROR ITMS-90000: refused for {OWNER} ({TEAM})")
    elif "--upload-app" in arguments:
        print("ERROR: [ContentDelivery.Uploader] Failed to create URL for 'CDUploaderStateInfoResumeFilePath'.")
        print("UPLOAD SUCCEEDED with no errors")
    elif "--validate-app" in arguments:
        print("VERIFY SUCCEEDED with no errors")
elif name == "plutil":
    print(plistlib.loads(Path(arguments[-1]).read_bytes())[after("-extract")])
elif name == "ditto":
    zipfile.ZipFile(arguments[-2]).extractall(arguments[-1])
elif name == "lipo":
    print("arm64")
elif name == "nm":
    print("_stat" if bundle == "dev.creso.edit" else "_open")
elif name == "codesign" and "--force" in arguments:
    rights = open(after("--entitlements")).read() if "--entitlements" in arguments else ""
    # The extension for calls has no rights.
    assert after("--sign") == "-" and ("<string>{GROUP}</string>" in rights) == (bundle != "dev.creso.edit.call"), rights
    # Only the app registers for notifications.
    assert ("aps-environment" in rights) == (bundle == "dev.creso.edit"), rights
elif name == "codesign" and "--entitlements" in arguments:
    print({RIGHTS}[bundle])
elif name == "codesign" and "-d" in arguments:
    print("Authority=Apple Distribution: {OWNER} ({TEAM})", file=sys.stderr)
elif name == "security":
    print({PROFILES}[bundle])
'''


@unittest.skipIf(os.name == "nt", "the iPhone app is only built on the Mac")
class ReleaseScriptTests(unittest.TestCase):
    TOOLS = ("xcodebuild", "xcrun", "plutil", "ditto", "lipo", "nm", "otool", "codesign", "security")

    @classmethod
    def setUpClass(cls):
        # One file for all tests: macOS scans every new program before its first start.
        folder = tempfile.TemporaryDirectory()
        cls.addClassCleanup(folder.cleanup)
        cls.bin = Path(folder.name)
        (cls.bin / "uname").write_text(TOOL)
        (cls.bin / "uname").chmod(0o755)
        for tool in cls.TOOLS:
            (cls.bin / tool).symlink_to("uname")

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.repo = self.folder / "repo"
        for file in ("scripts/ios-release.sh", "scripts/check-ios-app.py", "scripts/mobile-release.py", "scripts/modern-python.sh",
                     "mobile/androidApp/build.gradle.kts", "mobile/iosApp/Config.xcconfig", "mobile/iosApp/AppGroup.entitlements",
                     "mobile/iosApp/CresoEdit.entitlements"):
            (self.repo / file).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(ROOT / file, self.repo / file)
        self.releases = self.repo / "mobile/iosApp/releases.txt"
        self.releases.write_text("# none\n")
        (self.repo / ".gitignore").write_text("/target\n__pycache__/\n")
        self.git("init", "-q", "-b", "main")
        self.git("add", "-A")
        self.git("commit", "-qm", "release")
        subprocess.run(["git", "init", "-q", "--bare", str(self.folder / "origin")], check=True)
        self.git("remote", "add", "origin", str(self.folder / "origin"))

        app = self.folder / "app"
        bundles = [(app, info(), manifest(TIMESTAMPS))]
        for bundle, name in zip(BUNDLES, ("Call", "Share", "Notifications"), strict=True):
            bundles.append((app / "PlugIns" / bundle, extension_info(name), manifest()))
        for folder, plist, privacy in bundles:
            folder.mkdir(parents=True, exist_ok=True)
            (folder / "Info.plist").write_bytes(plistlib.dumps(plist))
            (folder / "PrivacyInfo.xcprivacy").write_bytes(plistlib.dumps(privacy))
        self.calls = self.folder / "calls"
        self.calls.touch()
        self.apple = self.folder / "apple"
        self.ipa = self.folder / f"out/CresoEdit-{VERSION}-ios.ipa"

    def git(self, *arguments):
        identity = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"]
        subprocess.run(["git", *identity, *arguments], cwd=self.repo, check=True, capture_output=True)

    def run_script(self, *arguments, answers="", **changes):
        env = {
            **os.environ,
            "PATH": f"{self.bin}:{os.environ['PATH']}",
            "CRESO_APPLE_DIR": str(self.apple),
            "CRESO_IOS_OUT": str(self.ipa.parent),
            "FAKE_CALLS": str(self.calls),
            "FAKE_APP": str(self.folder / "app"),
            "GITHUB_ACTIONS": "true",
            **changes,
        }
        command = [self.repo / "scripts/ios-release.sh", *arguments]
        result = subprocess.run(command, input=answers, env=env, capture_output=True, text=True)
        if env["GITHUB_ACTIONS"]:
            # The log of a workflow is public.
            for private in (KEY_ID, ISSUER, TEAM, OWNER):
                self.assertNotIn(private, result.stdout + result.stderr)
        return result

    def store_credentials(self):
        self.apple.mkdir()
        (self.apple / f"AuthKey_{KEY_ID}.p8").write_text("-----BEGIN PRIVATE KEY-----\n")
        (self.apple / "issuer-id").write_text(f"{ISSUER}\n")
        (self.apple / "team-id").write_text(f"{TEAM}\n")

    def built(self):
        self.store_credentials()
        result = self.run_script("build")
        self.assertEqual(result.returncode, 0, result.stderr)
        return result

    def test_says_everything_that_is_missing_before_the_build(self):
        for command in ("credentials", "build"):
            result = self.run_script(command)
            self.assertEqual(result.returncode, 3)
            for missing in ("API key", "issuer ID", "team ID"):
                self.assertIn(missing, result.stderr)
        self.assertNotIn("archive", self.calls.read_text())
        self.store_credentials()
        self.assertEqual(self.run_script("credentials").returncode, 0)
        (self.apple / "AuthKey_OLD4567890.p8").touch()
        self.assertIn("a single API key", self.run_script("credentials").stderr)

    def test_setup_stores_the_credentials_for_this_user_only(self):
        key = self.folder / f"AuthKey_{KEY_ID}.p8"
        key.write_text("-----BEGIN PRIVATE KEY-----\n")
        result = self.run_script("setup", str(key), answers=f"{ISSUER}\n{TEAM}\n")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual({path.stat().st_mode & 0o077 for path in [self.apple, *self.apple.iterdir()]}, {0})
        self.assertEqual(self.run_script("credentials").returncode, 0)

    def test_builds_without_and_signs_with_the_credentials(self):
        self.built()
        self.assertTrue(self.ipa.is_file())
        calls = self.calls.read_text()
        archive, export = [line for line in calls.splitlines() if line.startswith("xcodebuild ") and "-version" not in line]
        self.assertIn("CODE_SIGNING_ALLOWED=NO", archive)
        # Exporting keeps the rights only when a signature names them; the extensions come before the app around them.
        for extension in BUNDLES:
            self.assertLess(calls.index(f"{extension}\n", calls.index("codesign --force")), calls.index("CresoEdit.app\n"))
        self.assertLess(calls.index("CresoEdit.app\n"), calls.index("-exportArchive"))
        self.assertNotIn(KEY_ID, archive)
        self.assertIn(KEY_ID, export)
        self.assertNotIn("altool", self.calls.read_text())
        self.assertEqual([path.name for path in (self.repo / "target/ios-release").glob("export*")], ["export.log"])

    def test_an_app_without_its_extensions_or_with_other_code_is_refused(self):
        plugins = self.folder / "app/PlugIns"
        (plugins / "Other.appex").mkdir()
        (plugins / "Other.appex/Info.plist").write_bytes(b"")
        self.assertIn("found: CresoEditCall.appex, CresoEditShare.appex, CresoNotifications.appex, Other.appex", self.run_script("build", "--unsigned").stderr)
        shutil.rmtree(plugins)
        self.assertNotEqual(self.run_script("build", "--unsigned").returncode, 0)

    def test_an_unsigned_build_needs_no_credentials(self):
        result = self.run_script("build", "--unsigned")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(self.ipa.exists())

    def test_a_failed_build_or_signature_leaves_no_app(self):
        self.built()
        for step, message in (("archive", "could not build"), ("export", "could not sign")):
            self.ipa.touch()
            result = self.run_script("build", FAKE_FAILURE=step)
            self.assertEqual(result.returncode, 1)
            self.assertIn(message, result.stderr)
        self.assertIn("export.log", result.stderr)
        self.assertIn("does not have permission", self.run_script("build", FAKE_FAILURE="export", GITHUB_ACTIONS="").stderr)
        self.assertFalse(self.ipa.exists())

    def test_uploads_only_what_was_built_from_the_pushed_tag(self):
        self.built()
        upload = lambda **changes: self.run_script("upload", str(self.ipa), **changes)
        self.assertIn("GitHub has no tag", upload().stderr)
        self.git("commit", "-q", "--allow-empty", "-m", "later")
        self.git("tag", "-a", f"mobile-v{VERSION}", "-m", "later")
        self.git("push", "-q", "origin", f"mobile-v{VERSION}")
        self.assertIn("Build it from the tag", upload().stderr)
        self.assertNotIn("altool", self.calls.read_text())

        self.run_script("build")
        self.assertIn("could not upload", upload(FAKE_FAILURE="altool").stderr)
        self.assertEqual(self.releases.read_text(), "# none\n")
        result = upload()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.releases.read_text(), f"# none\n{VERSION}\n")
        self.assertEqual(upload().returncode, 0)
        self.assertEqual(self.releases.read_text(), f"# none\n{VERSION}\n")

    def test_changed_sources_are_never_uploaded(self):
        (self.repo / "mobile/new.kt").touch()
        self.built()
        self.git("tag", f"mobile-v{VERSION}")
        self.git("push", "-q", "origin", f"mobile-v{VERSION}")
        self.assertIn("with-changes", self.run_script("upload", str(self.ipa)).stderr)

    def test_validating_uploads_nothing(self):
        self.built()
        result = self.run_script("validate", str(self.ipa))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("--validate-app", self.calls.read_text())
        self.assertNotIn("--upload-app", self.calls.read_text())
        self.assertIn("Apple found problems", self.run_script("validate", str(self.ipa), FAKE_FAILURE="altool").stderr)


if __name__ == "__main__":
    unittest.main()
