#!/usr/bin/env python3
"""Add release entries to the Ed25519-signed CresoEdit catalog.

One catalog entry describes one version. Its `manifest`, `sha256` and the archive
`<id>-<version>.zip` are the entry's own package, the only one older app versions read. Native
extensions list packages for further platforms in `packages` (`{"linux-x86_64": {"sha256": …}}`),
published as `<id>-<version>-<platform>.zip`; their manifests differ only in `platform`.
"""

import argparse
import json
import re
import subprocess
import tempfile
from pathlib import Path


def openssl(*args):
    return subprocess.run(
        ["openssl", *map(str, args)], check=True, capture_output=True
    ).stdout


# Preferred platform for the package older app versions read (`manifest`, `sha256` and the
# archive `<id>-<version>.zip`) when a new version ships several platform packages.
PRIMARY_PLATFORM = "macos-aarch64"


# Catalog lists in the order older clients learned them; `releases` holds the oldest kinds.
CATALOG_LISTS = (
    "releases", "image_tools", "paged_documents", "hex_editors", "tables", "github_stars", "extensions", "themes",
    "credential_extensions", "canvas_extensions", "language_tool_extensions",
)


def without_platform(manifest):
    return {key: value for key, value in manifest.items() if key != "platform"}


def add_entry(indexed, entry):
    """Add one package to the catalog index, as the entry's own package or a platform package."""
    manifest = entry["manifest"]
    identity = (manifest["id"], manifest["version"])
    current = indexed.get(identity)
    if current is None:
        indexed[identity] = {"manifest": manifest, "sha256": entry["sha256"]}
        if "source" in entry:
            indexed[identity]["source"] = entry["source"]
        # Older clients ignore additional release fields, but reject unknown manifest fields.
        if "language" in entry:
            if manifest["kind"] != "language":
                raise ValueError("Only language packs can supply language metadata")
            indexed[identity]["language"] = entry["language"]
        return
    if current.get("language") != entry.get("language"):
        raise ValueError("The published version has a different language definition")
    if current.get("source") != entry.get("source"):
        raise ValueError("The platform packages of one version must share their source")
    platform = manifest.get("platform")
    own = current["manifest"].get("platform")
    if platform == own:
        if current["manifest"] != manifest or current["sha256"] != entry["sha256"]:
            raise ValueError("The published version points to a different archive")
        return
    if platform is None or own is None or without_platform(current["manifest"]) != without_platform(manifest):
        raise ValueError("The platform packages of one version must share their manifest")
    packages = current.setdefault("packages", {})
    if packages.setdefault(platform, {"sha256": entry["sha256"]}) != {"sha256": entry["sha256"]}:
        raise ValueError("The published version points to a different archive")


# IDs under this prefix are built from CresoEdit's own repository and never from a submission.
RESERVED_PREFIX = "creso."
SOURCE_REPOSITORY = re.compile(r"https://github\.com/[A-Za-z0-9](?:[A-Za-z0-9-]{0,38})/[A-Za-z0-9._-]{1,100}")
SOURCE_COMMIT = re.compile(r"[0-9a-f]{40}")
VERSION = re.compile(r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([0-9A-Za-z.-]+))?")


def catalog_entries(catalog):
    """Every entry of a catalog payload, whatever list its kind lives in."""
    return [entry for field in CATALOG_LISTS for entry in catalog.get(field, [])]


def same_repository(left, right):
    """Whether two source repository URLs name the same GitHub repository."""
    def normalize(url):
        url = url.strip().rstrip("/")
        return (url[: -len(".git")] if url.endswith(".git") else url).lower()
    return normalize(left) == normalize(right)


def version_key(version):
    """Sort key following SemVer precedence (a pre-release sorts before its release)."""
    match = VERSION.fullmatch(version)
    if not match:
        raise ValueError(f"Invalid extension version: {version}")
    core = tuple(int(part) for part in match.groups()[:3])
    if match.group(4) is None:
        return (core, 1, ())
    identifiers = tuple(
        (0, int(part), "") if part.isdigit() else (1, 0, part) for part in match.group(4).split(".")
    )
    return (core, 0, identifiers)


