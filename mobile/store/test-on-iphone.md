# Test the app on a real iPhone and iPad

For someone who has never seen the app. It takes about 50 minutes. Do it with the build from TestFlight before
the first version goes to the App Store, and again after changes to the camera, the connection, sharing, Live, notifications, or the texts for
screen readers. A simulator has no camera and never asks for the local network, so nobody could try these steps
before.

**You need** an iPhone with iOS 16 or newer, a computer with CresoEdit, and both in the same Wi-Fi. On the computer,
open a project in CresoEdit and start any agent chat in it.

Write down the iPhone model, the iOS version, and for each step whether it worked. When something is different
from what is written here, take a screenshot.

## 1. The demo

1. Install the app from TestFlight and open it. You see **Pair a computer**.
2. Scroll down and tap **Try the Demo**. You see **Demo Computer** at the top and a list of chats. The iPhone asks
   for nothing.
3. Open **Fix the flaky upload test** and tap **Allow**. After a moment an answer appears word by word.
4. Turn the phone sideways and back. Nothing is cut off, also not at the notch.

## 2. Pair with the camera

1. On the computer, open **Settings → Remote** in CresoEdit, turn on **Remote Companion**, and click **Pair Device**. A
   QR code appears. It is valid for two minutes; click again for a new one.
2. On the iPhone, tap **Demo Computer** at the top and then **Pair Another Computer**.
3. Tap **Scan QR Code**. The iPhone asks for the camera, and the text says that it is for the pairing code and photos.
   Allow it.
4. Hold the phone **sideways** and point it at the code. The picture is upright and the code is recognized.
5. The iPhone asks whether CresoEdit may find devices in the local network. Tap **Don't Allow** this time.
6. The app says that it got no answer and that the local network may be blocked. It has a button to the settings.
7. Tap that button, turn on **Local Network** for CresoEdit, and go back to the app.
8. Make a new code on the computer and scan it again, now with the phone upright. The app shows the name of your
   computer and your chats.

## 3. Use a chat

1. Open the chat of your project and send: `Count slowly from 1 to 40, one number per line.`
2. While the answer grows, lock the phone. Wait one minute and unlock it. The app catches up by itself, and no number
   is missing or there twice.
3. Send it again. This time, switch to another app for a minute and come back. The result is the same.
4. Tap the plus next to the message field and choose **Camera**. Take a photo with the phone held sideways and send it.
   It appears upright, also on the computer.
5. Tap the plus again, choose **Photo Library**, and pick two pictures. The iPhone does not ask for access to all your photos.
6. Copy a picture in the Photos app. Tap the plus and choose **Paste Image**: the picture is attached. Touch and hold the
   message field and tap **Paste**: it is attached again. Then copy some text: **Paste** writes the text, and the plus
   no longer offers **Paste Image**.
7. Turn off Wi-Fi on the iPhone for a few seconds. The app says that the computer is not reachable. Turn Wi-Fi on
   again: it connects by itself.
8. Tap the copy button next to the agent's name above a reply. It turns into a check mark for a moment. Paste into the
   message field: the whole reply is there.
9. Tap the share button next to it. The share sheet opens; send the reply to **Notes**. Open the sheet again and close
   it by swiping down. The app works as before.

## 4. Share from other apps

1. Take a screenshot, tap its preview, and tap the share button. Choose **CresoEdit**; if it is not in the row of apps,
   look under **More**. CresoEdit opens and shows the screenshot.
2. Pick a chat. The screenshot is in the message field, and nothing was sent.
3. Close CresoEdit completely (swipe it away in the app switcher). In **Photos**, select five large photos, among them one
   from the camera in its highest resolution, and share them. The share sheet does not disappear by itself before
   CresoEdit opens, and all five are there.
4. In **Safari**, share a page. Its title and address are in the message field, after what you wrote there before.
5. If CresoEdit ever does not open, the share sheet says **Waiting in CresoEdit**. Open CresoEdit yourself: the content is
   there, once. Write down when this happened.

## 5. Talk to it (Live)

Download the voice on the computer under **Settings → Speech → Voice** first.

1. Open a chat and tap the sound wave at the top. The iPhone asks for the microphone and for speech recognition. Allow both.
2. When the screen shows **Listening**, ask: "What did we do here last?" The answer comes from the loudspeaker, and
   the app does not hear itself.
3. Lock the phone during an answer, wait for its end, and ask something else. The call goes on.
4. Ask the agent to run the tests of your project. When the voice asks for permission, say "yes". Tap **Interrupt** while
   it works: the voice is silent, and the agent goes on.
5. Connect a Bluetooth headset and ask again. Let somebody call you: Live stops, and after the phone call it goes on
   by itself or with **Resume**.
6. During the call, share a text from **Notes** to CresoEdit and pick another chat. The call goes on.
7. Lock the phone. The lock screen shows **CresoEdit Live** with the state and the time. If the iPhone asks whether to allow
   Live Activities, allow them. Ask something: the state changes to **Working…** and **Speaking**, also while the screen
   dims (iPhones with an always-on display), and the time is right.
