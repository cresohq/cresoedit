# Privacy of the notifications

What has to be published before the first version with notifications is released. Only the maintainer publishes it.

## Privacy policy

For the part about the app on <https://edit.creso.dev/legal/privacy/>:

> **Notifications.** The phone app can notify you when an agent on your computer needs you, also while the app is closed.
> This is off until you turn it on for a computer, when the app asks after pairing or in its settings. Google (Android) or Apple (iPhone)
> then gives your phone an address for notifications, which the app sends to your computer.
>
> For each notification, your computer sends an encrypted message with this address to our server `push.creso.dev`, which
> passes it on to Google or Apple. Only your phone can decrypt it. Neither we nor Google or Apple can see which chat or
> project it is about or what it says. Our server processes the address of the phone, the IP address of your computer, the
> time, the approximate size, and a code that is the same for notifications about the same chat. It needs them to deliver
> the notification and to stop abuse (Art. 6(1)(b) and (f) GDPR). It does not store them, keeps no list of users, and
> writes no addresses into logs. The server runs at Cloudflare, Inc., which processes the data for us. For the delivery, the privacy
> policies of [Google](https://policies.google.com/privacy) and [Apple](https://www.apple.com/legal/privacy/) apply.
>
> To end this, turn the notifications off, remove the computer in the app, or revoke the phone in CresoEdit. Your computer
> then deletes the address.

This is a draft, not legal advice. Check that the policy names Cloudflare as a processor and covers transfers to the USA.

## App Store: App Privacy

**Data Not Collected** stays right. For Apple, data is collected when it can be accessed for longer than it takes to answer the
request, and our server keeps nothing. `PrivacyInfo.xcprivacy` stays as it is, and so does the answer about encryption: the app uses
CryptoKit, which is a part of iOS.

## Google Play: Data safety

- **Does your app collect or share any of the required user data types?** Yes: **Device or other IDs** (the address for
  notifications).
- **Collected** or shared: collected. Handing it to Google for the delivery is the work of a service provider.
- **Processed ephemerally:** yes. **Required or optional:** optional, users can choose. **Purpose:** app functionality.
- **Encrypted in transit:** yes. **Can users ask for deletion:** turning notifications off deletes the address.
- The contents of the notifications are encrypted from end to end, which Google does not count as collected.
