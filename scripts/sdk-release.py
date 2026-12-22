#!/usr/bin/env python3
"""Release helpers for the extension SDK (`creso-extension-api`) on crates.io. Run with python3 -I.

Commands (see docs/releasing.md, "Publish the extension SDK"):

  check            Offline: the crate README names the Rust version and protocol versions of the
                   sources, and the manifest keeps its own version and license.
  package          Packages the crate on its own and builds it (`cargo package --locked`).
  state            For the release workflow: prints `publish=true` when the SDK version is not on
                   crates.io yet, else `publish=false` (also before the first upload).
  check-release    Fails when the SDK version is already on crates.io with other sources.
  semver           Runs cargo-semver-checks against the newest version on crates.io; skipped with
                   a message before the first upload.
  switch-template  Moves the template and docs/extension-api.md from the git tag to the crates.io
                   version. Run once, after the first upload.
"""

import gzip
import io
import json
import os
import re
import runpy
import subprocess
import sys
import tarfile
import tomllib
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NAME = "creso-extension-api"
SDK = ROOT / "crates" / NAME
API = f"https://crates.io/api/v1/crates/{NAME}"
DOWNLOAD = "https://static.crates.io/crates/{name}/{name}-{version}.crate"
# crates.io asks automated clients to name themselves.
USER_AGENT = "cresoedit-release-scripts (https://github.com/cresohq/cresoedit)"
LICENSE = "MIT OR Apache-2.0"
PROTOCOLS = {"extension": "extension.rs", "session": "session.rs", "protocol": "protocol.rs"}
VERSION_CONST = re.compile(r"^pub const VERSION: u32 = (\d+);$", re.MULTILINE)
# Files cargo writes itself: the normalized manifest is compared through its tables instead.
GENERATED = {".cargo_vcs_info.json", "Cargo.lock", "Cargo.toml"}
MANIFEST_TABLES = ("dependencies", "build-dependencies", "dev-dependencies", "features", "target", "lints")
# Inherited from the workspace, so they change without a change in the crate's own files.
PACKAGE_KEYS = ("edition", "rust-version")

template = runpy.run_path(str(ROOT / "scripts" / "check-extension-template.py"))


# --- check -----------------------------------------------------------------------------------

def protocol_versions(sources):
    """Maps each protocol module to its `VERSION` constant, from {module: source text}."""
    versions = {}
    for module, text in sources.items():
        match = VERSION_CONST.search(text)
        if match is None:
            raise ValueError(f"cannot read `pub const VERSION: u32` from src/{PROTOCOLS[module]}")
        versions[module] = int(match.group(1))
    return versions


def readme_errors(readme, rust_version, versions):
    errors = []
    if f"Rust {rust_version} or newer" not in readme:
        errors.append(f"README.md does not say `Rust {rust_version} or newer` (rust-version)")
    for module, version in versions.items():
        row = re.compile(rf"^\|[^|\n]*\|\s*`{module}::VERSION`\s*\|\s*{version}\s*\|$", re.MULTILINE)
        if not row.search(readme):
            errors.append(f"README.md has no table row `| … | `{module}::VERSION` | {version} |`")
    return errors


def manifest_errors(package):
    errors = []
    if not isinstance(package.get("version"), str):
        errors.append("the SDK needs its own `version`, not the workspace version")
    if package.get("license") != LICENSE:
        errors.append(f"the SDK must be licensed `{LICENSE}`")
    if package.get("publish", True) is not True:
        errors.append("the SDK must stay publishable (no `publish = false`)")
    if "include" not in package:
        errors.append("the SDK must list its packaged files with `include`")
    return errors


def check():
    manifest = tomllib.loads((SDK / "Cargo.toml").read_text())
    workspace = tomllib.loads((ROOT / "Cargo.toml").read_text())
    rust_version = workspace["workspace"]["package"]["rust-version"]
    sources = {module: (SDK / "src" / file).read_text() for module, file in PROTOCOLS.items()}
    errors = manifest_errors(manifest["package"])
    errors += readme_errors((SDK / "README.md").read_text(), rust_version, protocol_versions(sources))
    errors += [
        f"{name} is missing in {SDK.relative_to(ROOT)}"
        for name in ("LICENSE-MIT", "LICENSE-APACHE")
        if not (SDK / name).is_file()
    ]
    return errors


