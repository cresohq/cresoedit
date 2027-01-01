# Hello — a CresoEdit extension template

A complete starting point for a native CresoEdit extension: a Cargo project, its
`extension.toml`, and a GitHub Actions workflow that builds packages for `macos-aarch64`,
`linux-x86_64`, `linux-aarch64`, and `windows-x86_64` and attaches them to a release.

With a coding agent, paste this prompt and say what the extension should do:

```text
Read https://edit.creso.dev/extension-skill.md and build a CresoEdit extension that …
```

To do it yourself, copy this folder into a new repository (it is self-contained), then:

1. Change `id` in `extension.toml` to `your-name.something`, and `name`, `description`, and the
   package `name` in `Cargo.toml` (also update `dev_binary` to match it).
2. Build it: `cargo build`.
3. In CresoEdit, open **Settings → Extensions → ⋯ → Load Extension Folder…** and choose this folder. The
   extension appears with the **Development** label. Run **Say Hello** from the command palette
   or press the shortcut.
4. Change the code, run `cargo build`, and click **Reload** in the Extensions list. Changes to
   `extension.toml` are picked up the same way. If the manifest has a mistake, the list names the
   field, for example `commands[0].keybinding: unknown key …`.
5. Click the extension and then **Show Log** to see what it wrote to stderr and its recent errors,
   crashes, and timeouts.

## Package it yourself

The release workflow does this for you. To build a ZIP on your own machine, download the packager
from the CresoEdit release in `CRESOEDIT_REF` of the release workflow (no checkout of CresoEdit
needed; it needs Python 3.11 or newer):

```sh
cargo build --release
curl -fsSLO https://raw.githubusercontent.com/cresohq/cresoedit/v5.1.0/scripts/package-addon.py
python3 package-addon.py extension.toml packages --native target/release/creso-hello
```

On Windows, run the same commands in Git Bash with `python` instead of `python3` and
`target/release/creso-hello.exe` as the executable. Before `cargo build`, also run
`export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-C target-feature=+crt-static"`, as the
workflow does: otherwise the extension needs the Visual C++ Redistributable.

Then use **Settings → Extensions → ⋯ → Install Trusted Native ZIP…**. The packager sets `platform` in the ZIP to
your machine; the value in `extension.toml` only matters for the ZIP, never for a folder you load.

## Publish a release

Set `version` in `extension.toml`, commit, and push a matching tag:

```sh
git tag v0.1.0
git push origin v0.1.0
```

The `Release` workflow builds the extension on each platform and attaches
`your-name.hello-0.1.0-<platform>.zip` files to the release. Others install it with
**Settings → Extensions → ⋯ → Install from URL…** and the link of the release page (CresoEdit picks the package
for their machine) or of one ZIP. **Check for Updates** in its details later looks for a newer release in
the same repository.

Native extensions run with the user's permissions. CresoEdit shows who published the package
and asks before installing it.

This template, like the `creso-extension-api` SDK and its examples, is licensed under
`MIT OR Apache-2.0` (see `LICENSE-MIT` and `LICENSE-APACHE` in
[`crates/creso-extension-api`](https://github.com/cresohq/cresoedit/tree/main/crates/creso-extension-api)),
not under CresoEdit's GPL, so you can license your extension as you like.

See [Build a Rust extension](https://github.com/cresohq/cresoedit/blob/main/docs/extension-api.md)
for everything an extension can contribute: commands, status buttons, views, custom editors,
settings, and document sidebars.
