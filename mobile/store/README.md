# App Store

What App Store Connect asks for, ready to paste. How a version gets there is in
[docs/releasing.md](../../docs/releasing.md#the-iphone-app).

| File | Field in App Store Connect |
|---|---|
| `en-US/name.txt`, `en-US/subtitle.txt`, `en-US/privacy_url.txt` | App Information, App Privacy |
| `en-US/promotional_text.txt`, `en-US/description.txt`, `en-US/keywords.txt` | The version |
| `en-US/support_url.txt`, `en-US/marketing_url.txt`, `en-US/copyright.txt` | The version |
| `en-US/review_notes.txt` | App Review Information → Notes, and the same field under TestFlight → Test Information |

`scripts/test-ios-release.py` (part of `check.sh`) checks the length limits.

## Answers to the questions

- **Category:** Developer Tools. **Price:** free. **Sign-in required:** no.
- **App Privacy:** **Data Not Collected**, the same as in `iosApp/CresoEdit/PrivacyInfo.xcprivacy`. The app sends data only to
  the computers the user pairs. Notifications pass through our server, which stores nothing: see
  [notifications.md](notifications.md), which also has the answers for Google Play and the text for the privacy policy.
- **Export compliance:** answered by `ITSAppUsesNonExemptEncryption` in `iosApp/Info.plist`: only standard encryption. What that means for France is in `notifications.md`, "Smart Connect".
- **Content rights:** no third-party content. **Age rating:** no to every question about content. The app shows chats
  with the user's own agents, so answer questions about chatbots or generated content by what they ask at that time.
- **License agreement:** Apple's standard one. The GPL with the permission for app stores in [LICENSE](../LICENSE)
  covers the rest; the description names the source code.

## Screenshots

`./scripts/ios-screenshots.sh` takes them in the simulator, without opening a window, and writes them to
`target/ios-screenshots`. They show only the demo. They are not in the repository: take them again for each version
whose screens changed.

| Files | Size | In App Store Connect |
|---|---|---|
| `6.3-….jpg` | 1206 × 2622 | iPhone with Dynamic Island (medium display), **required** |
| `6.9-….jpg` | 1320 × 2868 | iPhone with Dynamic Island (large display) |
| `13-….jpg` | 2064 × 2752 | iPad, 13-inch display, **required**; Apple scales them for smaller iPads |

From April 2027, Apple also requires screenshots of the **iPhone Duo** (1398 × 2034 and 2007 × 2853) for apps built
with the iOS 27.1 SDK or newer. That needs a simulator with iOS 27.1 or newer: add the device to the script then.

## Test on a real iPhone and iPad

[test-on-iphone.md](test-on-iphone.md) is the list for a tester.
