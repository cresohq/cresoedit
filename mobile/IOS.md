# What is left for iOS

The app runs on the iPhone with the functions of the Android app; [README.md](README.md) explains how to build
it, and [docs/releasing.md](../docs/releasing.md#the-iphone-app) how it is signed and sent to Apple. This is what is
still missing.

## Not checked yet

- **On a real iPhone:** a simulator has no camera and never asks for the local network.
  [store/test-on-iphone.md](store/test-on-iphone.md) is the list.
- **Signing and uploading:** `scripts/ios-release.sh` was written without an Apple distribution certificate. Up to
  the signature everything was tried; the signature, `validate`, and `upload` run for the first time with the
  credentials of the maintainer.

## Before the first TestFlight build

These steps need the owner of the Apple account; [docs/releasing.md](../docs/releasing.md#the-apple-account) explains
each one.

1. Register the bundle ID `dev.creso.edit` and create the app in App Store Connect.
2. Create the API key and store it with `./scripts/ios-release.sh setup`.
3. Release a new version of the phone app (`mobile-v1.0.0` is older than the parts Apple asks for), then `validate` and
   `upload` the signed build.
4. Go through the list for a real iPhone with the build from TestFlight.

External testers and the App Store also need a privacy policy that covers the app. The one on the website does not yet
([cresohq/website#14](https://github.com/cresohq/website/issues/14)).

The texts, the answers to Apple's questions, and the script for the screenshots are in [store/](store/README.md).
**License:** [LICENSE](LICENSE) allows the App Store and TestFlight as long as the source code of the published
version is available to everyone and the app or its store listing says where. Both do, and `upload` refuses a build
without its public tag. See [README.md](README.md#license) for what every published version needs.

## Not there yet

- **iPad:** the app runs in the iPhone's size. The shared screens already have a layout with two panes.
- **Icon variants:** iOS 18 and newer tint the one icon by themselves for dark and tinted Home Screens.
- **iPhone Duo:** from April 2027 the App Store requires screenshots of it, see [store/README.md](store/README.md#screenshots).