# --- crates.io -------------------------------------------------------------------------------

def fetch(url):
    """The response body, or None for 404."""
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    try:
        with urllib.request.urlopen(request, timeout=60) as response:
            return response.read()
    except urllib.error.HTTPError as error:
        if error.code == 404:
            return None
        raise


def published_versions():
    """Every version on crates.io (yanked ones too: they cannot be uploaded again), or None
    while the crate does not exist."""
    body = fetch(API)
    if body is None:
        return None
    return [entry["num"] for entry in json.loads(body)["versions"]]


def sdk_version():
    return tomllib.loads((SDK / "Cargo.toml").read_text())["package"]["version"]


def publish_state(versions, version):
    """(publish, message) for the release workflow."""
    if versions is None:
        return False, (
            f"{NAME} is not on crates.io yet: the maintainer does the first upload by hand "
            "(docs/releasing.md, \"Publish the extension SDK\")."
        )
    if version in versions:
        return False, f"{NAME} {version} is already on crates.io."
    return True, f"{NAME} {version} is not on crates.io yet: publishing it."


# --- packages --------------------------------------------------------------------------------

def target_dir():
    return Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))


def package(verify):
    command = ["cargo", "package", "--locked", "-p", NAME, "--allow-dirty"]
    if not verify:
        command.append("--no-verify")
    subprocess.run(command, cwd=ROOT, check=True)
    return target_dir() / "package" / f"{NAME}-{sdk_version()}.crate"


def crate_files(data):
    """{path inside the package: bytes} of a `.crate` (a gzipped tar with one top folder)."""
    files = {}
    with tarfile.open(fileobj=io.BytesIO(gzip.decompress(data)), mode="r:") as archive:
        for member in archive.getmembers():
            if member.isfile():
                path = member.name.split("/", 1)[1]
                extracted = archive.extractfile(member)
                files[path] = extracted.read() if extracted else b""
    return files


def manifest_tables(data):
    manifest = tomllib.loads(data.decode())
    tables = {key: manifest.get(key) for key in MANIFEST_TABLES}
    package = manifest.get("package", {})
    tables["package"] = {key: package.get(key) for key in PACKAGE_KEYS}
    return tables


def differences(local, published):
    """Paths whose contents differ between two packages, ignoring what cargo generates."""
    paths = sorted((set(local) | set(published)) - GENERATED)
    changed = [path for path in paths if local.get(path) != published.get(path)]
    if manifest_tables(local.get("Cargo.toml", b"")) != manifest_tables(published.get("Cargo.toml", b"")):
        changed.append("Cargo.toml (dependencies, features, lints, edition, or rust-version)")
    return changed


def check_release():
    version = sdk_version()
    try:
        versions = published_versions()
        if versions is None or version not in versions:
            print(f"{NAME} {version} is not on crates.io yet; nothing to compare.")
            return 0
        data = fetch(DOWNLOAD.format(name=NAME, version=version))
    except (urllib.error.URLError, TimeoutError) as error:
        # A crates.io outage must not block the app release; the maintainer checks again by hand.
        print(
            f"::warning::Cannot reach crates.io ({error}); run `python3 -I scripts/sdk-release.py "
            "check-release` before publishing the release.",
        )
        return 0
    if data is None:
        print(f"ERROR: cannot download {NAME} {version} from crates.io", file=sys.stderr)
        return 1
    changed = differences(crate_files(package(verify=False).read_bytes()), crate_files(data))
    if not changed:
        print(f"{NAME} {version} on crates.io matches the checkout.")
        return 0
    print(
        f"ERROR: {NAME} {version} is on crates.io, but these packaged files changed since:\n  "
        + "\n  ".join(changed)
        + f"\nRaise `version` in {(SDK / 'Cargo.toml').relative_to(ROOT)} (semver) before the release.",
        file=sys.stderr,
    )
    return 1


def semver():
    if published_versions() is None:
        print(f"::notice::{NAME} is not on crates.io yet; the semver check starts after the first upload.")
        return 0
    return subprocess.run(["cargo", "semver-checks", "--package", NAME], cwd=ROOT).returncode


# --- switch-template -------------------------------------------------------------------------

