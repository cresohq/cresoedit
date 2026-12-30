#!/usr/bin/env python3
"""Validate an extension submission (`submissions/<id>.toml`) using Python 3.11+.

A submission pins one commit of a public GitHub repository that holds a native Rust extension
(`kind = "extension"`, like the template in `crates/creso-extension-api/template`):

    id = "jane.reverse"                                   # must match the file name and manifest
    repository = "https://github.com/jane/creso-reverse"
    commit = "0123456789abcdef0123456789abcdef01234567"   # full SHA, never a branch or tag
    path = "."                                            # folder with extension.toml, Cargo.toml
    license = "MIT"                                       # SPDX expression
    license_file = "LICENSE"                              # optional, relative to the repository
    author = "Jane Doe"                                   # shown in CresoEdit's Extensions list
    contact = "@jane"                                     # GitHub handle or email for the review

CresoEdit's own extensions (`creso.*`) are published the same way, from
`cresohq/cresoedit-extensions` only.

`validate` reads only files (it never runs code from the source), so the pull request check runs
it before the per-platform builds, and the publish job runs it again on the merged submission.
"""

import argparse
import json
from pathlib import Path, PurePosixPath
import re
import runpy
import sys
import tomllib


SIGNER = runpy.run_path(str(Path(__file__).with_name("sign-addon-catalog.py")))
REQUIRED = ("id", "repository", "commit", "license", "author", "contact")
OPTIONAL = ("path", "license_file")
ID = re.compile(r"[a-z0-9-]+(?:\.[a-z0-9-]+)+")
LICENSE = re.compile(r"[A-Za-z0-9.+() -]{1,100}")
# Paths end up in GitHub outputs and checkouts: no newlines, spaces or other surprises.
PATH = re.compile(r"[A-Za-z0-9._/-]{1,200}")
# The only repository that publishes `creso.*` IDs. It has no override: the IDs moved there from
# CresoEdit's own repository once (issue #729).
FIRST_PARTY_REPOSITORY = "https://github.com/cresohq/cresoedit-extensions"
LICENSE_FILES = ("LICENSE", "LICENSE.md", "LICENSE.txt", "LICENSE-MIT", "LICENSE-APACHE", "COPYING")


def is_first_party(ident):
    """Whether `ident` is one of CresoEdit's own extensions."""
    return ident.startswith(SIGNER["RESERVED_PREFIX"])


class SubmissionError(ValueError):
    """A submission that cannot be published, with a reason for its author."""


def load_submission(path):
    """Reads and checks the submission's own fields (no source access)."""
    try:
        submission = tomllib.loads(Path(path).read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, tomllib.TOMLDecodeError) as error:
        raise SubmissionError(f"{Path(path).name}: cannot read the submission: {error}") from error
    unknown = sorted(set(submission) - set(REQUIRED) - set(OPTIONAL))
    if unknown:
        raise SubmissionError(f"Unknown submission fields: {', '.join(unknown)}")
    for field in REQUIRED + OPTIONAL:
        if field in submission and not (isinstance(submission[field], str) and submission[field].strip()):
            raise SubmissionError(f"`{field}` must be a non-empty string")
    missing = [field for field in REQUIRED if field not in submission]
    if missing:
        raise SubmissionError(f"Missing submission fields: {', '.join(missing)}")
    ident = submission["id"]
    if not ID.fullmatch(ident):
        raise SubmissionError(f"`{ident}` is not a publisher-qualified ID such as `your-name.tool`")
    if is_first_party(ident) and submission["repository"] != FIRST_PARTY_REPOSITORY:
        raise SubmissionError("The creso.* prefix is reserved for CresoEdit's own extensions")
    if Path(path).name != f"{ident}.toml":
        raise SubmissionError(f"Name the file submissions/{ident}.toml after the extension ID")
    if not LICENSE.fullmatch(submission["license"]):
        raise SubmissionError("`license` must be an SPDX expression such as `MIT` or `Apache-2.0`")
    if len(submission["contact"]) > 200 or not submission["contact"].isprintable():
        raise SubmissionError("`contact` must be a GitHub handle or an email address")
    submission.setdefault("path", ".")
    for field in ("path", "license_file"):
        if field in submission:
            submission[field] = relative_path(field, submission[field])
    try:
        SIGNER["validate_source"](source_of(submission))
    except ValueError as error:
        raise SubmissionError(str(error)) from error
    return submission


def relative_path(field, value):
    """A forward-slash path inside the repository, without `..` or a leading `/`."""
    path = PurePosixPath(value)
    if not PATH.fullmatch(value) or path.is_absolute() or ".." in path.parts:
        raise SubmissionError(f"`{field}` must be a path inside the repository")
    return path.as_posix()


