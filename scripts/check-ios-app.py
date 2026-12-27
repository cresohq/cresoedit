#!/usr/bin/env python3
"""Checks a built iPhone app before it goes to Apple: what an upload needs, as far as it can be
seen without one. Run on a Mac with Xcode, by scripts/ios-release.sh.

    python3 -I scripts/check-ios-app.py <CresoEdit.app>
        Info.plist, export compliance, and the privacy manifest compared with the APIs that the
        binary really uses.
    python3 -I scripts/check-ios-app.py --signed <CresoEdit.app>
        The same, and that it is signed for App Store Connect. The team comes from CRESO_APPLE_TEAM.
"""

import importlib.util
import os
import plistlib
import re
import subprocess
import sys
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("mobile_release", SCRIPTS / "mobile-release.py")
mobile = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mobile)
Problem = mobile.Problem

BUNDLE_ID = "dev.creso.edit"
# https://developer.apple.com/news/upcoming-requirements/ (iOS 26 SDK since April 28, 2026).
OLDEST_SDK = 26
TEXTS = (
    "NSCameraUsageDescription", "NSLocalNetworkUsageDescription", "NSMicrophoneUsageDescription",
    "NSPhotoLibraryUsageDescription", "NSSpeechRecognitionUsageDescription",
)

# https://developer.apple.com/documentation/bundleresources/app-privacy-configuration/nsprivacyaccessedapitypes/nsprivacyaccessedapitype
# C functions, constants, and classes the binary imports, and Objective-C methods it calls. The
# getattrlist family is in two categories; it is reported as a timestamp, and disk space by its own calls.
REQUIRED_REASONS = {
    "NSPrivacyAccessedAPICategoryFileTimestamp": {
        "NSFileCreationDate", "NSFileModificationDate", "NSURLContentModificationDateKey", "NSURLCreationDateKey",
        "fileModificationDate", "getattrlist", "getattrlistbulk", "fgetattrlist", "getattrlistat",
        "stat", "fstat", "fstatat", "lstat",
    },
    "NSPrivacyAccessedAPICategorySystemBootTime": {"systemUptime", "mach_absolute_time"},
    "NSPrivacyAccessedAPICategoryDiskSpace": {
        "NSURLVolumeAvailableCapacityKey", "NSURLVolumeAvailableCapacityForImportantUsageKey",
        "NSURLVolumeAvailableCapacityForOpportunisticUsageKey", "NSURLVolumeTotalCapacityKey",
        "NSFileSystemFreeSize", "NSFileSystemSize", "statfs", "statvfs", "fstatfs", "fstatvfs",
    },
    "NSPrivacyAccessedAPICategoryActiveKeyboards": {"activeInputModes"},
    "NSPrivacyAccessedAPICategoryUserDefaults": {"NSUserDefaults"},
}


def used_names(imports, methods):
    """Plain names from `nm -u` (`_fstat`, `_OBJC_CLASS_$_NSUserDefaults`) and the method names of `otool`."""
    names = set()
    for line in imports.splitlines():
        symbol = line.strip()
        names.add(re.sub(r"^_(OBJC_CLASS_\$_)?", "", symbol).split("$", 1)[0])
    names.update(line.split()[-1] for line in methods.splitlines() if line.split())
    return names


def used_categories(names):
    """The categories of Apple's list that the app uses, each with the names that show it."""
    found = {category: sorted(apis & names) for category, apis in REQUIRED_REASONS.items()}
    return {category: apis for category, apis in found.items() if apis}


def check_privacy(manifest, used):
    if manifest.get("NSPrivacyTracking") is not False or manifest.get("NSPrivacyTrackingDomains"):
        raise Problem("the privacy manifest says that the app tracks its users")
    if manifest.get("NSPrivacyCollectedDataTypes") != []:
        raise Problem("the privacy manifest says that the app collects data")
    declared = {entry["NSPrivacyAccessedAPIType"]: entry["NSPrivacyAccessedAPITypeReasons"] for entry in manifest.get("NSPrivacyAccessedAPITypes", [])}
    for category, apis in used.items():
        if not declared.get(category):
            raise Problem(f"the app uses {', '.join(apis)}, but PrivacyInfo.xcprivacy gives no reason for {category}")
    for category in declared:
        if category not in used:
            raise Problem(f"PrivacyInfo.xcprivacy declares {category}, but the app does not use it")


