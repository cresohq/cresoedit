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

At the moment there is none.

`zbus` was here until 5.19.2 came with the fix for
[RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724). AccessKit, `atspi`, and `keepawake` have no
release with zbus 6 yet, so `creso-core`, `ashpd` (0.13), and `notify-rust` (4.18) stay on zbus 5 as well. Move all
of them to zbus 6 in one change: two versions cost 0.8 MiB of the program file.
