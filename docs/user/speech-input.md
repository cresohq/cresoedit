# Speech input

Dictate a prompt into an agent chat instead of typing it. Click the microphone in the chat's message box, speak, and click again to stop; the text lands in the message box for you to edit and send. Dictation also works offline with a local Whisper model.

## Engines

Choose the engine under **Settings → Speech → Dictation engine** (`speech_engine`):

| Engine | Value | How it works |
|---|---|---|
| **System** | `"system"` | macOS dictation: transcribes while you speak. The default on macOS. |
| **Local Whisper** | `"local"` | A Whisper model on your computer: records with a waveform and transcribes when you stop. Works offline. Linux always uses it, because Linux has no system dictation. |

## Whisper models

Download a model under **Settings → Speech → Whisper models** before you use Local Whisper. Models are downloaded from Hugging Face, checked against a built-in checksum, and loaded only when you dictate. They are stored in `speech-models` inside the CresoEdit data folder (`~/Library/Application Support/cresoedit` on macOS, `~/.local/share/cresoedit` on Linux, `%APPDATA%\cresoedit` on Windows).

| Model | Id (`speech_model`) | Download | Notes |
|---|---|---|---|
| Tiny | `tiny-q5_1` | about 32 MB | Fastest and lightest, okay for short prompts. |
| Base | `base-q5_1` | about 60 MB | Recommended balance of quality and speed (default). |
| Small | `small-q5_1` | about 190 MB | Best for German and English technical dictation on Apple Silicon. |

Each model row has **Download** and **Remove**; the active one is marked **Active**. A download that stops receiving data for 30 seconds is cancelled and leaves no partial file.

## Language

The language menu next to the microphone (and **Dictation language** in Settings, `speech_locale`) picks the language, for example English or German. **System language** follows your system and lets Local Whisper detect the spoken language.

## Privacy

Local Whisper never sends audio anywhere. System dictation follows your operating system's dictation settings. The only network access is the model download you start.