def validate_source(source):
    """Checks the `source` object of a third-party entry: repository, pinned commit, author."""
    if not isinstance(source, dict) or set(source) != {"repository", "commit", "author"}:
        raise ValueError("A source needs exactly repository, commit and author")
    if not isinstance(source["repository"], str) or not SOURCE_REPOSITORY.fullmatch(source["repository"]):
        raise ValueError("The source repository must be https://github.com/<owner>/<repository>")
    if not isinstance(source["commit"], str) or not SOURCE_COMMIT.fullmatch(source["commit"]):
        raise ValueError("The source commit must be a full 40-character commit SHA")
    author = source["author"]
    if not isinstance(author, str) or not author.strip() or len(author) > 100 or not author.isprintable():
        raise ValueError("The source author must be a short, printable name")


def check_sources(catalog, entries, allow_source_change=False):
    """Rules for third-party entries before they join `catalog` (a payload).

    `creso.*` IDs are reserved for CresoEdit's own extensions and carry no `source`. Every other
    ID needs one, a version above every published version (or the same version from the same
    commit, to add platform packages), and the source repository it was first published from.
    `allow_source_change` is the maintainer's override for a project that moved.
    """
    published = catalog_entries(catalog)
    for entry in entries:
        manifest = entry["manifest"]
        ident = manifest["id"]
        source = entry.get("source")
        if ident.startswith(RESERVED_PREFIX):
            if source is not None:
                raise ValueError(f"{ident}: the creso.* prefix is reserved for CresoEdit's own extensions")
            continue
        if source is None:
            raise ValueError(f"{ident}: a third-party extension needs its source repository and commit")
        validate_source(source)
        version = version_key(manifest["version"])
        for previous in published:
            if previous["manifest"]["id"] != ident:
                continue
            owner = previous.get("source")
            if owner is None:
                raise ValueError(f"{ident}: this ID is taken by an extension without a source")
            if not same_repository(owner["repository"], source["repository"]) and not allow_source_change:
                raise ValueError(
                    f"{ident}: this ID belongs to {owner['repository']}. Only a maintainer can move "
                    "it to another repository (allow_source_change)."
                )
            previous_version = version_key(previous["manifest"]["version"])
            if previous_version > version or (
                previous_version == version and owner["commit"] != source["commit"]
            ):
                raise ValueError(
                    f"{ident}: version {manifest['version']} must be higher than the published "
                    f"{previous['manifest']['version']}"
                )


def next_serial(catalog):
    """Raise the signed `serial`, so clients can refuse an older catalog served after this one.

    Catalogs signed before the field existed count as serial 0.
    """
    serial = catalog.get("serial", 0)
    if type(serial) is not int or serial < 0:
        raise ValueError("Invalid add-on catalog serial")
    catalog["serial"] = serial + 1
    return catalog


def merge(catalog, entries):
    """Merge release entries from package-addon.py into a catalog payload (schema 1)."""
    indexed = {
        (entry["manifest"]["id"], entry["manifest"]["version"]): entry
        for entry in catalog_entries(catalog)
    }
    # A new version's own package is the macOS one when it is part of this run, so older
    # macOS clients keep finding it.
    for entry in sorted(entries, key=lambda entry: entry["manifest"].get("platform") != PRIMARY_PLATFORM):
        add_entry(indexed, entry)
    ordered = [indexed[identity] for identity in sorted(indexed)]
    # Kinds older clients cannot parse live in their own optional lists.
    separate = {
        "image-tool": "image_tools",
        "paged-document": "paged_documents",
        "hex-editor": "hex_editors",
        "tables": "tables",
        "github-stars": "github_stars",
        "extension": "extensions",
        "theme": "themes",
    }
    catalog["releases"] = [
        entry for entry in ordered if entry["manifest"]["kind"] not in separate
    ]
    for kind, field in separate.items():
        entries_of_kind = [
            entry for entry in ordered
            if entry["manifest"]["kind"] == kind and newer_list(entry) is None
        ]
        if entries_of_kind:
            catalog[field] = entries_of_kind
    # CresoEdit 3.0 would install these and then never ask for the credential, fail to draw the
    # canvas, or not run the language tools, instead of keeping the older version it can run.
    for field in NEWER_LISTS:
        entries_of_list = [entry for entry in ordered if newer_list(entry) == field]
        if entries_of_list:
            catalog[field] = entries_of_list
    return catalog


