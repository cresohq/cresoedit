# macOS Developer ID Signing & Notarization

CresoEdit releases distributed outside the Mac App Store are signed with a **Developer ID Application** certificate, hardened runtime (`--options runtime`), secure timestamps (`--timestamp`), and notarized + stapled with Apple's Notary service so macOS Gatekeeper opens the app cleanly without a security warning.

The `cresocli` command (`./scripts/package-cli.sh`) is signed and notarized with the same certificate and profile. Apple cannot staple a ticket to a plain program, so macOS looks it up online when `cresocli` first starts.

Contributor local builds (`./scripts/bundle-macos.sh`) continue to use ad-hoc signing (`-`) by default and do not require an Apple Developer account.

On a Mac with the certificate, `./scripts/install-macos.sh` builds the checkout, signs it with the Developer ID (without notarizing), and replaces `/Applications/CresoEdit.app`; the updater stays. Use it instead of running an ad-hoc bundle next to the installed app: macOS ties permissions such as the microphone to the signature, so two differently signed apps with the same bundle ID keep taking them from each other.

## 1. Install a Developer ID Application Certificate

You need a **Developer ID Application** certificate (not "Apple Development" or "Mac App Distribution") in your login Keychain.

### Option A — Via Xcode (fastest)

1. Open **Xcode → Settings → Accounts** (`⌘,`) and sign in with your Apple Developer account.
2. Select your team and click **Manage Certificates…**.
3. Click **`+` → Developer ID Application**.
4. Verify it appears in your Keychain:

```bash
security find-identity -v -p codesigning
```

You should see an entry similar to:

```text
  1) ABCDEF0123456789... "Developer ID Application: Your Name (TEAMID1234)"
```

### Option B — Via Apple Developer Portal + Keychain Access

