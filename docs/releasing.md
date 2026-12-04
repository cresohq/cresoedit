# Releasing CresoEdit

Maintainer notes for local app bundles, signed releases, and Sparkle updates.
End users only need the [install steps in the README](../README.md#install).

## Local app bundle

Install Python 3 and `cargo-about`, then build the bundle:

```bash
cargo install --locked --features cli cargo-about --version 0.9.3
./scripts/bundle-macos.sh
```

The bundle is written to `dist/CresoEdit.app`. Its dependency notices and asset licenses are in `Contents/Resources/Third-Party-Notices/`.

## Prerequisites for signed releases

Build releases on an Apple Silicon Mac with Xcode, a **Developer ID Application** certificate, an Apple `notarytool` Keychain profile, and an authenticated `gh`. The build reads the repository’s `SPARKLE_PUBLIC_KEY` and `CRESO_ADDON_PUBLIC_KEY` variables, signs and notarizes `CresoEdit.app` (including Sparkle and the bundled Color Picker binary), and signs the Sparkle appcast with the key in the macOS Keychain under the `cresohq` account.

See [macOS Developer ID Signing & Notarization](macos-signing.md) for certificate and `notarytool` setup (`./scripts/macos-signing.sh check`). If the Sparkle key is on another Mac, import the original key so installed versions can verify the update.

## New update channel

For initial setup of a new update channel, generate the key and register its public half:

```bash
./scripts/build-sparkle.sh
target/sparkle/Release/generate_keys --account cresohq
target/sparkle/Release/generate_keys --account cresohq -p | gh variable set SPARKLE_PUBLIC_KEY -R cresohq/cresoedit
```

## Build a release locally

Commit the workspace version bump, lockfile, and versioned changelog entry on `main`. Run the checks, then tag and push the release commit:

```bash
tag=v1.2.0
./scripts/check.sh &&
git tag -a "$tag" -m "CresoEdit $tag" &&
git push --atomic origin main "refs/tags/$tag"
```

Build and sign the release on your Mac, then create the GitHub draft:

```bash
./scripts/prepare-macos-release.sh
```

The script selects the matching tag, verifies that GitHub has the same commit, and reuses the shared Cargo target directory and cached Sparkle tools. For an earlier tagged commit, it builds from a temporary snapshot and keeps your current branch checked out.

The script saves the ZIP, signed appcast, and release notes under `dist/release/`, uploads them to a draft, and prints its URL. Use `--local-only` to prepare files without creating a draft, or use an existing output directory to skip the build:

```bash
./scripts/prepare-macos-release.sh --draft-only dist/release/v1.2.0.ABC123
```

Open the printed URL, review the draft, and click **Publish release**. GitHub then runs **Sparkle Update Feed**, which copies the signed appcast to the public `sparkle-feed` branch so installed copies can find the update.

## Update the Homebrew cask

Once the stable release is public, update `version` and `sha256` in the [CresoEdit cask](https://github.com/cresohq/homebrew-tap/blob/main/Casks/cresoedit.rb). Compute the checksum from the published `CresoEdit-vX.Y.Z-macOS-arm64.zip` with `shasum -a 256`. Publish the cask update, refresh the tap with `brew update`, and verify it with `brew audit --cask --strict cresohq/tap/cresoedit`.

## Announce the release

Once the stable release is public and its macOS ZIP is available, check [Announcements](https://github.com/cresohq/cresoedit/discussions/categories/announcements) for a post for that version. If there is none, publish one titled `CresoEdit vX.Y.Z`. Summarize the main user-facing changes in one to three bullets, link to the version's GitHub release for downloads and full notes, and invite feedback in the discussion. Include `brew install --cask cresohq/tap/cresoedit` once the tap serves that version.