8. Unlock the phone and go to the Home Screen. On an iPhone with a Dynamic Island, it shows a symbol and the time. Touch
   and hold it: the state and **Hang Up** appear. Tap the small display: the call opens.
9. Let somebody call you while the phone is locked. The display says **On hold** during the phone call.
10. Lock the phone and tap **Hang Up** on the lock screen (iOS 17 or newer). The app does not open, the iPhone does not ask
    for Face ID or the code, and the display disappears.
11. Start another call and swipe the app away in the app switcher. The display disappears within a few seconds.
12. Turn off **Live Activities** under **Settings → Apps → CresoEdit** and start a call: it works, and the lock screen shows
    nothing. Turn it on again.
13. Start a last call and tap **Hang Up** in the app. The orange dot for the microphone at the top of the screen disappears. The chat shows everything that
   was said, and you can type on.

## 6. Dictate a message

Needs a Whisper model and, for the answer, **Read replies aloud** and the voice, all under **Settings → Speech**.

1. Tap the microphone in the message field and speak. The bars move with your voice. Tap the check mark: the text lands
   in the message field after what you typed before.
2. Dictate again and tap the arrow. When the agent has finished, the iPhone reads its answer. **Stop** ends it at once.
3. Let somebody call you while you dictate. The recording stays above the message field, and **Write Down** gives you
   its text.
4. Turn on the flight mode before you tap the check mark. The recording stays; turn it off again and tap **Write Down**.

## 7. Notifications

1. After pairing, the app asks whether it may notify you. Tap **Turn On**. The iPhone asks too; tap **Allow**. Open the
   settings with the gear button: **Notifications from** your computer is on, with five more switches below it. **Show Chat Names on the Lock Screen** is off, the others are on.
2. Close the app: swipe it away in the app switcher. Lock the phone.
3. On the computer, ask an agent for something it needs a permission for, such as running a command, and then look at another
   chat or program. After a few seconds the lock screen shows **CresoEdit has news.** and no name of a chat.
4. Unlock the phone and open the notification center: now you see the chat, the project, and what the agent waits for.
5. Tap it. The app opens that chat. Allow the command, close the app again, and wait for the answer: "The agent has finished."
6. Open the app and the chat. The notification is gone.
7. Leave the app open and let the agent ask again. No notification appears; the app shows it by itself.
8. Close the app and let the agent ask again. Answer on the computer, then open the app: the notification is gone.
9. Turn on **Show Chat Names on the Lock Screen**, close the app, and lock the phone. The next notification shows the name of the
   chat on the lock screen.
10. Turn **Notifications from** your computer off and close the app. Nothing arrives any more.

## 8. Listen to it

1. Turn on **VoiceOver** (Settings → Accessibility → VoiceOver). Tapping now reads aloud, and a double tap activates.
2. Swipe right through the list of chats. Each chat is read with its title and state, and each tab at the bottom with
   its name.
3. Open a chat and swipe through it: messages, the message field, and the send button are read in a sensible order.
   No button is read only as "button".
4. Turn VoiceOver off again.

## 9. On an iPad

Do sections 1 to 4 on the iPad as well, then:

1. Turn the iPad all four ways. The chat list is next to the open chat; an iPad with a small screen held upright shows one of
   them at a time. Nothing is cut off. In a wide window the chat keeps the larger part.
2. Open a chat, scroll up a little, and type a few words without sending them. Put the app next to another one, make it narrow,
   and then wide again. The chat, your words, and the place you scrolled to are still there.
3. Leave the other app next to CresoEdit and scan a pairing code. The camera works, or the app says that it is not available
   and to make CresoEdit fill the screen. After that, the camera picture appears.
4. In the same position, tap the plus and choose **Camera**, then close it. Do the same with **Photo Library**, and turn the
   iPad while the library is open.
5. Tap the share button above a reply and turn the iPad. The share sheet stays on the screen; a tap next to it closes it.
6. Connect a keyboard. **Enter** sends a message, **Shift+Enter** starts a new line, and **Cmd+C** and **Cmd+V** copy and paste.
   Write a word in Japanese or Chinese: **Enter** takes the word and sends nothing.
7. Start a Live call next to another app. It hears you, and it goes on when you change the size.
   Lock the iPad: the lock screen shows the state and the time, and **Hang Up** ends the call.

## 10. Clean up

1. On the iPhone, tap the computer's name at the top, tap the trash can next to your computer, and confirm with **Remove**. The app goes back to the demo, or to
   **Pair a computer**.
2. On the computer, look at **Settings → Remote → Paired devices**. The iPhone is gone. If it is still there, revoke it.
3. Turn off **Remote Companion** if you do not use it otherwise.
4. Delete the app from the iPhone.
