#!/usr/bin/env python3
"""Checks for the releases of the phone app (mobile/), which have their own version and tags.

    python3 -I scripts/mobile-release.py state
        Whether the app changed since its last release, whether that one was finished, and what is
        missing for a new one. Asks GitHub through `gh`.
    python3 -I scripts/mobile-release.py check
        Whether Android and iPhone have the same version (part of check.sh).
    python3 -I scripts/mobile-release.py check-release mobile-v1.2.0
        Whether this tag may be released: it matches the app's version, and the version code is
        higher than in every earlier release (Android refuses the update otherwise).
    python3 -I scripts/mobile-release.py keep-latest
        Makes sure that GitHub's "latest" release is one of the desktop app. The Linux updater and
        the website read it. Needs GH_TOKEN; run by the Phone App Release workflow.

See "Phone app releases" in docs/releasing.md.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REPO = "cresohq/cresoedit"
GRADLE = "mobile/androidApp/build.gradle.kts"
XCCONFIG = "mobile/iosApp/Config.xcconfig"
TAG = re.compile(r"mobile-v(\d+)\.(\d+)\.(\d+)")
DESKTOP_TAG = re.compile(r"v(\d+)\.(\d+)\.(\d+)")
# The versions that were sent to Apple. Until the first one, nobody has the iPhone app.
IPHONE_RELEASES = "mobile/iosApp/releases.txt"
# Texts from outside mobile/ that the app shows (mobile/shared/build.gradle.kts).
SHOWN_IN_THE_APP = ("LICENSE", "licenses/Lucide.txt")
# The Android app has it as its native library (mobile/smart-connect).
IN_THE_ANDROID_APP = "crates/creso-smart/src"
# Files that change nothing in an installed app.
NOT_THE_APP = re.compile(r"mobile/(.*\.md|release-certificate\.sha256|store/.*|iosApp/releases\.txt|iosApp/[a-zA-Z]*Tests/.*|shared/src/[a-zA-Z]*Test/.*)")
ONLY_THE_IPHONE_APP = re.compile(r"mobile/(shared/src/iosMain|iosApp)/.*")


class Problem(Exception):
    """Something that stops the release, in words for the person who runs it."""


def only_match(pattern, text, what):
    found = re.findall(pattern, text, flags=re.MULTILINE)
    if len(found) != 1:
        raise Problem(f"expected one {what}, found {len(found)}")
    return found[0]


def android_version(gradle):
    """(version name, version code) of the Android app."""
    name = only_match(r'^\s*versionName = "(\d+\.\d+\.\d+)"$', gradle, f"versionName like 1.2.3 in {GRADLE}")
    code = only_match(r"^\s*versionCode = (\d+)$", gradle, f"versionCode in {GRADLE}")
    return name, int(code)


def iphone_version(xcconfig):
    name = only_match(r"^MARKETING_VERSION = (\S+)$", xcconfig, f"MARKETING_VERSION in {XCCONFIG}")
    code = only_match(r"^CURRENT_PROJECT_VERSION = (\d+)$", xcconfig, f"CURRENT_PROJECT_VERSION in {XCCONFIG}")
    return name, int(code)


def app_version(gradle, xcconfig):
    """The version both apps have."""
    android, iphone = android_version(gradle), iphone_version(xcconfig)
    if android != iphone:
        raise Problem(f"Android has version {android[0]} ({android[1]}), the iPhone {iphone[0]} ({iphone[1]}): keep them the same")
    return android


def version_of(tag):
    match = TAG.fullmatch(tag)
    return tuple(map(int, match.groups())) if match else None


def check_release(tag, version, earlier):
    """`earlier` maps the tags of earlier releases to their version codes."""
    if version_of(tag) is None:
        raise Problem(f"expected a tag like mobile-v1.2.3, got {tag}")
    name, code = version
    if tag != f"mobile-v{name}":
        raise Problem(f"the app has version {name}, the tag is {tag}")
    for other, other_code in earlier.items():
        if version_of(other) >= version_of(tag):
            raise Problem(f"{other} is already released: raise versionName above it")
        if other_code >= code:
            raise Problem(f"{other} already has versionCode {other_code}: raise it above that, or Android refuses the update")


def iphone_releases(text):
    """The versions in `IPHONE_RELEASES`, the newest last."""
    lines = [line.strip() for line in text.splitlines() if line.strip() and not line.startswith("#")]
    for line in lines:
        if version_of(f"mobile-v{line}") is None:
            raise Problem(f"{IPHONE_RELEASES} has a line that is no version: {line}")
    return sorted(lines, key=lambda line: version_of(f"mobile-v{line}"))


def app_files(paths, iphone):
    """The changed files that make a new release necessary; those of the iPhone app when it has releases."""
    return [
        path for path in paths
        if path in SHOWN_IN_THE_APP
        or path.startswith(IN_THE_ANDROID_APP + "/")
        or (path.startswith("mobile/") and not NOT_THE_APP.fullmatch(path) and (iphone or not ONLY_THE_IPHONE_APP.fullmatch(path)))
    ]


def iphone_is_behind(releases, last_tag):
    """Whether Apple never got the version of the last tag, although it has an older one."""
    return bool(releases) and version_of(f"mobile-v{releases[-1]}") < version_of(last_tag)


def release_state(tag, status, output, error):
    """`published`, `draft`, `incomplete`, or `missing`, from `gh release view <tag> --json isDraft,assets`.

    The draft exists before the Mac signs, so without its files that step failed or is not done yet.
    """
    if status == 0:
        release = json.loads(output)
        name = f"CresoEdit-{tag.removeprefix('mobile-v')}-android"
        files = {f"{name}.{kind}{suffix}" for kind in ("apk", "aab") for suffix in ("", ".sha256")}
        if not release["isDraft"]:
            return "published"
        return "draft" if files <= {asset["name"] for asset in release["assets"]} else "incomplete"
    if "release not found" in error:
        return "missing"
    raise Problem(f"could not ask GitHub for the release: {error.strip()}")


def newest_desktop(releases):
    """The newest published desktop release, or `None`."""
    desktop = [
        release for release in releases
        if DESKTOP_TAG.fullmatch(release["tag_name"]) and not release["draft"] and not release["prerelease"]
    ]
    return max(desktop, key=lambda r: tuple(map(int, DESKTOP_TAG.fullmatch(r["tag_name"]).groups())), default=None)


def run(*command):
    result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
    if result.returncode != 0:
        raise Problem(f"{' '.join(command[:3])} failed: {result.stderr.strip()}")
    return result.stdout


def current_version():
    return app_version((ROOT / GRADLE).read_text(encoding="utf-8"), (ROOT / XCCONFIG).read_text(encoding="utf-8"))


def release_tags():
    tags = [tag for tag in run("git", "tag", "--list", "mobile-v*").split() if version_of(tag)]
    return sorted(tags, key=version_of)


def state():
    name, code = current_version()
    tags = release_tags()
    if not tags:
        print(f"The phone app has no release yet. Its version is {name} ({code}).")
        return
    last = tags[-1]
    view = subprocess.run(
        ["gh", "release", "view", last, "--repo", REPO, "--json", "isDraft,assets"], cwd=ROOT, capture_output=True, text=True
    )
    match release_state(last, view.returncode, view.stdout, view.stderr):
        case "draft":
            print(f"{last} is a draft, as it should be while the app is for testers. Check that the Play Console has its bundle.")
        case "incomplete":
            print(f"The draft of {last} lacks signed files: run the Phone App Release workflow for it again.")
        case "missing":
            print(f"{last} is tagged but has no release: run the Phone App Release workflow for it again, or release a newer version.")
    releases = iphone_releases((ROOT / IPHONE_RELEASES).read_text(encoding="utf-8"))
    if iphone_is_behind(releases, last):
        print(f"The iPhone app is still at {releases[-1]}: Apple never got {last}.")
    changed = app_files(run("git", "diff", "--name-only", last, "--", "mobile", IN_THE_ANDROID_APP, *SHOWN_IN_THE_APP).splitlines(), iphone=bool(releases))
    if not changed:
        print(f"The phone app did not change since {last}: no new version needed.")
        return
    print(f"The phone app changed since {last} ({len(changed)} files): release it.")
    old_name, old_code = android_version(run("git", "show", f"{last}:{GRADLE}"))
    if version_of(f"mobile-v{name}") <= version_of(last) or code <= old_code:
        print(f"Raise its version first: {name} ({code}) is not above {old_name} ({old_code}).")


def keep_latest():
    latest = json.loads(run("gh", "api", f"repos/{REPO}/releases/latest"))["tag_name"]
    if DESKTOP_TAG.fullmatch(latest):
        print(f"The latest release is {latest}.")
        return
    releases = json.loads(run("gh", "api", f"repos/{REPO}/releases?per_page=100"))
    desktop = newest_desktop(releases)
    if desktop is None:
        raise Problem(f"the latest release is {latest}, and there is no desktop release to put in its place")
    run("gh", "api", "-X", "PATCH", f"repos/{REPO}/releases/{desktop['id']}", "-f", "make_latest=true")
    print(f"::warning::{latest} was marked as the latest release; {desktop['tag_name']} is again.")


def main(arguments):
    match arguments:
        case ["state"]:
            state()
        case ["check"]:
            name, code = current_version()
            print(f"Phone app {name} ({code})")
        case ["check-release", tag]:
            earlier = {other: android_version(run("git", "show", f"{other}:{GRADLE}"))[1] for other in release_tags() if other != tag}
            check_release(tag, current_version(), earlier)
            print(f"{tag} can be released.")
        case ["keep-latest"]:
            keep_latest()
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
