# CresoEdit phone app

Follows and answers agent chats from a phone or tablet, paired with one or more computers. It talks to the
Remote Companion of CresoEdit (`crates/creso-remote`, `/api/v1`) and is its only client besides CresoEdit on other computers.

This folder is a Gradle project of its own (Kotlin, Compose Multiplatform). The Cargo workspace and
`scripts/check.sh` neither need nor build it. It runs on Android, on the iPhone, and on the iPad; what is missing for
the App Store is in [IOS.md](IOS.md), and the texts for it in [store/](store/README.md).

## Layout

| Folder | What is in it |
|---|---|
| `shared/src/commonMain` | The app: everything that is not listed below |
| `… /api` | Requests, answers, and the transport of `/api/v1` |
| `… /live` | Live events, chat patches (`chat_delta`), reconnecting |
| `… /call` | Live calls: talking to the agent of a chat |
| `… /logic` | Rules without state: resending, times, Markdown, swipes, usage limits, … |
| `… /session` | State: computers, open chats, message fields, actions |
| `… /demo` | The demo computer with sample chats |
| `… /ui` | Screens and navigation |
| `… /platform` | The interfaces a system has to implement |
| `shared/src/iosMain` | The iOS implementations of `platform`, in Kotlin: Swift cannot implement their suspending and composable functions |
| `smart-connect` | The native library of Smart Connect, in Rust |
| `androidApp` | Entry point and the Android implementations of `platform` |
| `iosApp` | Xcode project: the window, `Info.plist`, the privacy manifest, and the icon. Everything else is shared code |
| `iosApp/CresoEditShare` | The share extension: CresoEdit in the share sheet of other apps, in Swift |
| `iosApp/Notifications` | The extension that decrypts notifications while the app is closed, in Swift |
| `iosApp/CresoEditCall` | The widget extension: a Live call on the lock screen and in the Dynamic Island, in Swift |
| `iosApp/CresoEditCallShared` | What the app and that extension have in common: the state of the call and the **Hang Up** button |
| `store` | Texts, review notes, and the test list for the App Store |

Rules:

- Shared code uses only libraries that support Android **and** iOS, and no Android class.
- Anything system-specific goes behind an interface in `platform/Platform.kt`.
- The app has a connection to the selected computer only, and only while it is in the foreground.
  No service, timer, or polling in the background: Google or Apple delivers notifications, and the app only shows them.
  The one exception is a Live call the user started: it keeps the microphone, the sound, and its own connection until
  it ends. Dictation and reading aloud stop when the app leaves the screen.
- Ignore fields and events the app does not know, and hide what an older CresoEdit does not offer.
- Tokens go into `SecretStore` only: never into settings, logs, or backups.
- The share extension of the iPhone app runs outside of the app, with little memory. It only copies the shared content
  into the folder of the app group (`ShareFolder.swift`) and opens the app, which takes the content over and deletes it
  (`SharedInbox.kt`). It has no Compose code, no access to the tokens, and no connection. Never give the two a
  Keychain group in common.
- The display of a Live call (`CallActivity.swift`) changes only when the state of the call does, and the system counts
  the time. The one exception: every three minutes it is renewed, so that it does not claim a running call for long
  after iOS ended the app. Anybody can read it on a locked phone, so it never shows the chat or what is said.

## Building for Android

Needs JDK 17 or newer (CI uses 21) and the Android SDK, with `ANDROID_HOME` set. Gradle downloads
missing SDK packages once their licenses are accepted (`sdkmanager --licenses`).

```bash
./scripts/build-android.sh debug      # target/android/CresoEdit-<version>-android-debug.apk
adb install -r target/android/CresoEdit-*-android-debug.apk
```

The debug app has its own ID (`dev.creso.edit.debug`) and installs next to the release app. The
Android emulator reaches the computer it runs on at `10.0.2.2`, so pair with `10.0.2.2:4789`.

### Smart Connect