# Lists of extensions CresoEdit 3.0 cannot run. An extension belongs in one of them and nowhere
# else; CresoEdit checks the same rule when it reads the catalog.
NEWER_LISTS = ("credential_extensions", "canvas_extensions", "language_tool_extensions")


def needs_credentials(entry):
    """Whether the package needs a host that asks for its credential (`credential_help`)."""
    manifest = entry["manifest"]
    return manifest["kind"] == "extension" and "credential_help" in manifest


def draws_a_canvas(entry):
    """Whether the package has a canvas editor (`surface = "canvas"`), such as Image Editor 2.0."""
    manifest = entry["manifest"]
    return manifest["kind"] == "extension" and any(
        editor.get("surface") == "canvas" for editor in manifest.get("editors", [])
    )


def newer_list(entry):
    """The list an extension CresoEdit 3.0 cannot run belongs in, or `None`."""
    if needs_credentials(entry):
        return "credential_extensions"
    if draws_a_canvas(entry):
        return "canvas_extensions"
    if entry["manifest"]["kind"] == "extension" and entry["manifest"].get("language_tools"):
        return "language_tool_extensions"
    return None


def asset_name(catalog, entry):
    """Release asset name of a package after `merge`: platform packages carry their target."""
    manifest = entry["manifest"]
    stem = f"{manifest['id']}-{manifest['version']}"
    platform = manifest.get("platform")
    published = next(
        item for item in catalog_entries(catalog)
        if (item["manifest"]["id"], item["manifest"]["version"]) == (manifest["id"], manifest["version"])
    )
    if platform is None or published["manifest"].get("platform") == platform:
        return f"{stem}.zip"
    return f"{stem}-{platform}.zip"


def publish(entries, previous, output, key, expected_public_key, allow_source_change=False):
    with tempfile.TemporaryDirectory() as directory:
        scratch = Path(directory)
        public_key = scratch / "public.pem"
        public_key.write_bytes(openssl("pkey", "-in", key, "-pubout"))
        der = openssl("pkey", "-pubin", "-in", public_key, "-outform", "DER")
        prefix = bytes.fromhex("302a300506032b6570032100")
        if der != prefix + bytes.fromhex(expected_public_key):
            raise ValueError("Signing key does not match CRESO_ADDON_PUBLIC_KEY")

        payload_path = scratch / "payload"
        signature_path = scratch / "signature"
        catalog = {"schema": 1, "releases": []}
        if previous:
            signed = json.loads(previous.read_text(encoding="utf-8"))
            payload_path.write_bytes(signed["payload"].encode("utf-8"))
            signature_path.write_bytes(bytes.fromhex(signed["signature"]))
            openssl(
                "pkeyutl", "-verify", "-rawin", "-pubin", "-inkey", public_key,
                "-in", payload_path, "-sigfile", signature_path,
            )
            catalog = json.loads(signed["payload"])
            if catalog["schema"] != 1:
                raise ValueError("Unsupported add-on catalog schema")

        check_sources(catalog, entries, allow_source_change)
        merge(catalog, entries)
        next_serial(catalog)

        payload = json.dumps(catalog, separators=(",", ":"), ensure_ascii=False)
        payload_path.write_bytes(payload.encode("utf-8"))
        signature = openssl("pkeyutl", "-sign", "-rawin", "-inkey", key, "-in", payload_path)
        output.write_text(
            json.dumps({"payload": payload, "signature": signature.hex()}) + "\n",
            encoding="utf-8",
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("entry", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--additional", type=Path, action="append", default=[])
    parser.add_argument("--previous", type=Path)
    parser.add_argument("--key", type=Path, required=True)
    parser.add_argument("--public-key", required=True)
    parser.add_argument(
        "--allow-source-change", action="store_true",
        help="maintainer override: publish a third-party ID from another source repository",
    )
    args = parser.parse_args()
    publish(
        [json.loads(entry.read_text(encoding="utf-8")) for entry in [args.entry, *args.additional]],
        args.previous, args.output, args.key, args.public_key, args.allow_source_change,
    )


if __name__ == "__main__":
    main()
