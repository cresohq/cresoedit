#!/usr/bin/env bash
# Writes the notices of the Rust libraries in the native library, which Settings → Licenses of the app shows. Run it
# when `Cargo.lock` changed. Needs cargo-about (`cargo install --locked --features cli cargo-about --version 0.9.3`).
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="${HERE}/../.."
TARGETS=(--target aarch64-linux-android --target armv7-linux-androideabi --target x86_64-linux-android
    --target aarch64-apple-ios --target aarch64-apple-ios-sim)
cargo about generate --locked --fail --format json -c "${ROOT}/about.toml" "${TARGETS[@]}" \
    --manifest-path "${HERE}/Cargo.toml" | python3 -I -c '
import json, sys

apache, texts = set(), {}
for license in json.load(sys.stdin)["licenses"]:
    crates = {"%s %s" % (used["crate"]["name"], used["crate"]["version"]) for used in license["used_by"]}
    if license["id"] == "Apache-2.0":
        apache |= crates
    elif license["id"] != "GPL-3.0-or-later":
        # Most texts differ only in who has the copyright, so each one is there once.
        lines = [line.strip() for line in license["text"].strip().splitlines()]
        owners = [line for line in lines if line.lower().startswith(("copyright (c)", "copyright ©", "copyright 20", "copyright 19"))]
        rest = [line for line in lines if line not in owners]
        if license["id"] == "MIT":
            rest = rest[next((at for at, line in enumerate(rest) if line.startswith("Permission is")), 0):]
        text = texts.setdefault((license["name"], " ".join(" ".join(rest).split())), ([], set(), rest))
        text[0].extend(owner for owner in owners if owner not in text[0])
        text[1].update(crates)
print("The Rust libraries of Smart Connect.\n\nUnder the Apache License 2.0, which is in this list on its own:\n")
print("\n".join("- " + name for name in sorted(apache)))
for (name, _), (owners, crates, rest) in sorted(texts.items(), key=lambda text: text[0]):
    listed = "\n".join("- " + crate for crate in sorted(crates))
    print("\n----\n\n%s:\n\n%s\n\n%s\n\n%s" % (name, listed, "\n".join(owners), "\n".join(rest).strip()))
' >"${HERE}/../shared/src/commonMain/composeResources/files/licenses/smart-connect.txt"