def check_info(info, version):
    name, code = version
    found = (info.get("CFBundleIdentifier"), info.get("CFBundleShortVersionString"), info.get("CFBundleVersion"))
    if found != (BUNDLE_ID, name, str(code)):
        raise Problem(f"expected {BUNDLE_ID} {name} ({code}), the app is {found[0]} {found[1]} ({found[2]})")
    if info.get("ITSAppUsesNonExemptEncryption") is not False:
        raise Problem("Info.plist does not answer the question about encryption (ITSAppUsesNonExemptEncryption)")
    for key in TEXTS:
        if not str(info.get(key, "")).strip():
            raise Problem(f"Info.plist does not say why the app asks ({key})")
    sdk = re.fullmatch(r"iphoneos(\d+)\.\d+", info.get("DTSDKName", ""))
    if not sdk or int(sdk[1]) < OLDEST_SDK:
        raise Problem(f"Apple takes only apps built with the iOS {OLDEST_SDK} SDK or newer, not {info.get('DTSDKName')}: update Xcode")
    for key in ("UILaunchScreen", "UISupportedInterfaceOrientations"):
        if not info.get(key):
            raise Problem(f"Info.plist has no {key}")
    if not info.get("CFBundleIcons", {}).get("CFBundlePrimaryIcon", {}).get("CFBundleIconName"):
        raise Problem("the app has no icon")


def check_signature(entitlements, profile, authorities, team):
    if not authorities or not authorities[0].startswith(("Apple Distribution", "iPhone Distribution")):
        raise Problem("the app is not signed with a distribution certificate")
    expected = f"{team}.{BUNDLE_ID}"
    if entitlements.get("application-identifier") != expected:
        raise Problem("the signature does not name the app and the team (application-identifier)")
    if entitlements.get("get-task-allow"):
        raise Problem("the app is signed for development (get-task-allow)")
    if "ProvisionedDevices" in profile or profile.get("ProvisionsAllDevices"):
        raise Problem("the provisioning profile is not one for App Store Connect")
    if profile.get("Entitlements", {}).get("application-identifier") != expected:
        raise Problem("the provisioning profile belongs to another app or team")


def output(*command):
    result = subprocess.run(command, capture_output=True, check=False)
    if result.returncode != 0:
        # Not the tool's own words: those of codesign can name the owner of the certificate.
        raise Problem(f"{command[0]} could not read the app")
    return result.stdout, result.stderr


def read_plist(path):
    if not path.is_file():
        raise Problem(f"{path.name} is missing in the app")
    return plistlib.loads(path.read_bytes())


def check_app(app, signed):
    info = read_plist(app / "Info.plist")
    check_info(info, mobile.current_version())
    binary = app / info["CFBundleExecutable"]
    # Each would need its own privacy manifest and signature.
    extra = [path.name for folder in ("Frameworks", "PlugIns") if (app / folder).is_dir() for path in (app / folder).iterdir()]
    if extra:
        raise Problem(f"unexpected code inside the app: {', '.join(sorted(extra))}")
    if output("lipo", "-archs", str(binary))[0].split() != [b"arm64"]:
        raise Problem("the app is not built for arm64 alone")
    imports = output("nm", "-u", str(binary))[0].decode()
    methods = output("otool", "-v", "-s", "__TEXT", "__objc_methname", str(binary))[0].decode()
    used = used_categories(used_names(imports, methods))
    check_privacy(read_plist(app / "PrivacyInfo.xcprivacy"), used)
    for category, apis in used.items():
        print(f"{category}: {', '.join(apis)}")
    if signed:
        team = os.environ.get("CRESO_APPLE_TEAM")
        if not team:
            raise Problem("CRESO_APPLE_TEAM is not set")
        output("codesign", "--verify", "--strict", "--deep", str(app))
        entitlements = plistlib.loads(output("codesign", "-d", "--entitlements", "-", "--xml", str(app))[0])
        authorities = re.findall(r"^Authority=(.*)$", output("codesign", "-d", "--verbose=2", str(app))[1].decode(), re.MULTILINE)
        profile = plistlib.loads(output("security", "cms", "-D", "-i", str(app / "embedded.mobileprovision"))[0])
        check_signature(entitlements, profile, authorities, team)
    print(f"The {'signed ' if signed else ''}iPhone app {info['CFBundleShortVersionString']} ({info['CFBundleVersion']}) is complete.")


def main(arguments):
    match arguments:
        case ["--signed", app]:
            check_app(Path(app), signed=True)
        case [app] if not app.startswith("-"):
            check_app(Path(app), signed=False)
        case _:
            print(__doc__, file=sys.stderr)
            return 2
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except Problem as problem:
        print(f"ERROR: {problem}", file=sys.stderr)
        sys.exit(1)