CARGO_DEPENDENCY = re.compile(
    r'(?:^#[^\n]*\n)*^creso-extension-api\s*=\s*\{\s*git\s*=[^}]*\}\n', re.MULTILINE
)
DOCS_BLOCK = re.compile(r"<!-- sdk-dependency:start -->\n.*?<!-- sdk-dependency:end -->", re.DOTALL)
GIT_DEPENDENCY = re.compile(r'^creso-extension-api\s*=\s*\{\s*git\s*=[^}]*\}$', re.MULTILINE)


def docs_paragraph(version, tag):
    return f"""<!-- sdk-dependency:start -->
The SDK is the [`creso-extension-api`](https://crates.io/crates/{NAME}) crate on crates.io, with its API on [docs.rs](https://docs.rs/{NAME}). Add it with `cargo add {NAME}`, or as the template does: `{NAME} = "{version}"`. You need no checkout of the app. The SDK has its own version, independent of the app; [Compatibility](#compatibility) says how it relates to the protocol versions. Features marked **After {tag}** are documented here but are in no SDK version on crates.io yet: to use one, depend on a commit of `main` with `{NAME} = {{ git = "https://github.com/cresohq/cresoedit", rev = "<sha>" }}`, and move back to a crates.io version once one contains it. Git dependencies on a CresoEdit release tag keep working.

The packager (`package-addon.py`) comes from a CresoEdit release tag. Take it from the release that published your SDK version or a newer one:

| SDK version | CresoEdit release |
| --- | --- |
| {version} | {tag} |
<!-- sdk-dependency:end -->"""


def switch(files, version):
    """The template files and docs/extension-api.md moved to the crates.io version."""
    tags = template["referenced_tags"](files).get("Cargo.toml")
    if not tags or len(tags) != 1:
        raise ValueError("the template's Cargo.toml has no single git tag: already switched?")
    (tag,) = tags
    cargo, count = CARGO_DEPENDENCY.subn(
        f"# The extension SDK from crates.io; its API is on https://docs.rs/{NAME}.\n"
        f'{NAME} = "{version}"\n',
        files["Cargo.toml"],
    )
    if count != 1:
        raise ValueError("cannot find the git dependency in the template's Cargo.toml")
    docs, count = DOCS_BLOCK.subn(lambda _: docs_paragraph(version, tag), files["extension-api.md"])
    if count != 1:
        raise ValueError("cannot find the sdk-dependency block in docs/extension-api.md")
    docs, count = GIT_DEPENDENCY.subn(f'{NAME} = "{version}"', docs)
    if count == 0:
        raise ValueError("cannot find the git dependency example in docs/extension-api.md")
    return {**files, "Cargo.toml": cargo, "extension-api.md": docs}


def switch_template():
    version = sdk_version()
    files = template["read_files"]()
    if version not in (published_versions() or []):
        print(f"ERROR: {NAME} {version} is not on crates.io yet; upload it first.", file=sys.stderr)
        return 1
    switched = switch(files, version)
    errors = template["consistency_errors"](switched, template["workspace_version"](), version)
    if errors:
        print("\n".join(f"ERROR: {error}" for error in errors), file=sys.stderr)
        return 1
    template["TEMPLATE"].joinpath("Cargo.toml").write_text(switched["Cargo.toml"])
    template["DOCS"].write_text(switched["extension-api.md"])
    print(f"Switched the template and docs/extension-api.md to {NAME} {version} from crates.io.")
    print("Now run: python3 -I scripts/check-extension-template.py")
    return 0


def main():
    command = sys.argv[1] if len(sys.argv) == 2 else ""
    if command == "check":
        errors = check()
        for error in errors:
            print(f"ERROR: {error}", file=sys.stderr)
        return 1 if errors else 0
    if command == "package":
        package(verify=True)
        return 0
    if command == "state":
        publish, message = publish_state(published_versions(), sdk_version())
        # Before the first upload, a visible warning in the run keeps the manual step from being
        # forgotten; otherwise a plain log line.
        first_upload_missing = not publish and "first upload" in message
        print(f"::warning::{message}" if first_upload_missing else message, file=sys.stderr)
        print(f"version={sdk_version()}")
        print(f"publish={'true' if publish else 'false'}")
        return 0
    if command == "check-release":
        return check_release()
    if command == "semver":
        return semver()
    if command == "switch-template":
        return switch_template()
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main())
