#!/usr/bin/env python3
"""Add release entries to the Ed25519-signed CresoEdit catalog.

One catalog entry describes one version. Its `manifest`, `sha256` and the archive
`<id>-<version>.zip` are the entry's own package, the only one older app versions read. Native
extensions list packages for further platforms in `packages` (`{"linux-x86_64": {"sha256": …}}`),
published as `<id>-<version>-<platform>.zip`; their manifests differ only in `platform`.
"""

import argparse
import json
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


def without_platform(manifest):
    return {key: value for key, value in manifest.items() if key != "platform"}


def add_entry(indexed, entry):
    """Add one package to the catalog index, as the entry's own package or a platform package."""
    manifest = entry["manifest"]
    identity = (manifest["id"], manifest["version"])
    current = indexed.get(identity)
    if current is None:
        indexed[identity] = {"manifest": manifest, "sha256": entry["sha256"]}
        return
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
        for entry in catalog["releases"]
        + catalog.get("image_tools", [])
        + catalog.get("paged_documents", [])
        + catalog.get("hex_editors", [])
        + catalog.get("tables", [])
        + catalog.get("github_stars", [])
        + catalog.get("extensions", [])
        + catalog.get("credential_extensions", [])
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
    }
    catalog["releases"] = [
        entry for entry in ordered if entry["manifest"]["kind"] not in separate
    ]
    for kind, field in separate.items():
        entries_of_kind = [
            entry for entry in ordered
            if entry["manifest"]["kind"] == kind and not needs_credentials(entry)
        ]
        if entries_of_kind:
            catalog[field] = entries_of_kind
    # CresoEdit 3.0 would install these and then never ask for the credential.
    credential = [entry for entry in ordered if needs_credentials(entry)]
    if credential:
        catalog["credential_extensions"] = credential
    return catalog


def needs_credentials(entry):
    """Whether the package needs a host that asks for its credential (`credential_help`)."""
    manifest = entry["manifest"]
    return manifest["kind"] == "extension" and "credential_help" in manifest


def asset_name(catalog, entry):
    """Release asset name of a package after `merge`: platform packages carry their target."""
    manifest = entry["manifest"]
    stem = f"{manifest['id']}-{manifest['version']}"
    platform = manifest.get("platform")
    published = next(
        item for field in (
            "releases", "image_tools", "paged_documents", "hex_editors", "tables", "github_stars", "extensions",
            "credential_extensions",
        )
        for item in catalog.get(field, [])
        if (item["manifest"]["id"], item["manifest"]["version"]) == (manifest["id"], manifest["version"])
    )
    if platform is None or published["manifest"].get("platform") == platform:
        return f"{stem}.zip"
    return f"{stem}-{platform}.zip"


def publish(entries, previous, output, key, expected_public_key):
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
    args = parser.parse_args()
    publish(
        [json.loads(entry.read_text(encoding="utf-8")) for entry in [args.entry, *args.additional]],
        args.previous, args.output, args.key, args.public_key,
    )


if __name__ == "__main__":
    main()
