# What is left for iOS

Screens, navigation, state, API client, live updates, storage logic, and the demo are shared code and
compile for iOS today: CI links the `Shared` framework for the simulator on every change. An iOS app
needs a thin Xcode project around it.

## Entry point

An app target (`mobile/iosApp`) with a `UIViewController` from `ComposeUIViewController { CresoApp(…) }`.
It creates one `AppController` with `createApp(…)` and passes `scenePhase` on with
`visibilityChanged(true/false)`, as `MainActivity` does. iOS suspends the app soon after it leaves the
screen; the shared code already closes the connection then and catches up on return.

## Platform interfaces (`platform/Platform.kt`)

| Interface | On iOS |
|---|---|
| `SecretStore` | Keychain, `kSecAttrAccessibleWhenUnlockedThisDeviceOnly` so tokens stay out of backups. The Keychain survives deleting the app: remove old entries on the first start. Answer `Secret.Unreadable` while the phone is locked, not `Secret.Gone`, or the computer counts as removed. |
| `KeyValueStore` | A file in *Application Support* that is excluded from backups; `UserDefaults` is part of them. |
| `LocalNetworkAccess` | iOS has no way to ask for the state. Return `isGranted = true`, let the first request bring up the system question, and open the app's settings page in `openSettings`. |
| `Images` | `PHPickerViewController` (needs no permission) and `UIImagePickerController` for the camera; scale down to `ImageLimits` and convert HEIC to JPEG. |
| `QrScanner` | `AVCaptureMetadataOutput` with `.qr`, in a `UIKitView`. |
| `Clipboard` | `UIPasteboard.general` |
| `deviceName`, `uses24HourClock` | `UIDevice.current.name` (a general name without a special entitlement); `DateFormatter` with the template `j`. |

## `Info.plist`

- `NSCameraUsageDescription`: scanning the pairing code and taking photos.
- `NSLocalNetworkUsageDescription`: reaching CresoEdit in the local network.
- `NSAppTransportSecurity` → `NSAllowsLocalNetworking`: plain HTTP to local addresses. It does not cover
  every address a user may type (for example a VPN address over HTTP); decide whether to require HTTPS
  there or to justify a wider exception in the review.

## Check on a device

- Back by swiping from the left edge (`BackHandler` in `ui/App.kt` uses `navigationevent`, which supports it)
  next to swiping chats in the list.
- Safe areas with the Dynamic Island and the home indicator, the keyboard, and Dynamic Type.
- VoiceOver labels, which come from the same semantics as TalkBack.

## Signing and store

- Apple Developer Program membership, bundle ID `dev.creso.edit`, and a distribution certificate, all kept outside
  the repository.
- App Review needs a way in without a computer: point it to **Try the Demo** on the pairing screen.
- Privacy details: the app sends data only to the computers the user pairs, and nothing to us.
- **License:** the repository is GPL. The App Store terms add restrictions that the GPL does not allow, so
  the license of this folder has to be settled before publishing there, and before accepting outside
  contributions to it.
