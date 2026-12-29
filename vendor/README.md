# Patched upstream crates

Crates in this directory replace their crates.io release through `[patch.crates-io]` in the root
`Cargo.toml`, because they need a change that no usable release has. The directory is excluded from the
workspace, so workspace lints and the file-size ratchet do not apply to it. Keep every change minimal,
marked in the code, and listed here, and delete a crate as soon as a release has the change.
`./scripts/check.sh` fails when a crate here is not used, because the version no longer matches.

Each is a copy of its crates.io archive (`https://static.crates.io/crates/<name>/<name>-<version>.crate`)
without `Cargo.lock`, `.cargo-ok`, `.cargo_vcs_info.json`, and `Cargo.toml.orig`. To upgrade one, commit
the new release unmodified first, then the change.

The UI kit is not here: it is our own code, in [`kit/`](../kit/README.md).

## `zbus` 5.19.0 (`z-galaxy/zbus`, MIT)

The only zbus in the program, on Linux. AccessKit and `keepawake` have no release with zbus 6 yet, so `ashpd`
(0.13) and `notify-rust` (4.18) stay on their last releases with zbus 5: two versions cost 0.8 MiB of the program
file. SHA-256 of the archive:
`5db4be7c075cb421e4b7ee645541604239bd243ba7c357511f4ff3a74b555907`.

| File | Change |
|---|---|
| `src/message/field_code.rs`, `src/message/fields.rs`, `src/message/mod.rs` | Backport of the fix for [RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724) ([#2251](https://github.com/z-galaxy/zbus/pull/2251), in 6.9.0; there is no fixed 5.x release): ignore header fields with unknown codes instead of closing the connection. Test: `unknown_header_fields_and_flags_are_ignored`. |
| `src/message/header.rs` | Ignore unknown header flags too, as zbus 6 does. |
| `src/connection/builder.rs`, `src/connection/mod.rs`, `src/proxy/mod.rs` | `build_inner`, `add_match`, and `receive_signals` return a boxed future. Every crate that awaited them compiled the whole connection setup again. Never upstreamed; drop it when it gets in the way of an update. |

Delete the crate once `accesskit_unix`, `atspi`, and `keepawake` use a fixed zbus, and move `creso-core`, `ashpd`,
and `notify-rust` to that version in the same change.