The app can reach a computer in another network ([docs/smart-connect.md](../docs/smart-connect.md)). `smart-connect/` is
a Cargo project of its own, outside of the workspace: a thin layer over `crates/creso-smart` that Kotlin calls
(`NativeSmart.kt` in `androidApp` and in `iosMain`). Shared code only knows `platform/SmartConnect.kt`. `build-android.sh` builds the library first, which
needs Rust and the Android NDK (`sdkmanager 'ndk;28.2.13676358'`). Without them, a debug app is built that has no Smart Connect, and
a release build fails. Gradle alone takes what the last `./mobile/smart-connect/build.sh` left. For iOS, Gradle runs `build-ios.sh` itself and
the library becomes a part of the framework `Shared`; HTTP over it is `api/StreamEngine.kt`. After a change of its
`Cargo.lock`, run `./mobile/smart-connect/licenses.sh`.

### Release builds

Releases (an APK and the bundle for Google Play) are built by the **Phone App Release** workflow and signed with a key that exists only on the
maintainer's Mac; see "Phone app releases" in [docs/releasing.md](../docs/releasing.md#phone-app-releases).
The application ID `dev.creso.edit` and that key are final: Android only updates an app when both stay the
same.

To try the optimized build, sign it with a key of your own, kept outside of the repository:

```bash
keytool -genkeypair -keystore ~/keys/test.jks -alias test -keyalg RSA -keysize 4096 -validity 10000
export CRESO_ANDROID_KEYSTORE=~/keys/test.jks CRESO_ANDROID_KEY_ALIAS=test
export CRESO_ANDROID_KEYSTORE_PASSWORD=… CRESO_ANDROID_KEY_PASSWORD=…
./scripts/build-android.sh release    # target/android/CresoEdit-<version>-android.apk
```

It cannot be installed over the released app, and the released app not over it.

## Building for the iPhone

