# Phone app changelog

Changes to the phone app go under **Unreleased**. It has its own version and releases; each release moves
the entries under the new version heading, which opens with a `### Highlights` section (see "Phone app
releases" in [docs/releasing.md](https://github.com/cresohq/cresoedit/blob/main/docs/releasing.md#phone-app-releases)).

## Unreleased

## 1.4.0

### Highlights

- **Reach your computer from anywhere (beta, Android):** with Smart Connect turned on in CresoEdit, the app connects from other networks too, without a VPN.
- **Scan again to bring a computer back:** what you removed before returns with a new scan.
- **Pairing is easier to find:** the **Connect** button stands out now.

### Changes

- **Reach your computer from anywhere (beta, Android):** with Smart Connect turned on in CresoEdit, scan its QR code and the app connects also from other networks, without a VPN. The app shows whether the connection is straight or goes through the encrypted relay. Scan two computers, and they connect with each other from other networks, too.

- Scanning a computer again brings back what you removed before.

- The **Connect** button on the pairing screen stands out. Before, it had the color of the background and was easy to miss.

## 1.3.0

### Highlights

- **Dictate for up to ten minutes:** twice as long as before, for the messages that need more words.
- **Scan once, reach all your computers:** computers you pair with this app can connect with each other, and your next phone or tablet gets all of them with one scan. Needs the next version of CresoEdit on your computers.
- **Nothing in the way:** the Read aloud button no longer covers a reply, the chat list stays at the top while agents work, and it has more room on the iPad.

### Features

- **Scan once, reach all your computers:** when **Automatically connect my devices** is on in CresoEdit, two computers you pair with this app connect with each other, and a new phone or tablet gets all of them with one scan. The list of computers says which one is still missing. Needs the next version of CresoEdit on your computers.
- Dictate for up to ten minutes instead of five.
- The **Read aloud** button of a chat is at the top right, above the messages. It no longer covers the text of a reply.
- On the iPad, the chat list next to an open chat is a little wider when there is room, so longer titles fit.
- An opened image has a frame and a margin, and its close button stands out. A screenshot of CresoEdit no longer looks like the app itself.

### Fixes

- A reply that is read aloud goes on where you heard it last, also when the connection broke or another device took the voice. Before, it could start over with the first progress update. Resuming needs the next version of CresoEdit on the computer; with an older one, the app tells you that it starts over.
- The chat list stays at the top when a working chat moves there. Before, the first chat could slip under the search field.

## 1.2.2

### Highlights

- **More room on tablets:** hide the chat sidebar on iPad and Android tablets and bring it back with a tap.
- **Pause and resume:** pick up where you left off when listening to a reply. By default, you hear just the final answer.

### Features

- Pause a reply while it plays and resume from the current sentence. When the agent wrote progress updates, you can choose to hear them too.

- On iPad and Android tablets, tap the button beside the chat title to hide or show the sidebar. Wide chats have more space on both sides, and the full Routines label fits in the sidebar.

## 1.2.1

### Highlights

- **Notifications with one tap:** the app now asks whether it may tell you when an agent needs you, so you no longer have to look for the switch.

### Features

- The app asks once for each computer whether it may notify you, right after pairing or after this update. One tap turns everything on; before, you had to find the switch in the settings.

## 1.2.0

### Highlights

- **Notifications while the app is closed:** know when an agent needs you, stops with an error, or is done. Your computer encrypts each one, and they are off until you turn them on.
- **Live in every chat:** go on by voice with the same agent, now in ten languages, and hang up from the lock screen of the iPhone.
- **Dictate messages:** your computer writes down what you say, and the app reads the answer to you.
- **Made for the iPad:** the chat list sits next to the open chat, and a keyboard works as on a computer.
- **Share, search, and rename:** send text, links, and images from other apps to a chat, find old chats, and give them your own titles.

### Features

- **Notifications while the app is closed:** the phone tells you when an agent waits for an approval or a plan, stops with an error, or is done, and what Creso Pilot does. A tap opens the chat. Turn it on for each computer in the settings of the app, where you also choose what you hear about. The lock screen shows no names unless you allow it. Your computer encrypts every notification, so neither our server nor Google or Apple can read it. Needs a CresoEdit newer than 4.6.0 on your computer, and on Android the Google Play services.
- **Live in every chat:** open a chat and tap the sound wave to go on by voice with the same agent, which knows everything written before. After you hang up, type on in the same chat; what you both said is there, on the computer, too. **Interrupt** only silences the voice, and the new **Stop Work** button stops the agent. The separate Live area with its own conversations is gone, and the **Live Options** keep the language. Needs a CresoEdit newer than 4.6.0 on your computer.
- **Dictate messages:** tap the microphone in the message field and speak. Your computer writes it down with the Whisper model, the vocabulary, and the language you use for dictation there, and only your computer gets the recording. Put the text into the message field or send it at once. If the connection breaks or something interrupts you, the recording stays until you try again or discard it. Needs a CresoEdit newer than 4.6.0 with a Whisper model on your computer.
- **Hear the answer to a dictated message:** when the agent has finished, the app reads its answer aloud, without the work before it. A short sound tells you when the agent needs you first. Needs **Read replies aloud** and the voice on your computer; turn it off in the settings of the app with **Read Replies to Dictated Messages**.
- **Made for the iPad:** the app fills the screen, upright and sideways, and shows the chat list next to the open chat. It also works in a window next to another app: when it is narrow, you get the layout of the phone, and your chat, draft, and place in it stay. On a real keyboard, Enter sends and Shift+Enter starts a new line.
- **Search your chats:** the field above the chat list finds words in titles, prompts, and replies of the project, also in archived chats. Tap a result to open the chat at the message that matches. Needs a CresoEdit newer than 4.6.0 on your computer.
- **Rename a chat:** tap **⋯** at the top of a chat, or touch and hold a chat in the list, and choose **Rename**. The agent does not replace a title you chose. Archiving an open chat is in the **⋯** menu now, too. Renaming needs a CresoEdit newer than 4.6.0 on your computer.
- **Commands, skills, and project files:** type `/` for the commands of your agent and your saved skills, or `@` for the files and folders of the project, as on the computer. Both are also under **+**. Files and skills you picked show above the message field, where you can remove them. Needs a CresoEdit newer than 4.6.0 on your computer.
- **Copy or share a whole reply:** tap the copy or the share button next to the name of the agent. You get the reply as Markdown, without thinking and tool calls. Your own messages can be copied, too.
- **Share to CresoEdit:** share text, links, or images from any app, for example a screenshot you just took, and pick the chat they go to, or start a new one. They land in the message field, so you can add something before you send them.
- **Live in more languages:** talk to your agents in French, Spanish, Italian, Portuguese, Russian, Chinese, Japanese, and Korean, too. Live uses the language of your phone; choose another one in the **Live Options**. In these languages, permissions and plans need a tap instead of a spoken yes. Needs a CresoEdit newer than 4.6.0 on your computer; an older one answers in English.
- **Live on the lock screen (iPhone and iPad):** during a call, the lock screen and the Dynamic Island show whether it listens, works, or speaks, and how long it has lasted. Tap **Hang Up** there to end the call without opening the app (iOS 17 or newer), or tap elsewhere to open the call. Needs iOS 16.2 or iPadOS 17 or newer.
- **Live in the notification (Android):** the notification of a call now also shows its state and how long it has lasted.
- **Live with a Bluetooth headset (Android):** the Whisper model of your computer now also writes down what you say into a Bluetooth headset, so you are understood as well as without one. You can connect or take off the headset during a call. Needs Android 13 or newer.
- **Paste images:** put an image from the clipboard into your message with **Paste** in the message field or with **+ → Paste Image**. On Android, tapping a screenshot or an image that your keyboard suggests attaches it, too.
- **Reject a plan with a reason:** tap **Reject** and write what should be different, and the agent changes its plan. A second tap on **Reject** without a text just rejects it. Needs a CresoEdit newer than 4.6.0 on your computer.
- **Confirm setup changes:** when an agent proposes changes to CresoEdit, its chat shows every change with its current and new value. Check the ones you want and tap **Apply**, or reject them. New MCP servers can only be confirmed on the computer. Needs a CresoEdit newer than 4.6.0 on your computer.

### Changes

- **One voice everywhere:** Live and replies that are read aloud now use the same voice. Choose it on your computer under **Settings → Speech → Voice → Speaking voice**, no longer in the **Live Options**.

### Fixes

- **Read replies aloud:** the screen stays on while a reply is read, so a long one is no longer cut off.
- **Pair a computer:** the keyboard no longer covers **Connect** while you type, and on most phones **Try the Demo** stays visible too.
- **Creso Pilot without CresoEdit:** while CresoEdit is closed on your computer, the **Pilot** tab says so instead of loading without an end.

## 1.1.0

### Highlights

- **Talk to your agents:** tap **Live** and speak with your computer, in German or English. Ask what your agents are doing, give them work, and hear the results.
- **Read replies aloud:** tap the speaker next to a reply to hear it.
- Both need CresoEdit 4.6.0 or newer on your computer, with the voice downloaded under **Settings → Speech**.

### Features

- **Live:** tap **Live** at the top and talk to your agents, in German or English. Ask what they are doing, start chats with the agent and model you name, send them messages, and hear the results. The screen stays on while you are in a call, and the call goes on while the phone is locked or shows another app. Your conversations are saved, so you can have several and go on with each of them later. It needs CresoEdit on your computer, with the voice downloaded under **Settings → Speech**. With a Whisper model there as well, the computer writes down what you say, which is more accurate than most phones when you mix German and English.
- **Read replies aloud:** tap the speaker next to an agent's reply to hear it, with the voice of your computer. Turn on **Read replies aloud** under **Settings → Speech → Voice** in CresoEdit on your computer first.

## 1.0.1

### Highlights

- **Privacy policy in the app:** **Settings → Privacy Policy** opens it in the browser.

## 1.0.0

### Highlights

- **Your agents, in your pocket:** follow and answer the chats of CresoEdit on your computer, and approve what an agent wants to do.
- **Several computers in one app:** pair as many as you like and switch between them.
- **Git, Creso Pilot, and routines** are on the phone, too.
- **Try the Demo** shows the app without a computer.

### Features

- **Your agent chats on your phone:** follow and answer the chats of CresoEdit on your computer, start new ones, approve permissions and plans, attach photos, and look at Git, Creso Pilot, and your routines.
- **Several computers:** pair as many as you like and switch between them at the top. Pair with the QR code from **Settings → Remote** in CresoEdit, or try the app without a computer in its demo.
