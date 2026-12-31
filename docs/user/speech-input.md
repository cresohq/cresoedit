# Speech input and reading aloud

Dictate a prompt into an agent chat instead of typing it. Click the microphone in the chat's message box, speak, and click the red square to stop; the text lands in the message box for you to edit and send. A Whisper model on your computer does the transcription, so dictation works offline, on every platform.

While you dictate, the bottom row of the message box turns into a recording bar: the bars show how loud you are (scaled to your microphone, so your loudest words reach the top even with a quiet headset), the clock shows how long you have been recording, and on the right **✕** discards the dictation, the red square stops and transcribes without sending, and the send button stops, transcribes, and sends. The model menus are back when the text is there; the approval menu above the message stays.

The bar says **Starting microphone…** until the microphone delivers sound; start speaking once the bars move. After you click the red square, it keeps listening for a moment so your last word is not cut off.

## Whisper models

Dictation needs one downloaded model. Get it in the **Dictate your prompts** step of the first-run setup or under **Settings → Speech → Whisper models**. The model is chosen there too; the message box only has the microphone. Without a model, the microphone opens that page. If the selected model is not downloaded but another one is, dictation uses the downloaded one. [Live](remote-companion.md#talk-to-your-agents-live) and [dictation on the phone](remote-companion.md#dictate-messages-on-the-phone) use the same model for what you say in the phone app.

Models are downloaded from Hugging Face, checked against a built-in checksum, and loaded only when you dictate or start a Live call. They are stored in `speech-models` inside the CresoEdit data folder (`~/Library/Application Support/cresoedit` on macOS, `~/.local/share/cresoedit` on Linux, `%APPDATA%\cresoedit` on Windows).

| Model | Id (`speech_model`) | Download | Notes |
|---|---|---|---|
| Tiny | `tiny-q5_1` | about 32 MB | Fastest and lightest, okay for short prompts. |
| Base | `base-q5_1` | about 60 MB | Recommended balance of quality and speed (default). |
| Small | `small-q5_1` | about 190 MB | Good for German and English technical dictation. |
| Large Turbo | `large-v3-turbo-q5_0` | about 550 MB | Most accurate, also when you mix languages. Slow without a graphics card or Apple Silicon. |

Each model row has **Download** and **Remove**; the active one is marked **Active**. A download that stops receiving data for 30 seconds is cancelled and leaves no partial file.

The model loads while you speak your first dictation and stays in memory between dictations, so later ones transcribe sooner. It is freed again after five minutes without dictation, on the computer or the phone, or a Live call.

Whisper runs on the GPU of a Mac and, on Linux and Windows, on a graphics card with Vulkan. There is nothing to set up. The very first time on a graphics card takes a few seconds longer. Integrated graphics are not used, because they are no faster than the processor. The processor also takes over without a graphics card, or when the card does not have enough free memory (Large Turbo needs about 1 GB).

## Vocabulary

Whisper spells words better when it expects them. Under **Settings → Speech → Vocabulary** (`speech_vocabulary`), list names and technical terms you dictate, separated by commas, for example `Tauri, Hyprland, Pull Request`. Common coding terms (Cargo, Clippy, Git, Commit, Branch, Pull Request, …) are always included.

## Language

**Settings → Speech → Dictation language** (`speech_locale`) sets the language, English or German. **Detect automatically** (the default) lets Whisper detect it, so you can dictate in any language Whisper knows.

Whisper writes a whole dictation in one language. When a short take mixes languages (for example German with many English technical terms) and Whisper cannot clearly tell which one you speak, it goes with the language you used in your last clear dictation, or your system language at first. A clearly detected language always wins. English terms in a German dictation stay English.

## Voice

**Settings → Speech → Voice**, or the **Listen to replies** step of the first-run setup, downloads the voice that speaks in [Live](remote-companion.md#talk-to-your-agents-live), talking to the agent of a chat in the phone app, and that reads replies aloud. It has nothing to do with dictation: it only speaks. The voice needs about 1.3 GB, is checked against a built-in checksum, and runs on your computer.

**Speaking voice** (`voice`) in the same place chooses who speaks, among nine voices. It is the same voice everywhere: in Live and when replies are read aloud, on the computer and on the phone. A call or reply that is running keeps the voice it started with.

**Speaking speed** (`voice_speed`, 100 % by default) there makes the voice talk faster or slower, in Live and when it reads replies aloud, on the computer and on the phone. The pitch stays the same. A change also applies to a call or reply that is running, after the sentences that are already prepared. On a computer that makes speech only a little faster than it plays, a high speed can cause short waits between sentences.

In German and English replies, the voice reads out separators in numbers such as versions and IP addresses. For example, it reads `5.0.0` as “five point zero point zero” and `0.0.0.0` as “four zeros separated by dots” in English. If the voice gets stuck repeating a number, it skips ahead to the next sentence. This applies to Live and to reading aloud on both the computer and the phone.

## Read replies aloud

On the desktop, every finished agent reply has a speaker button next to **Copy**, including in archived chats. If reading aloud is off (the default) or the voice is missing, click the speaker to open **Settings → Speech → Voice**. Turn on **Read replies aloud** (`read_aloud`) and download the voice. You can also do both in the **Listen to replies** step of the first-run setup.

Click the speaker on a reply or use the floating speaker button in the chat. Click again to pause, then press Play to resume from the current sentence. The playback bar also lets you stop. If the agent wrote progress updates, you hear only the final answer by default. Choose **Full reply** to include those updates or **Summary only** to return to the final answer.

Nothing is read automatically on the desktop. The phone app reads the answers to [dictated messages](remote-companion.md#dictate-messages-on-the-phone).

- The first click after a while takes a few seconds, until the voice is loaded. The sound starts with the first sentence, while the rest is still being made.
- Code blocks and tables are left out. Replies in German, English, French, Spanish, Italian, Portuguese, Russian, Chinese, Japanese, and Korean are recognized and read in their language. If the language of a reply is unclear, for example because it is very short, the voice decides itself how to read it.
- One reply is read at a time: another one takes its place, also when it is started on the phone. Closing the chat stops the reading.
- Starting a dictation on the computer stops a reply that is read there, in whatever chat or window. It does not continue afterwards; click the speaker button to hear it again from the beginning. A reply that is read on the phone goes on.
- A running [Live](remote-companion.md#talk-to-your-agents-live) call has the voice to itself; a call that starts ends the reading.
- A computer that cannot speak without gaps stops and says so. [Live](remote-companion.md#talk-to-your-agents-live) lists what it needs.

The [phone app](remote-companion.md#read-replies-aloud-on-the-phone) shows the button when reading aloud is enabled. Five minutes after the last reply, the voice is removed from memory.

## Privacy

Dictation never sends audio anywhere; a message you [dictate on the phone](remote-companion.md#dictate-messages-on-the-phone) goes only to your computer. Replies are read aloud by the voice on your computer. The only network access is the model download you start. For Live, see [what leaves your devices](remote-companion.md#talk-to-your-agents-live).
