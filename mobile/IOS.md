# What is left for iOS

The app runs on the iPhone and iPad with the functions of the Android app; [README.md](README.md) explains how to build
it, and [docs/releasing.md](../docs/releasing.md#the-iphone-app) how it is signed and sent to Apple. This is what is
still missing.

## Not checked yet

- **The rest of the list for a real iPhone:** with 1.0.1 from TestFlight, these work (2026-12-27): pairing with the QR
  code, a chat, locking the phone during an answer, a photo from the camera, and connecting again after Wi-Fi was off.
  Still open in [store/test-on-iphone.md](store/test-on-iphone.md): VoiceOver, and Live and sharing from other apps,
  which are newer than 1.0.1.
- **Signing the extensions** for sharing and for the display of a Live call: they were only built without the certificate
  so far. Before the next signed build, do the steps for them in [docs/releasing.md](../docs/releasing.md#the-apple-account).
- **Notifications while the app is closed** need the push server, a key of the developer account, and an iPhone. The steps
  are in [push/README.md](../push/README.md#set-it-up), [docs/releasing.md](../docs/releasing.md#notifications-of-the-iphone-app),
  and part 7 of [store/test-on-iphone.md](store/test-on-iphone.md).

- **A real iPad:** the app was only tried in simulators (iPad mini and 13-inch iPad Pro). The camera, also next to
  another app, and a real keyboard are section 9 of the list.

## TestFlight and the App Store

The next version is the first one for the iPad. From then on every version has to support it: Apple does not let an app
drop a device family. The first upload needs the iPad screenshots.

Version 1.0.1 was the first build sent to App Store Connect and was submitted to the App Store review on 2026-12-27;
it has been in the [App Store](https://apps.apple.com/app/id6852706717) since 2026-12-29.
After the approval the maintainer releases it by hand; [docs/releasing.md](../docs/releasing.md#the-iphone-app) has
the steps, also for the next versions. It is offered everywhere except in China mainland, where Apple asks for filings
about generated content and a security assessment.

The [privacy policy](https://edit.creso.dev/legal/privacy/) that both need covers the app.

The texts, the answers to Apple's questions, and the script for the screenshots are in [store/](store/README.md).
**License:** [LICENSE](LICENSE) allows the App Store and TestFlight as long as the source code of the published
version is available to everyone and the app or its store listing says where. Both do, and `upload` refuses a build
without its public tag. See [README.md](README.md#license) for what every published version needs.

## Not there yet

- **Icon variants:** iOS 18 and newer tint the one icon by themselves for dark and tinted Home Screens.
- **iPhone Duo:** from April 2027 the App Store requires screenshots of it, see [store/README.md](store/README.md#screenshots).
