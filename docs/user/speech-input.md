# Speech input

Dictate a prompt into an agent chat instead of typing it. Click the microphone in the chat's message box, speak, and click again to stop; the text lands in the message box for you to edit and send. Dictation also works offline with a local Whisper model.

With Local Whisper, the button says **Starting microphone…** until the microphone delivers sound; start speaking once the waveform moves. After you click stop, it keeps listening for a moment so your last word is not cut off.

## Engines

Choose the engine under **Settings → Speech → Dictation engine** (`speech_engine`):

| Engine | Value | How it works |
|---|---|---|
| **System** | `"system"` | macOS or Windows dictation: transcribes while you speak. The default on macOS and Windows. Windows needs **Settings → Privacy & security → Speech → Online speech recognition** turned on. |
| **Local Whisper** | `"local"` | A Whisper model on your computer: records with a waveform and transcribes when you stop. Works offline. Linux always uses it, because Linux has no system dictation. |

## Whisper models

Download a model under **Settings → Speech → Whisper models** before you use Local Whisper. Models are downloaded from Hugging Face, checked against a built-in checksum, and loaded only when you dictate. They are stored in `speech-models` inside the CresoEdit data folder (`~/Library/Application Support/cresoedit` on macOS, `~/.local/share/cresoedit` on Linux, `%APPDATA%\cresoedit` on Windows).

| Model | Id (`speech_model`) | Download | Notes |
|---|---|---|---|
| Tiny | `tiny-q5_1` | about 32 MB | Fastest and lightest, okay for short prompts. |
| Base | `base-q5_1` | about 60 MB | Recommended balance of quality and speed (default). |
| Small | `small-q5_1` | about 190 MB | Good for German and English technical dictation. |
| Large Turbo | `large-v3-turbo-q5_0` | about 550 MB | Most accurate, also when you mix languages. Slower on computers without a fast GPU (best on Apple Silicon). |

Each model row has **Download** and **Remove**; the active one is marked **Active**. A download that stops receiving data for 30 seconds is cancelled and leaves no partial file.

The model loads while you speak your first dictation and stays in memory between dictations, so later ones transcribe sooner. It is freed again after five minutes without dictation.

## Vocabulary

Whisper spells words better when it expects them. Under **Settings → Speech → Vocabulary** (`speech_vocabulary`), list names and technical terms you dictate, separated by commas, for example `Tauri, Hyprland, Pull Request`. Common coding terms (Cargo, Clippy, Git, Commit, Branch, Pull Request, …) are always included. The field is shown when the dictation engine is Local Whisper.

## Language

The language menu next to the microphone (and **Dictation language** in Settings, `speech_locale`) picks the language, for example English or German. **System language** follows your system and lets Local Whisper detect the spoken language, so you can dictate in any language Whisper knows.

Whisper writes a whole dictation in one language. When a short take mixes languages (for example German with many English technical terms) and Whisper cannot clearly tell which one you speak, it goes with the language you used in your last clear dictation, or your system language at first. A clearly detected language always wins. English terms in a German dictation stay English.

## Privacy

Local Whisper never sends audio anywhere. System dictation follows your operating system's dictation settings. The only network access is the model download you start.
