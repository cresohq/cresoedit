#!/usr/bin/env python3
"""Add a release entry to the Ed25519-signed CresoEdit catalog."""

import argparse
import json
import subprocess
import tempfile
from pathlib import Path


def openssl(*args):
    return subprocess.run(
        ["openssl", *map(str, args)], check=True, capture_output=True
    ).stdout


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

        indexed = {
            (entry["manifest"]["id"], entry["manifest"]["version"]): entry
            for entry in catalog["releases"]
            + catalog.get("image_tools", [])
            + catalog.get("paged_documents", [])
        }
        for entry in entries:
            identity = (entry["manifest"]["id"], entry["manifest"]["version"])
            if indexed.setdefault(identity, entry) != entry:
                raise ValueError("The published version points to a different archive")
        ordered = [indexed[identity] for identity in sorted(indexed)]
        # Kinds older clients cannot parse live in their own optional lists.
        separate = {"image-tool": "image_tools", "paged-document": "paged_documents"}
        catalog["releases"] = [
            entry for entry in ordered if entry["manifest"]["kind"] not in separate
        ]
        for kind, field in separate.items():
            entries_of_kind = [entry for entry in ordered if entry["manifest"]["kind"] == kind]
            if entries_of_kind:
                catalog[field] = entries_of_kind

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
