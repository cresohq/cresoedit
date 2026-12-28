#!/usr/bin/env python3
"""Updates that follow a published release. Run with python3 -I.

  readme VERSION [README]           Point the README download links at VERSION.
  cask VERSION SHA256 CASK          Set version and sha256 in the Homebrew cask.
  formula VERSION SUMS FORMULA      Write the Homebrew formula of `cresocli` from its template, with
                                    the checksums from the release's .sha256 files in SUMS, and
                                    move the tap from the old name `creso` to it.
  announcement VERSION NOTES        Print the Discussions announcement for VERSION.

`readme`, `cask`, and `formula` never move a file back to an older version: they leave it unchanged
and say so. They exit with 1 when the file does not look as expected, so a workflow notices instead of
committing a broken file.
"""

import json
import re
import sys
from pathlib import Path

VERSION = r"\d+\.\d+\.\d+"
REPO_URL = "https://github.com/cresohq/cresoedit"

# Every download link in the README, with the version as the only variable part.
README_LINK = re.compile(
    rf"\[`(?P<name>[^`]*?{VERSION}[^`]*)`\]"
    rf"\((?P<url>{re.escape(REPO_URL)}/releases/download/v{VERSION}/[^)]+)\)"
)
README_FILES = (
    "CresoEdit-v{v}-macOS-arm64.zip",
    "CresoEdit-{v}-x86_64.AppImage",
    "CresoEdit-{v}-aarch64.AppImage",
    "cresoedit_{v}_amd64.deb",
    "cresoedit_{v}_arm64.deb",
    "cresoedit-{v}-1-x86_64.pkg.tar.zst",
    "cresoedit-{v}-1-aarch64.pkg.tar.zst",
    "cresoedit-{v}-linux-x86_64.tar.gz",
    "cresoedit-{v}-linux-aarch64.tar.gz",
    "cresoedit-{v}-windows-x86_64-setup.exe",
    "cresoedit-{v}-windows-x86_64.zip",
)


class FollowupError(Exception):
    pass


def parse_version(text):
    if not re.fullmatch(VERSION, text):
        raise FollowupError(f"Expected a version like 1.2.3, got {text!r}.")
    return tuple(int(part) for part in text.split("."))


def readme_links(text):
    """The versions of the README's download links, by file name pattern."""
    found = {}
    for match in README_LINK.finditer(text):
        version = re.search(VERSION, match.group("name")).group(0)
        pattern = match.group("name").replace(version, "{v}", 1)
        if match.group("url") != f"{REPO_URL}/releases/download/v{version}/{match.group('name')}":
            raise FollowupError(f"The link for {match.group('name')} points to another file.")
        found[pattern] = version
    return found


def update_readme(text, version):
    """Returns the README with every download link on `version` (unchanged when it is older)."""
    target = parse_version(version)
    links = readme_links(text)
    missing = [name for name in README_FILES if name not in links]
    if missing:
        raise FollowupError("The README has no download link for " + ", ".join(missing) + ".")
    versions = set(links.values())
    if len(versions) != 1:
        raise FollowupError("The README links name different versions: " + ", ".join(sorted(versions)) + ".")
    current = versions.pop()
    if parse_version(current) >= target:
        return text, current

    def replace(match):
        name = match.group("name").replace(current, version)
        return f"[`{name}`]({REPO_URL}/releases/download/v{version}/{name})"

    return README_LINK.sub(replace, text), current


CASK_VERSION = re.compile(rf'^(  version ")({VERSION})(")$', re.MULTILINE)
CASK_SHA = re.compile(r'^(  sha256 ")([0-9a-f]{64})(")$', re.MULTILINE)


def update_cask(text, version, sha256):
    """Returns the cask on `version` with `sha256` (unchanged when it is older)."""
    target = parse_version(version)
    if not re.fullmatch(r"[0-9a-f]{64}", sha256):
        raise FollowupError("Expected a SHA-256 of 64 lowercase hex digits.")
    versions = CASK_VERSION.findall(text)
    shas = CASK_SHA.findall(text)
    if len(versions) != 1 or len(shas) != 1:
        raise FollowupError("Expected one version and one sha256 line in the cask.")
    current = versions[0][1]
    if parse_version(current) >= target:
        return text, current
    text = CASK_VERSION.sub(lambda m: m.group(1) + version + m.group(3), text)
    text = CASK_SHA.sub(lambda m: m.group(1) + sha256 + m.group(3), text)
    return text, current


FORMULA_TEMPLATE = Path(__file__).resolve().parent.parent / "packaging" / "homebrew" / "cresocli.rb"
# The name of the formula in 4.6.0, the only release with it.
OLD_FORMULA = "creso"
# The packages of the `cresocli` command (scripts/package-cli.sh), by placeholder in the template.
FORMULA_PACKAGES = {
    "@SHA256_MACOS_ARM64@": "cresocli-{v}-macos-arm64.tar.gz",
    "@SHA256_LINUX_X86_64@": "cresocli-{v}-linux-x86_64.tar.gz",
    "@SHA256_LINUX_AARCH64@": "cresocli-{v}-linux-aarch64.tar.gz",
}