Needs a Mac with Xcode 16 or newer, an iOS simulator, JDK 17 or newer (`brew install openjdk@21`), and [Rust](https://rustup.rs). The app
runs on iOS 16 and newer.

- **In Xcode:** open `mobile/iosApp/CresoEdit.xcodeproj`, choose a simulator, and press Run. Xcode builds the
  shared code through `build-shared.sh`, which looks for the JDK itself when `JAVA_HOME` is not set.
- **In the terminal:**

  ```bash
  xcodebuild -project mobile/iosApp/CresoEdit.xcodeproj -scheme CresoEdit \
    -destination 'platform=iOS Simulator,name=iPhone 17 Pro' -derivedDataPath target/ios build
  xcrun simctl boot 'iPhone 17 Pro'
  xcrun simctl install booted target/ios/Build/Products/Debug-iphonesimulator/CresoEdit.app
  xcrun simctl launch booted dev.creso.edit.debug
  ```

  Open the Simulator app to see it. The simulator reaches the Mac it runs on at `127.0.0.1:4789`.
- **On a real iPhone:** put `DEVELOPMENT_TEAM = <your team ID>` into `mobile/iosApp/Local.xcconfig`, which Git
  ignores. A free Apple account is enough for your own phone. Its team cannot use `dev.creso.edit`: add
  `CRESO_BUNDLE_ID = <an ID of your own>` there as well. The IDs of the extensions and of the app group follow
  from it, and a free account may use them. It gets no notifications, though: add
  `CRESO_ENTITLEMENTS = AppGroup.entitlements`. Then choose the phone in Xcode and press Run.

The debug app has its own ID (`dev.creso.edit.debug`) and installs next to a release app.

**For App Store Connect**, `./scripts/ios-release.sh build` archives and signs the app with the maintainer's
credentials; see "The iPhone app" in [docs/releasing.md](../docs/releasing.md#the-iphone-app). With `--unsigned` it
needs none and only checks the app. The check compares `PrivacyInfo.xcprivacy` with the APIs in the built app: when an
update of a library adds one that needs a reason, the build fails and names it.

**Plain HTTP** works in the local network only: private IP addresses, `.local`, names without a dot, and the
names under `NSExceptionDomains` in `Info.plist`. iOS refuses everything else, also the addresses of a VPN
such as Tailscale (`100.64.0.0/10`), so the app asks for an `https://` address there.

**On the iPad** it is the same app. What differs:

- From 840 × 480 dp on, `Screens` in `ui/App.kt` shows the chat list next to the chat, as on Android tablets. The size can
  change at any time, because the app runs in windows: state that must survive it belongs into the session or into what
  `Screens` moves between the layouts.
- Texts take the word for the device from `Platform.device` instead of saying "phone".
- Popovers of the system need a place and crash without one (`IosSharing`).
- Compose for iOS does not pass on Enter of a real keyboard, so `RootViewController` does (`IosEnterKey`).
- Try changes in a small and in a large simulator (`name=iPad mini (A17 Pro)`, `name=iPad Pro 13-inch (M5)`), turned, and in
  a small window: drag the corner at the bottom right.

## Tests

```bash
cd mobile
./gradlew :shared:testAndroidHostTest :androidApp:lintDebug   # runs on the computer, no emulator
./gradlew :shared:iosSimulatorArm64Test                       # needs a Mac with an iOS simulator
./iosApp/test-notifications.sh                                # needs a Mac; the notification extension
../scripts/test-share-extension.sh                            # needs a Mac with Xcode, no simulator
```

CI (`.github/workflows/mobile.yml`) runs them when this folder, `crates/creso-remote`, or a license text that the app shows changed.

### Recorded API answers

`crates/creso-remote/tests/api-fixtures/` is the contract between CresoEdit and the app. The Rust
tests check that the server still answers, accepts, and sends exactly this; the app's tests
(`ApiFixtureTest`, `LiveCommandFixtureTest`, `CallFixtureTest`) check that the app understands it.

- `answers.json`: answers of every endpoint the app reads.
- `requests.json`: requests the app sends. Written by hand; recording fills in what they do.
- `live.json`: events of the live connection, including chat patches.
- `push.json`: an encrypted notification with its key and contents (`ReadNotificationTest`, and `iosApp/test-notifications.sh` for the iPhone extension).
- `calls.json`: both directions of a Live call.

After an intended API change, record again and run the app's tests:

```bash
CRESO_UPDATE_API_FIXTURES=1 cargo test -p creso-remote api_fixtures
cd mobile && ./gradlew :shared:testAndroidHostTest
```

An app that is already installed keeps talking to newer versions of CresoEdit. Add fields, but do
not rename or remove what the app reads.

## License

The app is under GPL-3.0-or-later, like CresoEdit, with additional permissions in [LICENSE](LICENSE): it may be
distributed through app stores, whose terms the GPL alone does not allow, and it may contain the Adobe DNG SDK,
which is part of Skia on the iPhone. Contributions to this folder are accepted under the same terms. Do not copy
outside contributions from other parts of the repository here without their authors' consent: they gave them
under the GPL without these permissions.

Tag the commit of every version you publish, in any store: the permissions need its source code to be available.

**Settings → Licenses** in the app shows this license and the notices of everything the app contains. When you
add or update a dependency:

- Its license, and those of the libraries it brings along, must be compatible with the GPL-3.0
  (`./gradlew :androidApp:dependencies --configuration releaseRuntimeClasspath` lists them for Android,
  `./gradlew :shared:dependencies --configuration iosArm64CompileKlibraries` for the iPhone).
- List it in `logic/Licenses.kt`, with its text in `shared/src/commonMain/composeResources/files/licenses/`.
- An update of Compose Multiplatform can bring a new Skia: compare the texts of Skia and its libraries with the
  versions in the `DEPS` file of the [JetBrains/skia](https://github.com/JetBrains/skia) tag that Skiko names in
  `dependencies.skia` (`skiko/gradle.properties`). The texts here are those of `m156-6416302ae5`.
