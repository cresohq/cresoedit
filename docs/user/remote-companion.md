# Remote Companion

The Remote Companion lets you follow and answer your agent chats from your phone, with the [phone app for iPhone, iPad, and Android](#phone-app-for-android-and-iphone), or from [CresoEdit on another computer](#open-projects-of-another-computer), which opens the projects in its own windows. It is off by default and opens no port until you turn it on.

**The web app is gone.** Earlier versions also served a web app for the browser. Its address now shows a page with links to the phone app and to CresoEdit for your computer. If you had added it to your Home Screen, delete that icon, and revoke the browser under **Settings → Remote → Paired devices**. There is no replacement for computers without CresoEdit or Android phones without Google Play.

## What you can do from the phone

- See every open project with live working and approval badges, and switch between them.
- Follow chats live (replies, thinking, tool calls, plans), send messages, attach or paste images, and cancel a turn. Messages show when they were sent; the **Message Times** switch in the app's settings hides them.
- Approve or reject tool permissions and plans (turn off with **Allow remote approvals**). An answer to a request that was already answered elsewhere is refused. The phone app can also [reject a plan with a reason](#use-the-phone-app) and [confirm setup changes an agent proposes](#use-the-phone-app).
- Start new chats (provider, account, model), switch model, reasoning effort, or mode, and archive or restore chats.
- Swipe a chat in the list to the left to archive it: a short swipe shows the **Archive** button, a long swipe archives at once. Tap the message that appears to undo it. A chat with running or waiting work asks first.
- Swipe a chat to the right to mark it as one to come back to; the same swipe removes the mark. A short swipe shows the button, a long swipe applies it at once. The bookmark button at the top of an open chat does the same. Marked chats are highlighted here and on the desktop.
- Switch an existing chat to another provider or account with the two controls on the right below the chat title, for example when an account hit its usage limit. The chat keeps its messages, and each reply keeps the name of the agent that wrote it; after a provider switch your next message includes recent chat history. Claude Code chats can also switch between the account sign-in and the stored API key there. Like on the desktop, switching waits until the current turn finishes and no approval is pending; the phone says why when it cannot switch yet.
- See your usage limits: the left of the row below the chat title shows how much of the account's 5-hour limit is used, for example `5h 62%`. Accounts without a 5-hour limit show their first limit, or a fuller one that is at least 70% used. Tap it, or the gauge button at the top of the home screen, for **Usage**: every agent account that reports limits, with its plan, a bar per limit, the reset time, and how old the values are. **Refresh** reads them again. Limits of accounts are only read while you look at **Usage**. Accounts on an API key, Ollama, and custom servers have no limits to show, and usage-limit resets can only be redeemed on the desktop.
- Plan a message for later with **Plan for later** above the keyboard.
- Follow long chats on mobile data: only what is new in the open chat is sent, and on a slow connection the phone skips straight to the latest state.
- Send safely on a weak connection: when the phone gets no answer, it retries the message, and CresoEdit takes it only once. If it still gets no answer, the message goes back into the field with a note to check the chat first. Sending almost the same message to a chat again within two minutes (for example when dictation wrote it back into the field) asks **Send again?** first.
- See the Git branch, ahead/behind counts, and uncommitted files of each project.
- Start, pause, and stop Creso Pilot in its **Pilot** tab, and see the queue, results, and manual tests.
- Manage each project's **Routines** in its **Routines** tab: see the next run and last result, create routines with **New routine**, and use **Run now**, **Pause**, **Resume**, **Edit**, **Delete**, and **Stop** on each of them. The form has the same choices as on the desktop (see the `routines-and-tasks` topic). Changes show on the phone and the desktop at once.
  - Times and dates are those of the computer. When your phone is in another time zone, the tab and the form name the computer's.
  - Routines run agents without asking. The first routine of a project therefore needs **I understand**, unless you already confirmed it there on the desktop or for Creso Pilot.
  - With **Allow remote approvals** off, you can only pause, stop, and delete routines from the phone.
  - If the routine was changed or deleted elsewhere while you edit it, the phone tells you and keeps what you typed. You then choose whether to replace the newer version or to save yours as a new routine.

## Turning it on

1. Open **Settings → Remote**.
2. Turn on **Enable Remote Companion**.
3. Decide about **Automatically connect my devices**, right below (see [Connect all your devices](#connect-all-your-devices)).
4. Keep **Network access** on **Local Network (LAN)** and leave **Public URL** empty to use it on your Wi-Fi.

## Pairing a device

1. In **Settings → Remote**, click **Pair Device** (under **Pair a Device**).
2. In the [phone app](#phone-app-for-android-and-iphone), tap **Scan QR Code** on the same network, or type the address `http://<your-computer's-LAN-IP>:4789` and the one-time code. The normal camera only opens a page with links to the app.

Pairing codes expire after two minutes and work once. Each device gets its own token; CresoEdit stores only its hash. **Paired devices** lists the devices: revoke one or all at any time, and a revoked device is disconnected at once. Removing the computer in the phone app does the same.

## Connect all your devices

With **Automatically connect my devices** (`remote.connect_devices`), three scans are enough for two computers, a phone, and a tablet:

1. Turn on the Remote Companion **on both computers** and check that **Automatically connect my devices** is on **on both**. If it is off on one of them, they do not connect.
2. Scan the code of the first computer with your phone, then the code of the second one. The two computers now connect with each other: each lists the other one under **All projects**, also when the phone is closed.
3. Scan the code of one computer with your tablet. The other one appears in the app by itself. The phone can be off.

**What it means:** every device you pair while it is on can use your other participating computers, and these computers can use each other: see the shared projects, read and answer chats, and start agents there, as far as each computer allows it. Phones and tablets never connect with each other.

- **On or off:** it is on in a new setup, and CresoEdit remembers when you turn it off. After an update from a version without it, it is off. Each computer decides for itself: one with the checkbox off is never connected automatically, so turn it on on every computer that should take part. Turned it on later? Scan the code of that computer once more.
- **Devices from before** keep working as they are and connect nothing else. Scan the code again to include one; you do not have to revoke it first. CresoEdit never connects two computers only because one phone can reach both.
- **Turning it off** ends connections that are still to come. Devices that are connected stay under **Paired devices**, where a line says through which device each one came. Revoke them one by one.
- **Revoking** a device ends its connection at once, and no other device brings it back by itself. Two computers forget each other completely: revoke or remove one, and it disappears from **Paired devices** and **All projects** on both, or on the other one as soon as it connects again. To connect them again, scan both codes with your phone once more, or pair them with a code.
- **A computer that is off** is connected later without another scan, when both are on again: as soon as it connects to the other one, when the Companion starts, or when you open the phone app. The list of computers in the app says what is still missing, and which computer needs its own code.
- **Different networks:** turn on [Smart Connect](#smart-connect-beta) on both computers before you scan. Then they also connect with each other from anywhere. Without it, they have to reach each other at the address the phone uses, or at their own one.
- It needs this version of CresoEdit on every computer, and the newest version of the phone app. Older ones pair one by one as before.

To connect only single devices, turn the checkbox off before you pair.

## Phone app for Android and iPhone

The [phone app](https://edit.creso.dev/phone/) runs on Android 8 and newer and on iPhones and iPads with iOS or iPadOS 16 and newer. It pairs with several computers, sends notifications while closed, and lets you [talk to your agents](#talk-to-your-agents-live) and [dictate messages](#dictate-messages-on-the-phone). For the iPhone and iPad, get it for free in the [App Store](https://apps.apple.com/app/id6852706717). On Android, you can get it as a [tester on Google Play](#get-the-android-app-as-a-tester).

**Settings → Remote** links to both under **Pair a Device**.

### Get the Android app as a tester

Google asks new developers to have at least 12 people test an app for 14 days in a row before everyone may get it on Google Play. Until then, the app is for testers, and anyone can become one:

1. Join the [CresoEdit Android Testers](https://groups.google.com/g/cresoedit-android-testers/about) group with the Google account you use in the Play Store on your phone. Other members cannot see who is in the group.
2. Open the [test page on Google Play](https://play.google.com/apps/testing/dev.creso.edit) with the same account, confirm that you take part, and install the app from there. If the page says the app is not available, check that you joined the group with this account. Updates come from Google Play, too.
3. Please stay in the test for at least 14 days, even if you do not use the app every day.

Without Google Play, you can [build the app from the source code](https://github.com/cresohq/cresoedit/tree/main/mobile#building-for-android).

### Use the phone app

- **Pair:** tap **Scan QR Code** and point the camera at the code from **Pair Device**, or type the address and the one-time code. On Android 17 and newer the app asks for access to devices in the local network; without it, it cannot reach a computer on your Wi-Fi. The iPhone asks the same at the first connection: allow it and connect again if the first attempt failed. You can change it later in the iPhone's settings under **Apps → CresoEdit**.
- **On iPad and Android tablets**, a wide window shows the chat list next to the open chat. Tap the sidebar button to the left of the chat title to give the chat the full width. Tap it again to bring the list back. A narrow window shows one pane at a time, as on a phone. On the iPad, the list is a little wider when the window leaves enough room for the chat. Resizing keeps your open chat, draft, and reading position. On an iPad with a physical keyboard, **Enter** sends, **Shift+Enter** starts a new line, and **Cmd+C** and **Cmd+V** copy and paste.
- **Addresses on the iPhone and iPad:** `http://` works in your local network only. For Tailscale, another VPN, or the internet, iOS needs an `https://` address, see [Using it away from home](#using-it-away-from-home).
- **Several computers:** tap the computer's name at the top to switch, rename, remove, or pair another one. Computers that are [connected with each other](#connect-all-your-devices) appear together. Each computer has its own access and its own status: connected, connecting, not reachable, or removed. When one is asleep or off, the app says so and offers **Retry**; the others stay usable.
- **Remove a computer:** the phone forgets it, and the computer drops the phone from **Paired devices** if it is reachable. Otherwise revoke the phone there yourself.
- **Attach images:** tap **+** next to the message field for **Photo Library** or **Camera**, or for **Paste Image** while the clipboard holds an image. **Paste** in the menu of the message field attaches it as well; when the clipboard also holds text, it pastes the text. On Android you can also tap a screenshot or an image that the keyboard suggests. Large images are scaled down, and a message takes up to six. If the agent accepts no images, the app says so.
- **Commands and skills:** type `/` at the start of a message, or choose **+ → Commands and Skills**, for the commands of this chat's agent and your [saved skills](agents.md). Skills are also offered on a line of their own further down. Picking one only inserts it, so you can write more before you send; a skill reaches the agent with its whole text.
- **Project files:** type `@`, or choose **+ → Project Files**, and a part of the name to attach a file or folder of the project. The agent gets its path, as from the `@` menu on the computer. Files and skills you picked show above the message field; the **×** removes one. They stay with a draft, and with queued and planned messages. The files need the project open in CresoEdit on the computer; otherwise the list says so. **File menu on @** in **Settings → Agents** (`agent_file_mentions`) turns them off for the phone, too. Both lists close with their **×**, and are not shown for the first message of a new chat.
- **Settings** (gear button): **Appearance** follows the computer's theme, follows the phone's light or dark mode, or uses a theme you choose. **Message Times** hides the times. **Privacy Policy** opens the privacy policy in the browser. **Licenses** shows the license of the app, where its source code is, and the notices of the libraries it contains.
- **Rename a chat:** open the **⋯** menu at the top of an open chat, or touch and hold a chat in the list, and choose **Rename**. The new title shows on the computer and your other devices, too, and the agent does not replace it. Archived chats cannot be renamed. The same menus archive a chat; the one in the list also marks it.
- **Copy or share a reply:** every finished agent reply has a copy and a share button next to the agent's name, also in archived chats. Both take the whole reply as Markdown, without thinking and tool calls; **Share** opens the share sheet of the phone. Your own messages have a copy button. To take only a part, select the text, or tap **Copy** on a code block.
- **Reject a plan with a reason:** tap **Reject** on a plan (with Claude Code and Qwen Code, the red answer) and write what should be different, then tap **Reject** again. Without a text, the second tap just rejects the plan; **Cancel** goes back. The agent gets the reason right away or as your next message, depending on the agent, and the chat shows it on the phone and the computer. If the plan was answered elsewhere while you typed, the app says so and puts your text into the message field.
- **Confirm setup changes:** when an agent proposes [changes to CresoEdit](agents.md), its chat is marked **Approval** and shows what the dialog on the computer shows: the reason and every change with its current and new value. Check the ones you want and tap **Apply**, or tap **Reject**. The dialog and the phone show the proposal at the same time; the first answer counts, and the other side closes. New MCP servers are shown, but only the dialog on the computer can confirm them; an answer on the phone leaves them out. With **Allow remote approvals** off, the app shows the changes and says that they wait on the computer. An open window of CresoEdit is needed to apply changes.
- **Notifications:** let the phone tell you when an agent needs you while the app is closed, see [Notifications on the phone](#notifications-on-the-phone).
- **Search chats:** type into the field above the list in the **Chats** tab, see [Search chats on the phone](#search-chats-on-the-phone).
- **Try the Demo** on the pairing screen shows the app with sample chats, without a computer.

The app is connected only while it is on the screen, and only to the computer you are looking at. It uses no battery or data in the background. [Notifications](#notifications-on-the-phone) still reach you while it is closed, because Google or Apple delivers them. Only a running [Live call](#talk-to-your-agents-live) goes on in the background. Access tokens are encrypted on the phone and are not part of backups.

Behind an HTTPS reverse proxy, the app accepts the certificates the phone's browser accepts, including those of your own certificate authority when you installed it on the phone.

### Notifications on the phone

The phone can tell you when an agent needs you or is done, also while the app is closed. It is off until you agree, for each computer. After pairing, the app asks once: tap **Turn On**, and allow notifications if the phone asks too.

To change it later, choose the computer, tap the gear button, and use the switch **Notifications from** your computer.

Below it you choose what you want to hear about. Everything is on at first:

| Switch | Tells you |
|---|---|
| **Approvals and Plans** | An agent waits for a permission or your answer to a plan. |
| **Errors** | An agent stopped with an error. |
| **Agent Finished** | An agent is done. Not while its background tasks still run. |
| **Creso Pilot** | An issue is finished, or no provider is available. |

**Show Chat Names on the Lock Screen** applies to all computers and is off by default: the lock screen then says only that CresoEdit has news. If your phone is set to always show the content of notifications on its lock screen, a notification that arrives while it is locked says only that after unlocking, too. On the iPhone this applies to every notification while **Show Previews** is set to **Always**.

- Tap a notification to open its chat. A newer one about the same chat replaces the older one. It disappears when you open the chat, and an approval also when the app sees that it was answered elsewhere.
- You get none while the app is open and connected to that computer, and none for a chat that is on the screen in the active CresoEdit window.
- Notifications come from every computer where you turned them on, no matter which one is selected. Removing a computer in the app, revoking the phone on the computer, or turning the switch off ends them. If the computer cannot be reached at that moment, it is told the next time the app connects. Until then the Android app drops what it still sends; the iPhone may show that CresoEdit has news.
- They come from a running CresoEdit or its [chat manager](agents.md#the-chat-manager), and the computer needs an internet connection. The phone can be anywhere: it does not have to reach the computer.
- After **Force stop** in the Android settings, no app gets notifications until you open it again.
- **Android without the Google Play services** cannot get them; the app says so.

**What leaves your computer:** Google and Apple deliver notifications only for the maker of an app, so they pass through a small server of ours, `push.creso.dev`. Your computer encrypts each one with a key that only it and your phone have. Our server, Google, and Apple cannot read it. They see the push address of the phone, the time, the approximate size, and a code that is the same for messages about the same chat; our server also sees the IP address of your computer. It stores none of this. Its [source code](https://github.com/cresohq/cresoedit/tree/main/push) is public. While no phone has notifications turned on, CresoEdit never contacts it. If the server does not answer, CresoEdit tries again for a few minutes and then gives up on that notification; everything else goes on.

### Search chats on the phone

The field above the list in the **Chats** tab searches the selected project, active chats first, then the archive (marked **Archived**). It finds the same as the search on the computer: every word has to occur in the title or in one prompt or reply, and upper and lower case do not matter. Tool calls and thinking are not searched.

- A result shows the title, the agent, the date, and the text around the first match. Tap it to open the chat at that message; going back leads to the results.
- The **×** in the field, or going back on Android, brings the chat list back. Choosing another project searches there for the same words.
- One search shows at most 50 chats and says when there are more.
- The search runs on the computer, so it needs a connection. The phone gets only the results.

### Share from other apps on the phone

On Android and the iPhone, the share sheet of other apps lists CresoEdit for text, links, and one or several images, for example right after a screenshot.

1. Choose **CresoEdit** in the share sheet. On the iPhone it may be under **More** at the end of the row of apps. The app opens and shows what was shared; the **×** on an image leaves it out.
2. Pick the project and one of its chats, the most recent ones first, or tap **New Chat** and choose the agent. With several computers, pick the computer first.
3. The content is now in the message field of that chat, after a draft you already had there. Nothing is sent until you tap **Send**.

- **Images** are scaled down like photos you pick in the app, and a message can have at most 6. If the agent of a chat accepts no images, the app says so and you can pick another chat or leave the images out.
- **Without a connection,** or before a computer is paired, the app says so and keeps the content while it is open. Closing the sheet drops it. If you share something else before you picked a chat, both go into the same message.
- **When the iPhone does not open the app,** the share sheet says **Waiting in CresoEdit**. Open the app yourself: it shows the content at once. Until then the content stays on the phone and is not part of backups.
- **Not taken:** other files, texts of more than 100,000 characters, and images that cannot be read or are larger than 64 MB.

## Talk to your agents: Live

Every chat of a project has a **Live** button in the phone app: go on with the chat by voice, for example on a walk, and type again after you hang up. You talk to the same agent, which knows everything written before, with the same account, model, folder, and permissions. What you both say are normal messages of the chat, on the phone and on the computer. It costs what the same messages would cost typed.

It works on macOS, Linux, and Windows. A Mac with Apple silicon or a graphics card with Vulkan answers at once. Without a graphics card, the processor speaks; that takes a fast desktop processor with many cores and about 3.5 GB of memory during the call, so many computers without one are too slow. When the computer cannot speak without gaps, the call ends and says so. That can also happen while it is busy with something else, such as a large build.

**Set it up once on the computer:** open **Settings → Speech → Voice** and download the voice (about 1.3 GB). It runs on your computer and speaks German, English, French, Spanish, Italian, Portuguese, Russian, Chinese, Japanese, and Korean.

**Be understood better:** with a [Whisper model](speech-input.md#whisper-models) under **Settings → Speech**, your computer writes down what you say, with the model and the [**Vocabulary**](speech-input.md#vocabulary) you use for dictation. That is more accurate than most phones, above all when you mix German and English; **Large Turbo** is the best at it, but needs a Mac with Apple silicon or a graphics card with Vulkan to be quick enough. The phone's text shows first and is corrected a moment later, before the agent gets it. When the computer takes too long for a sentence (more than 6 seconds, or a bit more for long ones), the agent gets the phone's text, and after two such sentences in a row the rest of the call uses the phone's text. The phone's text is also used without a model, and on Android before version 13.

**Bluetooth headset:** Live uses the microphone of the headset, and you can connect or take off the headset during a call. Many headsets sound like a phone call while their microphone is on; the sound is back to normal when you hang up. If the microphone of the headset cannot be used on Android, the speech recognition of the phone listens instead, and the agent gets the phone's text.

**Call:** open a chat, or start a new one, tap the Live button (the sound wave at the top), and allow the microphone. A chat in the archive has to be restored first. Speak when the screen shows **Listening**; a short pause ends your sentence.

- **What you hear:** the agent answers in short sentences. Code, tables, and long output are not read out; Live says that they are in the chat, and the speech bubble at the top opens it. During long work Live now and then says in a few words what the agent is doing, and it speaks up when the agent is done.
- **While the agent works:** you can start a call at any time; Live says that the agent is working and tells you the result. What you say meanwhile is handled like a message typed at that moment.
- **Interrupt** only silences the computer, so you can speak. The agent works on. **Stop Work**, which shows while the agent works, stops what it is doing. The phone does not listen while the computer works or speaks, so it never hears itself.
- **Mute** stops listening. **Hang Up** ends the call; the agent finishes its work.
- **One call at a time:** tapping Live in another chat ends the running call and starts one there. Live only talks about the chat of the call.
- **Go on with something else:** the arrow at the top shows your chats while the call continues; tap the strip at the top to come back. During a call the screen does not turn off by itself while the app is open. The call also goes on in other apps and when you lock the phone yourself. During a phone call Live pauses; if it does not go on afterwards, tap **Resume**.
- **On the lock screen:** a notification on Android, and on the iPhone and iPad the lock screen and the Dynamic Island (where the device has one), show the state of the call (for example **Listening**, **Working…**, **Speaking**, **Microphone off**, or **On hold**), how long it has lasted, and **Hang Up**, which ends the call without opening the app. Neither the name of the chat nor anything that is said shows there. On the iPhone and iPad:
  - It needs iOS 16.2 or iPadOS 17 or newer, and **Hang Up** needs iOS or iPadOS 17. Tap anywhere else on it to open the call.
  - iOS asks once whether CresoEdit may show it. You can change that in the settings of the device under **Apps → CresoEdit → Live Activities**; without it, calls work the same, but only show in the app.
  - If iOS ends the app during a call, the display says **Interrupted** after at most five minutes. It goes away when you tap **Hang Up** or open the app.
- After a short loss of the connection the call goes on where it was. The computer waits 30 seconds for the phone. If the call ends, the agent still finishes its work.

**Language:** a call uses the language of your phone, or the one you choose under **Language** in the Live options. CresoEdit and the agent then speak it, too. If the voice does not know the language of the phone, the call is in English. If the speech recognition of your phone does not have a language, the app says so; some phones need a language pack for it.

**Permissions:** when the chat of the call needs one, Live reads the question out and shows it. A clear spoken "yes" or "no" is enough for harmless requests, such as reading files, editing a file of the project, or running tests. Plans can be accepted that way too, once Live has read out what the plan is about. Spoken answers work in calls in German and English, with the words of that language. In the other languages every permission and plan needs a tap, and Live says so. Everything else needs a tap in every language: deleting or moving files, pushing, publishing, commands that are long or name a folder or a web address, and whatever CresoEdit cannot judge. An answer only counts after you heard the whole question; if you interrupt it, Live asks again later. Commands that are too long to be shown on the phone are answered on the computer. With **Allow remote approvals** off, Live only says that the chat waits. Requests of other chats show in the app as usual.

**Options** (the button at the top right of the call) set the language, from the next call on. Agent, account, and model are those of the chat. A fast model answers sooner. Who speaks and how fast is set on the computer with [**Speaking voice** and **Speaking speed**](speech-input.md#voice).

**What leaves your devices:** your speech is turned into text by the speech recognition of your phone. Depending on the phone, its language packs, and its settings, that happens on the phone or at its vendor (usually Google or Apple). CresoEdit gets the text and, when your computer has a Whisper model, also the sound of your sentences, over the connection the app already uses. The computer turns it into text itself and does not save it. The voice of the answers is made on your computer. What you say goes to the provider of the chat's agent, like every message, and is saved with the chat; the sound is not saved.

**Conversations from CresoEdit 4.6** and app version 1.1.0, which had their own list, no longer show in the app. Their files stay on your computer in the folder `live-conversations` next to the [list of paired devices](getting-started.md#where-cresoedit-keeps-its-files); CresoEdit neither reads nor deletes them.

When no call has been made for a few minutes, the voice and the Whisper model are removed from memory. While you never use Live, it costs nothing.

## Dictate messages on the phone

Say a message instead of typing it: tap the microphone in the message field of a chat, speak, and your computer writes it down with the [Whisper model](speech-input.md#whisper-models), the [vocabulary](speech-input.md#vocabulary), and the [language](speech-input.md#language) you chose there for dictation. The answer to a dictated message is then read to you.

On the computer, CresoEdit must be open and a Whisper model downloaded under **Settings → Speech**; without one, the app says so as soon as you tap the microphone.

While you speak, a bar in place of the message field shows how loud you are and for how long you have been recording. **✕** discards the recording, the check mark puts the text into the message field, and the arrow sends the message at once. The text goes where the cursor is; what you typed before stays.

- **Nothing you said gets lost:** when the connection breaks, the computer cannot write the text down, a phone call comes in, or you leave the chat or the app, the recording stays above the message field of its chat. **Write Down** or **Send** tries it again, **Discard** removes it. It is only in the memory of the phone and gone when the app is closed completely.
- **Length:** a recording can be 10 minutes long. The app warns you 30 seconds before the end and keeps what you said.
- **Live:** you cannot dictate during a [Live call](#talk-to-your-agents-live). A call that starts ends the recording, which is kept.
- **Microphone:** the phone asks for it the first time. If you refused, allow it in the system settings.

**Hear the answer:** turn on **Read replies aloud** and download the voice on the computer, under **Settings → Speech → Voice**. When the agent has finished, the app reads its final answer, without its thinking, its tool calls, and its notes in between, also when the message waited in the queue or you corrected the text before you sent it. **Stop** above the message field ends the reading; a new recording, a Live call, and leaving the chat do as well. Answers to typed messages are not read by themselves.

- The chat has to stay open on the screen. An answer that finished while you were away is not read later; tap its speaker button.
- When the agent needs you before it can answer, for a permission, a plan, or because of an error, a short sound tells you.
- To turn it off, open the settings of the app and turn off **Read Replies to Dictated Messages**.

**What leaves your phone:** only your computer gets the recording, over the connection the app already uses, and does not save it. The agent gets the text, like that of every message. The speech recognition of the phone is not used.

## Read replies aloud on the phone

The phone app can read a single reply to you, with the same voice as Live. On the computer, download the voice and turn on **Read replies aloud** under **Settings → Speech → Voice**. Every finished agent reply in the app then has a speaker button next to its name, also in archived chats. Tap it to listen. The round speaker button at the top right of the chat, above the messages, reads the reply you are looking at, or the latest one at the end of the chat; it is hidden while a reply of this chat is being read. You can pause and resume from the current sentence, also after the connection broke; the app may repeat a sentence, but it skips none. When CresoEdit on the computer is too old for that, the app says that it starts over. By default you hear the final answer, with the option to include progress updates. [**Speaking voice** and **Speaking speed**](speech-input.md#voice) on the computer also apply here.

The voice is made on your computer and sent to the phone over the connection the app already uses. The screen stays on until the reading ends. Reading stops when you leave the chat or the app, lock the phone, unplug your headphones, dictate a message, or start a Live call.

## Open projects of another computer

CresoEdit on one computer can open the projects of another computer that runs CresoEdit too, and work with its agent chats, Creso Pilot, and routines in the same chat view as for your own projects. The agents keep running on the other computer. It works between macOS, Linux, and Windows, in both directions. Nothing is connected until you add a computer or pair both with the same phone while [Automatically connect my devices](#connect-all-your-devices) is on.

Click the arrow or computer name to fold or unfold its projects. A folded row shows the project count, connection status and **…** menu. Chats and notifications keep working. While another computer is connected, you can also fold **This computer**. If the last connection drops, local projects reappear until a computer reconnects.

All windows share these choices. CresoEdit remembers them across restarts, renaming and pairing again. Removing a computer clears its choice. Search shows matching projects even in folded lists. Clear the search to restore your view.

### Connect to a computer

1. On the other computer, open **Settings → Remote**, turn on **Enable Remote Companion**, and click **Pair Device**.
2. On this computer, open **All projects** (`⌘⇧P`, `Ctrl+Shift+P` on Linux and Windows) and click **Connect to another computer…**.
3. Enter the address and the one-time code. The link of **Copy Link** works as well. The addresses are the same as for the phone: `http://` in your network, Tailscale, or `https://` behind a reverse proxy (see [Using it away from home](#using-it-away-from-home)).

You do this once per computer. The list then shows a section for each computer with its name and whether it is connected, connecting, not reachable, or needs an update. The **…** menu renames it, pairs it again, or removes it. Removing it also signs this computer out over there and removes it from the list there, if the other one can be reached.

The other computer lists this one under **Paired devices** and can revoke it at any time. The connection then ends at once, and the window says why; **Pair again** connects it with a new code.

### Work with a project

The section of a computer lists what it makes available to paired devices: projects with an open window and its **Always-Available Projects**. Click a project to see its chats, and a chat or **Focus project** to open it in the same window. The title and the status bar name the computer. While the window shows such a project, the conversation is in the middle, and there are no files, no editor, no terminal, and no Git; commands that need files say where the files are. **All projects** leads back: a project of this computer then has its tabs and its layout as before. To keep both on the screen, choose **Open in new window** in the **…** menu. The window comes back with the project when you restart CresoEdit.

- **Chats** work as usual: live replies, tool calls, subagents, the queue, planned messages, new chats, provider, account, model, effort, mode, rename, rewind, marks, the archive, search, and usage limits. Accounts, models, and settings are those of the other computer.
- **Files and images** you attach come from this computer and are sent along: texts up to 1 MiB, images up to 12 MiB, and one message with everything in it up to 64 MiB.
- **Approvals** can be answered on both computers. The first answer counts, and the request closes on the other one. **Allow remote approvals** of the other computer decides whether you can answer from here.
- **Creso Pilot:** start, pause, and stop it, and see the queue, the results, and the manual tests.
- **Routines:** see, create, edit, run, pause, resume, stop, and delete them. Times are those of the other computer; if its time zone is another one, the page says so. The same limits apply as on the phone. Creso Pilot and routines need CresoEdit to be open on the other computer.

If the connection is lost, the chats stay on the screen, and CresoEdit connects again by itself with growing pauses; **Try now** does not wait. You then see what happened meanwhile. A message you could not send stays in the message field, and no message is sent twice.

Both computers may have different versions of CresoEdit. If two versions cannot work together, the list and the window say which computer needs the update.

### What works only on the other computer

| Not available from here | Why |
|---|---|
| Opening a file, a folder, or the difference of a changed file | The files are on the other computer. The chat shows which files changed; a click on a path says where the file is and never opens a file of the same name here. |
| Undoing the file changes of a single turn | It uses the local history of the other computer. **Rewind** restores files there. |
| Suggestions for project files after `@` | They come from the file tree, which stays on the other computer. You can still write a path; the agent finds it there. |
| Attaching folders, and files that are neither text nor image | Only the content of texts and images is sent. |
| The output of a background command in the terminal | The terminal runs on the other computer. |
| Pull requests and GitHub Actions, and their agent actions | They belong to Git, which this window does not have. |
| Installing agent CLIs, signing in, accounts, and other settings; trusting a folder | They change the other computer. Set them there. |
| Starting a chat in a place of an extension, for example a container | The extension runs on the other computer. |
| [Live calls](#talk-to-your-agents-live) | They are a feature of the phone app. |

## Network options

| Setting | Key | Default | Meaning |
|---|---|---|---|
| **Network access** | `remote.bind_mode` | Local Network (LAN) | **Local Network (LAN)** listens on all interfaces for devices on your network; **Localhost Only (Reverse Proxy)** listens only on `127.0.0.1`, for use behind a reverse proxy or tunnel. |
| **Server port** | `remote.port` | 4789 | TCP port the phone app and other computers connect to. |
| **Public URL (optional)** | `remote.public_url` | empty | The `https://` address the QR code points to behind a reverse proxy, for example `https://creso.example.com`. |
| **Allow remote approvals** | `remote.allow_approvals` | on | Paired devices may answer permission and plan requests, confirm setup changes an agent proposes (except new MCP servers), and create, edit, resume, and run routines. |

**Always-Available Projects** (`remote.pinned_projects`): **Add Folder…** or **Add Saved Project** pins a project so paired devices reach it while CresoEdit runs, even with its window closed. Projects with an open window are always reachable. A project with planned messages or running agent work also stays reachable until that work is done.

## While CresoEdit is closed

The Companion runs in the [chat manager](agents.md#the-chat-manager), not in the editor. On macOS and Linux a paired phone therefore stays connected while an agent works, also when you quit or update CresoEdit; after an update it reconnects by itself.

To reach your chats at any time, turn on **Stay reachable while CresoEdit is closed** in **Settings → Remote** (`remote.stay_reachable`, off by default). The chat manager then keeps running after you quit, until you log out, and changes to a new version by itself after an update as soon as no agent works. It does not start with the computer: open CresoEdit once after you log in.

Without the app at all, [`cresocli remote`](cli.md#your-phone-without-the-app) does the same from a terminal: it turns the Companion on, pairs a phone, and keeps your chats reachable, also on a computer without a display.

What ends the Companion besides turning it off:

- **Logging out** at the computer itself. Over SSH, closing the connection ends nothing. Only where the administrator set `KillUserProcesses=yes` for systemd, start it with `loginctl enable-linger` and then `systemd-run --user --scope cresocli remote`.
- **A restart of the computer.** Open CresoEdit or run `cresocli remote` again; paired devices stay paired.
- **A crash of the chat manager.** CresoEdit starts it again at once. After `cresocli remote`, the next start of `cresocli` does.

Without an editor the phone shows the projects that were reachable last, and after `cresocli remote` all [projects of the computer](cli.md#your-phone-without-the-app). **Routines** and **Live** are hidden until CresoEdit is open again, and the **Pilot** tab says that it needs CresoEdit. Picking project files with `@` needs the editor, too. To pair a new device, run `cresocli remote`.

## Using it away from home

- **Tailscale:** run `tailscale serve --bg http://127.0.0.1:4789`, set **Network access** to **Localhost Only**, and **Public URL** to `https://<your-computer>.<your-tailnet>.ts.net`.
- **nginx or another HTTPS reverse proxy:** forward to `http://127.0.0.1:4789` with WebSocket upgrade headers (`Upgrade`, `Connection "upgrade"`) and long read timeouts, then set **Public URL**.

## Smart Connect (beta)

Smart Connect reaches your computer from another network without a VPN or a public address. Paired devices connect straight to each other where the networks allow it. For that, CresoEdit may ask your router to open a port (UPnP, NAT-PMP, or PCP), behind which it answers paired devices only. Otherwise our relay `relay.creso.dev` passes the data on. The relay cannot read it, but it sees the IP addresses of your devices, when they are connected, and how much they send. It runs at Cloudflare and stores only how much each computer and each paired device sent on the day. Smart Connect is off until you turn it on.

It works between computers and with the Android app. The iPhone app does not have it yet: use the local network or [Tailscale](#using-it-away-from-home) there.

1. In **Settings → Remote**, turn on **Enable Remote Companion** and **Use Smart Connect**, on every computer that should be reached from other networks. The line below says when the relay is connected.
2. Click **Pair Device**. Scan the QR code with the Android app (the iPhone app reads the same code and uses the local network), or click **Copy Invitation** and paste it in the app or in **Connect to a Computer** of CresoEdit on another computer, where **Use Smart Connect** has to be on, too. An invitation works once and for two minutes. Send it only to yourself: who has it can pair.

**Devices you paired before have to be paired once more.** Until then they keep using the address and only connect where they did before. Scan the new QR code with them: it takes the place of the old pairing, so you do not have to revoke anything first. **Settings → Remote** names the devices that are still missing.

Pairing with the address and the code works as before. A computer is listed once: pairing with it again in the other way replaces the way before.

**Two computers and a phone:** turn on **Automatically connect my devices** and **Use Smart Connect** on both computers, then scan the QR code of each with the Android app. The computers [connect with each other](#connect-all-your-devices), also in different networks.

The word next to the name of the computer says how the data gets there, in **All projects** and at the top of the phone app:

| Label | Meaning |
|---|---|
| **LAN** | Straight, in the same network |
| **Tailscale** | Straight, through Tailscale |
| **Direct** | Straight, through another network such as a VPN |
| **Internet** | Straight, over the internet |
| **Relay** | Through the relay. What an agent writes then comes in short steps |
| **Address** | Through the address you entered, without Smart Connect |

Point at it, or open the list of computers in the phone app, for an explanation. The way can change while you are connected.

If it does not work:

- **The relay does not answer:** it has a limit for each day and is free for everybody, so it can be used up until midnight UTC. CresoEdit tries it again by itself. In the local network everything still works.
- **This computer is only reached the way you chose:** with **Localhost Only** or a **Public URL**, Smart Connect is not used.
- **Connecting… for half a minute after the network failed:** a lost relay is noticed only then. What you sent meanwhile is sent once when the connection is back.
- **Relay although both are in the same network:** on a Mac, macOS may block the local network for CresoEdit, above all after an update: in **System Settings → Privacy & Security → Local Network**, turn CresoEdit off and on again, even if it is on. The label changes to **LAN** after a moment. A guest Wi-Fi often separates its devices, too.
- **Always Relay from another network:** many routers allow no straight connection. This is normal.

To stop, turn off **Use Smart Connect**. Devices that were paired with an invitation are then not connected until you turn it on or pair them again with the address. When you remove such a computer while Smart Connect is off, it is not told: revoke the device there, too. **Your own relay** can stay empty; [A relay of your own](own-relay.md) says what it is for. How Smart Connect works is in [docs/smart-connect.md](https://github.com/cresohq/cresoedit/blob/main/docs/smart-connect.md).

## Keeping the computer awake

The phone only reaches a computer that is awake. By default CresoEdit keeps it awake while the Companion is on, as long as it runs on external power; on macOS, Windows, and KDE Plasma you do not need to change any system setting. Change this under **Settings → Application → Keep computer awake**, see [Keep computer awake](settings.md#keep-computer-awake).

What a new Mac does on its own:

- With the lid open or as a desktop Mac, it goes to sleep some time after the display turns off. CresoEdit prevents this; the display still turns off.
- With the lid closed and no external display, it sleeps at once, also on external power. CresoEdit cannot prevent this: leave the lid open.
- With the lid closed, external power, and an external display, it keeps running like a desktop Mac, so CresoEdit keeps it awake.

On battery the computer sleeps as usual, and a sleeping computer cannot be woken from the phone.

## While agents use the whole processor

The phone keeps getting updates while agents build and test. CresoEdit starts agents with a slightly lower CPU priority than its own (**Settings → Agents → Run agents with lower priority**, on by default). On a Mac it also asks the system not to slow it down in the background (App Nap) while the Companion is on and a device is paired, or while agents work, also on battery.

## Linux firewall

Many Linux distributions block incoming connections. If the phone app cannot reach the computer, allow the port: `sudo ufw allow 4789/tcp`, or `sudo firewall-cmd --add-port=4789/tcp --permanent && sudo firewall-cmd --reload`. In LAN mode, **Settings → Remote** detects an active `ufw` or `firewalld` and shows the command to copy with a **Recheck** button.

## Several CresoEdit windows

All windows and editors of this version share one Companion, so you can pair and revoke devices in any of them. When another copy of CresoEdit, for example an older version, serves the same port, **Settings → Remote** shows **Served by another CresoEdit window**. When that one quits, this one takes over within about a second and the phone reconnects on its own. When a program other than CresoEdit holds the port, CresoEdit tries again every 5 minutes; **Retry** tries at once.

## Security

- Off by default; nothing listens while it is off.
- Device tokens are random and stored on this computer only as a hash (`remote-devices.json`, readable only by you on macOS and Linux; on Windows it has the permissions of your user profile folder). When that file is damaged, CresoEdit keeps a copy as `remote-devices.unreadable.json` next to it and starts with an empty list; pair your devices again.
- For [notifications on the phone](#notifications-on-the-phone), the address of the phone and the key are stored in `remote-devices.json` too, and never appear in a log. Revoking the phone deletes them.
- A computer that is [connected to this one](#open-projects-of-another-computer) reaches the same projects as a phone, and every request is checked on the computer that runs the project. It never receives environment variables, keys, or files. The access token of a computer you connect to is kept in the folder for credentials in CresoEdit's settings folder, readable only by you, never in `config.toml` or a log. An `http://` address is not encrypted; use Tailscale or `https://` outside your own network.
- [Automatic connections](#connect-all-your-devices) give every device an access of its own, which you can revoke. No device ever passes on its own token: a computer makes a ticket for exactly one other device, which works once. A device that came in this way cannot bring in further computers.
- Web pages cannot use the Companion: requests that change something are refused when they come from a page of another address.
- Settings, extensions, and Creso Pilot settings can only be changed on the desktop. The one exception are changes an agent proposes: the phone app can [confirm them](#use-the-phone-app) while **Allow remote approvals** is on. It sends only which changes you checked, never values, and the computer checks and applies them. New MCP servers can never be confirmed on the phone.