def source_of(submission):
    """The `source` object a catalog entry of this submission records."""
    return {
        "repository": submission["repository"],
        "commit": submission["commit"],
        "author": submission["author"],
    }


def package_dir(submission, source_root):
    return Path(source_root) / submission["path"]


def inside(source_root, path):
    """`path` if it resolves inside the checkout. A symlink to a file elsewhere (for example
    `/proc/self/environ` in the publish job, which holds the signing key) is refused."""
    root = Path(source_root).resolve()
    resolved = Path(path).resolve()
    if resolved != root and root not in resolved.parents:
        raise SubmissionError(f"`{Path(path).name}` points outside the repository")
    return resolved


def read_source_text(source_root, path):
    return inside(source_root, path).read_text(encoding="utf-8")


def read_manifest(submission, source_root):
    """Parses the extension's `extension.toml` at the pinned commit."""
    manifest_path = package_dir(submission, source_root) / "extension.toml"
    try:
        return tomllib.loads(read_source_text(source_root, manifest_path))
    except FileNotFoundError as error:
        raise SubmissionError(f"No extension.toml in `{submission['path']}`") from error
    except (OSError, UnicodeDecodeError, tomllib.TOMLDecodeError) as error:
        raise SubmissionError(f"extension.toml does not parse: {error}") from error


def license_file(submission, source_root):
    """The license file the package is published with: `license_file`, or a usual name in the
    package folder or the repository root."""
    root = Path(source_root)
    if "license_file" in submission:
        candidates = [root / submission["license_file"]]
    else:
        folders = [package_dir(submission, root), root]
        candidates = [folder / name for folder in folders for name in LICENSE_FILES]
    found = next((path for path in candidates if path.is_file()), None)
    if found is None:
        raise SubmissionError("No license file found (set `license_file` or add a LICENSE file)")
    return inside(root, found)


def validate_source(submission, source_root):
    """Checks the source at the pinned commit without running anything; returns the manifest."""
    manifest = read_manifest(submission, source_root)
    if manifest.get("id") != submission["id"]:
        raise SubmissionError(f"extension.toml has id `{manifest.get('id')}`, not `{submission['id']}`")
    if manifest.get("kind") not in ("extension", "theme"):
        raise SubmissionError('Only native Rust extensions (kind = "extension") and color themes (kind = "theme") can be submitted')
    version = manifest.get("version")
    try:
        SIGNER["version_key"](version if isinstance(version, str) else "")
    except ValueError as error:
        raise SubmissionError(f"extension.toml needs a SemVer `version`, found `{version}`") from error
    folder = package_dir(submission, source_root)
    if manifest["kind"] == "theme":
        # Data only: there is nothing to build, so the reviewed files are the package.
        check_theme_files(manifest, folder, source_root)
        license_file(submission, source_root)
        return manifest
    if not (folder / "Cargo.toml").is_file():
        raise SubmissionError(f"No Cargo.toml in `{submission['path']}`")
    inside(source_root, folder / "Cargo.toml")
    if not any((parent / "Cargo.lock").is_file() for parent in lock_folders(folder, Path(source_root))):
        raise SubmissionError("Commit Cargo.lock, so the reviewed dependencies are the ones built")
    license_file(submission, source_root)
    binary_name(folder, source_root)
    return manifest


def check_theme_files(manifest, folder, source_root):
    """Every theme file the manifest lists exists inside the checkout and holds JSON."""
    listed = manifest.get("themes")
    if not isinstance(listed, list) or not 1 <= len(listed) <= 16:
        raise SubmissionError("A theme package lists 1 to 16 files under [[themes]]")
    for item in listed:
        name = item.get("file") if isinstance(item, dict) else None
        if not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9_.-]+(?:/[A-Za-z0-9_.-]+)*\.json", name) or ".." in name.split("/"):
            raise SubmissionError(f"Invalid theme file path: {name!r}")
        try:
            json.loads(read_source_text(source_root, folder / name))
        except (OSError, UnicodeDecodeError, ValueError) as error:
            raise SubmissionError(f"Theme file `{name}` cannot be read as JSON: {error}") from error


def lock_folders(folder, root):
    """The package folder and its parents up to the repository root (a workspace's lock file)."""
    folder = folder.resolve()
    root = root.resolve()
    folders = [folder]
    while folder != root and root in folder.parents:
        folder = folder.parent
        folders.append(folder)
    return folders


