# CresoEdit on Windows

Status: **Supported.** Since 4.0.0, every release carries a portable ZIP and a per-user setup program (see [Releasing](releasing.md#windows-package)). The workspace builds on Windows x64 with the MSVC toolchain and passes `./scripts/check.sh` in Git Bash.

Last checked: **2026-12-22** on `main` (milestone issues #546–#562), in a Windows 11 x64 virtual machine and, where the table says so, on a real PC with a dedicated GPU.

Platform code is chosen at compile time. Unix behavior does not change; Linux and macOS keep their own checks.

## What is different on Windows

| Area | Windows | Where |
| --- | --- | --- |
| Packages | A portable ZIP (`CresoEdit\cresoedit.exe` for the Windows subsystem, `bin\cresoedit.exe` for terminals) and `…-setup.exe`, which installs it for the current user. It asks about the Explorer menu and `PATH` entries (Enter means yes) and then starts CresoEdit; with `--quiet` both stay off and nothing starts. | `scripts/package-windows.sh`, `crates/creso-setup` |
| Launching | A second start hands its paths to the running instance over a named pipe, passes on its right to come to the front (`AllowSetForegroundWindow`), and exits. An instance run as administrator uses its own pipe (`run\elevated`), so normal launches keep going to the normal window. The pipe drops a client that sends nothing for 3 seconds. | `crates/creso-core/src/launch/windows_instance.rs` |
| Data | Settings, history, chats, and add-ons live in `%APPDATA%\cresoedit`. Setup, upgrades, and uninstall never touch them. Debug builds keep everything but the settings in `%APPDATA%\cresoedit-dev`, and can use an isolated profile for all of it with `CRESO_DEBUG_PROFILE=<absolute dir>`. Release builds cannot. | `crates/creso-core/src/paths.rs`, `paths/own.rs` |
| Saving | Saves write a temporary file and swap it in with `ReplaceFile` (no flags), which keeps the file's own access list, named streams, creation time, and attributes; the old file waits under a backup name the save created itself (never a name another file has) and moves back if the swap fails. There is no rename fallback: where the file cannot be replaced (a file system without `ReplaceFile`, a name that is not Unicode) the content is written into the existing file, which keeps its metadata but is not atomic. A read-only attribute that cannot be set again is reported. A file another program holds only for a moment (virus scanner, search index) is tried again for about 1.5 seconds, like every other file CresoEdit moves into place (`creso_core::sharing`); files held longer are still refused as locked. A confirmed read-only overwrite keeps the attribute. A file with other hard links is written in place, so every link gets the new content. They report "in use by another program" only when another program really holds the file, and "access denied" for permission problems. | `crates/creso-extension-api/src/files.rs` |
| Shells | Terminals start PowerShell 7 when it is installed, otherwise Windows PowerShell. Tasks run in `%COMSPEC%` (`cmd.exe`), because Windows PowerShell does not know `&&`. The shell setting replaces both. Helper commands run without console windows. | `crates/creso-terminal/src/session/shell.rs` |
| Git worktrees | Removing a worktree is left to Git. If a file is in use, CresoEdit reports what is left instead of deleting it (macOS and Linux show Git's own error, as before). | `crates/creso-git/src/client/worktrees.rs` |
| SSH | Windows OpenSSH cannot share one connection, so each operation logs in. The first login asks for host keys, passwords, and passphrases over an owner-only named pipe; later logins reuse the password or passphrase from memory. | `crates/creso-ssh` |
| Updates | `WINDOWS_RELEASE_KEY` pins the minisign release key. A setup install (its `install.json` record) downloads the next `-setup.exe`, checks its checksum and its signature for that exact file name, and hands over to `setup --update --restart`, which waits for the app to exit, rolls back on failure, and restarts it. The portable ZIP only hears of releases. | `crates/creso-update/src/signature.rs`, `crates/creso-update/src/setup.rs`, `crates/creso-setup/src/update.rs` |
| `cresocli` | A ZIP with the program and a static C runtime. Its update needs the same signature as the setup program, and moves the running program aside as `.cresocli.exe.old`, which the next chat or update deletes. The app installs it into `%LOCALAPPDATA%\Programs\cresocli` and can add that to the user's `PATH`. It reads the console itself: Windows reports releases, AltGr, emoji, and pasted text in a way crossterm does not sort out. The chat manager ends with the last program, so `cresocli remote` keeps running. | `crates/creso-cli/src/tui/console_keys.rs`, `crates/creso-update/src/cli` |
| Checks | `check.sh` compares render counts with `crates/creso-ui/perf-baseline-windows.json`. The `windows` CI job runs `check.sh lint` and `check.sh test` in Git Bash on pull requests. | `scripts/perf-check.sh`, `.github/workflows/ci.yml` |

## Known limits

- No Authenticode signature: SmartScreen asks before the first start, and Smart App Control on Windows 11 can block the setup program and the app with no way to allow them ([code signing policy](code-signing-policy.md)). In-app updates have their own minisign signature check with the pinned release key (#561).
- The verified setup program waits in the user's own `%LOCALAPPDATA%\cresoedit\updates` until the restart; a program running as the same user could swap it in that time. The signature protects the download, not the user's own account.
- An update waits up to a minute for every `cresoedit.exe` from the install to exit, including the MCP bridge an agent CLI started and SSH askpass helpers. If one keeps running, setup keeps the current version and the next start reports why.
- When the quit after **Restart and Install** is cancelled (a dialog about unsaved viewer edits), the update installs at the next quit instead.
- SSH on Windows logs in once per operation. Passwords and passphrases are replayed from memory; hosts that ask for a one-time code at every login need a key or ssh-agent (#555).
- Testing against Win32-OpenSSH's `sshd` started in the same desktop session steals focus: it runs every command through a new `cmd.exe` console, which Windows Terminal opens as a tab. Run that server as a service or use another host for GUI tests. CresoEdit's own `ssh.exe` opens no console.
- A process started from a terminal whose working folder is the install folder, or the portable folder, still blocks replacing that folder; setup then stops with "in use" and changes nothing.
- On a drive without `ReplaceFile` (some network shares) saves are written in place, so a crash or a lost connection in the middle can leave a partly written file. Not reproduced with a real share; the error mapping and the write in place are covered by tests.
- Agent CLIs are started only as `.exe` files. Cursor, Qwen Code, OpenCode, and Pi install `.cmd` or `.ps1` launchers on Windows, so CresoEdit offers no install for them. Copilot is not offered either, because `winget` is not on every Windows.
- `cresocli` shows no system notification when an agent waits for an answer, because agents end with the last program anyway.
- Creso Pilot shows no desktop notifications: Windows toasts need an app identity, which would also have to be set on the Start menu shortcut.
- Copying links, or restoring deleted ones, needs Developer Mode or admin rights, as everywhere on Windows.

## Verification

Results from the VM. "Not verified" items need real hardware or accounts and stay open before a release recommendation.

| Area | Result | Issue |
| --- | --- | --- |
| Full `check.sh` (fmt, Clippy, tests, rustdoc, render counts, cargo-deny), two jobs | Passed on 2026-12-21 in the VM: 4,204 Rust tests passed, 0 failed, 85 ignored; render counts within the Windows baseline | #562 |
| `windows` CI job (GitHub's Windows runner) on `6fbe771d`: fmt, Clippy, tests, rustdoc, render counts | Passed on 2026-12-22: 4,409 Rust tests passed, 87 skipped; 74 render scenarios within the Windows baseline. The macOS and Linux jobs passed on the same commit | #562 |
| Portable ZIP: metadata, icons, notices, DLL imports, checksum | Verified | #557, #560 |
| Setup: install, upgrade, opt-ins, data kept, user files kept, downgrade refused, held file and running program stop it, rollback, uninstall, self-removal | Verified with the real setup program in a sandbox folder (`--sandbox`) | #560 |
| Setup integration in a sandbox with a debug package (path with a space and non-ASCII letters): the recorded Explorer commands for a folder, a file, and a folder background, and `cresoedit` from the recorded `PATH` entry, each hand their path to the running instance; uninstall refuses while the app runs, then removes the install, the Explorer entries, the `PATH` value, and the Start menu link, and keeps the profile | Verified with a disposable profile | #560 |
| Setup against the real `HKEY_CURRENT_USER`, Explorer menu entries in the real Explorer | Reading verified; writing not verified (it would change the user profile) | #560 |
| No release key means no updates; the portable ZIP is never offered the setup program | Verified by tests | #561 |
| Signed updates with throwaway keys: valid, other key, flipped byte, swapped file with matching checksum, older signed setup under the new name, edited trusted comment, missing signature (local HTTP server); signing and verifying the real 76 MB setup program | Verified by tests and by hand | #561 |
| Update hand-over with the real setup program in a sandbox: waits for the running app, upgrades, restarts it, reports the outcome; refuses to install fresh or downgrade; rollback restores and restarts the previous version | Verified by tests | #561 |
| Click-through in the app (offline rehearsal, debug build installed by the debug setup program into a sandbox, throwaway key, loopback feed): **Download** fetches the checksum, then the signature, then the setup; **Restart and Install** (toast and Settings row) quits, backs up the unsaved tab, and starts setup, which upgrades, restarts the app, and the tab comes back ("Restored 1 unsaved tab"); a read-only sandbox registry makes setup roll back (record and registry unchanged) and the restarted previous version reports why; a running `bin\cresoedit.exe --mcp` makes setup wait a minute, keep the version, and report the helper; a setup with a matching checksum but no valid signature is refused with nothing staged. Nothing outside the sandbox and profile was written | Verified in the GUI | #561 |
| In-app update against a real signed release: 4.0.0 from the release setup (both opt-ins) finds 4.1.0 through **Check for Updates**; **Download** checks the checksum and the minisign signature with the pinned key; **Restart and Install** quits, upgrades, and restarts 4.1.0 with the project and its tabs and **What's Changed**; `install.json` says 4.1.0 and keeps both opt-ins, the update folder is empty afterwards, no setup folders are left, and the profile is unchanged apart from the log and `last-update-check` | Verified on 2026-12-23 in the VM | #561 |
| Saves: CRLF, BOM, read-only, hard links, locks versus denied access, junctions, interrupted saves | Verified by tests | #548 |
| Local History in the debug app: saves and outside changes recorded, restore keeps BOM, CRLF, the Hidden attribute, and a second hard link | Verified in a disposable debug profile | #548 |
| Shells: Unicode, quoting, spaces, cancellation, child cleanup | Verified by tests. Ctrl+C in ConPTY passes only from a clean console (test ignored under `cargo test`) | #550 |
| Saved tasks in the debug app: a task from `tasks.toml` and one added in the picker, with a Unicode working folder, variables, quoting, and exit codes | Verified in a disposable debug profile | #550 |
| Git: worktrees, conflicts, held files, bare remotes | Verified by tests | #551 |
| Window focus, keyboard, clipboard, file forwarding (debug build) | Verified in a disposable debug profile | #549, #556 |
| Two instances: separate profiles run side by side; a second start with the same profile hands files and folders to the first and exits; a start after a killed instance takes over its stale lock | Verified with debug builds in disposable profiles | #556 |
| Release setup from the workflow, marked as downloaded, double-clicked with Defender on: SmartScreen names an unknown publisher (**More info → Run anyway**), install with both opt-ins, first start from the Start menu on an empty profile, **Open with CresoEdit** hands a folder to the running app, upgrade refused while it runs and done once closed, uninstall removes everything but the user data | Verified on 2026-12-22 in the VM, no Defender detection | #560 |
| Terminals and tasks in the app: PowerShell in a project folder with spaces, a saved task with its own variables, multi-line paste, Ctrl+C, a closed tab ends its program | Verified on 2026-12-22 | #550 |
| Window and mouse: snap, edge resize, minimize and restore, wheel, drag selection, AltGr characters on a German layout, Unicode paste, files dragged and pasted from the Explorer | Verified on 2026-12-22 | #549 |
| Remote Companion hand-over between two running apps with the same pairing data, after a normal exit and a killed process | Verified on 2026-12-22 (0.2 s each) | #556 |
| Phone pairing with the Remote Companion | Verified on a real PC on 2026-12-22 | #556 |
| Everyday use on a real PC with a dedicated GPU | No problems reported on 2026-12-22 | #549 |
| Moving the window between two monitors; a 107 MB SQL file with 650,000 lines | Verified on a real PC on 2026-12-22, smooth | #549 |
| Monitors with different scaling, dead keys, IME input | Not confirmed one by one | #562 |
| Speech models: download, use after a restart, a download cut off by a killed app counts as missing and can start again | Verified on 2026-12-22 | #558 |
| Whisper speed: a 3.5 s sentence with **Small** takes 2.7 s in the VM (12 cores); 30.5 s before `scripts/cmake/whisper-msvc-release.cmake` | Verified on 2026-12-22 | #558 |
| Live microphone dictation | Verified on a real PC on 2026-12-22, at normal speed with the optimized build | #558 |
| Voice of Live calls on the processor (VM with 12 cores of a Core Ultra 9 285K, no graphics card): starts without Vulkan or with a broken driver, 1.1 to 1.3 times as fast as speech, ends with the call, a closed or killed CresoEdit, and a killed guard | Verified on 2026-12-27 | #696 |
| Voice of Live calls on a graphics card | Not verified (needs a real PC) | #696 |
| Video in the app: message without FFmpeg, unreadable file, clip without sound, Unicode name, play, seek, pause; closing the tab ends the decoders | Verified on 2026-12-22 | #559 |
| Audible video playback | No problems reported on a real PC on 2026-12-22; unplugging the audio device not tried | #559 |
| Agent chats with real Claude Code and Codex accounts: streaming, approval of a shell command, edits, `list_active_agents` and `get_editor_state` through the built-in MCP server, no processes left after a killed app | Verified on 2026-12-22 | #552, #553 |
| Other agent providers with real accounts | Not verified (needs accounts) | #552 |
| Extension catalog: native extensions without a Windows package cannot be installed and say so; the Python grammar installs and colors a file | Verified on 2026-12-22 | #557 |
| SSH projects against a local Windows OpenSSH server (loopback, Git `sh` as the remote shell): `live_host` test, connect, open, save with CRLF and Unicode, search, Git status | Verified with an isolated client config (`CRESO_SSH_CONFIG`) | #555 |
| SSH prompts in the app against the local server: unknown host key (fingerprint checked, answer written to `known_hosts`), key passphrase (wrong answer asked again, right one logs in), later logins answered from memory (43 logins, no further prompts), cancelled prompt stops the login (unit test) | Verified in the GUI with throwaway keys over an owner-only named pipe | #555 |
| SSH focus and typing against a loopback test server that opens no consoles (Python `paramiko`, throwaway keys and password): no foreground change during logins, the watch helper, or saves; 44 keys at 10 ms intervals and 138 keys in one burst all reached the remote file, CRLF kept | Verified in the GUI | #555 |
| SSH password prompts in the app: host key fingerprint matched, a cancelled password sends nothing and leaves no `ssh` running, a wrong password is asked again, the right one serves 18 later logins without prompts; the password is in no log or profile file | Verified in the GUI | #555 |
| SSH project on a real Linux host: open, remote terminal, Git status, save; the connection cut during an edit shows as disconnected, keeps the change, writes nothing locally, and saves after a click on the badge | Verified on 2026-12-22 | #555 |
| Creso Pilot with two slots, real Claude Code and Codex agents, and an offline stand-in for GitHub: opening pull requests, merging, a merge conflict solved by the agent, one check at a time, each run tests its own checkout in a reused slot, Stop and Play again, platform and dependency filters, a killed app leaves no agent processes | Verified on 2026-12-22 | #554 |

## Review findings (2026-12-21)

An independent review of the whole port against `main` found these. Each fix has a regression test.

| Finding | Result | Test |
| --- | --- | --- |
| H1: uninstall with `--pause` (Installed apps) left `uninstall.exe` and the folder | Fixed: the delete-after-exit helper starts after the pause and retries for a minute | `an_uninstall_that_waits_for_enter_still_removes_itself`, `the_uninstaller_is_deleted_by_retrying_until_it_has_exited` |
| M1: remembered SSH secrets matched words inside host names (`spinnaker`, `vscode`) | Fixed: whole words only, ignoring `user@host` and quoted parts | `crates/creso-ssh/src/askpass/remember.rs` tests |
| M2: saves dropped the file's own access list, streams, and creation time | Fixed with `ReplaceFile` (flags 0, owned backup name, restore on failure, no rename fallback; where the file cannot be replaced, it is written in place) | `a_save_keeps_the_files_own_access_list_streams_and_creation_time`, `a_confirmed_read_only_overwrite_keeps_metadata_and_the_attribute`, `a_backup_name_someone_else_uses_is_skipped_and_kept`, `a_failed_replacement_keeps_the_file_and_unrelated_backups`, `without_a_free_backup_name_nothing_changes`, `file_systems_without_replace_file_are_told_apart_from_other_failures`, `a_name_that_is_not_unicode_is_not_replaced_but_written_in_place`, `a_read_only_attribute_that_cannot_be_set_again_is_reported`, hard-link and lock tests |
| M3: stopping an agent left the processes it started | Fixed: `taskkill /T /F` on the tree while the agent runs; a failed `taskkill` is logged | `ending_an_agent_ends_the_programs_it_started`, `a_tree_that_cannot_be_ended_is_reported` |
| L1: a forwarded launch could not bring the window forward | Fixed: `AllowSetForegroundWindow` for the instance's process | `a_forwarding_launch_lets_the_instance_come_to_the_front` |
| L2a: backslash in an SSH host rejected on Unix too | Not a regression: `main` already rejects it | — |
| L2b: "in use by another program" message on Unix | Fixed: Windows only | `a_partial_removal_outside_windows_reports_gits_own_error` (Unix) |
| L3a: the instance pipe waited forever for a silent client | Fixed: 3-second read deadline | `a_client_that_never_sends_is_dropped_after_the_timeout` |
| L3b: New File accepted `nul`, `com1.txt`, `a?b` | Fixed on Windows for New File, New Folder, and Rename (local projects; SSH hosts keep their own rules) | `rejects_invalid_paths_before_creating_directories`, `names_that_only_look_like_devices_are_allowed`, `new_folders_and_renames_refuse_names_windows_reserves` |
| L4: one permission prompt queue per chat | Intended | — |
| P1: an upgrade blocked by a program working inside the install folder | Confirmed (a working folder blocks the rename); setup fails safe. Fixed the cause: the shortcut and the restart after an update start CresoEdit in the user folder | `the_app_never_starts_inside_its_install_folder` |
| P2: an elevated instance caught normal launches, which then opened extra windows | Confirmed: its pipe is owned by Administrators at high integrity. Fixed with a separate instance for elevated processes | `an_elevated_process_has_an_instance_of_its_own` |
| P3: the install folder compared by text only | Confirmed (fails safe: no update offered). Fixed: falls back to the resolved paths | junction case in `only_the_setup_programs_install_is_a_windows_setup_install` |
| P4: Check for Updates reported a failure while Windows updates are off | Confirmed. Fixed: a neutral answer with the release page | `a_build_without_updates_answers_a_manual_check_without_an_error` |
| P5: SSH prompt server drop could hang | The described path (wake not connecting) does not hang: the listener always keeps a free instance, or the waiting client is accepted and the stop flag seen. A silent client did hang it: the prompt read now gives up after 5 seconds, while the wait for the user's answer has no limit | `windows_a_client_that_never_sends_is_dropped_and_later_prompts_work`, `windows_waits_for_the_user_as_long_as_it_takes` |
| P6: New File failed when the root and folder were spelled differently (`\\?\C:\` and `C:\`) | Confirmed. Fixed: falls back to resolved paths, a folder reached through a link stays outside | `a_root_spelled_differently_from_the_folder_still_works` |

A second review, done on macOS before the merge into `main`, looked for Unix assumptions that were left. Fixed:

| Finding | Result |
| --- | --- |
| Agent sign-in, CLI installs, and CLI updates ran through `/bin/sh` | Sign-in and updates start the CLI directly; installs use Windows PowerShell with the vendor's Windows installer, or say that the CLI has to be installed outside CresoEdit |
| The program search path added Unix folders (`C:\usr\bin`), which any local user can create | Windows has its own list of install folders |
| Saving failed on drives without `ReplaceFile` | The file is written in place |
| Deleting, copying, or undoing the deletion of folder links and junctions (pnpm projects) failed | Links to files and folders are told apart |
| **Open in External Terminal**, the Finder labels, and the shortcut style setting were Unix only | Windows Terminal, PowerShell, or Command Prompt opens; File Explorer label; the style setting is hidden |
| `cresoedit "C:\my dir\"` arrived with a quote at the end | The quote is turned back into the backslash |
| The Pilot checks gate could not start `npm` and other batch files by their short name | It looks them up like a Windows shell |
| Setup refused a user `PATH` stored with an extra terminator | It is read like any other |
| The SSH prompt server on macOS and Linux waited forever for a silent client when a project closed | The client is dropped after 5 seconds, as on Windows |
| A save failed now and then ("in use by another program") when a virus scanner still held the file; seen as two extra redraws in one render scenario on GitHub's Windows runner | Saves, chats, Local History, extensions, agent installs, and the update download try again for a moment (`a_file_held_only_for_a_moment_is_saved`, `a_folder_with_a_file_open_for_a_moment_is_renamed`) |
| Language tool messages were spaced by the real clock but sent by the executor's timer, so a render count depended on machine load on every system (#602) | Both use the executor's clock |
| Repeated refresh requests of an extension view were merged only once the host's input had ended | Merged when they are queued |
| Removing extension views stopped the sessions before the loop that listens to them, which failed a render scenario now and then on every system | The loop stops first |
