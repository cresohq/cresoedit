# Releasing CresoEdit

Maintainer notes for local app bundles, signed releases, Sparkle updates, the Linux packages, the `cresocli` packages, and the phone app.
End users only need the [install steps in the README](../README.md#install).

## Release checklist

Agents do every step themselves (AGENTS.md §6.3).

A stable app release follows this order:
1. [Extension list empty](#publish-extensions-before-each-app-release): `python3 -I scripts/extensions-to-release.py` lists nothing (the release script and workflows refuse otherwise).
2. [Branch cleanup](#clean-up-merged-branches): `python3 -I scripts/prune-merged-branches.py`, then `--delete`.
3. [User docs](#check-the-user-documentation): every **Unreleased** changelog entry is reflected in `docs/user/`.
4. [Function order](performance.md#memory-on-linux-function-order-and-freed-memory): on x86-64 Linux, record it with `python3 -I scripts/record-function-order.py` and commit `scripts/function-order/used.txt`. Skip this step when no such computer is at hand; an older list only saves less memory.
5. [Signing rehearsal](#rehearse-the-signed-cresocli-build): run **CLI Packages** with `macos=signed` on `main` and wait until it is green, before anything is tagged.
6. [Changelog](#release): move **Unreleased** under the new version and open it with `### Highlights` (3–5 bullets, plus a closing bullet thanking every `@login` credited in the release's entries).
7. [Phone app](#phone-app-releases): when `python3 -I scripts/mobile-release.py state` says that it changed, release it under its own version before publishing the desktop draft. Its GitHub release stays a draft while the Android app is only for testers on Google Play. Sending the Android app to Google (uploading or submitting anything in the Play Console) and the iPhone app to Apple (`scripts/ios-release.sh upload`, reviews) is not part of a release: the user allows each separately.
8. Tag and push the release commit.
9. The tag push starts the **App Release** workflow: it creates the draft and attaches the attested Linux, Windows, and `cresocli` packages and the signed macOS ZIP (built on `creso-mac`, which also signs the Windows setup program and `cresocli` for Windows). Wait until it is green.
10. Check that the draft has every file, then publish it.
11. [After publishing](#after-publishing): the **Published Release** workflow publishes the Sparkle feed, rebuilds the website, updates the README download links, the Homebrew cask, and the `cresocli` formula, and posts the announcement. Check that it is green; do failed steps by hand.
12. [Website](#update-the-website): end the report with the blog post and copy recommendation.

## Local app bundle

Install Python 3 and `cargo-about`, then build the bundle:

```bash
cargo install --locked --features cli cargo-about --version 0.9.3
./scripts/bundle-macos.sh
```

The bundle is written to `dist/CresoEdit.app`. Its dependency notices and asset licenses are in `Contents/Resources/Third-Party-Notices/`.

## Prerequisites for signed releases

The **App Release** workflow builds the macOS release on the `creso-mac` runner: the maintainer's Apple Silicon Mac with Xcode, `cargo-about`, a **Developer ID Application** certificate, an Apple `notarytool` Keychain profile, and the Sparkle key in the Keychain under the `cresohq` account. The build reads the repository’s `SPARKLE_PUBLIC_KEY` and `CRESO_ADDON_PUBLIC_KEY` variables, signs and notarizes `CresoEdit.app` (including Sparkle, the bundled Color Picker binary, and the voice of Live calls), and signs the Sparkle appcast with the Keychain key.

See [macOS Developer ID Signing & Notarization](macos-signing.md) for certificate and `notarytool` setup (`./scripts/macos-signing.sh check`). If the Sparkle key is on another Mac, import the original key so installed versions can verify the update.

The runner keeps the Sparkle tools in `~/Library/Caches/cresoedit-release/sparkle`, outside its checkout, so the Keychain keeps trusting them. The first release after the tools are built shows a Keychain prompt for `generate_keys` and `generate_appcast` on the Mac: choose **Always Allow**. Until someone answers it, the macOS job waits (it stops after 150 minutes). The runner's LaunchAgent only runs while the maintainer is logged in, with an unlocked Keychain.

The LaunchAgent (`~/Library/LaunchAgents/actions.runner.cresohq-cresoedit.cresoedit-mac.plist`) must not contain `SessionCreate`: with it, the runner gets its own security session in which the login Keychain is locked, and the notary check fails with `keychainLocked` although `./scripts/macos-signing.sh check` passes in a terminal. The runner's `svc.sh install` adds the key, so remove it after reinstalling the service (`/usr/libexec/PlistBuddy -c "Delete :SessionCreate" <plist>`) and reload the agent with `launchctl bootout` and `launchctl bootstrap gui/$(id -u) <plist>`.

## New update channel

For initial setup of a new update channel, generate the key and register its public half:

```bash
./scripts/build-sparkle.sh
target/sparkle/Release/generate_keys --account cresohq
target/sparkle/Release/generate_keys --account cresohq -p | gh variable set SPARKLE_PUBLIC_KEY -R cresohq/cresoedit
```

## Publish extensions before each app release

Run `python3 -I scripts/extensions-to-release.py` from the repository root with full Git history.
Publish every listed extension for all platforms first using **Publish Extension** in
`cresohq/cresoedit-addons` with the reviewed source commit. The new app may no longer run
older packages. Pull the resulting commits and repeat the command until it exits successfully
with an empty list. If the check reports changed sources, bump the package version first.

An extension needs a new version (and so a publish) only when files in its own
`extensions/<name>/` folder changed since its recorded commit, when `extension::VERSION`,
`session::VERSION`, or `protocol::VERSION` in `crates/creso-extension-api` went up, or when
someone bumped its version on purpose (for example to ship an SDK bug fix). Additive SDK
changes that keep every protocol version do not force a rebuild of the first-party extensions.
The **App Release** workflow refuses to create a draft while the release commit lists any
extension, and so do `./scripts/build-macos-release.sh`, the **Linux Packages** workflow for a
release tag, and the **Published Release** workflow before it publishes the feed.

A new language pack (an entry in `ADDONS` in `crates/creso-core/src/language_addons.rs`) also has
to be in the catalog before the app release, or users cannot install it. The list above does not
cover language packs; check them with
`cargo test --locked -p creso-ui --lib -- --ignored signed_catalog_has_every_language_pack` and
publish missing ones with **Publish Extension** (package: the language ID, such as `fish`).

The publishing workflow records each first-party version and build commit in
`extensions/released.toml`. For initial setup, sync the [caller workflow](../extensions/download-repo/.github/workflows/publish-extension.yml)
to the add-ons repository and set its `CRESO_RELEASE_RECORD_TOKEN` secret to a fine-grained
token with Contents read/write access only to `cresohq/cresoedit`. The add-ons repository's
default token cannot update this file. If recording fails after publishing, correct access
and rerun only the failed job.

First-party **Publish Extension** runs dispatched from `main` build macOS packages on the
Apple Silicon runner in `cresohq/cresoedit-addons` with labels
`[self-hosted, macOS, ARM64, creso-mac]`. Its LaunchAgent starts at login, including the first
login after a reboot. Community submissions use GitHub-hosted `macos-15`. Keep fork-run
approval set to `all_external_contributors` in the public add-ons repository, and review
workflow changes in fork PRs before approving their runs. The approval policy also applies
to returning external contributors, and review must catch any jobs requesting a self-hosted runner.

The main repository's macOS CI jobs use the same labels on pushes to `main` and for pull requests
from its own branches (merging or closing one stops its jobs there), and the
**App Release** workflow builds the signed macOS release there for a pushed tag or a dispatch.
Its separate LaunchAgent runs from `~/actions-runner-cresoedit`. macOS checks
of pull requests from forks run on GitHub-hosted `macos-15`. Keep fork-run approval set to
`all_external_contributors` in `cresohq/cresoedit` as well.

### Through a submission

Our extensions move to [`cresohq/cresoedit-extensions`](https://github.com/cresohq/cresoedit-extensions). From there they are published like community extensions, without a token for another repository:

1. Raise the version there, merge it into `main`, and wait for its CI.
2. In `cresohq/cresoedit-addons`, open a pull request that sets `commit` in `submissions/creso.<name>.toml` to that commit. **Check Submission** builds it on all four platforms.
3. Merge the pull request after the maintainer's approval. **Publish Submission** builds the commit again, signs the packages into the catalog, for all four platforms at once. A published version never changes: to add or replace a package, raise the version. One pull request per extension.

The scripts accept `creso.*` from that repository only (`FIRST_PARTY_REPOSITORY` in `scripts/extension-submission.py`), and there is no override. The catalog records no source for them, because older versions of CresoEdit refuse one.

### The Color Picker in the app packages

The macOS app and the Windows packages ship a published Color Picker. `crates/creso-extensions/bundled/packages.toml` pins its version and checksums, and packaging stops when the package is missing or differs. After a new version is published, run `python3 scripts/bundled-color-picker.py --update` (Python 3.11 and OpenSSL 3, not the ones of macOS) and commit the result. For a signed macOS app, `scripts/sign-bundled-addon.sh` signs the program in the package again, because Apple notarizes only programs with our Developer ID.

### Tried with the editor

The workflow **Own Extensions** installs our extensions into the current editor code and uses each one. CI runs it when the SDK or the extension system changed, with the published packages and with their current source. **App Release** runs it with the published packages: publish a release only when it is green.

## Publish the extension SDK

The extension SDK, [`creso-extension-api`](../crates/creso-extension-api), is published on crates.io under its own [semver](https://semver.org) version (`version` in its `Cargo.toml`), independent of the app. It is never published automatically: the upload waits for the maintainer's approval, because a version on crates.io can be yanked but never deleted or replaced.

**Before a release.** When the SDK changed since its last version on crates.io, raise its `version` in the release commit: a patch for fixes, a minor version for additions that keep existing code compiling, and a major version for a raised protocol version or any breaking change of its Rust API. A protocol addition can still be a breaking Rust change, for example a new field of a struct without `#[non_exhaustive]`; `cargo-semver-checks` decides. The checks help:

- The CI job `sdk-semver` runs `cargo-semver-checks` (a pinned version) against the newest version on crates.io whenever a pull request or push changes the SDK, and fails when a breaking change comes without a major version. Locally: `cargo install --locked cargo-semver-checks`, then `python3 -I scripts/sdk-release.py semver`.
- The **App Release** workflow runs `python3 -I scripts/sdk-release.py check-release` before it creates the draft. It packages the SDK and fails when its version is already on crates.io with other sources. When crates.io cannot be reached, it warns instead of blocking the release; run it again by hand before you publish the draft. Ordinary pull requests are not blocked by it, and tags made before this check skip it.
- `./scripts/check.sh` packages and builds the SDK on its own (`cargo package --locked -p creso-extension-api`, also through `python3 -I scripts/sdk-release.py package`), so a file missing from its `include` list fails early.

**The regular step.** After the release is published, the **Published Release** workflow checks whether the SDK version is on crates.io (`sdk-version`). When it is new, the `publish-sdk` job waits in the `crates-io` environment: open the run, check the version, and click **Approve and deploy**. It then runs `cargo publish` with a token from crates.io Trusted Publishing that expires after 30 minutes; the repository has no crates.io secret. When the version is already on crates.io, nothing happens and nothing asks for approval. **Re-run failed jobs** reuses the earlier answer of `sdk-version` and asks for approval again, but `publish-sdk` checks crates.io once more and skips the upload when the version arrived in the meantime. A failed upload blocks nothing else of the release: fix the cause and rerun the job.

**One-time setup.** Version 1.0.0 was uploaded by hand on 2026-12-22 from the tag `v4.0.0`, because Trusted Publishing can only be added to a crate that exists. The template and the docs name the crates.io version since then. The regular step needs these two settings:

- On the crate's page: **Settings → Trusted Publishing**, GitHub, owner `cresohq`, repository `cresoedit`, workflow filename `release.yml`, environment `crates-io`.
- In `cresohq/cresoedit`: **Settings → Environments → `crates-io`**, with **Required reviewers** set to the maintainer and **Deployment branches and tags** limited to tags `v*`.

Each new SDK version gets a row in the table under "Which SDK version" in `docs/extension-api.md` with the CresoEdit release that published it, because the template still takes the packager (`package-addon.py`) from a release tag. Raise the version requirement in the template's `Cargo.toml` and in `docs/extension-api.md` when the template uses something new; `scripts/check-extension-template.py` checks that both name the same requirement and that the checkout satisfies it.

**A broken version.** Yank it so new projects do not pick it (`cargo yank --version X.Y.Z creso-extension-api`, with a token of the maintainer's account), then publish a fixed version with the next patch number. Yanked versions stay downloadable for projects whose `Cargo.lock` names them; `cargo yank --undo` reverses it. A version can never be uploaded again with other contents.

## Clean up merged branches

List the branches whose work is already in `main`, including squash-merged ones (the branch tip is the head of a merged pull request), then delete them:

```bash
python3 -I scripts/prune-merged-branches.py --verbose
python3 -I scripts/prune-merged-branches.py --delete
```

It covers the remote branches on `origin` and your local branches. It keeps `main`, `sparkle-feed`, branches with an open pull request, branches of issues labeled `agent:working`, and branches checked out in a worktree. Without `--delete` it only lists them.

## Check the user documentation

Read every entry under **Unreleased** in the changelog and check that `docs/user/` describes it: new and changed settings, shortcuts, and features are documented, and removed ones are gone. Agents answer user questions from these files (through the `search_docs` and `get_doc` tools of the built-in MCP server), so a gap here becomes a wrong answer. Fix gaps in a commit before the release commit.

## Release

Before tagging, do the [signing rehearsal](#rehearse-the-signed-cresocli-build). Commit the workspace version bump, lockfile, and versioned changelog entry on `main`. Rename **Unreleased** to the version and open it with a `### Highlights` section: 3–5 short bullets on what users will notice most, above the detailed entries (an optional `### Note from the maintainer` may come first). When entries in the release thank outside reporters or contributors (`Thanks @<login> …`), end the Highlights with one more bullet that names them all, for example `- Thanks to @a, @b, and @c for reports and contributions!`; it does not count toward the 3–5 and goes into the release notes and the announcement with the other Highlights. The GitHub release notes are this section, and the release workflow refuses a version without Highlights (`scripts/release-notes.sh`). In the same commit, move the CresoEdit tag of the extension template to the new version (`CRESOEDIT_REF` in its release workflow, and the tag in its README and in `docs/extension-api.md`; `scripts/check-extension-template.py` fails when they differ), and remove the **After vX.Y.Z** marks in `docs/extension-api.md` for features the release contains. When the extension SDK changed since its last version on crates.io, raise its version as described in [Publish the extension SDK](#publish-the-extension-sdk). Run the checks, then tag and push the release commit:

```bash
tag=v1.2.0
./scripts/check.sh &&
git tag -a "$tag" -m "CresoEdit $tag" &&
git push --atomic origin main "refs/tags/$tag"
```

The tag push starts the **App Release** workflow (`.github/workflows/app-release.yml`):

1. It checks that every extension is published, that the tag matches the workspace version, and that the changelog section has Highlights, then creates the draft `CresoEdit vX.Y.Z` with those notes (or updates the notes of an existing draft).
2. The **Linux Packages** workflow builds the eight Linux packages on GitHub; the workflow checks them against their `.sha256` files and uploads both.
3. The **Windows Packages** workflow builds the portable ZIP and the setup program on GitHub and installs, upgrades, and uninstalls the setup program once. The `creso-mac` runner checks them against their `.sha256` files, signs the setup program and the `cresocli` package for updates (see [Signed Windows updates](#signed-windows-updates)), and uploads them.
4. At the same time the `creso-mac` runner builds, signs, notarizes, and staples the app with `./scripts/build-macos-release.sh` and uploads `CresoEdit-vX.Y.Z-macOS-arm64.zip` and the signed `appcast.xml`.
5. The **CLI Packages** workflow builds and checks the four packages of the `cresocli` command (see [cresocli packages](#cresocli-packages)); the workflow checks them against their `.sha256` files and uploads both.

GitHub attests every package and the ZIP (`gh attestation verify <file> --repo cresohq/cresoedit`), and the files are uploaded by GitHub Actions, not by a person. If a job fails, fix the cause and start the workflow again for the same tag: **Actions → App Release → Run workflow** with `release_tag`, or `gh workflow run app-release.yml --ref main -f release_tag=v1.2.0`. It reuses the draft and replaces its files. A rerun takes the workflow files from `main` but builds the tag's code and scripts, so a fix in the app or its build scripts needs a new patch version and tag.

Once the run is green, open the draft, check that it lists 34 files (the macOS ZIP, `appcast.xml`, eight Linux packages with their `.sha256` files, the two AppImage `.zsync` files, the Windows ZIP and setup program with their `.sha256` files, the setup program's `.minisig`, the four `cresocli` packages with their `.sha256` files, and the `.minisig` of the one for Windows), and click **Publish release**. GitHub then runs **Published Release**, which does the rest (see [After publishing](#after-publishing)).

To test a signed macOS build on your Mac without a draft, run `./scripts/build-macos-release.sh` (`--unsigned` for an ad-hoc build, `--out <dir>` for the output folder; by default a new folder under `dist/release/`).

## Linux packages

`scripts/package-linux.sh` builds the Linux packages for the machine it runs on, with one `.sha256` file per package:

| Package | File name |
| --- | --- |
| AppImage | `CresoEdit-X.Y.Z-x86_64.AppImage`, `CresoEdit-X.Y.Z-aarch64.AppImage` |
| Debian package | `cresoedit_X.Y.Z_amd64.deb`, `cresoedit_X.Y.Z_arm64.deb` |
| pacman package (Arch) | `cresoedit-X.Y.Z-1-x86_64.pkg.tar.zst`, `cresoedit-X.Y.Z-1-aarch64.pkg.tar.zst` |
| Archive | `cresoedit-X.Y.Z-linux-x86_64.tar.gz`, `cresoedit-X.Y.Z-linux-aarch64.tar.gz` |

The in-app updater on Linux finds an update by these names in the latest GitHub release and refuses a package without its `.sha256` file, so a release needs both. The names and the layout (`lib/cresoedit/` with the binary, the voice of Live calls, and the `package-kind` marker, `bin/cresoedit`, `share/`) are shared with `crates/creso-update`; change them together. The packages are not signed: the checksum guards the download, and GitHub's HTTPS guards the checksum.

The pacman package is built without `makepkg`, so it also builds on Ubuntu. CresoEdit downloads an update of it and shows the `pacman -U` command that installs it. It is not in a pacman repository, so `pacman -Syu` does not update it. It is not signed, and pacman refuses unsigned packages from a URL, so users download the file first. The Linux Packages workflow installs the x86_64 package in a clean Arch container.

Each AppImage also gets a `CresoEdit-X.Y.Z-<arch>.AppImage.zsync` file (no `.sha256`) and carries the update information `gh-releases-zsync|cresohq|cresoedit|latest|CresoEdit-*-<arch>.AppImage.zsync`, plus `X-AppImage-Name`, `-Version`, `-Arch`, `-Homepage`, and `-UpdateURL` in its desktop entry. AppImageUpdate and AppImage managers (AppManager, Gear Lever) use them to find and download only the changed blocks of the latest release. The Linux Packages workflow checks all of this for every build, and the App Release workflow uploads both `.zsync` files.

Releases carry only these versioned names. Releases up to 3.5.0 also had copies without the version (`CresoEdit-x86_64.AppImage`, `CresoEdit-macOS-arm64.zip`, …); from 3.6.0 on, `…/releases/latest/download/<name>` links do not work, so link to a version (see [Update the README download links](#update-the-readme-download-links)) or to the release page.

They are built by the **Linux Packages** workflow, which builds on Ubuntu 24.04 (`ubuntu-24.04` and `ubuntu-24.04-arm`, glibc 2.39) and publishes nothing itself. The **App Release** workflow calls it for a release tag and uploads the packages to the draft (see [Release](#release)). To test a build by hand, run it from `main`; it checks out the tag given as `release_tag` (or builds `main` without one) and keeps the packages as workflow artifacts:

```bash
gh workflow run linux-packages.yml --ref main -f release_tag=v1.2.0
```

Every package carries the license under `share/doc/cresoedit/`: `copyright`, the GPL text as `LICENSE.txt`, and `Third-Party-Notices/` with the same notices as the macOS bundle. The AppImage and the archive add the licenses of the keyboard libraries they bring along (`packaging/linux/licenses/`), and the AppImage adds the license of its runtime. When you raise `APPIMAGE_RUNTIME_VERSION` in the script, update the three checksums below it.

A release published without Linux packages still works: Linux users get an "Update available" notice that opens the release page.

To build locally instead, install `cargo-about` (see above), ImageMagick, `bsdtar` (`libarchive-tools` on Ubuntu) and `zstd` for the pacman package, CMake, `glslc` and `libvulkan-dev` (Arch: `shaderc`, `vulkan-icd-loader`) for the voice of Live calls, and the [Linux build packages](../README.md#build-from-source), then run `./scripts/package-linux.sh`. The packages land in `dist/linux/` (`--out <dir>` for another folder; agents use one under `target/`, see AGENTS.md §6.1) and need the glibc of the build machine or a newer one. `--formats` limits the build to some of `appimage`, `deb`, `pacman`, and `tar.gz`. The script downloads `appimagetool` and the AppImage runtime once into `target/linux-packaging/tools/` and checks them against pinned SHA-256 sums.

## Windows package

The **Windows Packages** workflow (`.github/workflows/windows-packages.yml`, on `windows-2025`) builds the Windows x64 packages and publishes nothing itself; the **App Release** workflow calls it for a release tag. To test a build by hand, run it from `main` and download the workflow artifact:

```bash
gh workflow run windows-packages.yml --ref main
```

After building, it runs `scripts/check-windows-setup.sh`: a real install, upgrade, and uninstall for the runner's user, with the Explorer and `PATH` entries. That script refuses to run outside GitHub Actions.

The packages come from `scripts/package-windows.sh`, which also builds them locally in Git Bash on Windows with the MSVC toolchain. It needs `cargo-about` (see above), and for the voice of Live calls CMake and LLVM 22 or later (the installer from llvm.org, or `winget install LLVM.LLVM`) next to the C++ build tools of Visual Studio with their CMake component; `scripts/build-voice.sh` downloads the pinned Vulkan SDK (about 280 MB) into a temporary folder and installs nothing. It signs the setup program for in-app updates only when asked to (see [Signed Windows updates](#signed-windows-updates)). It writes these files to `target/windows-packages/` (`--out <dir>` for another folder; never `dist/`, see AGENTS.md §6.1):

- `cresoedit-X.Y.Z-windows-x86_64.zip`, the portable package, and its `.sha256` file.
- `cresoedit-X.Y.Z-windows-x86_64-setup.exe` and its `.sha256` file: the per-user setup program from `crates/creso-setup`, with the unchanged ZIP appended.
- `cresoedit-X.Y.Z-windows-x86_64-setup.exe.minisig`: its signature, only when `CRESO_WINDOWS_SIGNING_KEY` is set.

The ZIP holds one `CresoEdit/` folder:

| Path | Content |
| --- | --- |
| `cresoedit.exe` | The app for the Windows subsystem, so the Explorer and the Start menu open no console window. It is the console program with only the subsystem field of its header changed (like `editbin /SUBSYSTEM:WINDOWS`), so both are built once. |
| `bin/cresoedit.exe` | The same program as a console program, for terminals (`--help`, `--version`) and the Creso Pilot checks gate, which uses it when it is there. |
| `cresoedit-whisper.exe`, `whisper.dll` | Whisper for graphics cards (see [Remote Companion](remote-companion.md)); uses the `ggml*.dll` of the voice. |
| `cresoedit-voice.exe`, `ggml*.dll` | The voice of Live calls (see [Remote Companion](remote-companion.md)) with its graphics part and the code for different processors, about 57 MB (18 MB in the ZIP). |
| `addons/creso.color-picker.zip` | The bundled Color Picker, found next to `cresoedit.exe`. |
| `LICENSE.txt`, `Third-Party-Notices/` | The GPL text, the `cargo about` notices for `x86_64-pc-windows-msvc`, and the notices in `licenses/`, Codicons, and VS Code Icons. |

Both programs carry the icon (`packaging/windows/cresoedit.ico`, made from the branding PNG with `scripts/make-windows-icon.ps1`) and version information from `crates/creso-app/build.rs`; GPUI adds the application manifest. Everything is built with the static C runtime (`+crt-static`), so a clean Windows needs no Visual C++ Redistributable. Before packing, the script checks the Whisper CPU flags (as on Linux), the version Windows shows for both programs, their subsystems, and with `scripts/check-windows-binary.py` that the programs load only DLLs that ship with Windows. `ggml-vulkan.dll` also needs the `vulkan-1.dll` that graphics drivers install, and is left out without it. `scripts/check-windows-voice.sh` starts the voice from the finished folder. Delete `target/windows-packaging/` and `target/windows-packages/` when you are done with a test build.

### Setup program

The setup program installs into `%LOCALAPPDATA%\Programs\CresoEdit` without admin rights. It stages the new files in a sibling folder, renames the old install aside and the new one into place, and only then writes the registry, so a failed step restores the previous install and registry values (`RolledBack`). Upgrades refuse while a file of the install is open, refuse foreign folders without an `install.json` record and downgrades (unless `--allow-downgrade`), and move files the user added into the new install. Each run also removes `CresoEdit.setup-new-…` folders that an earlier run could not delete, and after a successful install old `setup-old-…` and `setup-failed-…` folders (files the user added move into the install first), unless one of their files is in use. An interactive run then opens the Start menu shortcut through Explorer, so CresoEdit gets the user's normal rights and the new `PATH`. Uninstall deletes only files the record names, then empty folders, and removes only registry entries that still point at that folder. It never deletes a folder with its contents, and it never touches `%APPDATA%\cresoedit`. It writes, all under `HKEY_CURRENT_USER`:

| What | Where | When |
| --- | --- | --- |
| Uninstall entry | `Software\Microsoft\Windows\CurrentVersion\Uninstall\CresoEdit` | always |
| Start menu shortcut | `%APPDATA%\Microsoft\Windows\Start Menu\Programs\CresoEdit.lnk` | always |
| Explorer menu | `Software\Classes\{*,Directory,Directory\Background}\shell\CresoEdit` | `--explorer` or yes at the prompt |
| `PATH` entry | `<install>\bin` appended to `Environment\Path`, other entries kept as written | `--path` or yes at the prompt |

Try it without touching your profile with `--sandbox <dir>`: everything, including a `registry.json` in place of the registry, then goes into `<dir>`. CresoEdit does not start from a sandbox unless you add `--launch`; it would open your real settings and chats. `cargo test -p creso-setup` runs the real program this way (`tests/setup_exe.rs`).

### First release with Windows packages

Once, before the first release that carries Windows packages, run **Publish Extension** with `platforms` set to `windows` for every native extension that `extensions-to-release.py` does not list. Listed ones get their Windows package with `all`; for the others the check does not notice that it is missing.

### Signed Windows updates

In-app updates on Windows download the setup program of the latest release, check its `.sha256` file and its [minisign](https://jedisct1.github.io/minisign/) signature (Ed25519, free tools, no certificate authority), and let it install while CresoEdit is closed. `WINDOWS_RELEASE_KEY` in `crates/creso-update/src/signature.rs` pins the release key; with `None` Windows would look for no releases and install nothing.

- **Signature.** The release asset `cresoedit-X.Y.Z-windows-x86_64-setup.exe.minisig` signs the setup program with the trusted comment `cresoedit-update file:<asset name>`. The app accepts only a signature by the pinned key whose trusted comment names exactly the file the release lists, so a validly signed older or other setup program cannot be passed off as the new one. Without a pinned key, a signature asset, or a matching signature nothing is installed, and the download is deleted.
- **Hand-over.** The verified program is kept in `%LOCALAPPDATA%\cresoedit\updates\` until the user clicks **Restart and Install**. CresoEdit then quits the usual way (running saves finish, unsaved tabs are backed up) and, as it exits, starts the program with `install --update --restart --result <file>`. Setup waits up to a minute for CresoEdit to exit, upgrades the existing install (never installs fresh, never downgrades, restores the previous version if a step fails), starts CresoEdit again (the previous version when the update failed), and writes the outcome to `%APPDATA%\cresoedit\update-result.json`. The next start shows a failure as a notice and deletes the setup program.
- **Keys.** The release key was made once (2026-12-22), in a terminal on the Mac of the `creso-mac` runner: `./scripts/windows-release-key.sh create`. It asks for a password, writes the encrypted key to `~/Library/Application Support/cresoedit-release/windows-release.key`, stores the password in the login Keychain (`cresoedit-windows-release-key`), signs and checks a test file, and prints the public key for `WINDOWS_RELEASE_KEY`. Back up the key file and its password: installed copies trust only this key, so a lost key means that everyone has to install the next version by hand. The key never goes into this repository, a GitHub secret, or a runner you do not control.
- **Signing.** The **App Release** workflow signs on `creso-mac` with `./scripts/windows-release-key.sh sign <setup.exe>`, which also checks the signature with the key pinned in the released code. While no key is pinned, it uploads the packages unsigned and prints a warning. By hand on Windows: `read -rs CRESO_SIGNING_PASSWORD && export CRESO_SIGNING_PASSWORD`, then `CRESO_WINDOWS_SIGNING_KEY=<secret key file> ./scripts/package-windows.sh` signs while packaging (reading the password keeps it out of the shell history). On its own: `cargo run -p creso-update --example sign_setup -- sign <key> <setup.exe>` (or `minisign -S -s <key> -m <setup.exe> -t "cresoedit-update file:<name>"`), and `… verify <public key file> <setup.exe>` or `… verify-release <setup.exe>` (the pinned key) checks it with the app's own code. The same commands take the `cresocli` ZIP. `… keygen <folder>` makes an unencrypted throwaway pair for tests; never sign a release with it.
- **Offline rehearsal.** A Windows debug build can run the whole update against local files, without a pinned key. With `CRESO_DEBUG_PROFILE=<absolute dir>` set (nothing below counts without it):
  - `CRESO_DEBUG_UPDATE_FEED`: a loopback `http://127.0.0.1:<port>/…` address that answers like GitHub's latest-release JSON, with its asset links on the same server. Debug builds on Linux and macOS take it too, for `cresocli update` and for installing `cresocli` from the settings (its release must have the version of the build).
  - `CRESO_DEBUG_UPDATE_KEY`: the base64 line of a throwaway public key.
  - `CRESO_DEBUG_SETUP_SANDBOX=<absolute dir>`: the folder of a `setup install --sandbox <dir>` install. The app started from that install's `LocalAppData\Programs\CresoEdit` counts as a setup install, and the setup program it hands over to gets `--sandbox`, so it writes `registry.json` there and never touches the user's registry.
  - Release builds compile none of this (`crates/creso-update/src/rehearsal.rs`).

## cresocli packages

The `cresocli` command ([agent chat in the terminal](user/cli.md), `crates/creso-cli`) ships with every app release, under the same version, tag, and changelog. `scripts/package-cli.sh` builds the package for the machine it runs on, with a `.sha256` file:

| Package | Built on |
| --- | --- |
| `cresocli-X.Y.Z-linux-x86_64.tar.gz` | `ubuntu-24.04`, static musl build |
| `cresocli-X.Y.Z-linux-aarch64.tar.gz` | `ubuntu-24.04-arm`, static musl build |
| `cresocli-X.Y.Z-macos-arm64.tar.gz` | `creso-mac`, signed and notarized |
| `cresocli-X.Y.Z-windows-x86_64.zip` | `windows-2025`, static C runtime; `creso-mac` signs it for `cresocli update` (`.minisig`) |

Each holds one folder `cresocli/` with the program, `README.txt` (how to install it on that system, from `packaging/cli/`), `LICENSE.txt`, and `Third-Party-Notices/` (only the dependencies of `cresocli`, and on Linux the license of musl). The names must not start with `cresoedit` or `CresoEdit`: the in-app updater, the cask, and the README links look for those. Do not rename the packages or move the program inside them: every installed `cresocli update` looks for exactly these names and for `cresocli/cresocli` (`cresocli/cresocli.exe` on Windows), and starts the new program with `--version` before it replaces the old one (`crates/creso-update/src/cli.rs`).

- **Linux.** The program is linked statically, so it runs whatever glibc the system has, and without graphics libraries. The script fails when the program needs any library.
- **macOS.** The program gets the same Developer ID signature and hardened runtime as the app (see [macOS signing](macos-signing.md)). Apple cannot staple a notarization ticket to a plain program, so macOS looks it up online at the first start. The script does the same lookup (`codesign --check-notarization`) and fails when macOS does not find the ticket.
- **Windows.** The program links the C runtime statically; `scripts/check-windows-binary.py` fails when it needs a DLL that Windows does not have. `cresocli update` and the installation from the app take the ZIP only with a `.minisig` by the [release key](#signed-windows-updates), like the setup program. The workflow makes it on `creso-mac`, and a release without it fails.
- **Check.** `scripts/check-cli-package.sh <archive>` checks the checksum and the files, and starts the packaged program with `--version` (it must match the release tag) and `--list-providers` (no agent may be installed). The workflow runs it for Linux in clean Ubuntu 22.04 and Debian 12 containers without a network. On the Mac, a sandbox hides the folders in which agents are installed.

The **CLI Packages** workflow (`.github/workflows/cli-packages.yml`) builds all four and publishes nothing itself; the **App Release** workflow calls it for a release tag. To test a build by hand, run it from `main` and download the workflow artifacts. `macos` can be `signed` (default), `unsigned`, or `skip`:

```bash
gh workflow run cli-packages.yml --ref main -f macos=signed
```

Locally, `./scripts/package-cli.sh` writes to `target/cli-packages/` (`--out <dir>` for another folder). It needs `cargo-about` (see above); on Linux also `musl-gcc` (`musl-tools` on Ubuntu, `musl` on Arch) and `rustup target add <arch>-unknown-linux-musl`; on macOS `--unsigned` when you have no certificate; on Windows Git Bash and the MSVC toolchain.

### Rehearse the signed cresocli build

Before each release, run the workflow on `main` with `macos=signed` (the command above) and wait until it is green. It publishes nothing, takes about five minutes, and finds an expired certificate, a locked Keychain, or a broken notary profile before a tag exists. The app is signed and notarized with the same certificate and profile. A green `macos-arm64` job means that Apple accepted the program and that macOS finds its ticket, which is what Gatekeeper checks after a browser download.

## Phone app releases

The phone app (`mobile/`) has its own version, changelog ([`mobile/CHANGELOG.md`](../mobile/CHANGELOG.md)), and releases with the tag `mobile-vX.Y.Z`, so nobody gets an update because only the desktop app changed.

**For now, the Android app is only for testers on Google Play** (decided 2026-12-27). Google requires 12 testers who stay for 14 days in a row before the app may go public, and a free download would leave them no reason to sign up. So the GitHub release of a phone version stays a **draft**, which only maintainers see, and its bundle goes into the closed test. Offering the APK on GitHub can follow once the app is public on Google Play.

As part of every desktop release, run

```bash
python3 -I scripts/mobile-release.py state
```

and release the phone app too when it says that the app changed. When it says that the last tag has no release or that its draft lacks files, run the workflow for it again or release a newer version. Do it before you publish the desktop release, whose notes may mention the app. Without the [signing key](#the-android-signing-key), skip it and tell the maintainer that the key is missing; the desktop release does not depend on it.

1. Raise `versionName` and `versionCode` (by one) in `mobile/androidApp/build.gradle.kts`, and `MARKETING_VERSION` and `CURRENT_PROJECT_VERSION` in `mobile/iosApp/Config.xcconfig` to the same values. The first release is 1.0.0 with code 1, as they are now.
2. Rename **Unreleased** in `mobile/CHANGELOG.md` to the version, open it with `### Highlights` like in the desktop changelog, and commit both to `main`.
3. Tag and push:

   ```bash
   tag=mobile-v1.1.0
   git fetch --tags && python3 -I scripts/mobile-release.py check-release "$tag" &&
   git tag -a "$tag" -m "CresoEdit phone app ${tag#mobile-v}" &&
   git push --atomic origin main "refs/tags/$tag"
   ```

4. The **Phone App Release** workflow (`.github/workflows/mobile-release.yml`) checks the version, runs the app's tests, and builds the APK and the bundle for Google Play on GitHub without a key. The `creso-mac` runner signs both, GitHub attests them, and a draft gets `CresoEdit-X.Y.Z-android.apk` and `CresoEdit-X.Y.Z-android.aab`, each with its `.sha256`. After a failed run, start it again with `gh workflow run mobile-release.yml --ref main -f release_tag=mobile-v1.1.0`. The draft is complete when the job `sign` is green: the job `iphone` after it is for [the iPhone app](#the-iphone-app), and Android never waits for it.
5. **Only when the user explicitly allows it for this version** (a desktop release or "release the phone app" is not enough), and not while Google still reviews an earlier version: upload the `.aab` in the Play Console under **Test and release → Testing → Closed testing**, with the highlights as release notes. The tester list is the Google Group `cresoedit-android-testers@googlegroups.com`. Do not publish the draft.

   The first version with Live needs more in the Play Console under **App content**: declare the microphone foreground service (`FOREGROUND_SERVICE_MICROPHONE`: a call the user starts, which goes on in the background until they hang up), and check that **Data safety** and the privacy policy cover the microphone. Google asks for a video of the feature there.

Once the app is public and the APK is offered on GitHub as well, publish the draft with exactly this command (in the browser, **Set as the latest release** would have to be off), and add the download to `docs/user/remote-companion.md`:

```bash
gh release edit "$tag" --draft=false --latest=false
```

A phone release must never be the repository's *latest* release: installed Linux copies look there for updates, and the website for its downloads. After publishing, the job `keep-latest` checks that and makes the newest desktop release the latest again if necessary. Wait until it is green.

A copy from GitHub looks for a new `mobile-v` tag with a published release at most once a day (`AppUpdates` in `mobile/shared`) and links to the release page. Copies from Google Play and the iPhone app never do.

### The Android signing key

One key signs every build of the app, wherever people get it. Android installs an update only when it has the same application ID (`dev.creso.edit`) and the same key as the installed app, so a lost key means that everyone has to delete the app and pair their computers again.

- **Create it once**, in a terminal on the Mac of the `creso-mac` runner, in a checkout of this repository: `./scripts/android-release-key.sh create`. It asks for a password, writes `~/Library/Application Support/cresoedit-release/android-release.jks`, stores the password in the login Keychain (`cresoedit-android-release-key`), and writes the fingerprint of the certificate to `mobile/release-certificate.sha256`. Commit that file; until then, no release can be signed.
- **Back up** the `.jks` file and its password, for example in a password manager. Neither goes into this repository, a GitHub secret, or a chat. `./scripts/android-release-key.sh pin` writes the fingerprint again when only that file is missing. To restore the key, put the file back and add the password with `security add-generic-password -a cresoedit -s cresoedit-android-release-key -w` (it asks for it).
- **Signing.** `./scripts/android-release-key.sh sign <in> <out>` signs an APK or a bundle (`.aab`) and refuses a result whose certificate is not the pinned one. It needs a JDK (`brew install openjdk@21`) and the Android build tools (`~/Library/Android/sdk`).
- **Registration.** Google requires developers to register the application ID and the key for apps outside Google Play, too: since September 30, 2026 in some countries, worldwide from 2027. `dev.creso.edit` is registered with the fingerprint in the Play Console (**Android developer verification**) since 2026-12-27.
- **Google Play.** For a new app, Google Play signs with a key of its own by default. Choose **Change key** under **Play app signing** and give it a copy of our key. This is possible only until the first release in the open testing or production track; do it before the first tester installs the app. Otherwise, copies from GitHub and from Google Play cannot update each other.

### The iPhone app

The iPhone app is also the iPad app. It has the version and the tag of the Android app. It is never on GitHub: people get it from TestFlight and the App Store. The job `iphone` of the **Phone App Release** workflow builds and signs it on `creso-mac` after the Android app and leaves `CresoEdit-X.Y.Z-ios.ipa` in `~/Library/Application Support/cresoedit-release/iphone/` on that Mac. It sends nothing to Apple. Without the [credentials](#the-apple-account) it ends with a warning.

Version 1.0.1 was the first one sent to Apple; `mobile-v1.0.0` has no iPhone app.

The first version after 1.1.0 is the first one with the share extension and the extension that shows a Live call. Before its build, register both and the app group once (steps 3 and 4 of [the Apple account](#the-apple-account)).

Sending a build to Apple, submitting it for review, and releasing it each need the maintainer's explicit permission. In a checkout of this repository on that Mac:

```bash
ipa="$HOME/Library/Application Support/cresoedit-release/iphone/CresoEdit-1.1.0-ios.ipa"
./scripts/ios-release.sh validate "$ipa"   # Apple checks it; nothing is published
./scripts/ios-release.sh upload "$ipa"     # App Store Connect, for TestFlight
```

1. `upload` accepts only an app that was built from its pushed tag, because [the license](../mobile/LICENSE) requires public source code for every version in a store. It adds the version to `mobile/iosApp/releases.txt`: commit that to `main`. `mobile-release.py state` reads that file: it says when Apple never got the version of the last tag.
2. After some minutes the build is under **TestFlight** in App Store Connect. Internal testers (up to 100 people of the team) get it at once. For other testers, fill in **Test Information** and submit it to the beta review.
3. Go through [the test list](../mobile/store/test-on-iphone.md) on a real iPhone and iPad.
4. For the App Store, create the version, paste the texts from [`mobile/store/`](../mobile/store/README.md), add the screenshots (`./scripts/ios-screenshots.sh`), choose the build, and submit it for review.
5. Only when people can really install it, say so in `docs/user/remote-companion.md`.

Apple accepts each build number once, so a rejected build needs a new version with a new tag. To build by hand, check out the tag and run `./scripts/ios-release.sh build`; the app is then in `target/ios`.

`-exportArchive` could also upload by itself, but there are reports that this fails with an API key. Therefore the script signs first and uploads with `altool`, as [Apple describes](https://developer.apple.com/help/app-store-connect/manage-builds/upload-builds). Apple raises the oldest accepted Xcode every spring: `OLDEST_SDK` in `scripts/check-ios-app.py` follows [the requirements](https://developer.apple.com/news/upcoming-requirements/).

### Notifications of the iPhone app

Once, before the first version with notifications, by the owner of the Apple account:

1. Set up [the push server](../push/README.md#set-it-up).
2. On [developer.apple.com](https://developer.apple.com/account/resources/identifiers/list), open the App ID `dev.creso.edit` and turn on **Push Notifications**.
3. Register the App ID `dev.creso.edit.notifications` (explicit) with the capability **App Groups** and the group `group.dev.creso.edit`, which the [share extension](#the-apple-account) uses as well. It is the extension that decrypts notifications.

`ios-release.sh build` checks that the signed app and its extensions really have these rights, and names what is missing.

Before a version with notifications is released, also update the privacy policy and the forms of both stores, see [`mobile/store/notifications.md`](../mobile/store/notifications.md).

### The Apple account

Once, by the owner of the account in the Apple Developer Program:

1. **Agreements:** accept what [App Store Connect](https://appstoreconnect.apple.com) asks for under **Business**. For the EU it also asks whether you are a trader (Digital Services Act); without an answer the app is not offered there. A trader's address, phone number, and email appear in the store.
2. **Bundle ID:** on [developer.apple.com](https://developer.apple.com/account/resources/identifiers/list), register the App ID `dev.creso.edit` (explicit). It is final.
3. **Share extension:** there, under **App Groups**, register the group `group.dev.creso.edit`. Under **Identifiers**, register a second App ID, `dev.creso.edit.share` (explicit). Turn on the capability **App Groups** for both App IDs and choose the group under **Configure**. Nobody has tried whether Xcode does this by itself with the API key. Without it, signing fails, or `check-ios-app.py` refuses the signed app because its signature does not name the group.
4. **Extension for calls:** under **Identifiers**, register the App ID `dev.creso.edit.call` (explicit), without capabilities. It shows a Live call on the lock screen.
5. **App:** in App Store Connect, **Apps → + → New App**: iOS, the name from `mobile/store/en-US/name.txt`, English (U.S.), the bundle ID, and any SKU, for example `cresoedit-ios`. The store shows the name of the account's owner as the provider.
6. **API key:** **Users and Access → Integrations → App Store Connect API → Team Keys → +**, with the role **Admin**. Smaller roles can upload, but by all reports cannot sign with the certificate that Apple keeps for the team. Apple offers the file `AuthKey_….p8` for download once.
7. **Store it** in a terminal on the Mac of the `creso-mac` runner: `./scripts/ios-release.sh setup ~/Downloads/AuthKey_….p8`. It asks for the issuer ID (above the list of keys) and the team ID (**Membership details**), and writes all three to `~/Library/Application Support/cresoedit-release/apple/`, readable for this user only.
8. **Back up** the key in a password manager and delete the download. It never goes into this repository, a GitHub secret, or a chat. If it leaks or gets lost, revoke it in App Store Connect and make a new one: unlike the Android key, nobody has to install the app again.

There is no distribution certificate to back up: Xcode signs with one that Apple keeps in the cloud. If that is refused, create an **Apple Distribution** certificate in Xcode (**Settings → Accounts → Manage Certificates**) on that Mac; Xcode then finds it in the Keychain. The Developer ID certificate of the Mac app cannot sign an iPhone app.

`./scripts/ios-release.sh credentials` says what is missing. The log of a workflow is public, and Xcode's messages can name the account's owner. So when signing fails there, the log only names the file on the Mac with the messages, `target/ios-release/export.log` in the runner's checkout. It is there until the next run.

The Android app is built on GitHub, but the iPhone app on the Mac that has the keys. Gradle and Xcode get no credentials passed, but they run as the user who owns the files: look at new Gradle plugins and libraries before you tag a release.

## After publishing

Publishing a stable release starts the **Published Release** workflow (`.github/workflows/release.yml`). Once the extension check passes, its jobs run on their own, and each skips what is already done, so a rerun is safe:

| Job | What it does |
| --- | --- |
| `publish-feed` | Copies the signed appcast to the `sparkle-feed` branch, so installed copies find the update. |
| `rebuild-website` | Starts the website build (see [Update the website](#update-the-website)). |
| `readme-links` | Points the README download links at the new version and commits to `main` ([Update the README download links](#update-the-readme-download-links)). |
| `homebrew-cask` | Sets `version` and `sha256` of the [CresoEdit cask](https://github.com/cresohq/homebrew-tap/blob/main/Casks/cresoedit.rb) and pushes to the tap ([Update the Homebrew cask](#update-the-homebrew-cask)). |
| `homebrew-formula` | Writes the `cresocli` formula for the new version and pushes to the tap ([Update the Homebrew formula](#update-the-homebrew-formula)). |
| `sdk-version`, `publish-sdk` | Publishes the extension SDK on crates.io when its version is new, after your approval ([Publish the extension SDK](#publish-the-extension-sdk)). |
| `announce` | Posts `CresoEdit vX.Y.Z` in [Announcements](https://github.com/cresohq/cresoedit/discussions/categories/announcements) ([Announce the release](#announce-the-release)). |

Check that the run is green. A failed job can be rerun from the Actions tab, or its step done by hand as described below. The text these jobs write comes from `scripts/release-followups.py`, tested by `scripts/test-release-followups.py`.

## Update the README download links

The `readme-links` job points the download links in the README's [macOS](../README.md#macos), [Linux](../README.md#linux), and [Windows](../README.md#windows) install sections at the new version: the macOS ZIP, the six Linux packages, and the two Windows packages, each named with its version, because releases carry no unversioned copies. It never moves the links back to an older version and fails when a link is missing or the links name different versions. By hand: `python3 -I scripts/release-followups.py readme X.Y.Z`, then commit.

## Update the Homebrew cask

The `homebrew-cask` job downloads the published `CresoEdit-vX.Y.Z-macOS-arm64.zip`, computes its SHA-256, sets `version` and `sha256` in the cask, and pushes to `cresohq/homebrew-tap`. It writes with the `HOMEBREW_TAP_DEPLOY_KEY` secret, the private half of a deploy key with write access to the tap only. Without the secret, the job prints a warning and does nothing. To set it up:

```bash
ssh-keygen -t ed25519 -N '' -C 'cresoedit release workflow' -f /tmp/tap-key
gh repo deploy-key add /tmp/tap-key.pub -R cresohq/homebrew-tap --allow-write --title 'cresoedit Published Release workflow'
gh secret set HOMEBREW_TAP_DEPLOY_KEY -R cresohq/cresoedit < /tmp/tap-key
rm /tmp/tap-key /tmp/tap-key.pub
```

By hand: compute the checksum with `shasum -a 256`, run `python3 -I scripts/release-followups.py cask X.Y.Z <sha256> <tap>/Casks/cresoedit.rb`, and push. To check the result, refresh the tap with `brew update` and run `brew audit --cask --strict cresohq/tap/cresoedit`.

## Update the Homebrew formula

The `homebrew-formula` job downloads the published `cresocli` packages, checks them against their `.sha256` files, fills the template [`packaging/homebrew/cresocli.rb`](../packaging/homebrew/cresocli.rb) with the version and the checksums, and pushes it as `Formula/cresocli.rb` to `cresohq/homebrew-tap`, with the same deploy key as the cask and after the cask job. It never goes back to an older version. The first release with `cresocli` packages creates the file, removes `Formula/creso.rb` (the name in 4.6.0), enters the new name in the tap's `formula_renames.json`, so `brew upgrade` moves installed copies over, and changes the name in the tap's README. Check these four files after that release, and never remove the entry in `formula_renames.json`. Change the formula in the template, never only in the tap: the next release overwrites it.

By hand, with a clone of the tap in `<tap>`:

```bash
gh release download vX.Y.Z --repo cresohq/cresoedit --pattern 'cresocli-*.sha256' --dir target/cresocli-sums
python3 -I scripts/release-followups.py formula X.Y.Z target/cresocli-sums <tap>/Formula/cresocli.rb
```

Then commit and push in the tap. To check the result, run `brew update`, `brew audit --strict --formula cresohq/tap/cresocli`, `brew install cresohq/tap/cresocli`, and `brew test cresohq/tap/cresocli`.

## Announce the release

The `announce` job posts `CresoEdit vX.Y.Z` in [Announcements](https://github.com/cresohq/cresoedit/discussions/categories/announcements) unless a discussion with that title exists. The post lists the release's **Highlights** bullets, links to the GitHub release for downloads and full notes, shows `brew install --cask cresohq/tap/cresoedit`, and invites feedback. Edit the post afterwards if a release needs more words. By hand: `python3 -I scripts/release-followups.py announcement X.Y.Z <notes.md>` prints the text.

## Update the website

The website ([edit.creso.dev](https://edit.creso.dev), repository [`cresohq/website`](https://github.com/cresohq/website)) takes the version, downloads, checksums, changelog, screenshots, docs, and themes from the release and this repository. Publishing a stable release starts its build right away: the **Published Release** workflow sends an `app-release` event to the website repository with the `WEBSITE_DISPATCH_TOKEN` secret (a fine-grained token for `cresohq/website` with **Contents: Read and write**). Without that secret the job only prints a warning. The website also checks for a new, complete release every 20 minutes and rebuilds every night, but GitHub starts scheduled workflows late or skips them, so do not rely on them. If the download page does not show the new version a few minutes after publishing, start the build with `gh workflow run deploy.yml -R cresohq/website`. Once the run succeeds, open the download page and check that it shows the new version. If the run fails (for example because a package or checksum is missing), the previous version stays online; fix the cause and run it again.

The website's own copy and blog do not update themselves. After every stable release, end your report with a short **Website** recommendation for the maintainer:

- **Blog post: yes or no.** Recommend one only for a change worth reading about on its own: a new major feature, a new platform or agent, a measurable performance gain, or an interesting technical story behind the release. Bug-fix and small polish releases get no post. When you recommend one, give a working title and two or three sentences on what it would cover. Posts live in `posts/` of the website repository (first three lines: ISO date, title, description; then Markdown).
- **Copy updates.** Name the pages whose text is now incomplete or wrong, such as a new feature missing from the features or FAQ texts in `copy/`, an outdated number (agents, themes, language packs), or a screenshot in `docs/media/` that no longer matches the app.

Only recommend: do not write a post or change the website copy until the maintainer asks for it.
