# What is left for iOS

The app runs on the iPhone with the functions of the Android app; [README.md](README.md) explains how to build
it, and [docs/releasing.md](../docs/releasing.md#the-iphone-app) how it is signed and sent to Apple. This is what is
still missing.

## Not checked yet

- **The rest of the list for a real iPhone:** with 1.0.1 from TestFlight, pairing with the QR code and working in a chat
  were tried and work (2026-12-27). The other steps of [store/test-on-iphone.md](store/test-on-iphone.md) are open,
  above all locking the phone during an answer, photos from the camera, VoiceOver, and Live, which is newer than 1.0.1.

## TestFlight and the App Store

Version 1.0.1 was the first build sent to App Store Connect (2026-12-27);
[docs/releasing.md](../docs/releasing.md#the-iphone-app) has the steps for the next ones. The list for a real iPhone
above comes before external testers and the App Store.

The [privacy policy](https://edit.creso.dev/legal/privacy/) that both need covers the app.

The texts, the answers to Apple's questions, and the script for the screenshots are in [store/](store/README.md).
**License:** [LICENSE](LICENSE) allows the App Store and TestFlight as long as the source code of the published
version is available to everyone and the app or its store listing says where. Both do, and `upload` refuses a build
without its public tag. See [README.md](README.md#license) for what every published version needs.

## Not there yet

- **iPad:** the app runs in the iPhone's size. The shared screens already have a layout with two panes.
- **Icon variants:** iOS 18 and newer tint the one icon by themselves for dark and tinted Home Screens.
- **iPhone Duo:** from April 2027 the App Store requires screenshots of it, see [store/README.md](store/README.md#screenshots).
