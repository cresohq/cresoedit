# Compatibility

Every place where CresoEdit still handles something old is listed here, with the moment it can go. Code for old versions that is not in this file gets forgotten, so **add a row in the same change** that adds such code, and delete the row together with the code.

## What must keep working

CresoEdit has few users and moves fast, so the promise is small on purpose:

| What | Promise |
|---|---|
| Updating from the **previous major version** (now: 4.0 and later) | Nothing is lost. |
| Updating from anything older | Chats and project files are safe. Settings, the window session, Pilot data, paired phones, and installed extensions may start over. |
| **Saved chats** | Every version reads the chats of all earlier ones, without an end date. |
| **Phone app** (`/api/v1`) | Stays compatible with installed apps: only additions. |
| **Extensions** (`extension::VERSION`, `session::VERSION`) | The current and the previous version, see [extension API](extension-api.md#compatibility). |
| Editor, `cresocli`, chat manager, and CresoEdit on other computers among each other | No promise: they ask for an update. Greeting, handover, and goodbye of the chat manager stay readable forever, or an update could not replace a running manager. |
| Going **back** to an older version | No promise. |
| [Smart Connect](smart-connect.md): invitations, tickets, the relay, and computers added with an invitation | No promise: only private test builds have it. Public builds keep these computers in the list, but do not reach them. |

## Is my change breaking?

It is when a released version wrote or sends something that the new code no longer understands: a renamed or removed key in a saved file, a new meaning or type of a value, a raised schema number, a moved file, or a changed message. Then:

1. Look at the table above. Without a promise, just change it. If users notice, say so in the changelog.
2. With a promise, first look for an additive way: a new optional field with a default needs no code for old versions and no row here.
3. Otherwise write the smallest code that takes the old data over, test it with a file the old version really wrote, and add a row below.

## Code for old versions

| Code | For | Can go |
|---|---|---|
| `crates/creso-agents/src/chat_files/takeover.rs`, `old_folder.rs`, `earlier_chats_dir` in `stored_chat.rs` | Chats of 4.6 and earlier in `agent-chats/`, which is only read | Never (saved chats) |
| `PhoneLook::icon` in `crates/creso-chats-client/src/protocol/phone.rs` | A chat manager of 5.0.0 that still works while a newer editor connects | When `PROTOCOL` in `crates/creso-manager/src/greeting.rs` is raised, or 6.0 |
| `RemoteAccessConfig::unnamed` in `crates/creso-core/src/remote_settings.rs` | Settings of 5.1 and earlier, where nobody was asked about `remote.connect_devices`: it stays off | 7.0 |
| `older` in `known` and `learn_ids` (`crates/creso-chats-client/src/computers/introductions.rs`), and the addresses in `entry` and `forget` (`crates/creso-ui-agents/src/away/saving.rs`) | Computers that were added by 5.1 and earlier have no `host_id` in the list | 7.0 |
| `OLD_LIMIT_SECONDS` in `mobile/shared/src/commonMain/kotlin/dev/creso/edit/session/Dictation.kt`, `logic/RecordingParts.kt` | CresoEdit 5.1 and earlier writes down five minutes at once: the phone app sends longer recordings in parts | 7.0 |
| `startsOver` in `mobile/shared/src/commonMain/kotlin/dev/creso/edit/session/ReadingAloud.kt` | CresoEdit 5.1 and earlier does not say which sentence it reads: the phone app says that it starts over | 7.0 |
| `crates/creso-remote/src/page/sw.js` | Browsers and Home Screen icons that still have the web app of 5.0 and earlier cached | 6.0 |
| `keybindings` next to `extra_keybindings` in `crates/creso-core/src/config/keybindings.rs` and `config_share.rs` | Versions before 2.4 read one key per action | When the format changes anyway; then take the old keys over |
| `credential_extensions`, `canvas_extensions`, `language_tool_extensions` in `crates/creso-extensions/src/addons/catalog.rs` and `scripts/sign-addon-catalog.py` | CresoEdit 3.0 must not see extensions it cannot run | Merge them only together with a new catalog schema: released versions expect each extension in its list |
| `crates/creso-extensions/src/addons/extension/compat.rs`, `compat/session.rs` | The previous extension API; no adapter exists yet, as both are at version 1 | Never; each adapter goes with the next breaking change |

## Removed

What an update from an older version no longer takes over:

| Removed after | What | Who notices |
|---|---|---|
| 5.0.0 | Move of session, Pilot data, paired phones, and extensions out of `~/.config/cresoedit` | Linux, updating from 2.8.1 or earlier: they start over. The files stay in the old folder. |
| 5.0.0 | Settings `git_file_display` and `github_stars_hidden` | Updating from 2.x or earlier: these two use their defaults |
| 5.0.0 | Old Rust recommendation for Pilot variables becomes a template | Updating from 3.4 or earlier: the variable stays as a custom one |
| 5.0.0 | Deleting the voices of the former read-aloud engine | Updating from 3.0 or earlier: `tts-models` keeps the files |
| 5.0.0 | Launch messages 1, and opening only the project when the running CresoEdit cannot show a chat | A CresoEdit of 2.8 or earlier still runs during the update: restart it |
| 5.0.0 | Web app of the Remote Companion and its sign-in by cookie | Anyone who used it in a browser: they get a page with links to the phone app. The browser stays in the list of paired devices until it is revoked. |
| 5.0.0 | What's Changed without a version marker | Updating from 1.1 or earlier: the dialog does not open once |
