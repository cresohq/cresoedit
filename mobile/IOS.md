# What is left for iOS

The app runs on the iPhone with the functions of the Android app; [README.md](README.md) explains how to build
it. This is what is still missing.

## Check on a real iPhone

A simulator has no camera and never asks for the local network.

- Scanning the pairing code, also with the phone held sideways, and taking a photo.
- The question about the local network at the first connection, and what the app says after **Don't Allow**.
- A chat that runs while the phone is locked: it catches up after unlocking.
- VoiceOver, by listening. The labels come from the same semantics as TalkBack.

## Not there yet

- **iPad:** the app runs in the iPhone's size. The shared screens already have a layout with two panes.
- **Icon variants:** iOS 18 and newer tint the one icon by themselves for dark and tinted Home Screens.

## Signing and store

- Apple Developer Program membership, bundle ID `dev.creso.edit`, and a distribution certificate, all kept outside
  the repository.
- App Review needs a way in without a computer: point it to **Try the Demo** on the pairing screen.
- Review may ask about the entries in `NSAppTransportSecurity`: they only allow plain HTTP to a computer in the
  user's own network.
- Privacy details: the app sends data only to the computers the user pairs, and nothing to us. The store also
  asks for a privacy manifest (`PrivacyInfo.xcprivacy`).
- **License:** the repository is GPL. The App Store terms add restrictions that the GPL does not allow, so
  the license of this folder has to be settled before publishing there, and before accepting outside
  contributions to it.
