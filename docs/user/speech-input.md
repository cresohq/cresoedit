# Speech input

Dictate a prompt into an agent chat instead of typing it. Click the microphone in the chat's message box, speak, and click the red square to stop; the text lands in the message box for you to edit and send. A Whisper model on your computer does the transcription, so dictation works offline, on every platform.

While you dictate, the bottom row of the message box turns into a recording bar: the bars show how loud you are (scaled to your microphone, so your loudest words reach the top even with a quiet headset), the clock shows how long you have been recording, and on the right **✕** discards the dictation, the red square stops and transcribes without sending, and the send button stops, transcribes, and sends. The model menus are back when the text is there; the approval menu above the message stays.

The bar says **Starting microphone…** until the microphone delivers sound; start speaking once the bars move. After you click the red square, it keeps listening for a moment so your last word is not cut off.

## Whisper models

Dictation needs one downloaded model. Get it in the **Dictate your prompts** step of the first-run setup or under **Settings → Speech → Whisper models**. The model is chosen there too; the message box only has the microphone. Without a model, the microphone opens that page. If the selected model is not downloaded but another one is, dictation uses the downloaded one.

Models are downloaded from Hugging Face, checked against a built-in checksum, and loaded only when you dictate. They are stored in `speech-models` inside the CresoEdit data folder (`~/Library/Application Support/cresoedit` on macOS, `~/.local/share/cresoedit` on Linux, `%APPDATA%\cresoedit` on Windows).

| Model | Id (`speech_model`) | Download | Notes |
|---|---|---|---|
| Tiny | `tiny-q5_1` | about 32 MB | Fastest and lightest, okay for short prompts. |
| Base | `base-q5_1` | about 60 MB | Recommended balance of quality and speed (default). |
| Small | `small-q5_1` | about 190 MB | Good for German and English technical dictation. |
| Large Turbo | `large-v3-turbo-q5_0` | about 550 MB | Most accurate, also when you mix languages. Slower on computers without a fast GPU (best on Apple Silicon). |

Each model row has **Download** and **Remove**; the active one is marked **Active**. A download that stops receiving data for 30 seconds is cancelled and leaves no partial file.

The model loads while you speak your first dictation and stays in memory between dictations, so later ones transcribe sooner. It is freed again after five minutes without dictation.

## Vocabulary

Whisper spells words better when it expects them. Under **Settings → Speech → Vocabulary** (`speech_vocabulary`), list names and technical terms you dictate, separated by commas, for example `Tauri, Hyprland, Pull Request`. Common coding terms (Cargo, Clippy, Git, Commit, Branch, Pull Request, …) are always included.

## Language

**Settings → Speech → Dictation language** (`speech_locale`) sets the language, English or German. **Detect automatically** (the default) lets Whisper detect it, so you can dictate in any language Whisper knows.

Whisper writes a whole dictation in one language. When a short take mixes languages (for example German with many English technical terms) and Whisper cannot clearly tell which one you speak, it goes with the language you used in your last clear dictation, or your system language at first. A clearly detected language always wins. English terms in a German dictation stay English.

## Live voice

**Settings → Speech → Live voice** downloads the voice for [Live](remote-companion.md#talk-to-your-agents-live), the spoken conversation with your agents in the phone app. It has nothing to do with dictation: it only speaks. The voice needs about 1.3 GB, is checked against a built-in checksum, and runs on your computer. It is available on macOS and Linux.

## Privacy

Dictation never sends audio anywhere. The only network access is the model download you start. For Live, see [what leaves your devices](remote-companion.md#talk-to-your-agents-live).