def binary_name(folder, source_root=None):
    """The executable `cargo build --release` produces: the only `[[bin]]`, or the package."""
    try:
        cargo = tomllib.loads(read_source_text(source_root or folder, Path(folder) / "Cargo.toml"))
    except (OSError, UnicodeDecodeError, tomllib.TOMLDecodeError) as error:
        raise SubmissionError(f"Cargo.toml does not parse: {error}") from error
    autobins = cargo.get("package", {}).get("autobins", True)
    if autobins is not False and (Path(folder) / "src" / "bin").is_dir():
        raise SubmissionError("The package must build exactly one executable (remove src/bin or set autobins = false)")
    bins = cargo.get("bin", [])
    names = [item.get("name") for item in bins] if isinstance(bins, list) else []
    if len(names) > 1:
        raise SubmissionError("The package must build exactly one executable")
    name = names[0] if names else cargo.get("package", {}).get("name")
    if not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9_-]+", name):
        raise SubmissionError("Cargo.toml needs a package name for the executable")
    return name


def check_catalog(submission, manifest, catalog):
    """Applies the catalog rules (ID ownership, version above the published one) to `catalog`,
    a signed envelope or its payload."""
    if "payload" in catalog:
        catalog = json.loads(catalog["payload"])
    entry = {"manifest": manifest, "source": source_of(submission)}
    if is_first_party(submission["id"]):
        # The catalog names no source for our own extensions (older CresoEdit versions refuse it),
        # so only the version is left to compare.
        version = SIGNER["version_key"](manifest["version"])
        for published in SIGNER["catalog_entries"](catalog):
            if (published["manifest"]["id"] == submission["id"]
                    and SIGNER["version_key"](published["manifest"]["version"]) >= version):
                raise SubmissionError(
                    f"{submission['id']}: version {manifest['version']} must be higher than the "
                    f"published {published['manifest']['version']}"
                )
        return
    try:
        SIGNER["check_sources"](catalog, [entry])
    except ValueError as error:
        raise SubmissionError(str(error)) from error


def without_platform(manifest):
    return {key: value for key, value in manifest.items() if key != "platform"}


def check_built(submission, source_manifest, entry):
    """A package built from the submission must carry the reviewed manifest (only `platform`
    is set by the packager), so a build cannot publish under another ID or version."""
    built = entry["manifest"]
    if built.get("id") != submission["id"] or without_platform(built) != without_platform(source_manifest):
        raise SubmissionError(f"{built.get('id')}: the built manifest differs from the submitted source")


def summary(submission, manifest, error=None):
    """Markdown for the pull request check summary."""
    lines = [f"### Submission `{submission.get('id', '?')}`", ""]
    if submission.get("repository"):
        lines.append(f"- Source: {submission['repository']} at `{submission.get('commit', '?')}`")
    if manifest:
        lines.append(f"- Version: `{manifest.get('version')}`")
    lines.append(f"- Result: {'failed: ' + str(error) if error else 'manifest, ID, version and license are valid'}")
    return "\n".join(lines) + "\n"


def validate(args):
    submission = {}
    manifest = None
    outputs = {}
    try:
        submission = load_submission(args.submission)
        manifest = validate_source(submission, args.source)
        if args.catalog:
            check_catalog(submission, manifest, json.loads(args.catalog.read_text(encoding="utf-8")))
        outputs = {"id": submission["id"], "version": manifest["version"]}
        error = None
    except SubmissionError as failure:
        error = failure
    if args.summary:
        with args.summary.open("a", encoding="utf-8") as file:
            file.write(summary(submission, manifest, error))
    if args.github_output:
        with args.github_output.open("a", encoding="utf-8") as file:
            file.writelines(f"{key}={value}\n" for key, value in outputs.items())
    if error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    print(f"{submission['id']} {manifest['version']} is valid")
    return 0


def checkout_fields(submission):
    """`repository` (as `owner/name`), `commit` and `path` for `actions/checkout`."""
    return {
        "repository": submission["repository"].removeprefix("https://github.com/"),
        "commit": submission["commit"],
        "path": submission["path"],
    }


def source_fields(args):
    """Prints the checkout fields as GitHub outputs."""
    for key, value in checkout_fields(load_submission(args.submission)).items():
        print(f"{key}={value}")
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    check = commands.add_parser("validate", help="check a submission and its source")
    check.add_argument("submission", type=Path)
    check.add_argument("--source", type=Path, required=True, help="checkout of the pinned commit")
    check.add_argument("--catalog", type=Path, help="published catalog-v2.json")
    check.add_argument("--summary", type=Path, help="append a Markdown result here")
    check.add_argument("--github-output", type=Path, help="append id and version here")
    fields = commands.add_parser("source", help="print the source repository, commit and path")
    fields.add_argument("submission", type=Path)
    binary = commands.add_parser("binary", help="print the executable name of a package folder")
    binary.add_argument("folder", type=Path)
    args = parser.parse_args()
    try:
        if args.command == "validate":
            return validate(args)
        if args.command == "source":
            return source_fields(args)
        print(binary_name(args.folder))
        return 0
    except SubmissionError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
