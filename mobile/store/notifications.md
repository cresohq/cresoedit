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

## Smart Connect

For the first version with Smart Connect, add to the privacy policy:

> **Smart Connect.** When you turn on Smart Connect in CresoEdit and pair the app with an invitation, the app reaches your
> computer also from other networks. Where no straight connection is possible, our server `relay.creso.dev` passes the data on. It
> is encrypted between your devices, and we cannot read it. Our server processes the IP addresses of your devices,
> their public keys, the time, and the amount of data. It needs them to make the connection and to stop abuse (Art. 6(1)(b)
> and (f) GDPR). It stores only how much each computer and each paired device sent on the day, with its public key, and
> deletes that the next day. Backups at Cloudflare can have it for up to 30 days more. The server runs at Cloudflare, Inc.,
> which processes the data for us. To end this, turn Smart Connect off or remove the computer in the app.

The app brings the encryption of Smart Connect along (TLS 1.3 in rustls and ring) instead of using the one of iOS. It is a
standard algorithm. Apple asks for a French encryption declaration for such an app when it is offered in France, and for no
other document. So either that declaration is in App Store Connect, or the app is not offered in France.

The answers about data safety stay: what goes through the relay is encrypted from end to end, and nothing of it is kept.