def read_checksum(folder, name):
    """The checksum in the release file NAME.sha256."""
    line = (Path(folder) / f"{name}.sha256").read_text(encoding="utf-8")
    match = re.fullmatch(r"([0-9a-f]{64})  (\S+)\n?", line)
    if not match or match.group(2) != name:
        raise FollowupError(f"{name}.sha256 is not a checksum of {name}.")
    return match.group(1)


def fill_formula(template, version, checksums):
    """Returns the formula for `version`; `checksums` maps package names to their SHA-256."""
    parse_version(version)
    text = template.replace("@VERSION@", version)
    for placeholder, package in FORMULA_PACKAGES.items():
        package = package.format(v=version)
        if text.count(placeholder) != 1 or text.count(f"/v{version}/{package}\"") != 1:
            raise FollowupError(f"Expected {package} and {placeholder} once in the formula template.")
        text = text.replace(placeholder, checksums[package])
    leftover = re.search(r"@[A-Z0-9_]+@", text)
    if leftover:
        raise FollowupError(f"Unknown placeholder {leftover.group(0)} in the formula template.")
    return text


def rename_old_formula(path):
    """Moves a tap that still has the formula under its old name `creso` over to `path`.

    With `formula_renames.json`, `brew upgrade` replaces an installed `creso` by `cresocli`."""
    formula = Path(path)
    tap = formula.parent.parent
    old = formula.with_name(f"{OLD_FORMULA}.rb")
    if not old.exists():
        return
    renames_file = tap / "formula_renames.json"
    renames = json.loads(renames_file.read_text(encoding="utf-8")) if renames_file.exists() else {}
    renames[OLD_FORMULA] = formula.stem
    renames_file.write_text(json.dumps(renames, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    readme = tap / "README.md"
    if readme.exists():
        text = readme.read_text(encoding="utf-8")
        readme.write_text(re.sub(rf"(?<![\w-]){OLD_FORMULA}(?![\w-])", formula.stem, text), encoding="utf-8")
    old.unlink()
    print(f"{old} renamed to {formula.stem}")


def write_formula(version, folder, path):
    """Writes the formula (creating it for the first release) unless it is on `version` or newer."""
    file = Path(path)
    current = "none"
    if file.exists():
        versions = CASK_VERSION.findall(file.read_text(encoding="utf-8"))
        if len(versions) != 1:
            raise FollowupError("Expected one version line in the formula.")
        current = versions[0][1]
        if parse_version(current) >= parse_version(version):
            print(f"{path} already names {current}; left unchanged.")
            rename_old_formula(path)
            return
    names = [package.format(v=version) for package in FORMULA_PACKAGES.values()]
    checksums = {name: read_checksum(folder, name) for name in names}
    text = fill_formula(FORMULA_TEMPLATE.read_text(encoding="utf-8"), version, checksums)
    file.parent.mkdir(parents=True, exist_ok=True)
    file.write_text(text, encoding="utf-8")
    print(f"{path}: {current} -> {version}")
    rename_old_formula(path)


def highlights(notes):
    """The bullets under `### Highlights` in the release notes."""
    bullets = []
    inside = False
    for line in notes.splitlines():
        if line.startswith("### "):
            if inside:
                break
            inside = line == "### Highlights"
            continue
        if inside and line.startswith("- "):
            bullets.append(line)
        elif inside and bullets and line.startswith("  ") and line.strip():
            bullets[-1] += "\n" + line
    if not bullets:
        raise FollowupError("The release notes have no bullets under ### Highlights.")
    return bullets


def announcement(version, notes):
    parse_version(version)
    tag = f"v{version}"
    lines = [f"CresoEdit {tag} is out.", "", *highlights(notes), ""]
    lines += [
        f"Downloads and full release notes: {REPO_URL}/releases/tag/{tag}",
        "",
        "Installed copies update themselves. With Homebrew:",
        "",
        "```",
        "brew install --cask cresohq/tap/cresoedit",
        "```",
        "",
        "Feedback is welcome in this discussion.",
    ]
    return "\n".join(lines) + "\n"


def rewrite(path, update, *args):
    file = Path(path)
    text = file.read_text(encoding="utf-8")
    new, current = update(text, *args)
    if new == text:
        print(f"{path} already names {current}; left unchanged.")
        return
    file.write_text(new, encoding="utf-8")
    print(f"{path}: {current} -> {args[0]}")


def main(argv):
    match argv:
        case ["readme", version]:
            rewrite("README.md", update_readme, version)
        case ["readme", version, path]:
            rewrite(path, update_readme, version)
        case ["cask", version, sha256, path]:
            rewrite(path, update_cask, version, sha256)
        case ["formula", version, sums, path]:
            write_formula(version, sums, path)
        case ["announcement", version, notes]:
            sys.stdout.write(announcement(version, Path(notes).read_text(encoding="utf-8")))
        case _:
            sys.stderr.write(__doc__)
            return 2
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except (FollowupError, OSError) as error:
        sys.stderr.write(f"ERROR: {error}\n")
        sys.exit(1)