1. Open **Keychain Access → Certificate Assistant → Request a Certificate from a Certificate Authority…**, choose **Saved to disk**, and save a `.certSigningRequest` file.
2. Open [developer.apple.com/account/resources/certificates/add](https://developer.apple.com/account/resources/certificates/add), select **Developer ID Application**, and upload the CSR.
3. Download the `.cer` file and double-click it to import into the **login** Keychain.
4. Make sure Apple's **Developer ID - G2** intermediate certificate is also present in Keychain (Xcode installs it automatically; otherwise download it from [apple.com/certificateauthority](https://www.apple.com/certificateauthority/)).

> **Back up your certificate:** Apple limits the number of active Developer ID Application certificates per account. Export the certificate **together with its private key** as a password-protected `.p12` from Keychain Access and store it safely in a password manager.

## 2. Store Apple Notarization Credentials (`notarytool`)

Store credentials once in the macOS Keychain under the default profile name `cresoedit-notary` (or another name via `CRESO_NOTARY_PROFILE`).

### Option A — Apple ID + App-Specific Password

1. Create an app-specific password at [account.apple.com](https://account.apple.com/) (**Sign-In and Security → App-Specific Passwords**).
2. Find your 10-character **Team ID** at [developer.apple.com/account](https://developer.apple.com/account) (Membership details).
3. Store the profile:

```bash
xcrun notarytool store-credentials "cresoedit-notary" \
  --apple-id "you@example.com" \
  --team-id "YOUR_TEAM_ID" \
  --password "xxxx-xxxx-xxxx-xxxx"
```

### Option B — App Store Connect API Key (recommended for automation)

1. Create an API Key in App Store Connect (**Users and Access → Integrations → App Store Connect API**) with at least **Developer** access and download `AuthKey_<KEY_ID>.p8`.
2. Store the profile:

```bash
xcrun notarytool store-credentials "cresoedit-notary" \
  --key /path/to/AuthKey_XXXXXXXXXX.p8 \
  --key-id "XXXXXXXXXX" \
  --issuer "00000000-0000-0000-0000-000000000000"
```

## 3. Run the Preflight Check

Verify your entitlements, Developer ID certificate, and notarization profile before building:

```bash
./scripts/macos-signing.sh check
```

(Equivalently: `./scripts/build-macos-release.sh --check-signing`.)

If you have multiple `Developer ID Application` certificates in your Keychain, set `CRESO_CODESIGN_IDENTITY` to the desired SHA-1 hash or full identity name:

```bash
export CRESO_CODESIGN_IDENTITY="Developer ID Application: Your Name (TEAMID1234)"
```

If you used a custom Keychain profile name for `notarytool`:

```bash
export CRESO_NOTARY_PROFILE="your-profile-name"
```

## 4. Build, Sign, and Notarize

### Full release flow

Pushing a release tag starts the **App Release** workflow, which runs the release script on the `creso-mac` runner and uploads the result to the GitHub draft (see [Releasing](releasing.md#release)). To test a signed release build on your Mac without a draft:

```bash
./scripts/build-macos-release.sh
```

The release script runs these steps automatically:

1. Preflights the Developer ID certificate, `notarytool` profile, and Sparkle Keychain key (`cresohq`) before compiling.
2. Runs `./scripts/bundle-macos.sh` with `CRESO_CODESIGN_IDENTITY` set:
   - Builds and signs the bundled native Color Picker executable (`plugin` inside `Contents/Resources/addons/creso.color-picker.zip`) with Hardened Runtime and a secure timestamp so Apple notarization accepts the nested archive.
   - Signs `Contents/Helpers/sparkle.app` **inside-out** (`Downloader.xpc`, `Installer.xpc`, `Updater.app`, `Autoupdate`, `Sparkle.framework`, then `sparkle.app`).
   - Signs `Contents/MacOS/cresoedit-voice`, the voice of Live calls, which `scripts/build-voice.sh` builds first (needs CMake).
   - Signs `CresoEdit.app` with Hardened Runtime, secure timestamp, and [`crates/creso-app/assets/entitlements.plist`](../crates/creso-app/assets/entitlements.plist).
3. Submits `CresoEdit.app` to Apple's Notary service via `xcrun notarytool submit --wait`. On failure, it automatically prints the notarization log.
4. Staples the notarization ticket directly onto `CresoEdit.app` (`xcrun stapler staple`) and verifies Gatekeeper acceptance (`spctl --assess --type execute --verbose=4`).
5. Zips the **stapled** `CresoEdit.app` into `CresoEdit-<tag>-macOS-arm64.zip` and signs the Sparkle `appcast.xml` feed.

### Test signing & notarization on a standalone local bundle

You can also sign and notarize a local bundle directly without tagging a release:

```bash
CRESO_CODESIGN_IDENTITY="Developer ID Application: Your Name (TEAMID1234)" \
  ./scripts/bundle-macos.sh
./scripts/macos-signing.sh notarize-app dist/CresoEdit.app
./scripts/macos-signing.sh verify-app dist/CresoEdit.app
```

Afterwards, launch `dist/CresoEdit.app` and smoke-test the Hardened Runtime features:
- Open a file using a downloaded Tree-sitter WASM language pack (verifies `com.apple.security.cs.allow-jit`).
- Start voice dictation in the AI composer with both local Whisper and macOS Speech Recognition (verifies `com.apple.security.device.audio-input`).
- Open the Color Picker add-on (verifies the signed bundled native binary).

## 5. Entitlements Rationale

[`crates/creso-app/assets/entitlements.plist`](../crates/creso-app/assets/entitlements.plist) requests only the minimal entitlements required under Hardened Runtime:

| Entitlement | Why CresoEdit needs it |
| --- | --- |
| `com.apple.security.cs.allow-jit` | Allows JIT-mapped pages for Wasmtime (Cranelift). |
| `com.apple.security.cs.allow-unsigned-executable-memory` | Required by Wasmtime (Tree-sitter WASM grammars and Wasm editor extensions), which allocates W^X code pages via `mmap` + `mprotect(PROT_READ \| PROT_EXEC)` rather than `MAP_JIT`. Without this, Hardened Runtime terminates the app with `CODESIGNING: Invalid Page` as soon as a WASM grammar executes. |
| `com.apple.security.device.audio-input` | Required under Hardened Runtime for microphone capture (local Whisper dictation and macOS Speech Recognition). |

CresoEdit does **not** enable App Sandbox (a code editor needs unrestricted workspace, terminal, Git, and CLI agent access) and does **not** disable library validation (all native dependencies are statically linked or Apple system frameworks, and native extensions run as separate child processes).

## 6. After the First Notarized Release

Once your first Developer ID signed and notarized release is published on GitHub:

1. Update the **Install** section in [`README.md`](../README.md) to remove the ad-hoc Gatekeeper "Open Anyway" workaround.
2. Verify an in-app Sparkle update from an older ad-hoc build to the signed build (and from one signed build to the next). Future signed updates verify both the Sparkle EdDSA signature and the Developer ID Team ID.
