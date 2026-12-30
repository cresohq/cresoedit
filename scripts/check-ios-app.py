#!/usr/bin/env python3
"""Checks a built app for the iPhone and iPad before it goes to Apple: what an upload needs, as far as it can be
seen without one. Run on a Mac with Xcode, by scripts/ios-release.sh.

    python3 -I scripts/check-ios-app.py <CresoEdit.app>
        Info.plist, export compliance, the app group, and the privacy manifest compared with the APIs
        that the binary really uses, for the app and its extensions.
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
# It hands over what other apps share through the app group.
SHARE = "CresoEditShare.appex"
SHARE_ID = f"{BUNDLE_ID}.share"
# It decrypts notifications while the app is closed. The app leaves the keys in the app group.
NOTIFICATIONS = "CresoNotifications.appex"
NOTIFICATIONS_ID = f"{BUNDLE_ID}.notifications"
# It draws a Live call on the lock screen, from what the app tells the system.
CALL = "CresoEditCall.appex"
CALL_ID = f"{BUNDLE_ID}.call"
APP_GROUP = f"group.{BUNDLE_ID}"
# https://developer.apple.com/news/upcoming-requirements/ (iOS 26 SDK since April 28, 2026).
OLDEST_SDK = 26
TEXTS = (
    "NSCameraUsageDescription", "NSLocalNetworkUsageDescription", "NSMicrophoneUsageDescription",
    "NSPhotoLibraryUsageDescription", "NSSpeechRecognitionUsageDescription",
)

TABLET_ORIENTATIONS = {
    f"UIInterfaceOrientation{name}" for name in ("Portrait", "PortraitUpsideDown", "LandscapeLeft", "LandscapeRight")
}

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


def check_identity(info, bundle_id, version):
    """What the app and its extensions have in common."""
    name, code = version
    found = (info.get("CFBundleIdentifier"), info.get("CFBundleShortVersionString"), info.get("CFBundleVersion"))
    if found != (bundle_id, name, str(code)):
        raise Problem(f"expected {bundle_id} {name} ({code}), found {found[0]} {found[1]} ({found[2]})")
    sdk = re.fullmatch(r"iphoneos(\d+)\.\d+", info.get("DTSDKName", ""))
    if not sdk or int(sdk[1]) < OLDEST_SDK:
        raise Problem(f"Apple takes only apps built with the iOS {OLDEST_SDK} SDK or newer, not {info.get('DTSDKName')}: update Xcode")
    if info.get("UIDeviceFamily") != [1, 2]:
        raise Problem(f"{bundle_id} is not built for the iPhone and the iPad (TARGETED_DEVICE_FAMILY)")


def check_group(info):
    bundle_id = info["CFBundleIdentifier"]
    if info.get("CresoAppGroup") != APP_GROUP:
        raise Problem(f"Info.plist of {bundle_id} does not name the app group {APP_GROUP} (CresoAppGroup)")


def check_info(info, version):
    check_identity(info, BUNDLE_ID, version)
    check_group(info)
    if info.get("ITSAppUsesNonExemptEncryption") is not False:
        raise Problem("Info.plist does not answer the question about encryption (ITSAppUsesNonExemptEncryption)")
    for key in TEXTS:
        if not str(info.get(key, "")).strip():
            raise Problem(f"Info.plist does not say why the app asks ({key})")
    for key in ("UILaunchScreen", "UISupportedInterfaceOrientations"):
        if not info.get(key):
            raise Problem(f"Info.plist has no {key}")
    if not TABLET_ORIENTATIONS <= set(info.get("UISupportedInterfaceOrientations~ipad", [])) or info.get("UIRequiresFullScreen"):
        raise Problem("an iPad app that shares the screen with others has to turn every way (UISupportedInterfaceOrientations~ipad)")
    for icons, device in (("CFBundleIcons", "iPhone"), ("CFBundleIcons~ipad", "iPad")):
        if not info.get(icons, {}).get("CFBundlePrimaryIcon", {}).get("CFBundleIconName"):
            raise Problem(f"the app has no icon for the {device}")
    if info.get("NSSupportsLiveActivities") is not True:
        raise Problem("the app cannot show a call on the lock screen (NSSupportsLiveActivities)")


def check_notifications_info(info, app, version):
    check_identity(info, NOTIFICATIONS_ID, version)
    check_group(info)
    if info.get("NSExtension", {}).get("NSExtensionPointIdentifier") != "com.apple.usernotifications.service":
        raise Problem("the extension is none for notifications")


def check_opens_app(info, app):
    schemes = [scheme for kind in app.get("CFBundleURLTypes", []) for scheme in kind.get("CFBundleURLSchemes", [])]
    if not info.get("CresoAppScheme") or info["CresoAppScheme"] not in schemes:
        raise Problem(f"{info['CFBundleIdentifier']} cannot open the app: its CresoAppScheme is no URL scheme of the app")


def check_call_info(info, app, version):
    check_identity(info, CALL_ID, version)
    if info.get("NSExtension", {}).get("NSExtensionPointIdentifier") != "com.apple.widgetkit-extension":
        raise Problem("the extension for calls is no widget")
    check_opens_app(info, app)


def check_share_info(info, app, version):
    check_identity(info, SHARE_ID, version)
    check_group(info)
    extension = info.get("NSExtension", {})
    if extension.get("NSExtensionPointIdentifier") != "com.apple.share-services":
        raise Problem("the extension is none for the share sheet")
    # Apple refuses an extension that is in every share sheet.
    if not isinstance(extension.get("NSExtensionAttributes", {}).get("NSExtensionActivationRule"), dict):
        raise Problem("the share extension does not say what it takes (NSExtensionActivationRule)")
    check_opens_app(info, app)


def check_rights(entitlements, bundle_id):
    """
    The app and its extensions share the app group, and nothing else: the access tokens are in the Keychain of the
    app. The extension for calls has nothing.
    """
    groups = entitlements.get("com.apple.security.application-groups", [])
    if bundle_id == CALL_ID:
        if groups:
            raise Problem(f"{bundle_id} needs no app group")
    elif groups != [APP_GROUP]:
        raise Problem(f"the signature of {bundle_id} does not name the app group {APP_GROUP} alone")
    own = entitlements.get("application-identifier")
    if any(group != own for group in entitlements.get("keychain-access-groups", [])):
        raise Problem(f"{bundle_id} shares its Keychain (keychain-access-groups)")
    if bundle_id == BUNDLE_ID and not entitlements.get("aps-environment"):
        raise Problem("the app may not get notifications (aps-environment)")


def check_signature(entitlements, profile, authorities, team, bundle_id=BUNDLE_ID):
    if not authorities or not authorities[0].startswith(("Apple Distribution", "iPhone Distribution")):
        raise Problem(f"{bundle_id} is not signed with a distribution certificate")
    expected = f"{team}.{bundle_id}"
    if entitlements.get("application-identifier") != expected:
        raise Problem(f"the signature does not name {bundle_id} and the team (application-identifier)")
    if entitlements.get("get-task-allow"):
        raise Problem(f"{bundle_id} is signed for development (get-task-allow)")
    if "ProvisionedDevices" in profile or profile.get("ProvisionsAllDevices"):
        raise Problem("the provisioning profile is not one for App Store Connect")
    if profile.get("Entitlements", {}).get("application-identifier") != expected:
        raise Problem("the provisioning profile belongs to another app or team")
    if bundle_id == BUNDLE_ID and entitlements.get("aps-environment") != "production":
        raise Problem("the app gets no notifications through the App Store (aps-environment): docs/releasing.md, \"The Apple account\"")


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


def inside(folder):
    """Code in `folder` that is signed on its own."""
    return sorted(path.name for name in ("Frameworks", "PlugIns") if (folder / name).is_dir() for path in (folder / name).iterdir())


def check_bundle(folder, info, team):
    """The binary, the privacy manifest, and the signature of the app or of an extension."""
    bundle_id = info["CFBundleIdentifier"]
    binary = folder / info["CFBundleExecutable"]
    if output("lipo", "-archs", str(binary))[0].split() != [b"arm64"]:
        raise Problem(f"{bundle_id} is not built for arm64 alone")
    imports = output("nm", "-u", str(binary))[0].decode()
    methods = output("otool", "-v", "-s", "__TEXT", "__objc_methname", str(binary))[0].decode()
    used = used_categories(used_names(imports, methods))
    check_privacy(read_plist(folder / "PrivacyInfo.xcprivacy"), used)
    for category, apis in used.items():
        print(f"{bundle_id}: {category}: {', '.join(apis)}")
    entitlements = plistlib.loads(output("codesign", "-d", "--entitlements", "-", "--xml", str(folder))[0] or plistlib.dumps({}))
    check_rights(entitlements, bundle_id)
    if team:
        authorities = re.findall(r"^Authority=(.*)$", output("codesign", "-d", "--verbose=2", str(folder))[1].decode(), re.MULTILINE)
        profile = plistlib.loads(output("security", "cms", "-D", "-i", str(folder / "embedded.mobileprovision"))[0])
        check_signature(entitlements, profile, authorities, team, bundle_id)


def check_app(app, signed):
    version = mobile.current_version()
    info = read_plist(app / "Info.plist")
    check_info(info, version)
    checks = {CALL: check_call_info, SHARE: check_share_info, NOTIFICATIONS: check_notifications_info}
    extensions = {name: app / "PlugIns" / name for name in checks}
    if inside(app) != sorted(extensions):
        raise Problem(f"expected only {', '.join(sorted(extensions))} inside the app, found: {', '.join(inside(app)) or 'nothing'}")
    infos = {name: read_plist(folder / "Info.plist") for name, folder in extensions.items()}
    for name, folder in extensions.items():
        checks[name](infos[name], info, version)
        if inside(folder):
            raise Problem(f"unexpected code inside {name}: {', '.join(inside(folder))}")
    team = None
    if signed:
        team = os.environ.get("CRESO_APPLE_TEAM")
        if not team:
            raise Problem("CRESO_APPLE_TEAM is not set")
        output("codesign", "--verify", "--strict", "--deep", str(app))
    check_bundle(app, info, team)
    for name, folder in extensions.items():
        check_bundle(folder, infos[name], team)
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
