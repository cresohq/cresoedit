# Changelog

Upcoming changes go under **Unreleased**. Each release moves them under the
new version heading, which opens with a `### Highlights` section: 3–5 short
bullets on what users will notice most, above the detailed entries (after an
optional note from the maintainer). The GitHub release notes and the release
announcement start with these bullets.

## Unreleased

## 5.2.0

### Highlights

- **All your projects in one window:** **All projects** (`⌘⇧P`, `Ctrl+Shift+P`) lists your projects, those of connected computers, and the chats of each. Switch between **Agent**, with the conversation in the middle, and **Editor**, with the code, without losing your place.
- **Connect all your devices with a few scans:** scan two computers with your phone and they connect with each other, too. A tablet then reaches both with one scan. Turn on **Automatically connect my devices** on every computer.
- **Reach your computer from anywhere (beta):** Smart Connect finds your paired devices in other networks, without an account or a VPN. Turn on **Use Smart Connect** on your computers and pair your devices once more. The iPhone app follows later.
- **Large projects open right away on Linux:** the chat, the files, and the tabs switch at once.
- **Listen to replies your way:** pause a reply and resume from the same sentence, and hear only the final answer or everything.

### Changes

- **Reach your computer from anywhere (beta):** Smart Connect connects paired devices also when they are in different networks, without a VPN: straight where that works, otherwise through an encrypted relay. Turn on **Settings → Remote → Use Smart Connect** and scan the code again with devices you paired before. It works between computers and with the next version of the Android app. It is off until you turn it on. You can also [run the relay yourself](docs/user/own-relay.md). If a Mac uses the relay although both computers are in the same network, CresoEdit says what to do.

- **Connect all your devices with a few scans:** pair two computers with your phone and they connect with each other, too. Scan one of them with a tablet, and it has both. **Automatically connect my devices** is right below **Enable Remote Companion**, in the setup and in **Settings → Remote**. It is on in a new setup and stays off after an update. With Smart Connect on, this works in different networks, too. Each device has its own access that you can revoke, and a computer you remove disappears from the lists of both. It needs the next version of the phone app.

- Setup now shows all coding agents in a compact list and lets you pair a phone or another computer without leaving the wizard.

- **One window for all your projects, in two views:** **Agent** has the conversation in the middle, **Editor** the code. The switch is at the top of the chat list in both, and `⌘I` (`Ctrl+I`) still works. Switching keeps the project and the chat.

- **All projects** (`⌘⇧P`, `Ctrl+Shift+P`) lists your projects, those of connected computers, and the chats of each, next to the conversation or the code. Look at the chats of another project without leaving yours, open one, or focus a single project. It replaces the Projects tab of the sidebar.

- In **All projects**, archive a chat with the button that shows under the mouse, or right-click it to rename, mark, or archive it, without leaving your project. Marked chats stand out there too, a right click on a project opens its menu, and the projects of other computers have their own heading.

- Start a chat right from the chat list of Agent: the **+** beside **Chats** uses the agent of your last chat in the project.

- A speaker beside a chat in the chat list of Agent and in **All projects** shows which chat is being read aloud.

- Codex chats on a Mac no longer show finished commands as running background tasks. Codex also answers faster again, because it no longer waits for commands that have already ended.

- Reading a reply aloud no longer says the first syllable and then pauses for a few seconds on a Mac.

- Set aside projects you rarely need: in **All projects**, they move to a folder below the others. Use the **…** menu of a project.

- `⌘L` (`Ctrl+L`) hides and shows the chat sidebar in both views and brings it back with what it showed. It no longer leaves Agent; `⌘I` (`Ctrl+I`) switches the view.

- Projects of another computer open in the same window. Your own project then comes back with its tabs, split view, and terminal.

- **Large projects open right away on Linux:** the chat, the files, and the tabs switch at once. Before, a project with a big build folder took about two seconds.

- Switching projects keeps message drafts and Markdown previews with their project.

- Files that were still loading no longer open in the project you switched to in the meantime.

- In Agent, the chat list sits opposite the file sidebar. Drag its inner edge to resize it.

- In Agent, the terminal opens below the conversation and leaves the chat list at full height.

- In Agent, notices about your chats, such as a waiting update, appear above the conversation and no longer cover the width of the chat list.

- Linux now always uses Ctrl shortcuts and leaves desktop shortcuts to the desktop. You can still assign individual Super shortcuts in Settings.

- **Extensions moved into Settings.** **Settings → Extensions** has one line per extension with a switch, under **Installed** and **Discover**; click one for its details, settings, log, and **Remove**. Panels such as Joplin keep their icon in the sidebar.

- **Missing languages install themselves:** open a file and CresoEdit downloads its language pack and colors it. Languages have their own page, **Settings → Languages**, where you can turn this off. If you had turned off the suggestions for language packs, nothing is downloaded.

- Language packs now appear in extension update notifications and **Update all**. A number on the gear in the status bar shows how many updates are available, and each row shows the installed and new versions.

- Choose Agent or Editor in setup. In Agent, closing the last editor tab brings you back to the conversation.
- Project Search keeps its option buttons visible in a narrow sidebar by shortening the heading.
- Use the floating speaker button to listen to a reply, pause, and resume from the current sentence. You hear the final answer by default. Choose **Full reply** to include progress updates.
- The voice now spells out file extensions such as `.rs` and `.tsx` in English and German.
- Language packs can supply file icons for tabs and the Explorer. Blood 1.0.1 includes the red drop and highlights tagged strings.
- CresoEdit no longer offers an update for OpenCode when the newest version is already installed.
- **Open Markdown Preview** opens at the place you are at in the file. Before, the preview of a longer file started at its end.
- The computer writes down dictated messages of up to ten minutes from the phone app. It was five.

## 5.1.0

### Highlights

- **Bring projects and chats from Claude Code, Codex, and Antigravity:** first-run setup discovers your local projects from those tools, adding a local project imports its earlier chats into the archive in the background (with **Show** and **Undo**), and existing projects get an **Import chats** button in the Projects sidebar.
- **New languages through Extensions without an editor update:** language packs can now add new languages at runtime (including **Blood** `.blood` support) and highlight matching files you already have open.
- **Projects sidebar improvements:** click a computer's name to fold its project list (search still finds projects inside), and windows showing another computer's project now include the Projects sidebar too.
- **The Remote Companion web app is gone:** use the [phone app](https://edit.creso.dev/phone/) on iOS and Android, or CresoEdit itself on another computer.
- **What's Changed shows every version you skipped:** after an update, the dialog lists the release notes of all versions since the one you used before.

### Features

- **Bring projects and chats along from Claude Code, Codex, and Antigravity:** first-run setup discovers your existing local projects from those tools and adds and imports the ones you keep selected when you finish. Adding any new local project automatically imports its earlier chats into the project's archive in the background (`import_chats_on_add`, on by default) with a notice offering **Show** and **Undo** (keeping any chat you have continued). Existing local projects also get an **Import chats** button in the Projects sidebar to pick unimported chats by tool, and imported chats can be searched, previewed, and restored to continue with any provider through history handoff. Chat imports exclude remembered CresoEdit sessions across projects, preserve slash commands and forked conversations, and let you undo multiple imports together or retry a failed Undo.
- **New languages can arrive through Extensions** without another editor update. Installing a language pack also updates matching files you already have open.
- **Blood** files (`.blood`) now support syntax highlighting with the Blood language pack, line comments and Go to Definition.
- Click a computer’s name in Projects to fold its list. Search still finds projects in folded lists.
- **Projects sidebar in the window of another computer:** a window that shows a project of another computer now has the list of projects too. Before, there was no visible way back to your own projects when it was the only window left, for example after closing the main window and starting CresoEdit again.
- **What's Changed shows every version you skipped:** after an update, the dialog has the notes of all versions since the one you used before, from the oldest to the newest, instead of only those of the new one.

### Changes

- **The Remote Companion web app is gone.** Use the [phone app](https://edit.creso.dev/phone/) instead: it is in the App Store for iPhone and iPad, and on Android you can get it as a tester on Google Play. On another computer, use CresoEdit itself. Opening the old address in a browser shows links to all of them. If you only used the browser, pair the app once under **Settings → Remote**; phone apps that are already paired keep working. There is no ready-made replacement for Android phones without Google Play or for computers without CresoEdit.
- The delegation button now sits just left of the account selector on the right side of the chat header.
- Antigravity’s **Default** mode selector now lives in the approval menu. Other active modes, such as **Plan**, still appear above the message.
- Selected projects, tabs, bookmarks and working indicators are easier to see on the phone in Creso One Dark and other themes with faint accents.
- The downloads of `cresocli` contain a `README.txt` that explains how to install and start it, and why macOS blocks it after a double-click in the Finder.
- Reading aloud and Live now spell out numbers in German and English and move on if the voice gets stuck repeating a number.
- Extensions have 30 instead of 10 seconds to start, so they no longer fail on a busy computer.
- Updating straight from 2.8.1 or earlier on Linux no longer moves the window session, Creso Pilot data, paired phones, and installed extensions to their new folders. Chats still come along. To keep the rest, update to 5.0.0 first.

### Fixes

- **Continue after usage limit** now also works when Codex stops a chat with "Your workspace is out of credits" before it reports the limit as fully used. Before, the chat just stopped with the error.
- A tooltip could end CresoEdit under Sway on Intel graphics.
- A planned message could be lost when it became due while CresoEdit was changing to a new version and no window was open.

## 5.0.0

### Note from the maintainer

This is by far the biggest update CresoEdit has had. A lot of the work went into things you won't immediately see on screen: we built our own UI kit (`creso-kit`) so we have full control over rendering and performance, and moved agent chats into a background chat manager. Even though the interface stays familiar, the payoff is huge — almost half the memory on macOS, less than half on Linux, faster startup, and chats that stay alive and in sync across the editor, `cresocli`, and your phone.

On top of that, the iPhone app is now available on the [App Store](https://apps.apple.com/app/id6852706717), and `cresocli` is ready for daily use.

### Highlights

- **iPhone & iPad app on the App Store:** download CresoEdit from the [App Store](https://apps.apple.com/app/id6852706717) (Android remains in Google Play testing). Now with Live voice directly inside every chat, voice dictation via your computer's Whisper model, push notifications while the app is closed, and 10 languages.
- **`cresocli` is ready for daily use and no longer a Beta:** full interactive terminal UI, saved chats, `/provider`/`/model`/`/mode`/`/effort`, one-click install from CresoEdit, live sync with the app and your phone, and `cresocli remote` for headless servers.
- **Agents keep working when you close CresoEdit or the terminal:** chats now run in a background chat manager (macOS and Linux), stay in sync across all windows and devices, and save each chat in its own file.
- **Much lower memory and faster rendering (powered by `creso-kit`):** almost half the memory on macOS (~146 vs. 269 MB), less than half on Linux (~81 vs. 207 MiB), faster startup (~70 vs. 115 ms on Linux), and ~60 % less GPU work while typing.
- **Open projects of another computer:** connect CresoEdit to CresoEdit on another machine with a one-time code and use its agent chats, Creso Pilot, and routines right in the app.
- Thanks to @triadwoozie for the contributions!

### Features

- **iPhone and iPad app on the App Store:** install CresoEdit directly from the [App Store](https://apps.apple.com/app/id6852706717) instead of building from source. On iPad, the chat list sits beside the open chat. Android remains available through Google Play testing (**Settings → Remote**).
- **Suggest the next message in agent chats:** turn on **Settings → Agents → Suggest the next message** (off by default) to see a gray follow-up suggestion in the empty message box after a finished turn with supported agents (currently Claude Code). Press `Tab` or click the `Tab` hint to put the suggestion into the box for editing before sending. `cresocli` shows it too; `Tab` inserts it.
- **Agents go on working while CresoEdit is closed (macOS and Linux):** quit, update, or restart CresoEdit while an agent works, and the chat shows everything that happened when you are back. Quitting asks once and can stop the agents instead. After an update, the chats change to the new version as soon as no agent works; a notice names the chat it waits for ([how it works](https://github.com/cresohq/cresoedit/blob/main/docs/user/agents.md#agents-go-on-while-cresoedit-is-closed)).
- **A notification when an agent needs your answer and CresoEdit is closed:** a click opens the chat. Turn it off under **Settings → Agents → Automation**.
- **Notifications on the phone while its app is closed:** the phone app for Android and iPhone can tell you when an agent waits for you, stops with an error, or is done, and what Creso Pilot does. The app asks once after pairing whether you want them; you can change it any time in its settings. CresoEdit encrypts every notification for your phone, and contacts our server only while a phone has them on.
- **The phone stays connected without the editor:** paired devices reach your chats while an agent works, also after you quit CresoEdit. With **Settings → Remote → Stay reachable while CresoEdit is closed** (off by default), they always do.

- **Open projects of another computer:** connect CresoEdit to CresoEdit on another computer with its address and a one-time code, and work with its agent chats, Creso Pilot, and routines in the normal chat view. The agents keep running over there. Start with **Connect to another computer…** in the Projects sidebar ([how it works](https://github.com/cresohq/cresoedit/blob/main/docs/user/remote-companion.md#open-projects-of-another-computer)).

- **Live in every chat of the phone app:** tap the Live button of a chat to go on by voice with the same agent, and type on after you hang up. Everything you both said is in the chat. This replaces the separate Live area, its conversations, and the settings **Let paired devices add projects** and **Folder for new projects**; the files of old conversations stay on your computer ([how it works](https://github.com/cresohq/cresoedit/blob/main/docs/user/remote-companion.md#talk-to-your-agents-live)).

- **Dictate messages on the phone:** the phone app has a microphone in the message field. This computer writes down what you say with the Whisper model, vocabulary, and language you use for dictation, and the phone reads the agent's answer to you ([how it works](https://github.com/cresohq/cresoedit/blob/main/docs/user/remote-companion.md#dictate-messages-on-the-phone)).

- **Joplin** lets you create notes, notebooks and sub-notebooks, rename them, move notes between notebooks, and send notes or empty notebooks to the trash.

- **The same chats in `cresocli` and the app, live:** a chat you start in the terminal appears in CresoEdit and on your phone by itself, and the other way round, with answers, tool calls, questions, and plans while they happen. You can write in any of them: messages share one queue, and a question is answered once ([how it works](https://github.com/cresohq/cresoedit/blob/main/docs/user/cli.md#the-same-chats-in-the-app)).
- **`cresocli` saves its chats:** `cresocli --continue` goes on with the latest one of the project, `/chats` searches and opens the others, `/archive` puts a chat away, `/archived` finds it again, `/new` starts another, and `/queue` shows waiting messages. In a subfolder of a project the app knows, the chat belongs to that project.
- **Agents go on when you close the terminal:** `cresocli` says so when it ends and names the way back to the chat.
- **Your phone without the app:** `cresocli remote` shows a QR code in the terminal, and the phone app or a browser follows and answers all chats of this computer, also on a server without a display. It stays reachable after you close the terminal or the SSH connection, until `cresocli remote off`; `cresocli remote status` and `revoke` show and remove paired devices ([how it works](https://github.com/cresohq/cresoedit/blob/main/docs/user/cli.md#your-phone-without-the-app)).

- `cresocli` now opens an interactive terminal UI with the Creso `C` mark, a scrollable transcript, in-place tool rows, a hairline multi-line composer, `/` command autocomplete, and scrollable permission/plan approval overlays (pass `--plain` or pipe stdin/stdout for plain-text mode). Thanks @triadwoozie for the contribution (#737).
- `cresocli` now supports an explicit opt-in `--dangerously-skip-permissions` flag for a single run (prints a warning, auto-approves only unique allow-once requests, logs every approval, never writes desktop config, and still asks for plans and unrecognized requests). Thanks @triadwoozie for the contribution (#740).
- `cresocli` can switch the provider, account, or model inside a chat with `/provider`, `/profile`, and `/model`, takes the conversation along, shows token use and quotas with `/usage`, and offers to switch when a usage limit is reached. Thanks @triadwoozie for the contribution (#738).
- `cresocli --delegate` lets the agent hand subtasks to the agents allowed under Settings → Delegation, asks you about their permissions in the same chat, and lists them with `/agents`. Thanks @triadwoozie for the contribution (#739).
- `cresocli config` shows and changes accounts, providers, default models, and delegation from the terminal, so you can set up `cresocli` without the app. An open app takes the changes over and keeps its own.
- **Modes and effort in `cresocli`:** choose **Ask**, **Auto**, **Plan** (Claude Code), or **Full Auto** with `/mode`, `Shift+Tab`, or `--mode`, and the reasoning effort with `/effort` or `--effort`. The active mode, the model, and its effort are always visible ([how it works](https://github.com/cresohq/cresoedit/blob/main/docs/user/cli.md#modes)).
- **Suggestions for everything in `cresocli`:** `/` also lists the agent's own commands and skills, commands suggest their values, and `@` suggests project files. `Enter` only runs what you typed or highlighted; a mistyped command shows similar ones.
- **`cresocli` for Windows:** the terminal program now also runs on Windows 10 and 11, in Windows Terminal, PowerShell, and Command Prompt, with the same chats as the app. Install it under **Settings → Application → Terminal Command**, where a button adds it to your `PATH`, or download the `.zip`; `cresocli update` keeps it up to date. On Windows, agents work only while CresoEdit or `cresocli` is open ([how it works](https://github.com/cresohq/cresoedit/blob/main/docs/user/cli.md#windows)).
- **Install `cresocli` from the app:** **Settings → Application → Terminal Command** and the command palette install the terminal program with one click, without `sudo`, and remove it again. If your terminal does not find it, the page shows the line to add; a `cresocli` you already have stays as it is ([how it works](https://github.com/cresohq/cresoedit/blob/main/docs/user/cli.md#from-the-cresoedit-app)).
- **Reasoning effort per delegation agent:** under **Settings → AI → Delegation**, choose an effort next to each agent's model, for example low for searches and high for reviews. You can add the same account and model twice with different efforts; the subagent card names the effort.
- **Formatted replies in `cresocli`:** headings, bold text, lists, tables, and code are shown as such instead of as Markdown source.
- **Choose the voice:** **Settings → Speech → Voice → Speaking voice** offers nine voices. The one you choose speaks in Live and reads replies aloud, on the computer and on the phone.
- **Reading replies aloud in the first-run setup:** a new optional step after dictation lets you turn on reading aloud and download the voice. To see it in an existing installation, choose **Help → Run Setup Again**.

- **Confirm setup changes from your phone:** when an agent proposes changes to CresoEdit, the phone app shows the same proposal as the dialog on the computer, and the first answer counts. A proposal no longer expires: it stays open until you answer it or stop or close the chat, and an agent that went on meanwhile gets the result with your next message. New MCP servers can only be confirmed on the computer.
- **Live and reading aloud in eight more languages:** French, Spanish, Italian, Portuguese, Russian, Chinese, Japanese, and Korean, besides German and English. Live uses the language of your phone or the one you choose in the phone app; replies are recognized by their text. In the new languages, permissions and plans need a tap instead of a spoken yes ([how it works](https://github.com/cresohq/cresoedit/blob/main/docs/user/remote-companion.md#talk-to-your-agents-live)).

### Changes

- **Creso Pilot stays in one chat per issue on fallback and retry:** when an issue falls back to another provider, account, model, or thinking level (after a usage limit, crash, sign-in error, or during merge-conflict resolution), or when a failed or stopped run is retried on another entry, Pilot switches the existing chat in place — preserving earlier reply labels, handing over the conversation history and changed files, and restoring the chat if it was archived — instead of opening a second chat. Resuming the same entry after a usage-limit reset keeps its existing native CLI session.
- **Agents and chats now run in a program of their own,** the chat manager. CresoEdit starts it by itself. All windows and all running editors show the same chats, and what you do in one appears in the others. If it ever crashes, CresoEdit starts it again, shows your saved chats, and marks the answer that was interrupted ([how it works](https://github.com/cresohq/cresoedit/blob/main/docs/user/agents.md#the-chat-manager)).
- **Every chat is saved in a file of its own.** A damaged file no longer affects other chats, and a message only counts as sent once it is saved. Chats of earlier versions are taken over when you open their project. The old folder stays as it is, so 4.6.0 keeps working with it. Messages that were still waiting there are paused until you press **Send them** ([details](https://github.com/cresohq/cresoedit/blob/main/docs/user/agents.md#where-chats-are-saved)).
- **CresoEdit says what is wrong with saved chats and what to do:** a damaged file, a chat of a newer version, a full disk, or a message that may not have reached the agent.
- Finished agent replies on the desktop now have a speaker button even when reading aloud is off. Click it to open **Settings → Speech → Voice**.
- **A spoken yes or no in Live counts only in the language of the call:** a German call no longer takes a phrase such as "do it" for a yes, nor an English one "mach das".
- **More room for the chat in the agent dock:** the app menu, the new-chat buttons, and the dock's own buttons now share one row at the top. The empty strip above them, the **Agents** title, and the chat count are gone, as is the **AI Workspace** title in the full-window view. In a narrow dock, the new-chat buttons move below the row.
- **The delegation switch in the chat header is now an icon:** it is filled while delegation is on and has a small dot when no agent is set up. Its tooltip names the state.
- `cresocli` starts another installed agent and says so when the default one is not installed, instead of ending with an error. Name one with `--provider`, or change the default with `cresocli config provider default`.
- The terminal program is now called `cresocli` instead of `creso`; all commands, options, settings, and accounts stay the same. If you downloaded `creso` 4.6.0, install `cresocli` once by hand, because `creso update` does not find it; Homebrew moves you over with `brew upgrade` ([how to switch](https://github.com/cresohq/cresoedit/blob/main/docs/user/cli.md#switch-from-creso)).

### Performance

- Dragging the sidebar or Agent Dock stays smoother with a long Markdown preview open. Only blocks near the visible area need to wrap again.
- **Almost half the memory on a Mac:** while you do not type, scroll, or watch something move, CresoEdit no longer redraws its window for the blinking text cursor, and macOS takes back the memory its graphics driver had reserved for that. With CresoEdit's own source code and a chat open, CresoEdit needs about 146 instead of 269 MB, including the new program that runs your agents. A window that is hidden or minimized gives back at least 20 MB more after five seconds. Everything looks the same as before.
- **Much less memory on Linux:** the parts of the program that are in use now lie next to each other, and memory that is no longer needed goes back to the system after the start, after a project was indexed, and after you close a tab or archive a chat. Together with the changes below, on a PC with an Intel and an NVIDIA graphics card, CresoEdit needs about 81 instead of 207 MiB with its own source code open and 61 instead of 177 MiB without a project, including the new program that runs your agents. The first part applies to the x86_64 packages.
- **Less memory for large files:** what the editor stores for each line is about a third smaller. With a 10 MB file open on Linux, CresoEdit needs about 130 instead of 268 MiB, all changes together.
- **Less graphics memory on Linux:** a window reserves only what it draws with and takes more when it needs it. With CresoEdit's own source code open, that is about 85 MB instead of 129 MB. A window that is minimized or on another workspace gives back about 40 MB more after five seconds, if your desktop tells CresoEdit that it is hidden, and draws at once when you look at it again.
- **Faster start on Linux:** CresoEdit prepares its drawing programs while the window is being built. The window appears after about 70 milliseconds instead of 115, also after an update of the graphics driver.
- **Typing draws less:** a key press now draws the window once instead of three or four times, and your desktop is told that only the line you type in changed. While nothing changes, nothing is drawn. On Linux, the graphics card works about 60 % less while you type.
- **Typing needs less power while a screen reader or another accessibility tool is running:** CresoEdit described the whole open file to it again on every keystroke. Now it only passes on the lines that changed. In a file with 2,000 lines on Linux, a keystroke takes about 40 % less processor time.
- **Less graphics memory after scrolling in large windows:** three seconds after the last scroll, a window gives back the memory it used to scroll smoothly. On Linux, that is about 32 MB after scrolling a Markdown preview in a 4K window. Archiving a chat does the same at once.
- **Faster start and less memory on Linux computers with several graphics drivers:** CresoEdit now loads only the driver of the graphics card that draws its window, not those of every installed card. On a computer with an Intel and an NVIDIA card, the window appeared about 0.1 seconds sooner and CresoEdit needed about 40 MB less memory. Dictation, Live, terminals, and agents still find every card.
- **Less memory while reading long chats:** a chat now keeps only the long answers near the visible ones ready to draw, not every one you scrolled past. After scrolling over 180 messages with long answers on Linux, CresoEdit needs about 30 MB less memory, and scrolling on hardly adds any more. Answers you scroll back to look the same and stay in the same place.
- **Less memory with a project open:** the list of symbols behind **Go to Symbol**, **Go to Definition**, and the completion menu is stored more compactly. With CresoEdit's own source code open (about 69,000 symbols), CresoEdit needs about 10 MB less memory on Linux. The results are the same.
- **Smaller app:** CresoEdit no longer contains two versions of its WebAssembly engine, or code for image formats it never opened. On Linux, the program is about 9 MB smaller and needs about 10 MB less memory. Your extensions, language packs, and image formats work as before.
- **Smaller again:** code that the program contained hundreds of times is now there once, and it no longer carries two versions of the library for desktop services. On Linux, the program file is 88 instead of 96 MiB. Everything works as before.
- **CresoEdit and the phone app keep responding while agents use the whole processor:** agents, and the builds and tests they run, now start with a slightly lower CPU priority than CresoEdit. Turn it off under **Settings → Agents → Run agents with lower priority**. On a Mac, CresoEdit also no longer slows down in the background while agents work or a phone is paired.

### Fixes

- **Settings → Remote** shows a device as soon as it is paired or removed, not only after you open the page again.
- **More links open with ⌘Click / Ctrl+Click:** web addresses in Jira tables and Jira links (`|https://…|`), with umlauts, or with characters such as `[]` and `{}` showed the tooltip, but clicking them did nothing. They now open.
- **Display problems no longer crash CresoEdit:** it goes on when the graphics driver restarts, a monitor goes away, the scale changes, a window has no size, a font or picture is damaged, or the clipboard holds something unusable. On Linux, a program that is slow to take a large copied text no longer freezes the windows. If no graphics device can draw the windows, or the connection to the display ends, your unsaved text is backed up at once, a desktop notification says so, and CresoEdit keeps trying or closes in an orderly way. After closing, the next start brings your text back and says what happened ([what to expect](https://github.com/cresohq/cresoedit/blob/main/docs/user/getting-started.md#when-the-display-fails)).
- **Settings in a small window with a large interface zoom:** the search field moves to a row of its own instead of shrinking to a few pixels, and page names on the left stay on one line, shortened with `…` when they do not fit.
- **No tooltip left behind:** when a button with the pointer on it disappeared because its panel updated, for example in the agent dock, its tooltip could stay on screen. It now goes away with the button.
- **No crash when an agent's models are unknown:** clicking **Model** in a chat that is not connected ended CresoEdit when the models could not be fetched, for example because the agent's CLI is not installed. The list now says that there are no models.
- **Dictating while a reply is read aloud:** the voice now stops as soon as you start a dictation, in whatever chat or window it reads, instead of talking over you. A reply that is read on your phone goes on.
- **Closing a tab frees its memory:** CresoEdit kept the text of files after you closed them. A closed 10 MB file held about 80 MB of memory.
- **Search hits and jumps open folded code:** when Find in File, a line number or symbol in Quick Open, Go to Definition, Find References, Problems, Project Search, the outline, or Go Back leads into a fold, CresoEdit opens it and shows the place. Other folds stay closed.
- **Codex always asks you in Ask mode:** with some accounts or Codex settings, Codex's own reviewer decided about commands that leave its sandbox, and they ran without a question. Now you are asked before such a command runs, in the app and in `cresocli`, in **Ask** and in **Auto**. **Full Auto** still allows everything.
- **Claude Code stays in Plan mode:** changing another option right after switching to Plan could put the chat back into the mode before, or show an outdated value.
- **Steer works in turns Claude Code starts on its own:** when Claude went on working after a background task or a wake-up, **Steer** did nothing and the message stayed in the queue. It now reaches Claude in the running turn.
- **Errors no longer look like empty or complete results:** CresoEdit now tells you when something you look at is incomplete or an action did not happen, instead of going on silently.
  - Project Search and the TODO list say how many files or folders could not be read. Replace All also lists files it could not read, and files with matches that are not UTF-8 text.
  - The Git panel says when it is out of date because Git could not read the repository, and keeps the branches, commits, and stashes it had. An open diff says when it could not be refreshed. A picture that cannot be read no longer looks deleted.
  - A pull request says when its changes or the comments on its code could not be loaded.
  - Local History shows **changes unknown** for versions it cannot read, instead of 0 changed lines.
  - Creso Pilot says when its results, manual tests, or `workflow.md` cannot be read, when a merged issue could not be closed, and when it could not check an agent's commits, instead of "No changes were committed".
  - A CLI installation, a chat, or a search for references that cannot start or stops halfway says so instead of waiting forever.
  - `cresocli` skips a line you type that is not UTF-8 text and says so, instead of ending the chat.
- **Large selections in Creso Tables:** copying, cutting, or changing cells failed with an error when they held between 2 and 4 MB. It works for every size now.
- **Paired phones:** if the list of paired devices is damaged, CresoEdit keeps a copy of it (`remote-devices.unreadable.json`) before you pair again.
- **Background subagents stay visible while they work:** a subagent that Claude, Copilot, or another agent runs in the background no longer disappears from the strip above the message box between its tool calls, and its card shows **Running** until it is done, failed, or stopped, also after the main answer has ended. The Remote Companion shows the same status.
- **The voice of Live no longer stays in memory on a Mac:** when CresoEdit was ended by name, for example with `killall cresoedit`, its voice program kept running with its model loaded. It now ends too.
- **The first Live call right after the voice is downloaded:** on a computer without a graphics card that is just fast enough, the call could end with "too slow" while the next one worked. A computer that is busy for a moment now gets a few more seconds before CresoEdit gives up, also when a reply is read aloud.
- **Answers from the phone reach the right plan:** an answer to a plan that was already answered on another device no longer counts for the plan that is open now. The same goes for permission requests. CresoEdit refuses it and says that the request was already answered.
- **A missing project folder never costs you chats:** when a project's folder was missing while CresoEdit loaded it, for example on an unplugged drive, new messages could replace its saved chats with an empty list. Its chats now stay, and queued and planned messages wait until the folder is back.
- **GitHub Stars on Windows:** the extension now uses your GitHub CLI sign-in, keeps the star counts between starts, and no longer creates a `.local` folder in the open project. Update the extension to 1.1.1; you can delete a `.local` folder it left behind.
- **More causes in the log:** many errors that left no trace before are now in the log with their cause.

## 4.6.0

### Highlights

- **Agent chat in the terminal (Beta):** the new `creso` command chats with your installed agents in any folder, without the app or a display. Install it on macOS or Linux with `brew install cresohq/tap/creso`.
- **Calmer AI workspace:** chats keep a readable width, open chats can show as tabs, and pull requests, Actions, Creso Pilot, and Routines are slim rows you can turn off.
- **Talk and listen to your agents:** call your computer from the phone app (Live), let a click read replies aloud, and dictate faster on Linux and Windows with your graphics card.
- **Simplified Chinese interface (Beta):** choose **简体中文 (Beta)** under **Settings → Application → Language**.
- **Windows is no longer a preview:** CresoEdit for Windows x64 is now a regular release alongside macOS and Linux.
- Thanks to @triadwoozie for the contribution!

### Features

- **Phone app for Android and iPhone:** a native app that does what the Remote Companion web app does and pairs with several computers, so you can switch between them at the top. Pair it with the same QR code, or try it without a computer in its demo. **Settings → Remote** shows how to get it. On Android, [sign up as a tester](https://github.com/cresohq/cresoedit/blob/main/docs/user/remote-companion.md#get-the-android-app-as-a-tester) to get it from Google Play once the test starts. For the iPhone, build it [from source](https://github.com/cresohq/cresoedit/blob/main/mobile/README.md#building-for-the-iphone).
- **Talk to your agents (Live):** call your computer from the phone app and speak with it, in German or English. Ask what your agents are doing, start chats with the agent and model you name, send them messages, and hear the results, with any of your agents. Harmless permissions can be answered with a spoken yes; deleting, pushing, and the like need a tap. You can have several conversations and go on with each of them later. Download the voice under **Settings → Speech** first. With a Whisper model there, your computer writes down what you say, which is more accurate than most phones when you mix German and English. Projects can be added by voice once you allow it under **Settings → Remote**. On Linux and Windows, a graphics card makes it answer at once; without one, it needs a fast processor, and the call tells you when the computer is too slow. It needs version 1.1.0 of the phone app; on the iPhone, that version is only available from source for now.
- **Read replies aloud:** turn on **Read replies aloud** under **Settings → Speech → Voice**, and every finished agent reply gets a speaker button that reads it to you with the voice of Live, on your computer and in the phone app. The voice runs on your computer; code and tables are left out. Nothing is read without a click.
- **Speaking speed:** choose under **Settings → Speech → Voice** how fast the voice talks, from 75 % to 200 %. It applies to Live and to replies read aloud, on your computer and in the phone app.
- **Manage routines from your phone:** create, edit, run, pause, stop, and delete routines in the **Routines** tab of the Remote Companion and the phone app, with the same choices as on the desktop. Times are those of your computer. While **Allow remote approvals** is off, you can only pause, stop, and delete them from the phone.
- **Agent chat in the terminal (Beta):** the new `creso` command starts a chat with your installed agents in the current folder, without the app or a display. It uses your existing accounts, asks before an agent runs something, and stops an answer with `/cancel`. Install it on macOS or Linux with `brew install cresohq/tap/creso` or as a [download from the release](https://github.com/cresohq/cresoedit/blob/main/docs/user/cli.md#download), without Rust; on Linux it runs on every distribution. It tells you about new versions, and `creso update` installs them. Chats are not saved yet, and [some other things are still missing](https://github.com/cresohq/cresoedit/blob/main/docs/user/cli.md#still-missing). Thanks @triadwoozie for the contribution (#669).
- **Dictation on the graphics card (Linux and Windows):** Whisper now runs on a graphics card with Vulkan, for dictation and for Live. **Large Turbo**, the most accurate model, writes a sentence in a fraction of a second instead of several. There is nothing to set up; without a graphics card, the processor does it as before.
- **Simplified Chinese interface (Beta):** choose **简体中文 (Beta)** under **Settings → Application → Language** to see menus, settings, and messages in Chinese. On a new installation, the setup opens in the language of your system if CresoEdit has it, otherwise in English, and its first page lets you choose another one. Corrections from native speakers are welcome (#676).
- **Calmer AI workspace:** in the fullscreen AI workspace, chats keep a readable width in the middle of the window instead of stretching across it; choose the width under **Settings → Agents → AI workspace**. Pull requests, Actions, Creso Pilot, and Routines are slim rows instead of big tiles, and the archive is one row that opens with a click. New chats start from the same small buttons as in the dock.
- **Turn off what you do not use:** **Pull requests**, **GitHub Actions**, and **Creso Pilot** can now be turned off under **Settings → Agents → AI workspace**, like Routines. What is off is gone from the app, and turning Creso Pilot off stops it.
- **Chat tabs in the AI workspace:** collapse the chat sidebar, and your open chats show as a row of tabs above the chat that scrolls sideways.
- **Windows is no longer a preview:** CresoEdit for Windows x64 is now a regular release alongside macOS and Linux.
- **Rename projects:** click the pencil next to a project in the **Projects** sidebar to rename it together with its folder. Open tabs, chats, Local History, Creso Pilot data, and project settings move along.

### Fixes

- **D-Bus security fix (Linux):** another program on your computer can no longer cut CresoEdit off from the desktop's services, such as notifications and screen readers, with an unusual message ([RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724)).
- **Long background tasks:** a background task that runs a long script no longer covers the whole chat. It takes one line above the message field, as short ones do.
- **Codex reconnecting:** a Codex chat no longer shows as failed when Codex loses its connection for a moment and continues by itself.
- **Antigravity and CresoEdit's own tools:** an Antigravity chat no longer asks for permission to read from CresoEdit, for example its documentation or the open file. Other agents already did not.
- **Bold links in chats:** a web address in bold or italics no longer shows stray `**` around it, and clicking it opens the right address. This also applies to links in the editor and the terminal.
- **Code in lists in the Remote Companion:** a code block below a list item now shows as a code block instead of as plain text with ```` ```bash ```` in front.
- **Remote Companion in a wide window:** the counts next to **Chats**, **Archive**, and the other sections no longer overlap their names. The sections now show an icon with the count above the name, as on the phone, and the selected one follows your theme's colors.
- **Settings header:** the search field now lines up with the settings below it, with **Modified** right next to it instead of floating between the search and the close button.

## 4.5.0

### Highlights

- **Keep your computer awake while agents work:** on external power, CresoEdit prevents automatic sleep while agents, routines, Creso Pilot, or the Remote Companion are active.
- **Mark chats to come back to:** highlight important chats from the tab menu on the desktop or by swiping right in the Remote Companion.
- **One-click missing language packs:** opening a file without syntax highlighting now offers to install its language pack right away, including a new **Fish** pack.
- **Faster Remote Companion on slow connections:** long chats stream only what changed instead of resending every running chat in full.
- **Clickable GitHub Stars & `open_url` for extensions:** click the star count in the status bar to open the repository on GitHub.
- Thanks to @docfallingapart for reporting!

### Features

- **Keep computer awake:** on external power, the computer no longer goes to sleep on its own while agents, routines, or Creso Pilot work, or while the Remote Companion is on. The display still turns off. On Linux this depends on the desktop. Change it under **Settings → Application → Power**.
- **Mark chats to come back to:** right-click a chat tab and choose **Mark Chat** to highlight it in the agent dock and the AI workspace. In the Remote Companion, swipe a chat from left to right. The mark shows on both and stays until you remove it.
- **Missing language packs are offered when you need them:** opening a file without syntax highlighting now shows a small toast that installs its language pack with one click. Choose **Don't ask again** for a language, or turn it off under **Settings → Editor → Suggest missing language packs** (`suggest_language_packs`).
- **Fish files are highlighted to the end:** `.fish` files such as `config.fish` now have their own **Fish** language pack. Before, they used the Shell pack, which lost its way at the first `function … end` block. Install **Fish** from **Extensions → Languages**; the Shell pack no longer colors fish files. Thanks @docfallingapart for reporting (#673).
- **GitHub Stars:** click the star count in the status bar to open the repository on GitHub. Update the extension to 1.1.0 to use it.
- For extension authors: status items, trees, and panels can open a web page in the browser with the new `open_url` action.

### Fixes

- **Remote Companion on slow connections:** replies now stream without falling behind on mobile data or a weak upload. CresoEdit sends the phone only what is new in the open chat instead of every running chat in full several times a second, and compresses what it loads. Before, long chats could lag far behind until you closed and reopened them.
- **Dictation in a wide chat:** the waveform now fills the whole row in the fullscreen chat instead of ending partway on wide windows.
- **Claude Code updates that changed nothing:** when GitHub could not be asked for the newest version, **Update** downloaded the version you already had and reported success. It now keeps your version and says why, for example that GitHub's hourly request limit is used up and when to try again. CresoEdit also asks GitHub less often.

## 4.4.0

### Note from the maintainer

Merry Christmas! Thank you to everyone who used CresoEdit, reported bugs, sent ideas, and contributed. Your feedback shaped every release.

### Highlights

- **Agent CLIs stay up to date on their own:** CresoEdit installs new versions of Claude Code, Codex, and the other agent CLIs as soon as it finds them. You can turn this off in the settings.
- **New Claude models arrive faster**, without waiting for a CresoEdit release.
- **Claude Code on Ollama stays on Ollama:** your own Anthropic address, key, and model settings no longer take over, and your key is never sent there.
- **Switching models on your own servers** works reliably in Claude Code chats, for queued messages and subagents too.

### Changes

- **Agent CLIs stay up to date on their own:** when the regular check finds a newer version of Claude Code, Codex, or another agent CLI, CresoEdit installs it right away and says so in a short notice. New chats use the new version; open chats keep running. Turn it off under **Settings → Application → Updates → Update agent CLIs automatically** (`auto_update_agent_clis`); then the update toast offers them as before.
- **New Claude models arrive faster:** Claude Code now installs the newest `claude-agent-acp` release from GitHub, checked against the SHA-256 GitHub publishes for it, so new Claude Code versions and models no longer wait for a CresoEdit release. Without a connection to GitHub, CresoEdit installs the release built into it (now 0.119.2).
- **OpenCode** now shows when a newer version is available, and updates like the other agent CLIs.

### Fixes

- Claude Code chats on Ollama always go to Ollama. Before, an address, key, custom headers, or model in Claude Code's own settings took over, so such a chat could end up at another server or send your Anthropic key to Ollama. Subagents now also run on the chat's model when their definition names a cloud model.
- Claude Code chats on custom servers: picking another model in an idle chat no longer fails with "Failed to update option 'model'", and a message queued during a turn runs on the model you picked meanwhile, including its subagents.

## 4.3.0

### Highlights

- **Claude Code on your own models:** Claude Code chats run on custom servers such as LM Studio and llama.cpp, without sending your Anthropic sign-in or key there.
- **Sound files play in a tab**, with the same controls and keys as videos.
- **A pacman package** for Arch-based Linux systems on x86_64 and aarch64.
- **Better image previews:** they zoom at the pointer, and you drag to move an enlarged image.
- **Remote Companion** takes photos from the **+** button and shows when an agent only works in the background.
- Thanks to @docfallingapart for reporting!

### Features

- Sound files (`.mp3`, `.wav`, `.flac`, `.ogg`, `.oga`, `.opus`, `.m4a`, `.aac`, `.aif`, `.aiff`, `.wma`) now open in their own tab and play there, with the same controls and keys as videos. Before, they could not be opened. The sound keeps playing while you work in another tab; pause it or close its tab to stop it. Like videos, this needs FFmpeg.
- Releases include a pacman package (`.pkg.tar.zst`) for Arch-based systems on x86_64 and aarch64. Install it with `sudo pacman -U`. For updates, CresoEdit downloads the new package and gives you the command that installs it. Thanks @docfallingapart for reporting (#657).
- Claude Code chats run on your own model server too, when it has an Anthropic-compatible API (`/v1/messages`), such as LM Studio 0.4.1 or newer, llama.cpp, and vLLM. Servers you already set up under **Settings → Providers → Custom servers** appear as Claude Code accounts without adding them again; the page shows when a server lacks the API. Your Anthropic sign-in and API key are never sent to the server.

### Changes

- A chat whose agent only has background tasks or a wake-up left now shows **Background** instead of "Idle" in the Remote Companion, and the status bar on the desktop counts such chats. Other agents see it as `background` too, so they no longer take the chat for finished.
- The message box in agent chats always shows the 5-hour limit when the account has one. Before, the weekly limit took its place once it was fuller and at least 70% used. Click it to see all limits, as before.
- Remote Companion shows the 5-hour limit, provider, and account of an open chat in one row: the limit on the left, provider and account on the right. Tap the limit to see all limits and when they reset.

### Fixes

- Linux: a `.tar.gz` install starts from the launcher even when `~/.local/bin` is not in the `PATH` of the desktop session. Start CresoEdit once from a terminal; it then writes its full path into its menu entry. Thanks @docfallingapart for reporting (#660).
- Remote Companion: **+** in the message box now offers **Take photo** on phones and tablets. Before, Android only let you choose existing images.
- Image and SVG previews zoom where the pointer is instead of always in the middle, and drag to move an enlarged image. The mouse wheel now zooms in when you scroll up; it was the wrong way round.
- Files with a few very long lines, such as HTML pages with embedded images, keep their syntax colors. Before, one line over 16 KB turned them off for the whole file; now only the very long lines stay uncolored. Minified bundles and files over 2 MB still open as plain text.

## 4.2.0

### Highlights

- **More room on Linux and Windows:** the separate title bar row is gone, so the editor, sidebar, and agent dock start right at the top of the window.
- **A cleaner message box in agent chats:** the usage limits moved into the box with a popup for every limit, and the thinking level and planned-message clock sit next to the approval menu.
- **Dictation keeps your text:** what you type or attach while it records stays, and Whisper no longer adds lines nobody said.
- **Windows setup in two presses of Enter**, with the Explorer menu and `PATH` entries on by default and CresoEdit opening afterwards.
- Thanks to @docfallingapart for reporting!

### Changes

- The message box in agent chats moved down to the bottom edge: the usage line below it is gone. The 5-hour limit now stands at the top left of the box, next to its refresh button; click it for all limits with their reset times, the context, tokens, and plan. Another limit takes its place when it is fuller and at least 70% used.
- In agent chats, the thinking level and the clock for planned messages now sit next to the approval menu above the message, and the Whisper model menu next to the microphone is gone (choose the model under **Settings → Speech**). The usage popup no longer cuts off long reset times and stays open while you refresh the limits.
- The button that stops a dictation and transcribes it is a red square instead of a check mark, which looked as if it would send the message.
- Windows setup is done after two presses of Enter: **Open with CresoEdit** in the Explorer menu and `cresoedit` in the `PATH` are now on unless you answer `n`, CresoEdit opens by itself, and the setup window closes. An upgrade keeps your earlier answers. `--no-launch` leaves CresoEdit closed, and `--quiet` still asks, turns on, and opens nothing unless you add `--explorer`, `--path`, or `--launch`.
- On Linux and Windows, the separate title bar row is gone: the editor, the sidebar, and the agent dock start right at the top of the window. The app menu button sits in the top-left corner and the window buttons, where your desktop does not provide them, in the top-right corner. Move the window by the empty space next to the tabs or above a side panel; double-click it to maximize.

### Fixes

- Dictation no longer replaces what you wrote in the message box. Text you type and files you attach while it records or transcribes stay, also when you discard the dictation, and the transcript is added after them.
- Dictation no longer adds lines nobody said, such as "Copyright WDR 2020", to the end of the text. Whisper learned them from subtitled TV programs.
- Zsh and fish files (`.zshrc`, `.zshenv`, `.zsh`, `config.fish`, and others) are highlighted as shell scripts instead of shown as plain text. Format Document leaves them alone, because not every `shfmt` version can read them. Thanks @docfallingapart for reporting (#651).
- On macOS, the level bars no longer freeze for seconds and then jump while you dictate. The cause also held back other work while anything on screen was animated, such as agent output; it now arrives without that delay.
- Windows setup no longer leaves a `CresoEdit.setup-new-…` folder in `%LOCALAPPDATA%\Programs` when it has to stop, for example because CresoEdit is still running. The next setup or update also removes such folders from earlier runs.

## 4.1.0

### Highlights

- **Resolve merge conflicts in the editor:** accept a side with one click above each conflict, or let an agent propose the resolution.
- **Run chats on your own server:** LM Studio, llama.cpp, vLLM, and other OpenAI-compatible servers work with Codex, OpenCode, GitHub Copilot, and Qwen Code.
- **One `AGENTS.md` for everything:** your global instructions reach every new agent chat, in all projects and with every provider.
- **Much faster in large projects:** project search takes about a quarter of the time, Git checks only the files that changed, and long chat answers no longer slow down while they stream.
- A tidier message box in agent chats, with a clear recording bar while you dictate.

### Features

- Resolve merge conflicts in the editor: every conflict of a conflicted file has **Accept Current**, **Accept Incoming**, **Accept Both**, and **Resolve with Agent** above it, and its sides are tinted. The agent proposes a resolution for one conflict that you accept or reject; **Resolve All Conflicts with Agent** asks for all of them. Saving after the last one stages the file. Clicking a conflicted file in the Git panel now opens the editor instead of the read-only conflict view.
- Global agent instructions: one `AGENTS.md` that every new agent chat gets, in all projects and with every provider, also in Creso Pilot, routines, and subagents. Open it with **Settings → Agents → Open AGENTS.md** or `>Global Instructions` in Quick Open.
- Run chats on your own OpenAI-compatible server, such as LM Studio, llama.cpp, Unsloth, or vLLM: **Settings → Providers → Custom servers** adds servers with an address and an optional API key and shows whether they answer and which models they offer. Codex, OpenCode, GitHub Copilot, and Qwen Code then list the server as an account and its models in the model picker. Codex needs a server with the Responses API (`/v1/responses`).

### Changes

- **Open** in the Git panel and **Open in Editor** in a diff show the file at its first change instead of at the top, and a conflicted file at its first conflict.
- A tidier message box in agent chats: the approval menu moved to the top right, next to attached files, and the **+ Context** button and its hint are gone (attach with `⌘⇧L` or by dragging files and tabs in). The thinking level, fast mode, and other agent options show an icon in front of their value, so `Off ▾ Off ▾` no longer leaves you guessing, and the model button drops "(recommended)" to keep the row on one line.
- Dictation has a clearer recording bar: while you speak, the bottom row of the message box shows level bars across its whole width, the recorded time, and buttons to discard, finish, or send right away, all three on the right. The bars scale to your microphone, so they move clearly even with a quiet headset. Before, a tiny wave was squeezed in next to the microphone.
- New chats no longer always show the same two example questions. Instead, at most once a day, one tip shows something CresoEdit can do, such as creating a theme, a routine, or an extension. Each tip appears only once and only if the features it needs are on. **×** or **Settings → Agents → Tips in new chats** turns them off.
- The setup wizard now preselects **Let agents propose changes to CresoEdit**, so a chat can set things up for you from the start. You still confirm every change.
- When Git refuses a repository because another user owns the folder or it is on a network share, the Git panel says so and shows the command that allows it, with a button to copy it. Before, it said "No Git repository in this project folder."
- A video tab that cannot find FFmpeg offers **Install FFmpeg**: one click installs it with Homebrew (macOS, Linux) or WinGet (Windows), and the video loads by itself afterwards. Without either, the tab shows the command for your system, a download link, and **Retry**.
- Updated the UI toolkit to GPUI Kit 1.1 and GPUI Fast 0.1.24: IME input is committed when a field loses focus, Enter in a dialog goes to the focused control first, notifications and popups stay above dialogs, scrolling long lists and chats takes less CPU, and Wayland touchpads without wheel notches scroll smoothly.
- For extension authors: the release workflow of the extension template now also builds a Windows package.
- For extension authors: the extension SDK is on crates.io (`cargo add creso-extension-api`), with its API on docs.rs. The extension template uses it from there.

### Fixes

- The first start with a folder (`cresoedit <folder> [file]`, without a saved session) opens one window with that project. Before, an extra empty window often opened next to it.
- Terminal tabs stay with their project. Switching projects with the terminal open shows the new project's tabs, or a new shell in its folder; the other project's terminals and tasks keep running and are there again when you switch back. Before, the old project's terminal stayed on screen, in the wrong folder.
- The lines an agent proposes in **Edit with Agent** are drawn in the editor's font, also when the font from the settings is not installed. Before, they appeared in the interface font.
- **Use Ours** and **Use Theirs** now also work when one side deleted the file: the file is removed or kept as chosen. Before, Git's error "does not have our version" appeared and the conflict stayed, also for the other selected files.
- **Continue Merge** no longer leaves Git's "# Conflicts:" list in the message of the merge commit.
- **Stage Hunk**, **Unstage Hunk**, and **Discard Hunk** work for deleted and new files: staging the hunk of a deleted file stages the deletion instead of an empty file, unstaging the hunk of a new file makes it untracked again, and discarding a deletion brings the file back instead of failing.
- Turning **Autosave** on saves the edits you made before. Their unsaved dot disappeared, but the file on disk stayed old until the next edit.
- With autosave on, a tab whose file another program changed under your edits shows its unsaved dot and asks before it closes. It looked saved, reported an error on every key press, and could not be closed.
- A file rewritten with the same text while you have unsaved edits (by a formatter, or a branch switched there and back) can be saved again. "This file changed on disk" no longer appears without a change, also not after your own save in an SSH project.
- Reloading many tabs from disk no longer puts older text back into a tab you kept typing in and saved meanwhile.
- Unsaved edits in a file you reopened with another encoding, such as ISO-8859-15, keep that encoding after a restart. Before, CresoEdit said the file had changed on disk, and saving wrote it in the wrong encoding.
- Agent chats in an SSH project are there again after a restart. Before, the project always opened without its chats, and the first new chat replaced the saved ones.
- In SSH projects, **Reopen Closed Tab** and dragging a file from the Explorer into the editor work. Before, both did nothing.
- Creso Pilot keeps what an agent worked on when an issue ends blocked or failed, or when you stop it before the agent starts: uncommitted changes and commits stay, and the next run continues on them. Before, the worktree was deleted, for example when the agent forgot to commit.
- Issues Creso Pilot was working on when CresoEdit crashed or was closed are no longer stuck on `agent:working`: the Pilot page lists them under **Left behind**, and **Put back in queue** lets the next **Play** continue in the kept worktree and branch. Issues another machine or chat works on are left alone.
- A Creso Pilot run that ends while the GitHub CLI cannot be reached is listed as failed with **Retry**. Before, it vanished from the list, and its worktree and branch were deleted with all commits.
- In SSH projects, file links in agent chats and in the terminal open the file on the host. Before, a chat link said "Could not find linked path" and a terminal link did nothing.
- A commit message typed while the previous commit was still running, for example during a slow hook, stays in the commit box. Before, it was cleared when that commit finished.
- On macOS, the title of an open Git diff no longer hides under the window buttons when the sidebar is on the right.
- Quick Open finds the actions that have no default shortcut and were missing after `>`: Toggle Autosave, Focus Other Split Pane, and Switch Sidebar Side.
- A Joplin note (or another extension's document) that is open in several windows is updated in all of them when you save it in one. Before, the other windows kept the old text, and saving there reported a conflict. Unsaved edits in another window stay as they are.
- The **Ollama host** row in **Settings → Providers** stays readable when the server cannot be reached. Before, its text showed one character per line. Long model, theme, font, icon pack, and formatter names no longer squeeze their settings rows either, and Settings leaves its pages more room in a small window with a large interface zoom.
- On the phone, the status of a subagent (**Running**, **Done**) is no longer cut off at the edge of its card, its task has its own line, and the card has its own color as in the app.
- The provider cards in **Settings → Providers** stay readable in a small window or with a large interface zoom: the switch and buttons move below the name and status instead of squeezing them to one character per line, and **Update All** is no longer cut off. Text fields in Settings, such as the dictation **Vocabulary**, no longer run past their row.
- The rest of Settings also fits a small window with a large interface zoom: the rows under **Speech → Whisper models** wrap by words and move their buttons below the text, choice buttons such as **Indentation** (Spaces / Tabs) wrap instead of running past their row, and **Done (Esc)** in the footer is no longer cut off.

### Performance

Measured on a MacBook Pro with M3 Pro. Small projects gain less, because they were fast before.

| | Before | Now |
|---|---|---|
| Project search, 30,000 files | 626 ms | 170 ms |
| Building the symbol index, 30,000 files | 355 ms | 113 ms |
| Memory after opening a project, 30,000 files | 112 MiB | 95 MiB |
| CPU time per key with Autosave on, 30,000 files | 510 ms | 161 ms |
| Work while a long chat answer streams | 100% | 26% |
| Git status after a save, 100,000 files | 154 ms | 11 ms |
| CPU time per regular check with the Git panel open, 100,000 files | 1,133 ms | 12 ms |

- On macOS, project search, Replace All, the TODO list, and the symbol index read files with fewer threads, because macOS slows down when many threads open files at once. Searching a project with 30,000 files takes about a quarter of the time (626 → 170 ms) and building its symbol index about a third (355 → 113 ms), with far less CPU load.
- No more short stutter when the symbol index of a large project is rebuilt.
- The symbol index takes about a quarter less memory.
- Long agent chats use less CPU while an answer streams: the list of changed files no longer processes every earlier edit again for each frame.
- Long answers no longer slow down while they stream: only the part in view is laid out for each new piece of text. An answer that has been streaming for 45 seconds takes about a quarter of the work it took before.
- Saving a file no longer scans the whole project again for Quick Open.
- Running Git costs less CPU on macOS and Linux: starting a process no longer copies CresoEdit's memory layout first.
- A Git refresh starts one or two processes instead of ten while no branch, commit, or stash changed.
- With Autosave on, typing uses far less CPU: Git refreshes for saved files run at most twice a second. In a project with 30,000 files, CresoEdit and Git together use less than a third of the CPU time per keystroke.
- On Linux, CresoEdit opens its window much sooner when the graphics driver has not cached its shaders yet (the first start, or after a driver update): about 160 instead of 300 ms on our test machine. The shaders now compile at the same time instead of one after another, and once per graphics card instead of again for every window, menu, and popup.
- After a file is saved or changed on disk, Git checks only that file instead of the whole project. In a project with 100,000 files, the Git status is there after 10 instead of 150 ms and takes a fraction of the CPU time. The regular check while the Git panel is open is also much cheaper in large projects.

## 4.0.0

### Highlights

- **CresoEdit runs on Windows (preview).** The native editor, with agent chats, terminals, Git, Creso Pilot, and extensions, now comes for Windows x64 as a setup program that needs no admin rights or as a portable ZIP, with signed in-app updates.
- **Dictation always stays on your computer.** Whisper replaces the macOS system dictation, and the first-run setup offers you a model.
- **More on your phone:** the Remote Companion shows your agents' usage limits, and a swipe archives a chat.
- **Extensions can do much more:** commands can edit the whole file and open files at a line, problems can show up on their own, and extensions use less memory.
- The Creso Pilot settings are now a page in the Settings window, and Settings search finds them.

### Features

- **Windows support (preview).** CresoEdit now runs natively on Windows x64, with projects, Git and GitHub, terminals, agent chats, Creso Pilot, SSH projects, the Remote Companion, and native extensions. It comes as a per-user setup program that needs no admin rights, or as a portable ZIP. The packages have no Windows publisher certificate, so SmartScreen may ask before the first start. Setup installs update themselves from inside the app, and only with a signed update.
- Dictation always runs on your computer with Whisper, on every platform. The macOS system dictation and the **Dictation engine** setting are gone, and with them the extra speech recognition permission. If you used it, the microphone now asks you to download a model once; the first-run setup offers one, too.
- New installations start with the **Creso Espresso** theme. Existing ones keep their theme.
- Remote Companion: swipe a chat in the list to the left to archive it, like a mail on your phone. A short swipe shows the **Archive** button, a long one archives at once, and a tap on the message undoes it.
- See your usage limits on the phone: an open chat in the Remote Companion shows how much of the account's limits is used and when they reset, and the new **Usage** button lists all your agent accounts with a **Refresh** button.
- The Creso Pilot settings are now a page in the Settings window (**Settings → Creso Pilot**), next to everything else, and Settings search finds them. **Settings** in the Pilot view opens that page. The Creso Pilot row under **Git & GitHub** is gone, because the page has its switches too.
- Extension commands can do much more: they can read and change the whole file in one undo step, know the cursor and the open project, and open files at a line. The trust dialog lists which commands may do that, and an update that wants more asks again.
- Extensions can show problems and decorations on their own, for example when a language server finishes its analysis later. A slow answer for hover text or completions no longer holds up the rest of the extension.
- Extensions with several parts (views, editor tabs, language tools, commands) run as one process per window instead of one per part, so they use less memory and share what they already loaded. A command's extension stays ready for ten minutes, so running it again is faster.
- Extensions that need a newer CresoEdit now say so and ask you to update, instead of failing to start.
- For extension authors: `EditDocument` and `OpenFile` effects, deferred answers, `Notifier`, commands in a session, `min_editor`, and a new `lsp_bridge` example that connects a language server. The extension API guide describes them.
- The extension SDK (`creso-extension-api`), its examples, and the extension template are now licensed under MIT or Apache-2.0, so extensions can use any license, and the SDK has its own version (1.0.0) so it can be published on crates.io with its API on docs.rs.
- The extension SDK's types can now grow in minor releases without breaking extensions: build them with `new` and the `with_…` methods instead of struct literals, and give every `match` on an SDK enum a `_` arm. The messages on the wire stay the same, so built extensions keep working.

### Fixes

- Dictation uses a Whisper model you downloaded even when another one is selected in Settings, and downloading your first model selects it.
- On Wayland, CresoEdit no longer crashes when the desktop sends key or modifier presses before the keyboard layout, as headless sway does after `wtype` typed keys. Modifiers and Caps Lock pressed in that moment take effect once the layout arrives.
- Creso Pilot starts issues labeled `platform:windows` only on Windows and shows "Needs Windows" elsewhere. CresoEdit 3.8.0 and older ignore this label, so update them before you queue such issues.
- SSH remembers passwords for hosts whose names contain words like "code" or "pin" and still never replays one-time codes.
- Confirming **Install** for an agent CLI no longer crashes CresoEdit.
- Claude Code chats no longer ask before CresoEdit's own read-only tools (such as `list_active_agents` or `get_editor_state`), and when an agent asks for several tools at once, each prompt is shown in turn instead of later ones hiding earlier ones, which left those tool calls stuck at "Queued".
- A video that stayed paused for more than two seconds after opening now plays with sound instead of silently.
- The Remote Companion server answers a closing browser's WebSocket close instead of dropping the connection.
- Closing an SSH project no longer hangs on macOS and Linux when a password prompt helper connected but never asked.
- Model and thinking menus in Settings, Creso Pilot, and routines show the list as soon as it has loaded. Before, a menu opened for the first time stayed at "Loading models…" until you closed and reopened it.
- Speech model downloads that were cut off when CresoEdit quit no longer keep their disk space: the next download removes them after a day.
- A video that FFmpeg cannot read shows only the reason, no longer the whole internal file path.
- In Creso One Dark, primary buttons stay readable while the mouse is over them.
- Gray terminal text, such as command options in PowerShell or shell suggestions, is easier to read in the dark themes.
- Agents, formatters, and Git tools started from CresoEdit now find Homebrew and other installed tools before the older ones that come with macOS, like in a terminal. Before, `python3` in an agent chat was Apple's Python 3.9 even with a newer one installed.

## 3.8.0

### Highlights

- **Dictation got much better.** Local Whisper is more accurate with code terms and mixed German and English, no longer cuts off your last word, stops faster, and drops made-up subtitle lines.
- New **Large Turbo** Whisper model and your own **Vocabulary** for names and terms under **Settings → Speech**.
- Write your own color theme: the docs now cover the full theme JSON, and themes can color the status bar and editor tabs.
- The Remote Companion no longer sends a message twice on a weak connection.

### Changes

- The user docs now describe how to write your own color theme: where the file goes, every field of the theme JSON, the editor and syntax colors under `highlight`, and which values fall back to defaults (a dark theme without `highlight` keeps the blue-gray One Dark editor). Agents in CresoEdit chats find it when asked to create a theme.
- Custom and extension themes whose `highlight` has no `syntax` object now load instead of being skipped, and the status bar and editor tabs follow a theme's `status_bar.background`, `tab.background`, `tab.foreground`, and `tab.active.foreground` when it sets them. Themes without these keys, including all built-in themes, look the same as before.
- Remote Companion now shows the app icon you selected in CresoEdit.
- Scrolling past the end of the Git diff preview (or any other bouncing list) in one long trackpad gesture no longer stores that distance: scrolling back moves the view again right away instead of only after the same distance back.
- Local Whisper dictation is more accurate: it decodes more carefully (beam search), expects common coding terms such as Cargo, Clippy, or Pull Request, and when it cannot tell two languages apart in a short take of German with English terms, it goes with the language you spoke last instead of translating your words. It no longer adds subtitle lines like "Untertitel im Auftrag des ZDF" or "Thanks for watching!".
- Add your own names and terms for dictation under **Settings → Speech → Vocabulary**.
- Dictation no longer cuts off the last word when you stop while still speaking, and the button says **Starting microphone…** until the microphone really hears you.
- Stopping a dictation is faster: the Whisper model loads while you speak and stays loaded between dictations (it is freed after five minutes without dictation).
- New **Large Turbo** Whisper model (about 550 MB): the most accurate choice, especially when you mix languages.
- **Later** (or ×) on the "CLI updates available" toast is now remembered after a restart: the toast stays hidden until a CLI offers a newer version or another CLI becomes outdated.
- After switching a chat to another provider, earlier replies keep the name of the agent that wrote them (for example **Codex**) instead of all showing the new provider, on the desktop and in the Remote Companion.
- The Remote Companion no longer sends a message twice on a weak connection or when iPhone dictation writes the message back into the field after **Send**. A message whose answer got lost is retried and still arrives only once, and sending almost the same message to a chat again within two minutes first asks **Send again?**.
- The **Trust and update these extensions?** dialog no longer cuts off its text after the first extension or two: the list scrolls between the title and the buttons, ends on a whole line, and the dialog shrinks to fit when there is less to show.
- After **Update all** for extensions that no longer ran, the "needs an update" dialog no longer opens for extensions that were just updated. It waits until every update is done and appears only for those that still do not run.
- When an agent proposes a setting change with the section in front of the key (like `font.font_size` or `editor.soft_wrap`, as `get_settings` groups them), the change now shows up in the proposal dialog instead of being refused. A key that is still unknown tells the agent the closest setting keys so it can try again.

## 3.7.0

### Highlights

- **Codex writes the code. Claude reviews it. One chat.** With delegation on, either agent can ask the other for a read-only review. You see the request, checks and verdict in the original conversation. Thanks @triadwoozie for suggesting cross-provider delegation (#407).
- Run subtasks in the background and ask follow-up questions on the same subagent card.
- Switch providers from your phone without losing the conversation.
- Thanks to @triadwoozie, @ianabrown, and @xmha97 for reports and suggestions!

### Changes

- Opening a submenu of the main menu (File, Edit, View, …) no longer crashes CresoEdit on X11 systems whose graphics driver cannot show it in a window of its own; the submenu then opens inside the CresoEdit window. Thanks @ianabrown for reporting (#589).
- The **What's Changed** dialog after an update now links mentioned GitHub users (`@name`) and issue or pull request numbers (`#123`), as the GitHub release page does.
- With delegation on, chats use CresoEdit's subagents. For a review, CresoEdit prefers a ready reviewer from another provider. It skips accounts at their usage limit and retries once with another available agent if a limit interrupts the review. If nobody is available, the card shows **Skipped** with the reason and the main agent takes over.
- CresoEdit now tells you on start when newer versions of your installed extensions are available, with a corner toast that offers **Update all**, **Show**, and **Later** (Later hides it until other updates appear). The Extensions sidebar shows **Update all (N)** whenever the catalog has updates. Turn the start check off under **Settings → Extensions → Check extensions for updates automatically**.
- The AppImage now carries update information and ships a `.zsync` file with every release, so AppImage managers such as AppManager, Gear Lever, and AppImageUpdate recognize CresoEdit and update it with a small download of only the changed parts. Thanks @xmha97 for reporting (#583).
- Switch an existing chat to another provider or account from the Remote Companion, including the sign-in / API key choice for Claude Code. The chat keeps its messages, and switching an account is now refused on the desktop too while a turn runs or an approval is pending.
- Agent chats can propose new MCP servers, such as "add the Postgres MCP server for this project", when you turn on **Allow agents to propose MCP servers** under **Settings → Agents → Setup changes** (off by default). The dialog shows the full command, every variable, and secret variables by name, and the server stays unchecked until you check it. You enter secret values yourself in **Settings → MCP Servers**.
- Creso Pilot's default workflow now chooses checks per issue and asks you to step in only when a check needs a person.
- See how many free usage-limit resets each Codex account has under **Settings → Providers** and redeem one with **Reset limit**. Chats and Creso Pilot runs waiting on that account continue right away, also when Codex lifts a limit early.
- Run delegated subagents in the background, ask follow-up questions on the same card, and assign read-only reviews or searches. Manage agents and custom roles under **Settings → AI → Delegation**.
- The setup wizard keeps **Back** and **Continue** inside its card on short windows; the step content scrolls instead.
- Agent chats can read the extension developer guide through CresoEdit's built-in documentation tools, so they can build an extension in your own project without web access.

## 3.6.0

### Note from the maintainer

I'm working on the Windows version right now and hope to ship the first Windows build tomorrow. I'm also looking for contributors: if you'd like to help with Windows, Linux, or anything else, pick an issue or say hi on [GitHub](https://github.com/cresohq/cresoedit/issues).

### Highlights

- Agent chats can explain how CresoEdit works and set it up for you, showing every proposed settings change for your approval first (off by default).
- Agent chats can hand subtasks to other agents, such as a review to Codex, and each subagent shows as its own card with its status and steps.
- Add your own MCP servers for agent chats, and MCP tool calls now show which server and tool they called.
- Settings are reorganized and easier to search: filter by category, compare changes with the defaults, and press a shortcut to see what uses it.
- Undo Last Commit works after pushing, Creso Pilot keeps an issue's work when you stop it, and Claude chats get one clear permission control.

### Agents

- Ask an agent chat how something in CresoEdit works, or to set it up for you: "turn on a light theme", "install the Python extension", "add a snippet for tests", "create a routine that reviews yesterday's commits". With **Allow agents to propose changes to CresoEdit** turned on under **Settings → Agents** (off by default), the agent shows its changes in one dialog, with the current and new value of each. Only the changes you leave checked are applied. Remote access, Git identity, permissions, MCP servers, environment variables, secrets, and updates stay out of reach. Empty chats suggest a question to start with, and the setup wizard offers the new setting.
- Claude Code chats show one permission control instead of two dropdowns that both said "Auto". CresoEdit's approval menu now sets Claude's own mode: **Ask** makes Claude ask before edits and commands (before, Claude's own Auto mode could approve them silently), **Auto** uses Claude's Auto mode, and **Full Auto** bypasses permissions. **Plan** is a separate item in the same menu. Delegated Claude subagents and the Remote Companion's options sheet follow the same setting; raising it from the phone needs **Allow remote approvals** (Settings → Remote). Claude is put back into the named mode whenever it switches on its own, so a chat never runs with more permissions than the menu shows.
- An agent chat can now hand focused subtasks to other agents, for example a review to Codex or a quick search to a fast Claude model, to save time and tokens. Allow the agents under **Settings → Agents → Delegation** (provider, account profile, optional model, and role tags like `fast` or `review`, plus how many may run at once and a time limit), then turn on **Delegation** in a chat's header. The chat's agent gets the tools through CresoEdit's MCP server; each delegated run shows inline as a subagent block labeled with the agent that ran it, its tool calls, and its answer, and has its own Stop button. Subagents work in the same folder with the chat's approval mode, ask for permission in the chat, cannot delegate further, and stop when the chat's turn stops. Off by default.
- Agent chat messages now show the time they were sent next to the author: only the time for today, or **Yesterday** or the date for older messages, using the clock format from Settings. Turn it off under **Settings → Agents → Chat → Message times**. The Remote Companion shows the times too, with its own **Message Times** switch in its menu. Messages from chats saved before this update have no time.
- Subagents now stand out in the agent chat: each one gets its own card in the conversation with its role, task, status, number of tool calls, and latest step, instead of hiding inside the collapsed "N tool calls" group (which now only counts the ordinary tool calls). Expanding a card shows the subagent's prompt, its tool calls, and its answer. While subagents run, a strip above the message box lists them with what they are doing. The Remote Companion shows the same cards.
- MCP tool calls in the agent chat now show which server and tool they called, for example "GitHub · list issues", marked with a plug icon, instead of a raw name like `mcp__github__list_issues`. Expanding the call shows its arguments (as readable key: value lines or formatted JSON) and its result, or the error message when it failed. Works for Claude and Codex chats.
- Add your own MCP servers for agent chats under Settings → MCP Servers: a name, a command (like `npx @modelcontextprotocol/server-postgres`), arguments, and environment variables, for all projects or just one. Secret variables are stored outside `config.toml` and never shown in logs or chats. New chats get the enabled servers together with those from extensions; a server named like an extension's server replaces it.
- A Claude chat can switch between the account's sign-in and the API key stored in **Settings → Providers** from the account menu at the top of the chat, without changing the account's default for new chats. The chat keeps its conversation, shows "· API key" next to the account while it runs on the key, and uses the new choice from the next message on; other chats stay as they are. Without a stored key the menu shows "API key (none stored)" and it cannot be picked.
- **Settings → Providers** now shows clearly whether a Claude Code API key is stored: a green check with "API key saved", a neutral "No API key", or a warning when the saved key can't be read. With a key saved, the input says that pasting a new key replaces it and the button reads **Replace**; **Clear** is now **Remove key** and asks first, noting that chats set to "Use API key" fall back to the account login.
- Agent chats can now look up how CresoEdit works: the built-in `cresoedit` MCP server has two new read-only tools, `search_docs` and `get_doc`, that search and read CresoEdit's new user documentation (settings with their `config.toml` keys and defaults, keyboard shortcuts, agents, Creso Pilot, routines, extensions, Git, Local History, Remote Companion, SSH projects, speech input, and updates). Ask an agent "how do I turn on sticky scroll?" and it answers from the docs instead of guessing. The docs are built into the app and are also readable in `docs/user/` on GitHub. Like the other tools, they are available while **Settings → MCP Servers → Let agents see the editor and other agents** is on.
- When a chat continues in a new agent session (after switching the provider or account, or when the agent could not resume the earlier conversation), the new agent now also learns which files the chat already changed, with lines added and removed and the turn that changed them, so it builds on that work instead of redoing or undoing it. The list comes from Local History; changes no agent claimed show as "unknown source". Turn it off with **Tell the new agent which files were already changed** in Settings → Agents.
- The "Waiting for wake-up" banner in an agent chat now has a **Stop** button next to the wake-up time, also in the Remote Companion. It cancels the agent's scheduled wake-up: the banner goes away, the chat is idle again and its agent process is no longer kept running for the wake-up, and the agent learns with your next message that its wake-up was cancelled.
- Agent tools that CresoEdit downloads are now checked before they run. The Claude Code ACP adapter comes from a pinned `claude-agent-acp` release (0.118.1) whose SHA-256 is built into CresoEdit, and every npm package of the Pi adapter is checked against the registry's sha512 hash; a mismatch stops the install, deletes the download, and says why. Clicking **Install** for an agent CLI first shows what will happen and the exact command or download address, and only starts after you confirm. The Copilot installer now uses its full GitHub address instead of the `gh.io` short link.
- The install confirmation for the Copilot CLI is now titled "Install GitHub Copilot?" instead of "Install Copilot?".
- The "Wakes up at" time of a Claude chat now matches the time Claude names for its wake-up, instead of sometimes showing one minute earlier.
- A subagent you stop, with its own Stop button or by stopping the chat, now shows a neutral **Stopped** badge instead of **Failed**, on the desktop and in the Remote Companion. Subagents that fail or time out still show **Failed**.
- The expanded chat tab strip in the agent dock no longer puts one tab alone in the first row and the rest below at some panel widths: the active tab is now exactly as wide as the others, so switching chats never re-wraps the tabs or shifts them sideways.
- Switching to another project no longer ends an agent's running background tasks or its scheduled wake-up: the project stays reachable in the Remote Companion until that work is done or the wake-up has passed.
- An agent PR review in one project can no longer be posted to another project's pull request when both projects' chats happen to get the same internal id; Creso Pilot and routine runs in different projects no longer pick up each other's turn ends either.
- The language label and Copy button of code blocks in agent chats and Creso Pilot no longer cover the end of the first code line, at every interface zoom.

### Creso Pilot

- Creso Pilot deletes the issue branch on the remote after merging it into the base branch, so merged `pilot/…` branches no longer pile up. Turn it off with **Delete remote branch after merge** in the Pilot settings.
- Creso Pilot no longer loses work when you stop an issue: an issue whose agent already worked, also one waiting for a usage limit to reset, keeps its worktree, branch, and chat, and the next Play continues there, also after restarting CresoEdit. Before starting an issue, the Pilot checks for uncommitted changes or unpushed commits an earlier run left and continues on them instead of starting over.

### Git

- Right-clicking a changed file in the Git panel now offers **Copy Path**, **Copy Relative Path**, and **Reveal in Finder** (**Show in File Manager** on Linux), like the Explorer; with several files selected, the copy items copy one path per line. Editor tabs get **Reveal in Finder** next to their copy items.
- Git error dialogs now have a **Copy** button that copies the whole error, including the command output, and an **Ask Agent** button that opens a new agent chat with the error attached, ready for you to add a note and send.
- **Undo Last Commit** in the Git panel now also works after the commit was pushed, like in VS Code and Cursor. A dialog warns first that the commit stays on the remote and that pushing again then needs a force push (Push menu → Force Push); after you confirm, the commit is removed locally, its changes are staged again, and its message is back in the commit box. Undoing the repository's first commit shows a clear message instead of a raw Git error.
- Staging and unstaging in the Git panel no longer waits several seconds behind an automatic fetch, and staged rows no longer jump back to Changes and return a moment later. Staging or unstaging many files at once now takes a single Git call.
- The Git panel's overflow menu only offers a force push when **Allow Force Push** is checked in its settings section (off by default, `git.allow_force_push`). The item now names what it runs: **Push (Force with Lease)**, or **Push (Force)** when `git.use_force_push_with_lease` is off, and a plain force push asks for confirmation first.
- The Git panel's **More Actions** (`···`) menu opens at the top again, with Sync and Pull in view, instead of jumping down to an enabled setting such as Inline Git Blame.
- Clicking Commit in the Git panel now disables the button and shows a spinner right away, also while the commit waits for another Git job ("Waiting to commit…"). Clicking again or using another commit action for the same repository no longer queues a second commit, and Commit & Push or Commit & Sync runs the push or sync only once. A failed commit keeps your message so you can try again.
- Turning on inline Git blame in Settings or in another window now shows blame in tabs that are already open, without reopening them.

### Remote Companion

- In the Remote Companion, tapping an image in a chat opens it full screen on a dark background: pinch to zoom, swipe or use the arrows to go through the other images of the same message, and close it with the ✕ button, a tap on the background, or Escape. The chat stays where it was.
- With several CresoEdit windows open and the Remote Companion on, one of them serves it and the others show **Served by another CresoEdit window** in Settings → Remote instead of a port-in-use error. When the serving one quits, crashes, or turns Remote off, another takes over within about a second and the phone reconnects on its own, without pressing Retry. When a program other than CresoEdit holds the port, CresoEdit now tries again every 5 minutes while Remote is on.
- On Linux, Settings → Remote no longer hides the firewalld hint when the Remote Companion port appears in the zone file only inside an XML comment or a rich rule; only an active port entry of the zone counts as open.
- **Copy** on a code block in the Remote Companion now copies the code on the phone also when the Companion is opened over plain `http://` (local Wi-Fi or a Tailscale IP) instead of showing **Failed**.
- The Remote Companion no longer reports "Agent finished turn" while the agent still has background tasks running or a wake-up pending.

### Editor

- Autosave can now wait for a one-second pause or for the editor to lose focus. Immediate saving remains the default.
- Scrolling in the Hex Editor is much faster: a screen of rows now loads about ten times faster, also in files of many gigabytes. Extensions that answer with `Reply::encode` get the same speedup for large answers.
- Typing an `@symbol` filter in Quick Open no longer stutters in large files: it reuses the symbols the editor already found in the background (the same list the Outline shows) instead of reading the whole file again on every keystroke.
- Format Document on a file whose language extension is not installed now says to install it from **Extensions → Languages** (instead of a Settings → Languages page that does not exist), with a **Show in Extensions** link that opens the Extensions panel at that language. The format-on-save note uses the same wording.
- Opening or restoring a zero-filled or sparse binary file (for example one made with `truncate -s 16M big.bin`) no longer fills up memory and freezes the editor. Files that are mostly null bytes now count as binary and open in the Hex Editor, or show the usual note for files CresoEdit cannot open, instead of loading as text. Large files that start with zeros are recognized from their first few kilobytes. Text with an occasional null byte, UTF-16, and an encoding picked in the status bar still open as text.
- With soft wrap on, the color swatch in front of a color that starts a wrapped row is now a normal small square next to the color, instead of a large block stretched over two rows at the left edge.
- Deleting a file or folder in the Explorer no longer drops unsaved edits in open tabs under it. A dialog now lists those files and offers **Save & Delete** (Undo then brings the edits back), **Discard & Delete**, or **Cancel**, also when delete confirmations are turned off. A tab you keep typing in while the delete runs stays open with its unsaved text instead of closing.
- **Save As** on an open image (PNG, JPEG, and other raster formats), video, or PDF shown without an extension now saves an exact copy of the file under the chosen name. Before, it did nothing, and in older versions it could replace the image with an empty file. Choosing the original file itself leaves it unchanged, and an image tab can never write its empty text over a file anymore.
- **Cancel** in the dialog that installs a missing formatter now really stops a running install: the installer and the processes it started are stopped, the button shows "Cancelling…" until they have exited, and the dialog then closes with "Cancelled the … install". Escape or a click outside the dialog during the install does the same. Before, the install kept running in the background and the next install could report the installer as busy.

### Settings

- Settings groups related pages and separates **Providers**, **Agents**, and **MCP Servers**. Expand a provider to manage accounts and updates. Find Git profiles under **Git & GitHub** and status bar items under **Appearance**.
- Under **Keyboard Shortcuts**, choose **Record keys** and press a shortcut to see what uses it, including shortcuts like Copy and Paste. Press Esc to return without changing any bindings.
- Filter settings by category without losing your search, or choose **Modified** to compare common preferences with their defaults and reset them individually.
- Choose a shell, font size, and scrollback limit under **Terminal**. Under **Editor**, choose tabs or spaces for files without a project indentation rule.
- Edits to `config.toml` made with another program while CresoEdit runs now take effect in every window within about a second, and CresoEdit no longer writes the old values back when you change a setting or quit.
- Switching the keymap preset between Default and Emacs now updates the shortcut hints right away, for example the hint line in an empty editor and "Press … to show or hide the sidebar" in Settings, instead of still showing the keys of the previous preset.
- On Linux with the macOS-style Super shortcuts, a cursor key such as **Alt+Left** (Move to Previous Word) that you removed and then reset in the keyboard shortcuts settings works again right away, instead of only after a restart.
- Switches that are turned off now show their track and thumb in every theme, instead of almost disappearing into the background, for example **Use API key** on the Claude Code account rows in **Settings → Providers** or **Delete remote branch after merge** in the Creso Pilot settings.

### General

- Every release download is now built and uploaded by GitHub Actions with a build attestation, so you can check where a file came from with `gh attestation verify <file> --repo cresohq/cresoedit`. Releases also list each download only once, with its version in the name: links to `…/releases/latest/download/CresoEdit-x86_64.AppImage` and the other names without a version no longer work for new releases.
- Startup no longer checks the disk for downloaded Whisper models. CresoEdit looks them up in the background the first time you open Settings, click the dictation button, or open the Whisper model menu.
- The dependency notices in the Linux packages (`Third-Party-Notices/Cargo.txt`) no longer call themselves macOS notices.
- `cresoedit --help` (`-h`) and `cresoedit --version` (`-V`) now print the usage or the version and exit instead of starting the editor. An unknown option prints a short error with a hint to `--help` and exits without opening a window; files and folders still open as before.
- On macOS, the installed `cresoedit` command now prints the answer to `--help`, `--version`, and unknown options in the Terminal too, instead of bringing up the app. Choose **CresoEdit → Install "cresoedit" Command…** once to update a command installed before.
- On Linux, picking an app icon no longer replaces a `cresoedit.desktop` in `~/.local/share/applications` that CresoEdit cannot read (for example one with invalid characters, or a symlink to a missing file); that file and its target stay as they are.
- On Linux, picking several app icons in quick succession now always leaves the last pick in the launcher and taskbar, instead of sometimes keeping an earlier one or an icon file that no longer exists.

## 3.5.0

### Highlights

- Creso Pilot works on up to four issues in parallel, with provider priorities, project templates, and checks that take turns so builds do not overload the computer.
- Run Codex, OpenCode, and Claude Code chats on local Ollama models (off by default, under Settings → Agents → Local models).
- Click a context chip in the agent chat to preview the pasted text, selection, or image it contains.
- The terminal draws Chinese, Japanese, Korean text and emoji two cells wide, so the cursor, selections, and links line up again.
- Quitting always keeps your latest tabs, windows, and settings, and Settings → Remote no longer freezes on unreachable project folders.

### Features

- Pilot settings now use five tabs with a shared Save button. Each provider has its own card with separate priority controls and labeled fields that wrap on narrow screens.
- Creso Pilot can work on up to four issues at the same time: set **Parallel issues** in the Pilot settings (default 1). Each running issue shows its own card with a **Stop** button, also in the Remote Companion. Runs merge one after another, and a run whose merge conflicts with work merged in the meantime resolves it in its own chat before it gives up.
- Parallel Pilot runs no longer overload the computer with builds and tests at the same time, which made tests with time limits fail: with **Checks one at a time** (on by default in the Pilot settings), each run's agent checks through `CRESO_PILOT_GATE`, which waits until no other run on the computer is checking. Agents still work side by side; only their checks take turns.
- Pilot providers have a **Priority**: providers with the same number share the work, a higher number is only used once the lower ones hit their usage limit. A limit one run hits now counts for every run of the project. Existing provider lists keep their order.
- Pilot **Templates** set the environment for a kind of project: the Rust template gives every parallel run its own Cargo build folder, so runs do not wait for each other's builds. The template is chosen from the project folder the first time, you can save your own templates for all projects, and untouched settings follow template updates. `{slot}` and `CRESO_PILOT_SLOT` are available in the environment variables.
- Click a context chip in the agent chat (a long paste, an editor or terminal selection, or an image) to see what it contains: a read-only preview with its source, line count, the full text, and a Copy button, in the composer, in queued messages, and in sent messages.
- Run Codex, OpenCode, and Claude Code chats on local models from Ollama: turn on **Ollama** under Settings → Agents → Local models (off by default, host editable), then pick the new **Ollama** account in a chat. Its model picker lists the models installed in Ollama, it shows no cloud usage limits, and it tells you when Ollama is not running or has no models. Your agents' own configuration files stay untouched.

### Fixes

- Rewinding a Codex chat no longer leaves it locked when you close the window or switch it to another project before the rewind finishes and the chat stays open in another window: it can send and be archived again. A finished rewind still trims the right chat, and an edited prompt is sent (or kept in the chat if it cannot be sent).
- An image pasted into an agent chat still arrives, and Send turns back on, when you switch the window to another project or close it while the image is loading and the chat stays open in another window. Images pasted at the same time in two windows no longer get in each other's way.
- Markdown links to addresses such as `https://www.example.com` stay clickable in agent chats.
- Narrow Markdown table columns, such as issue numbers like **#157** or short numbers and headers in the agent chat, stay on one line instead of breaking mid-number, also at zoom levels other than 100%.
- The terminal draws wide characters such as Chinese, Japanese, or Korean text and emoji two cells wide, so the text after them, the cursor, selections, clickable links, and Find highlights line up with the characters again.
- AI commit messages and inline edits never run a tool, even when the agent offers no way to decline it: instead of approving it in the background or waiting on a hidden approval prompt, the request stops and shows an error.
- A chat search that is open while you switch to another project now finds that project's saved chats once they have loaded, instead of showing no results until you change the search. It never shows results from the project you left.
- An open chat search updates when you restore, archive, or delete a chat it lists: a restored chat no longer shows as **Archived** until you clear the search, and a deleted one leaves the results.
- The context chip preview shows its text in full at larger interface zoom instead of cutting off the bottom of each line.
- The "ready" hint of an empty agent chat no longer draws over an error message below it when the chat panel is short.
- Edit with Agent keeps its instruction field usable in a narrow editor: Accept and Reject are compact buttons, and the line below names their keys.
- After Duplicate, Paste, or New File from a context menu, the Explorer no longer highlights a row that moved under the pointer as if it were selected.
- A chat switched from an Ollama account back to a regular account starts on your preferred model and reasoning effort again, and a chat whose Ollama account is gone after turning Ollama off moves to the regular account instead of getting stuck.
- Quitting always keeps your latest open tabs, windows, projects, settings, and agent profiles: an earlier save still running in the background can no longer finish last and bring back an older state on the next start.
- When Duplicate or dropping files into the Explorer fails partway, the copies made before the error now show up in the tree and Undo removes them, instead of undoing an unrelated earlier action. A copy that failed halfway is no longer left behind.
- Settings → Remote no longer freezes the window while it checks saved project folders, for example on a disconnected network drive: the folders are checked in the background and **Add Saved Project** fills in once the check is done.

## 3.4.0

### Highlights

- Confirmations and notices open as themed in-app dialogs instead of system alerts.
- Remote Companion chats can attach or paste images from your phone.
- Closing a window, quitting, or switching projects asks before discarding unsaved PDF and extension-document edits.
- Failed Git operations show only in the Git error dialog; Explorer Undo is safer with unrestorable files.
- Undoing an agent turn with conflicts opens a scrollable modal with Local History per file.

### Fixes

- Undoing the creation of a file or folder in the Explorer no longer deletes it when its contents cannot be kept for Redo (larger than 16 MiB or an unsupported file type). The Explorer shows why and keeps the step, so you can try Undo again. In remote projects, Undo of a creation says it cannot be undone and leaves the files in place.
- The Explorer stays responsive with very large selections and while the inline New File, New Folder, or Rename field is open in big folders.
- Failed Git operations show their error only in the Git error dialog. The Git panel no longer keeps a cut-off red message under the branch, the status bar no longer keeps a stale "Pushing…" or a truncated error, and Git operations that cannot start (for example because of unsaved files) now open the dialog too.
- Run Task waits for the current task list and blocks stale commands after a load error. Rapid edits and deletions now survive reopening the picker.
- Pull Requests follows project switches and keeps drafts and action results separate for each pull request. Finishing a fix preserves other active worktrees.
- Unstaging a rename restores both paths in the index and keeps your working files intact.
- Failed Claude and Pi adapter updates preserve the previous installation. Quota refresh can time out even when a helper leaves its output open.
- Launch errors appear in the newly focused window, including when no window was open.
- Shortcut recording captures keys already assigned to commands and shows conflicts without running the commands.
- Pilot keeps older failures available for retry, preserves revoked full-auto consent when saving settings, and protects existing worktrees and branches when setup fails.
- Scheduled messages stay active when another chat opens. Archiving and cancellation now survive recovery, and invalid send times leave pending plans intact.
- Project Replace All respects project boundaries, filters, and ignore rules in open tabs.
- Grabbing the minimap near the end of a file no longer jumps upward. Syntax colors update across blank lines after multiline edits.
- Retrying a failed transcription model removal now repeats the removal.
- Closing a window, quitting, or switching projects asks whether to save or discard unsaved PDF and extension-document edits instead of silently losing them.
- Saving an open image or video after renaming it in the Explorer (for example to `.txt`) no longer empties the file.
- Renaming or moving an open PDF in the Explorer keeps its unsaved edits and conflict protection, and reloading it after a change on disk no longer fails.
- PDF Viewer: Highlight reports an error instead of silently leaving out a page whose text cannot be read.

### Agents

- Remote Companion: attach or paste images in a chat from your phone. Large photos are scaled down automatically, and images show as thumbnails in the chat timeline.
- Improved: When undoing an agent turn's file changes hits conflicts, CresoEdit now shows a scrollable modal with an **Open Local History** action on each skipped file and returns to the modal after closing or restoring so you can step through multiple conflicted files without losing the list.
- Improved: Creso Pilot runs the project's full checks once, after its own review.
- Fixed: Continue after usage limit now recognizes Google Antigravity individual-quota notices with leading warning markers and compact countdowns (such as `5h31m51s`).
- Fixed: Quoting or discussing a usage-limit notice in an ordinary completed agent reply no longer triggers automatic continue, and malformed signed timezone offsets no longer overflow the reset-time parser.

### Git

- Fixed: Staging, unstaging, and discarding single hunks now works for filenames containing tabs or control characters.

### General

- Confirmations and notices (clearing or restoring Local History, undoing an agent turn, rewinding a chat, dropping a stash, overwriting a read-only file, reopening with another encoding, trusting, updating, or removing extensions, switching to a production environment) and the agent "Run in" picker now open as themed dialogs inside the window instead of system alerts. They stack above open modals like Settings and close with Esc.
- Fixed: Opening a folder in External Terminal on macOS now reaps the `open` process and reports an error when launching Terminal fails.
- Fixed: Rejecting an invalid Remote Companion public URL no longer keeps a pending port change in memory.
- Fixed: Completing a save on one tab no longer dismisses the unsaved-changes close prompt for another dirty tab.
- Fixed: Quick Open now jumps to `:line` and `:line:column` coordinates when selecting an open standalone tab without a project tree.
- Fixed: Remote Companion planned messages now schedule at the right local time across daylight-saving clock changes instead of jumping a day late or shifting tomorrow's hour.
- Fixed: Remote Companion code blocks now follow the selected theme and stay readable in light themes.
- Fixed: On macOS, typing characters such as `@`, `[`, and `|` with Option in the terminal no longer sends an extra Escape.

## 3.3.0

### Highlights

- Agent chats can use the new built-in, read-only CresoEdit MCP server to see other agents working in the same repository, the open editor, and current diagnostics, without approval prompts.
- Updated to GPUI Kit 1.0 and GPUI Fast 0.1.23, with incremental Tree-sitter syntax highlighting.
- Restored chats show the model selector right away, and picking a model no longer starts the agent CLI upfront.
- Many fixes for Git diffs and the Git queue, autosave, backup restore, Explorer deletes, and terminal restart and control keys.

### Agents

- New: Built-in read-only CresoEdit MCP server (`Settings → Agents`, on by default and configurable in the onboarding Agents step) so agent chats can inspect other active agents in the same repository (including worktrees and Creso Pilot runs), the open editor state, and current diagnostics without approval prompts.
- Fixed: Restored chats in newly opened windows (and chats after switching providers) now show the model selector right away instead of only the approval mode until the first message is sent, and picking a model or thinking level works without starting the agent CLI upfront.

### Git

- Fixed: Switching projects while a Git operation is running no longer lets the old operation clear the new project's Git queue slot or cancel button.
- Fixed: Opening a different Git diff, closing the diff view, or opening a file now drops slower earlier diff results instead of letting them replace the current view.
- Fixed: Pressing the Git panel shortcut while the sidebar is hidden and Git was the last active tab now opens the Git panel instead of switching to Files.

### General

- Changed: Updated the UI toolkit to GPUI Kit 1.0 and GPUI Fast 0.1.23, picking up upstream rendering, editor, and incremental Tree-sitter syntax highlighting improvements.
- Fixed: Toggling LF/CRLF line endings from the status bar now saves immediately when autosave is on and schedules a backup when autosave is off.
- Fixed: Restoring a session whose project folder no longer exists now clears the stale project state, shows the Projects list, and reports the missing folder.
- Fixed: Restoring an unsaved backup into an already open, unedited tab now keeps the tab's document ID so saving, closing, and dirty state continue to work.
- Fixed: Deleting multiple Explorer items when one item fails now still records Undo, closes tabs, and refreshes the tree for the items that were deleted before showing the error.
- Fixed: Pressing Enter in the only exited terminal tab now restarts the shell in place instead of hiding the terminal panel.
- Fixed: Terminal control shortcuts now send the expected control codes (`Ctrl+Space` / `Ctrl+@` send NUL, `Ctrl+^` sends `0x1e`, `Ctrl+_` / `Ctrl+/` send `0x1f`, and `Ctrl+Alt+<key>` sends ESC plus the control byte).

## 3.2.0

### Highlights

- Extensions can add color themes (`kind = "theme"`) that appear alongside the built-in themes in the theme picker.
- Extensions can add native sidebar panels with searchable lists, detail tables, forms, and actions that open project files or switch custom editor tabs.
- Extension API v1 and session protocol v1 are now stable with N-1 compatibility, rate and size limits to keep CresoEdit responsive, and faster retained rendering for extension panels and grids.
- Git pull no longer fails on tag conflicts, and installing the `cresoedit` Terminal command no longer asks for your password when it is already up to date.

### Extension API

- New: Extensions can add their own sidebar panels with a searchable list, a detail section and a form, for example a database browser or a task board. The panel appears next to the other sidebar buttons and does nothing while it is closed.
- New: Extension panels can open project files, switch an open tab of their own custom editor (for example to another table), and show query results as a table or monospace text in the detail section. The Data Browser example has a Query panel that does all three.
- New: Extension packages can add color themes. A theme package (`kind = "theme"`) holds theme JSON files in the format of the built-in themes and no code. Its themes appear in the theme picker next to the built-in ones, marked **Extension**, and disappear again when you disable or remove the package; a selected theme then falls back to the default. See [Color themes](docs/extension-api.md#color-themes).
- New: Extension API v1 and session protocol v1 are now stable: breaking changes keep a compatibility adapter for the previous version (N-1) so installed extensions keep working across CresoEdit updates. See [Compatibility](docs/extension-api.md#compatibility).
- New: Extensions with views, editors or language tools keep working when CresoEdit moves to a newer session protocol version, as long as the version is still supported.
- New: Extension commands can be limited to their context menus (no more "Choose a file…" errors from the command palette), can name several file types in one condition (`when_any`), and can ask for the path of the focused file. Existing extensions see no change.
- New: A package with commands, editors and views can now be one executable. `extension::run_or_serve` handles both ways CresoEdit starts it.
- Changed: The extension template and docs now agree: the template depends on the SDK through a git tag and packages with a downloadable script (no checkout of CresoEdit needed), the docs say which features are newer than the latest release, the command label prefix, and the unit of column widths, and a check keeps the template building.

### Extensions

- Changed: A misbehaving extension can no longer slow down CresoEdit. Refresh requests (20 per second), dialogs and progress updates (50 per second) and replies above 2 MiB are limited, with a note in **Show Log** at most once a minute. An extension that keeps flooding for 10 seconds, sends a reply above 4 MiB or stops reading messages is stopped, and its tabs tell you why. See [the session protocol](docs/extension-api.md#session-protocol-v1-foundation).
- Faster typing and table edits with extensions: a changed extension status label redraws only the status bar, and editing cells leaves unrelated sidebar and agent views cached.
- Faster extension panel scrolling: scrolling or picking rows in an extension sidebar panel redraws only the panel itself instead of the whole workspace.

### Git

- Fixed: Pulling no longer fails with a "Tag Conflict" error when a local tag differs from the remote one. Pull now retries without `--tags`, and fetching tags on pull is off by default.

### General

- Fixed: Installing the "cresoedit" Terminal command no longer asks for your password when it is already up to date.

## 3.1.0

### Highlights

- Rust extensions can now provide Go to Definition, Find References, Rename Symbol, editor decorations, completions, formatting and live linting.
- Extensions can add their own tools to agent chats through MCP servers, and Codex chats ask for approval before calling them.
- The first-run setup wizard lets you pick several coding agents, install missing agent CLIs and confirm your Git identity.
- Claude Code can run on an API key stored in **Settings → Agents**, and Cursor chats get a **Trust Workspace** button.
- Creso Tables edits full cells up to 1 MiB, and the app is about 25 MB smaller after removing Read Aloud.

### Extension API

- New: Rust extensions can offer **Go to Definition**, **Find References** and **Rename Symbol**, for example as a bridge to a language server. F12 and ⌘-click (Ctrl-click) ask the extension first and fall back to CresoEdit's own symbol index when it has no answer within 1.5 s. **Find References** (⇧F12 / Shift+F12, editor context menu, command palette) lists the results by file with a preview of each line. **Rename Symbol** (F2) shows every file and change before it applies them: open files change as one undo step each and nothing is saved for you, and files that changed in the meantime are left alone with a message. See [Language tools](docs/extension-api.md#language-tools); the TODO Lint example renames words.

- New: Rust extensions can decorate the editor with gutter icons, background highlights, underlines and short inline hints, for example test coverage, TODO markers or type hints. Hints sit between the characters without becoming part of the text: the cursor, selections and copied text skip them. Clicking an icon or hint can run one of the extension's commands. Turn single sets off in the status bar's context menu, or all of them under **Settings → Editor → Extension decorations**. See [Language tools](docs/extension-api.md#language-tools) and the TODO Lint example.

- New: Extensions can give agent chats their own tools through MCP servers. Turn each one on under **Settings → Extensions** (all are off until you do); from then on, new chats of every agent get its tools, without setting up each agent's CLI by hand. The chat names the MCP servers it started with, and running chats say when the servers changed so you know new chats will use the new ones. Disabling or removing the extension takes its servers out of new chats. Extension authors declare `[[mcp_servers]]`, with values from their settings and secrets; see [MCP servers](docs/extension-api.md#mcp-servers) and the Word Tools example.

- New: Rust extensions can open files on a canvas instead of a grid, for viewers and editors of images, diagrams or rendered previews. The extension draws only the visible part in tiles; CresoEdit scrolls, zooms (pinch, ⌘+ / ⌘−, ⌘0, or the **−**, **%**, **+**, **Fit Width** and **Fit Page** buttons in the tab's status line) and shows a placeholder until a tile arrives, so scrolling never waits for the extension. Selections and handles the extension draws follow the mouse at once, and saving works as in other extension editors. See [Canvas editors](docs/extension-api.md#canvas-editors) and the PPM Viewer example. For extension authors: `Layout` has a new `canvas` field and `Input` a new `Pointer` variant, so add `canvas: None` or `..Layout::default()` and a `_` arm when you update the SDK.

- New: Rust extensions can offer completions and format files. Their suggestions appear in the completion popup below CresoEdit's own (also after characters such as `.` when the extension asks for them), and the popup never waits more than 300 ms for them. **Format Document** and **Format on save** use an extension formatter for languages without a built-in one, or when you pick it under **Settings → Editor → Formatters**, and the result undoes as one step. See [Language tools](docs/extension-api.md#language-tools); the TODO Lint example shows both.

- New: Rust extensions can check your files as you type, like a linter or spell checker. Their problems show as wavy underlines and gutter marks, their messages on hover, and in **Problems: Show** from the command palette for all open files. Quick fixes appear in the editor context menu and on ⌘. / Ctrl+., and undo as one step. Turn it off under **Settings → Editor → Extension language tools**. See [Language tools](docs/extension-api.md#language-tools) and the TODO Lint example.

- New: Building an extension is easier. Start from the template in `crates/creso-extension-api/template` (a Cargo project with a GitHub workflow that builds macOS and Linux packages and attaches them to a release). **Extensions → Load Extension Folder…** runs an extension straight from its folder, marked **Development**, with a **Reload** button after each `cargo build`; CresoEdit remembers the folder until you remove it. Every native extension has **··· → Show Log** with what it wrote to stderr and its recent errors, crashes and timeouts (kept in memory only), and a broken `extension.toml` now names the field, for example `` commands[2].keybinding: unknown key `cmdd` ``. See [Build your first extension](docs/extension-api.md#build-your-first-extension).

- New: Rust extensions can show native dialogs: a filterable pick list (one or several items), a form with text, number, checkbox and choice fields, and notifications with up to three buttons. Session extensions can also show the progress of a running request in the status bar, with a button to cancel it. A window shows one extension dialog at a time; Escape or a click outside cancels it. See [Build an extension](docs/extension-api.md#dialogs). For extension authors: `Event` has a new `Answer` variant, so handle it or add a `_` arm when you update the SDK.

- New: Rust extension commands can appear in the Explorer, tab and editor context menus, only where they apply (for example only for Markdown files or when text is selected), and can have keyboard shortcuts. Change or remove them under **Settings → Keybindings**. They never take a key from a built-in or your own shortcut; such conflicts are listed there instead. See [Build an extension](docs/extension-api.md#menus-conditions-and-shortcuts). For extension authors: `Event::Command` has a new `target` field, so match it with `..` when you update the SDK.

- New: Rust extensions can declare settings, including secrets such as API tokens. Change them under **Settings → Extensions**, globally or as an override for the open project. Secrets are stored in a file only you can read and are never shown again. Removing an extension asks first and deletes its settings too. See [Build an extension](docs/extension-api.md#settings).

- New: Rust extensions with a document sidebar can ask for a token or password (`credential_help`). CresoEdit stores it and sends it only to that sidebar. See [Build an extension](docs/extension-api.md#virtual-documents).

- Changed: Extensions built for an older version of the extension API keep working after CresoEdit updates the API, so authors no longer have to republish for every API change. An extension that cannot run now says why in **Extensions**: **Needs a newer CresoEdit.** or **Built for an API this CresoEdit no longer supports.** See [Compatibility](docs/extension-api.md#compatibility).

- Fixed: **Problems: Show** is now in the command palette, as the docs say.

- Fixed: The last row of the Find References list (Shift+F12) is no longer cut off at the bottom.

- Fixed: In extension forms, Enter on a checkbox now submits the form, as the header says, instead of only toggling it.

### Extensions

- New: When an editor update leaves extensions unable to run, CresoEdit offers to update them together after you review their permissions.

- New: Creso Tables edits full cells up to 1 MiB. Press Shift+Enter to insert a line break in a CSV or Excel cell.

- New: **Extensions** shows what an extension can do before you install it: which programs it starts, whether it uses the network, files besides the opened document, or stored secrets, and which commands, views, editors and document search it adds. The trust dialog of **Install Trusted Native ZIP…**, **Install from URL…** and catalog installs lists it with a note that native extensions are not sandboxed, and **Details** in the list shows the same. An update that can do more than the installed version asks again and marks the new items. Extension authors declare this in a new `[capabilities]` table; see [Capabilities](docs/extension-api.md#capabilities).

- New: Community extensions can join the online catalog. Authors open a pull request on [cresoedit-addons](https://github.com/cresohq/cresoedit-addons) that pins a commit of their repository; after review, CresoEdit's CI builds and signs it for macOS and Linux. In **Extensions**, these extensions are marked **Community**, name their author, and have a **Source** link to the exact code the package was built from. See [Publish your extension](docs/extension-api.md#publish-your-extension).

- New: **Extensions → Install from URL…** installs an extension from a GitHub release: paste the release page (CresoEdit picks the package for your machine) or the link of one ZIP. CresoEdit asks before installing it, now also for **Install Trusted Native ZIP…**, and shows its name, version and where it comes from. **··· → Check for Updates** looks for a newer release in the same repository.

- Changed: **Image Editor** 2.0.0 is a regular Rust extension with its own tab. Open an image and choose **Edit in Image Editor** in the viewer's toolbar (or **Open With → Image Editor**): crop with handles, rotate, flip, draw arrows, rectangles and circles, and **Resize & Compress…**, all with undo and redo. ⌘S saves the image in place and **Save As…** writes a copy; both keep the color profile, and copies get normal file permissions. Refreshing extensions no longer touches unsaved edits, and with **Recover unsaved edits** on they also survive an update or crash. Update it under **Extensions**; the old 1.0.0 package is shown as replaced by a newer version, and CresoEdit no longer has image editing built in. For extension authors: an editor can show a dialog for one document with `Context::show_for` and gets the answer as the new `Input::Answer`, so add a `_` arm when you update the SDK.

- Changed: **PDF Viewer 2.0** runs on the general extension API as a canvas editor. PDFs open, scroll, zoom (now also **Fit Page**), search, select and copy text, highlight, rotate, move and delete pages, and save as before; selections and search matches follow the mouse at once, every edit can be undone even after saving, and with **Recover unsaved edits** on, unsaved edits come back after a crash. The **Pages** thumbnail panel is gone: the page tools act on the page in view or the pages you ⌘-click (Ctrl-click), and **Go to Page** (⌘G) replaces the page field. In every canvas editor, the arrow keys, Page Up/Down and Home/End (⌘↑/⌘↓) now scroll. PDF Viewer 1.0 shows **Update required**; open PDF tabs stay in the session and open again once you update it. Without the extension, opening a PDF shows a hint in the status bar that leads to the PDF Viewer (PDFs no longer fall back to the Hex Editor). For extension authors: canvas effects can scroll a region into view (`canvas.reveal`), every input carries the page in view (`view_page`), and `MAX_CLIPBOARD` names the clipboard limit; add `reveal: None` (or `..Default::default()`) and `view_page: None` when you update the SDK.

- Changed: **Color Picker** 2.0.0 is a regular Rust extension and works as before: swatches next to color literals, the color under the cursor in the status bar, and the picker that writes the new color in the literal's own notation. **Settings → Editor → Color picker file extensions** still decides which files get swatches; the swatches now also follow **Settings → Editor → Extension language tools**, and untitled files no longer get them. On macOS the bundled copy takes the place of an installed 1.1.0; elsewhere 1.1.0 no longer runs, so install 2.0.0 under **Extensions**. Rust extensions can report colors the same way (`colors = true`); see [Language tools](docs/extension-api.md#language-tools).

- Changed: **Joplin** 2.0.0 is a regular Rust extension and works as before: browse notebooks, search, open, edit and save notes from the sidebar. The token you entered for the old version keeps working. Update it under **Extensions**; the old 1.0.0 package is shown as replaced by a newer version.

- Fixed: In the extension update notice on macOS, **Update all** is now the default button instead of **Later**.

- Fixed: PDF Viewer 2.0.1 keeps selections and Find matches visible as you scroll. You can also drag the vertical scrollbar in canvas editors.

- Fixed: Copying a large PDF now keeps text in page order up to the 8 MiB clipboard limit and gives the viewer more time to finish.

- Fixed: Large table changes now apply in one undo step even when they exceed 4 MiB.

- Fixed: Returning from **Edit as Text** restores the table filter, column group, selection and scroll position when the rows still match.

- Fixed: Refreshing, installing or turning extensions on and off no longer throws away unsaved marks, selections or resize settings in the image editor. When the image tool you are using was updated, turned off or removed, CresoEdit asks before discarding your edits, and you can keep them to save a copy with the previous version.

- Fixed: Installing a language and refreshing the Extensions store at the same time can no longer make CresoEdit forget that it already saw a newer add-on catalog, so an outdated catalog stays refused.

- Fixed: Closing an extension or its tab now also ends the helper programs it started, such as `gh` or `ssh` for GitHub Stars. Before, they could keep running until they finished on their own.

### Agents

- New: Claude Code can run on an Anthropic API key you store in **Settings → Agents**, so you no longer have to export `ANTHROPIC_API_KEY` before starting CresoEdit. Set or clear the key on the Claude Code card and turn on **Use API key** for an account. Chats on that account show "API key" instead of a plan and skip the subscription usage check, and a rejected key gets a clear message in the chat. The key lives in CresoEdit's private credential folder, never in a config file, and is not sent to SSH hosts.

- New: Extensions can offer isolated execution targets for new agent chats. Review the changes before applying them or creating a branch. See [Execution targets](docs/extension-api.md#execution-targets).

- Fixed: MCP tools from extensions (for example Word Tools) now work in Codex chats. Codex's request to call an MCP tool shows the usual approval prompt and the call runs after you allow it; declining ends it with a clear result. Other requests from Codex that CresoEdit does not handle now appear in the chat with their method name.

- Fixed: Cursor chats that fail with "Workspace Trust Required" (newer Cursor CLI versions refuse folders they were never told to trust) now show a **Trust Workspace** button. It trusts the folder for the Cursor CLI, and your next message connects.

- Removed: Read Aloud in desktop and Remote Companion chats. Dropping the voice engine cuts about 25 MB from the app. Whisper and macOS dictation are unchanged.

### Editor

- Fixed: Editing or deleting a selection in a syntax-highlighted file (such as XML/XLF) could crash or freeze CresoEdit if a previous quick highlight parse had timed out.

### Git

- Fixed: In the Git panel, **+** beside **Changes** or **Untracked** now stages only files in that group. **Stage All Changes** still stages both groups.

### Terminal

- Fixed: Interactive prompts in the built-in terminal, such as `gh secret set`, no longer hang. The terminal now answers when a program asks for the cursor position or the terminal's status, so typing, pasting and Enter reach the prompt.

### Setup wizard

- New: The first-run setup wizard now lets you pick your default coding agent and install missing agent CLIs, confirm your Git commit identity or create a CresoEdit Git profile, choose optional official extensions to install in the background, and jump straight to Remote Companion, Creso Pilot, Local History, or Settings from the final step. Existing users can re-run the wizard anytime via **Help → Run Setup Again** or the command palette without removing installed extensions or saved profiles.

- Changed: The setup wizard's Agents step now lets you select several coding agents instead of one default. Only the selected agents are enabled, selected agents point to **Settings → Agents** for logging in, and the step notes that you can change the selection there anytime.

## 3.0.0

### Note from the maintainer

Huge thanks for all the love and stars lately — welcome to every new user trying out CresoEdit!

### Extension API

- New: A single trusted Rust extension can now add commands, clickable status bar buttons and a searchable document sidebar. The editor starts its executable only when you use it. See [Build an extension](docs/extension-api.md) for a working example.

- New: Rust extensions can add live status bar items and sidebar trees that update when you switch projects or save files, for local and SSH projects. The extension runs only while one of its items or trees is visible and stops when you hide them. [Build an extension](docs/extension-api.md#views) includes a Project Statistics example. Right-click the status bar to hide an extension's item for the current project. Installing, disabling or removing an extension now takes effect in every open window.

- New: Rust extensions can open files in their own editor tabs. CresoEdit draws a fast grid that the extension fills, and the extension keeps the file, the edits and undo. Typing, selecting, copy and paste, undo, Save, Save As and reloading after outside changes work as in other tabs, even for files with millions of rows. Matching files open in the extension's editor, and **Open With** in the Explorer and tab context menus switches between it and the text editor. The extension runs only while one of its tabs is open. Toolbar buttons can open a search or go-to field (⌘F and ⌘G work too), and an extension can move its own cursor and draw selections that run across rows. [Build an extension](docs/extension-api.md#custom-editors) includes an Env Editor example for `.env` files.

I will put more work into it over the next few releases so you can build even richer extensions.

### Editor

- New: Turn on **Settings → Editor → Extension editors → Recover unsaved edits** to restore confirmed changes in Hex Editor and Excel tabs after the extension stops or is updated. **Restore edits** keeps undo history and leaves the file untouched until you save. The setting is off by default and applies to newly opened tabs.

- Fixed: Sorting CSV and TSV files preserves a carriage return at the end of a field, even when the row moves to the end of the file.

- New: **GitHub Stars** extension. Install it under **Extensions** (search for `stars`) to see the star count of the project's GitHub repository in the status bar, for example `★ 1.2k`; hover it for the exact number. The repository is found from the project's Git remotes (HTTPS or SSH, picked the way `gh` does, including a default set with `gh repo set-default`), and the count is read through the GitHub CLI when the badge first shows and then every ten minutes while it is shown. Right-click the status bar and untick **GitHub Stars** to hide it for the current project only; the choice is remembered across restarts. The extension is a standalone Rust package that CresoEdit runs only while the badge is shown, so hidden badges, projects without a GitHub remote, and a disabled or removed extension make no requests at all. In SSH projects the badge appears for hosts that accept your SSH key without a prompt. When GitHub cannot be reached, `gh` is missing or signed out, or the rate limit is used up, the badge keeps the last count (or shows `★ —`) and explains why in its tooltip, without popups or rapid retries.

- New: **Creso Tables** runs as a standalone extension. Local CSV and TSV files open in a grid with editing, sorting, filters and search. **Edit as Text** and **Toggle Extension Editor / Text** switch views while keeping unsaved changes and undo history. Without the extension, these files open as text. Local manifest-only test packages are marked as retired and stay on disk.

- **Creso Tables** opens Excel workbooks (`.xlsx` and `.xlsm`) with a sheet selector, formatting, filters and **Go to** for cell addresses. Edit formulas with F2, undo changes across sheets and save while preserving macros. Excel recalculates formulas when it opens the file. If the file changed on disk, save again to replace that version or use **Save As** to keep both. Legacy `.xls` files open read-only.

- New: **Hex Editor** extension. Install it under **Extensions** (search for `hex`) to open binary files that CresoEdit cannot show as text in a hex tab: offsets, hex bytes, and printable characters side by side. Move with the arrow keys, Page Up/Down, Home/End, and ⌘↑/⌘↓ (Shift selects), switch between the hex and text columns with Tab, jump with **Go to Offset…** (⌘G), and search for hex bytes or text with ⌘F. Typing overwrites bytes, or inserts them after pressing Insert; Backspace and Delete remove bytes; undo, redo, ⌘S, and **Save As…** work as in text tabs, and bytes you did not change are saved exactly as they were. **Open With → Hex Editor** in the Explorer and tab context menus opens any local file this way. If another program changed the file since you opened it, the first save stops and says so, and saving again replaces it. Only the rows on screen are read, so even very large files open at once. The extension is a standalone Rust package that runs only while a hex tab is open; local manifest-only test packages are marked as retired and can be replaced under **Extensions**. Without the extension, opening a binary file shows a hint in the status bar with a link to it; images, PDFs, and videos keep their own tabs.

- Fixed: In hex and table tabs, ⌘F opens the tab's own find bar, and the find, filter, and **Go to Offset…** fields take your typing after you click a toolbar button or the field. Before, typing changed bytes or cells instead. Escape closes those fields and cancels a cell edit.

- Fixed: With both Hex Editor and Creso Tables installed, `.xlsx` files open as a workbook instead of a hex tab.

- Fixed: A CSV table opened at startup no longer shows an empty grid until you switch tabs. After saving a workbook, the note about formula results now says Excel recalculates them when it opens the file. Undoing back to the saved values removes the note. A sheet with a comment lists "comments" only once.

- New: **Workspace Profiles**. Save your current setup as a named profile under **Settings → Workspace Profiles** and switch between profiles there or with **Workspace Profile: Use …** in the command palette. A profile keeps the sidebar and agent dock (shown or hidden, side, width), the terminal panel (open or closed, height), the theme, the editor font and size, your shortcuts and keymap, and the agents chosen for commit messages and Edit with Agent. Profiles are shared by all projects: switching in a project window makes it that project's profile, which comes back every time the project opens. A switch keeps open tabs with unsaved changes, running terminals, and agent chats, and other windows keep their own layout. Later changes stay out of the profile until you click **Update from Current**; profiles can also be renamed and removed. Git identities, agent accounts, and environment variables are never saved in a profile. Without a profile, CresoEdit restores your windows exactly as before.

- New: **Remote SSH projects**. **File → Connect to SSH Host…** (also **Remote: Connect to SSH Host…** in the command palette) opens a folder on another machine as a project. Pick a host from your SSH config or type `user@host`, choose the folder, and edit, save, create, rename, and delete files there as in a local project. Your SSH config, keys, and ssh-agent are used as they are. Passwords, key passphrases, and unknown host keys are asked in the window, and passwords are never saved. Terminals, tasks, project search, Quick Open, Git, and coding agents run on the host; when the connection is down they report it instead of running on your computer. The status bar shows **SSH: user@host** while a remote project is open. When the connection drops it turns red: open tabs keep their unsaved changes, saving reports the error, and a click reconnects. A save that is cut off leaves the file on the host as it was. To notice files changed on the host outside CresoEdit, CresoEdit offers to install a small helper script in `~/.cache/cresoedit` on the host and installs it only after you agree. **Not Now** is remembered for that host, and **Remote: Install Watch Helper** offers it again. Local projects work as before and never start `ssh`.

- Formatting with Prettier no longer runs code from a project's Prettier config without asking, also when only the Prettier installed on your computer is available. A JavaScript or TypeScript config (such as `prettier.config.js` or `.prettierrc.mjs`), a config that lists plugins, or a shared config package now needs the same per-project permission as the project's own Prettier: **Allow** keeps using the project's config, **Don't Allow** formats without the project's Prettier settings. Plain JSON, YAML, and TOML configs work as before without a question.

- After **Don't Allow** on the Prettier config question, the status bar now keeps showing "This project formats without its prettier config". Before, "Formatted with prettier" or "Saved: …" replaced it at once.

- Restoring a file from **Local History** and undoing an agent turn now write the file like a normal save: the file keeps its Finder tags and other extended attributes, its owner and group (where allowed), and its other hard links, which before were cut off and kept the old content.

- `cresoedit <files>` opens the files when CresoEdit starts and brings back your last session: the session's tabs come back and the files open on top of them, with the last one in front. Before, the restored tabs replaced them. A folder passed this way no longer opens in a window whose saved tabs are still loading.

- Video files (`.mp4`, `.m4v`, `.webm`, `.mov`, `.mkv`) now open in their own tab and play there, with sound, instead of failing as text. The bar under the picture has Play/Pause, a seek bar you can click or drag, the time, and Mute. With the video tab focused, Space (or K) plays and pauses, Left and Right jump 5 seconds, and M mutes. Clicking the picture also plays and pauses. Videos start paused; **Settings → Editor → Previews → Autoplay videos** makes them start playing right away. Switching to another tab pauses the video, and closing the tab stops it. Playback uses the `ffmpeg` and `ffprobe` installed on your system, so no codecs ship with CresoEdit. Without FFmpeg, or for a file it cannot read, the tab says why and offers **Open in System Player**.

- Right-clicking a line number offers **Copy Path with Line** and **Copy Relative Path with Line**, which copy a location such as `src/main.rs:42` for a chat or a bug report. They copy the line you clicked, in the pane you clicked, wherever the caret is, and leave your selection as it was. A right-click in the gutter no longer moves the caret. For a new file that was never saved, both are greyed out.

- Files opened without a project (`cresoedit file.txt`, **File → Open**, drag and drop, or a restored window without a project) now notice when another program changes them: a tab without unsaved changes shows the new text, and a tab with unsaved changes keeps them and is marked as changed on disk. Before, the tab kept the old text and the next save, including Instant autosave, wrote over the other program's change without a warning. Saving also checks the file right before writing in every window: if it changed since it was opened or last saved, the save is refused with "This file changed on disk. Save As to keep your edits in a separate file." A window without a project only looks for changes while it has a file tab open.

- Ending CresoEdit with a `SIGTERM` or `SIGINT` (`kill`, Ctrl+C in the terminal that started it, a logout) now quits it like **Quit CresoEdit**: running saves finish, unsaved tabs are backed up, the session is saved, and the SSH connections of remote projects are closed instead of being left running.

- New: **TODO Explorer** in Quick Open. Type `!` to list the `TODO`, `FIXME`, and `HACK` markers of the project with their message, file, and line, and press Enter or click to jump there. `!todo`, `!fixme`, and `!hack` show one kind, and more words narrow the list by text (`!todo login`). Markers count in code comments (a `"TODO"` string in code does not) and anywhere in Markdown and `.txt` files. Ignored files (when the Explorer hides them) and binary files are skipped. The project is searched only when you type `!`, and results stream in while you refine the query; the list says when the search is still running. Choose your own markers under **Settings → Files → TODO Explorer**.

### Extensions

- Extension editors can share a file's unsaved text, undo history and save handling with the text editor. Wide grids now follow the cursor horizontally.

- When a file changes in place, Hex Editor explains why it cannot recover the original bytes. **Reload…** asks before discarding your edits.

- PDF Viewer 1.0.1 shows colors correctly: red and blue were swapped, so an orange page showed as light blue and a red heading as blue.

### Agents

- Chats return to the workspace approval mode when a routine or Creso Pilot run ends or is stopped. The next automatic run uses Full Auto again.

- Fixed: Antigravity routines now start with the selected model even when the saved choice includes a thinking level. Previously the chat could run with the default model instead.

- CresoEdit no longer runs your agent CLIs in the background at startup when you don't use agents. They are checked the first time you open the agent dock or AI workspace, start or restore a chat, open **Settings → Agents**, or use Creso Pilot, routines, or the Remote Companion, and all of them are checked at the same time, so the list is complete sooner. Providers turned off in **Settings → Agents** are checked only when you open that page. Until a check reports, the dock and settings show **Checking…** instead of **Not installed**. This also stops a fresh profile from filling its cache folder with hundreds of MB from `copilot --version`.

- New: **Actions** in the fullscreen AI workspace, next to Pull requests and Creso Pilot, shows the latest GitHub Actions runs of the project's repository with workflow, branch, commit, trigger, and status. Open a run to see its jobs and failed steps, read a job's log (the failed steps of a failed job, or the whole job), copy it, or open the run on GitHub. **Rerun failed jobs**, **Rerun all jobs**, and **Cancel run** appear only when the run allows them, and **Run workflow…** starts a workflow that has a `workflow_dispatch` trigger on the branch or tag you enter, with its inputs. Every one of these first asks you to confirm, naming the repository and the run or workflow, and a request is sent only once. Missing permissions are explained instead of failing silently. The list refreshes on its own only while it is on screen (every 10 seconds while a run is active, every minute otherwise), and long logs show their last 2,000 lines. Everything goes through the GitHub CLI (`gh`), which the view helps you install and sign in to.
- New: **Routines** run an agent prompt on a schedule, for example "Every weekday at 08:00" or every two weeks on Monday and Thursday. Open **Routines** in the AI workspace (on by default; toggle under **Settings → Agents → Routines**) to create, edit, pause, resume, delete, or run them by hand. Each run starts a new chat in full-auto mode, in the project folder or in its own worktree, with its own agent, account, model, and thinking. It falls back to the Creso Pilot providers when a usage limit is hit. Runs missed while CresoEdit was closed run once when it opens again, unless you turn off **Catch up a missed run**. The Remote Companion shows the routines list with the next run and the last result.
- **Actions** logs no longer show color codes such as `^[[1m` as text, also when you copy the log. While a run is queued or running, the list refreshes after 10 seconds from the start instead of waiting a minute first. **Run workflow** no longer lists GitHub's own workflows (Copilot, Dependabot, …), which cannot be started by hand.
- With **Routines** on, the four tiles in the AI workspace now sit in two rows and no longer spill over the main view. Turning **Routines** off now also stops a run's agent, like **Stop**, instead of only marking the run as stopped. A routine's chat shows **Full Auto** as its approval mode instead of the workspace's mode. In the Remote Companion, the routine card fits the screen and the next run uses the same 24-hour time as the schedule.
- Creso Pilot now waits for a usage limit to reset and then continues the same chat, also when Claude Code reports it as "You've hit your limit · resets …" or only as its last reply. Before, it did not recognise these messages and opened a new chat for the issue every time it tried again.
- Background commands of Grok Build now show in the chat's **Running in background** strip, like those of Claude Code, Codex, Copilot, and Qwen Code, and the agent stays open until they end. **Open in terminal** follows a command's output, and **Stop** ends it. A command that exits with an error shows as failed.
- Restoring an archived agent chat no longer hangs on "Restoring chat…" when the agent asks for permission (or for a plan decision) while it loads the chat. The question now shows up under the chat in the archive (and in the archived chat's preview), and Allow or Reject goes back to the agent, so the restore finishes. The × of a chat that is being restored (or **Stop** in its preview) stops the restore: the agent is closed and the chat stays archived. Remote Companion does not show such a question yet, because the chat only appears there once it is restored: answer it on the desktop.
- Quitting CresoEdit or closing a chat while its agent is still connecting or restoring the chat now stops the agent right away. Before, an agent such as Cursor could keep running after CresoEdit quit. Quitting also stops the helpers agents started for the project, such as a language server, including those of chats that were parked or closed earlier; shared services that run on their own keep running.

### Terminal

- New: **Environments** switch named sets of environment variables per project, such as Staging or Production, without editing each task. Create, duplicate, and edit them under **Settings → Environments** (name, color, variables, secret values that stay masked until you reveal them) or import a `.env` file; the file itself is never changed and nothing in it is run or expanded. Once a project has environments, the status bar shows the active one next to the Git branch: click it to switch, return to **None**, or create, import, and manage environments. Quick Open has the same choices under `>Environment`. Switching to an environment named Production asks first, and the status bar shows it in red. Only new terminals and tasks of that project use the active environment (a task's own variables still win); running processes keep theirs, and Git and formatters never see it. AI agents use it only when you turn on **AI agents** for that environment. Definitions are stored per project on your computer, not in the project; secret values are kept in a separate file only you can read. Right-click the status bar to hide the indicator without changing the selection.
- Right-clicking in the terminal opens a menu with Copy, Paste, and Clear. Copy is available while text is selected, and Paste is greyed out in read-only output and in ended sessions. In programs that use the mouse themselves, such as `htop` or `vim` with mouse support, a right-click still goes to the program; Shift+right-click opens the menu there.
- Clear (from the menu or `Cmd+K`) removes the output and scrollback of that tab without sending anything to the shell: the line you are typing stays at the top, and a running command keeps running and printing below it. Before, `Cmd+K` also sent `Ctrl+L` to whatever was running.
- On Linux, Ctrl+F, Ctrl+P, Ctrl+T, and the other Ctrl+letter shortcuts now reach the shell in a focused terminal, as intended. Before, Ctrl+F opened the editor's Find bar and Ctrl+P opened Quick Open. This includes Ctrl+Q, which no longer quits CresoEdit while the terminal has focus. Find in Terminal stays on Ctrl+Shift+F.

### Remote Companion

- **Read aloud** in the Remote Companion now reads file names, paths, numbers, and short terms like the desktop: `Cargo.toml` becomes "Cargo dot toml" in an English reply and "Cargo Punkt toml" in a German one, a path is read as its last part, and numbers and short terms in code (`42`, `v1.2.0`, `gpt-5`) are no longer skipped. A sentence no longer reads "I changed and" when code next to "and" is left out. The phone picks its voice for the language of the reply, so a German reply is read by a German voice also on a phone set to English.

### Linux

- Software centers now link to the CresoEdit website at [edit.creso.dev](https://edit.creso.dev/) for the homepage and help.
- Each GitHub release also ships the macOS ZIP and Linux packages under fixed names (for example `CresoEdit-x86_64.AppImage` and `CresoEdit-macOS-arm64.zip`), so download links that use `/releases/latest/download/…` keep working across versions. The in-app updater still uses the versioned file names.

### Appearance

- Workspace profile names stay visible in narrow windows. **More** gives access to Update, Rename and Remove.

- On macOS, the Dock now shows the app icon you pick in the settings, including Impasto Sand. Before, after an update the Dock could keep showing the previous `</>` icon while the default icon was selected.
- The Impasto app icons are now centered: the painted C sat too far to the left and a little high on its tile, and the tile itself was slightly off-center. This applies to every theme's icon, the Linux launcher icon, and the macOS app icon.
- The new-chat buttons for Claude, Cursor, Codex, and the other agents in the Agent sidebar are now all the same size, and their icons are no longer cut off at the top and bottom. The Claude icon now sits on a dark tile like the others, and the Cursor mark is a little larger, so Cursor no longer looks smaller than Claude.
- On Linux, greyed-out items in right-click menus (such as Copy with nothing selected) now look dimmed. Before, in themes such as Creso One Dark they looked exactly like the items you can click.
- On Linux, long text in confirmation dialogs (Undo this message's changes, Reopen with Encoding) and the Actions panel's error line now wraps instead of being cut off at the right edge.

## 2.9.0

### Appearance

- CresoEdit has a new app icon, "Impasto": a hand-painted C on a light sand tile. Every built-in theme has its own version of it. Under **Settings → Appearance → App icon** you pick one icon for every theme, choose **Match theme** so the icon changes along with the theme, or go back to **Legacy**, the previous `</>` icon. A theme without its own icon shows Impasto. The choice shows on the welcome screen and in onboarding, on macOS in the Dock while CresoEdit runs, and on Linux in the app launcher and taskbar: CresoEdit points the `Icon=` of its desktop entry at the picked icon (a copy in `~/.local/share/applications` when the entry is installed system-wide), and back to Impasto when you pick Impasto Sand again (a copy for a system-wide install is removed then). This also replaces the old `</>` icon an AppImage integration extracted once and never updated. Some bars only show the new icon after CresoEdit or the bar restarts.

### Agents

- Reopening an agent chat no longer stalls when the agent asks for permission before it has finished loading the chat. The permission prompt shows up right away and your answer goes back to the agent, instead of the chat staying on "Connecting" for 20 seconds and then starting a fresh session. An agent that quits while the chat loads now leaves "Connecting" with its exit code and last error output, instead of only `Broken pipe (os error 32)`. Messages you queued meanwhile stay queued and are sent once.
- A restored agent chat no longer gets stuck when the agent asks for permission or quits while the chat is being reopened. The permission prompt now shows up in the chat, and an agent that quits shows an error (with the exit code and its last error output) instead of a chat that looks connected until the next message fails.
- When a Codex chat hits its usage limit with a message that names no time (such as "Your workspace is out of credits"), CresoEdit now still sends `continue` on its own once the limit resets. Before, a quota update for another Codex limit erased the reset time it had received, so no automatic `continue` was scheduled and the usage display could go empty.
- An `agents.json` that CresoEdit cannot read (for example because of its file permissions, a disk error, or bytes that are not valid UTF-8) no longer gets overwritten with default agent settings on the next save. The file is kept next to it as `agents-recovery….json` with a warning in the log, so profiles, custom CLI paths, and per-project approval modes can be restored from it. Saving agent settings from two CresoEdit windows or processes at once can also no longer leave a mixed, broken file.
- On a shared Linux machine, another user can no longer plant agent settings, hooks, or instructions that the agent CLIs pick up when CresoEdit fetches their model lists. The model check now runs in a private folder in your own cache (`~/Library/Caches/cresoedit/model-probe` on macOS, `~/.cache/cresoedit/model-probe` on Linux) instead of a shared folder in `/tmp`, and a folder there that belongs to someone else or is open to others is never used.
- Agent CLI checks that print a lot of output (for example Cursor's `agent models` with a long model list, or a CLI that prints a large banner or stack trace) no longer hang for 6 seconds and fail with "Timed out". The model list, version, and sign-in status of such a CLI now show up right away.
- After switching a chat's account or handing a chat over to a new agent session, a last answer longer than about 48,000 characters now reaches the new session with as much of its end as fits. Before, only its very last character was passed on, so the new session had almost no context.
- Closing an agent chat, or quitting CresoEdit, now always stops the agent's process. Before, an agent that had closed its output but kept running stayed alive in the background. Such an agent is now also stopped on its own 5 seconds after its output closed.
- An agent that prints a line that is not valid UTF-8 (for example tool output in Latin-1 or a stray binary byte) no longer loses its connection: before, the session stopped receiving the agent's messages and ended with a misleading "timed out waiting for initialize" error, or a CLI install or update stopped showing its log. Such characters now show up as `�` and everything after them still arrives.

### Editor

- Formatting a CSS, HTML, Markdown, YAML, or Prettier-configured JavaScript file no longer runs a project's own `node_modules/.bin/prettier` without asking. The first time, CresoEdit asks whether to run that project's Prettier: **Allow** uses it, **Don't Allow** formats with the Prettier installed on your computer, and the answer is remembered per project (in the local, not shared, part of `config.toml`). For a file outside the open project, CresoEdit only looks for a project Prettier up to the file's Git root or your home folder, so a `node_modules` in a shared folder such as `/tmp` is never used.
- Formatting a JavaScript or TypeScript file outside an open project no longer looks for a Prettier in folders above it just because one of them holds an empty `.git` folder (for example a stray `/tmp/.git`). Only a real Git repository widens the search now.
- Toggle Line Comment in CSS, HTML, XML, and Markdown now keeps the caret on the character it was on. Before, commenting a line moved the caret toward the closing `*/` or `-->`, and uncommenting could move it several characters back, even onto the line above.
- Saving a file now keeps its Finder tags and other extended attributes (on Linux also ACLs and security labels) and, where the system allows, its owner and group. A file with other hard links is updated in place, so every link shows the new content. Files with very long names (up to the 255-byte limit) can be saved again, and a save now also survives a power loss right after it.
- Saving a file you have no write permission for no longer replaces it silently: CresoEdit asks "File is read-only – overwrite anyway?". After **Overwrite**, the tab keeps saving to that file (it stays read-only); after **Cancel**, autosave leaves the tab unsaved until you save it again with ⌘S. A file locked in Finder is reported as locked and never replaced.
- Clicking a file that is already open, restoring a session, or closing a tab no longer checks every open file on disk first. With many tabs, or files on a slow or unresponsive network drive, switching to an open file no longer makes the window stall. Loading and saving settings with pinned Remote Companion projects no longer touches the disk either.
- On Linux, opening a file from the file manager or the app menu while CresoEdit is already running now brings its window to the front on desktops that block focus stealing, such as GNOME under Wayland. Before, the file opened in a tab but the window stayed behind with a "CresoEdit is ready" notification.

### Settings and sessions

- On Linux, `~/.config/cresoedit` now only holds settings. The window session, Pilot's per-project state and worktrees, and paired Remote Companion devices moved to `~/.local/state/cresoedit`, and installed add-ons (including their programs) to `~/.local/share/cresoedit`, as the Linux notes already said. The first start moves existing files there once without losing them, and Pilot worktrees keep working after the move.
- After going back to an older CresoEdit version, the windows, projects, and tabs of the last session now still restore when the newer version saved a window mode the older one does not know (that window opens as a normal window). A single window that cannot be read is left out instead of dropping the whole session.
- A `config.toml` with a quoted key in `keybindings` or `prompt_skills` (for example `"my.action" = "cmd-k"` or a name with a space or colon) is now written back quoted when CresoEdit saves its settings. Before, the next save dropped such an entry or made the file invalid, so the next start fell back to default settings.
- On Linux, one open file or project whose name is not valid UTF-8 no longer stops the open windows from being restored at the next start, and no longer stops the unsaved text of every other tab in that window from being backed up against a crash. Only that one tab (or a window of such a project) is left out.

### Local history

- Restoring a file from local history and undoing an agent turn now also work for files whose name is close to the 255-byte limit, which failed with "File name too long" before. Like a normal save, they write the new content to a short, private temporary file next to it first, which never follows a link someone placed at that name.

### Speech

- Dictation with Local Whisper now uses the language picked in the dictation language menu (German or English) instead of always guessing the language, so short German or English prompts are no longer transcribed in the wrong language. "System language" keeps detecting the spoken language automatically.
- Downloading a Local Whisper model or a Piper voice no longer fails after 10 minutes on slow connections: a download that keeps receiving data runs until it is done, and only one that stops receiving data for 30 seconds is cancelled. A failed download no longer leaves a partial file of up to 190 MB in the models folder, and downloading the same model twice at once no longer breaks both downloads.
- Read aloud no longer loads espeak-ng data from a folder named `espeak-ng-data` in the directory CresoEdit was started from (for example `cresoedit .` inside a cloned repository). It always uses the data that ships with the app, so such a folder can no longer break or change the voices.

### Remote Companion

- Remote Companion can now look like CresoEdit. Under **Appearance** you choose **Desktop** (the default, also on phones that picked something else before), which uses the colors of the theme the computer shows and changes along when you switch themes there; **System**, which follows the phone's light or dark setting; or **Choose**, which lists every theme installed in CresoEdit (including your own) so you can pick a different one for the phone. Buttons and highlights use the theme's accent color. The earlier fixed **Dark** and **Light** choices are gone.
- In Remote Companion, tapping **Steer** on a queued message now jumps the chat to its latest message and keeps following the steered message and the agent's reply. Before, the chat stayed where it was, and could stop following new messages when the queue strip below it shrank, so you had to scroll down by hand. Scrolling up to read earlier messages still pauses following and shows **↓ Latest**.

### Logs

- Errors and warnings from the updater, the Remote Companion, local file history, and Creso Pilot now reach the log file at the log level chosen in Settings. Before, they were dropped unless `CRESO_LOG` or `RUST_LOG` was set. The log summary of a bug report now also lists events from these parts and from the GitHub integration.
- Bug reports now list when Remote Companion started and stopped, as a timestamped `INFO Remote` line without the address, access URL, or other details. Before, these events were in the log but missing from the report.

### Extensions

- The extension store now refuses an online catalog that is older than one it already accepted, so a stale mirror or an intercepting proxy can no longer hide extension updates or offer old versions for a fresh install. A single broken entry in the catalog now hides only that extension version instead of the whole store.
- Native extensions (Color Picker, Image Editor, PDF Viewer, Joplin) now run on systems where `/tmp` is mounted `noexec`, and keep working after a temp cleaner deletes old files while CresoEdit runs for days. Their programs now live in a private folder in the user's cache (`~/Library/Caches/cresoedit/extension-bin` on macOS, `~/.cache/cresoedit/extension-bin` on Linux) and are extracted again automatically when they go missing.
- Native extensions for Linux on x86_64 (Color Picker, Image Editor, PDF Viewer, Joplin) are now always built on Ubuntu 24.04, like the app and the ARM extensions, so a future extension release can no longer need a newer glibc than CresoEdit itself and fail to start with `GLIBC_… not found`.
- The Image Editor keeps the color profile of the original image when it saves a cropped, annotated, or resized copy. Photos and macOS screenshots in Display P3 no longer look washed out after an edit.
- When the PDF Viewer cannot load its PDF engine (PDFium), the error it shows now includes the reason, which is also written to the debug log, instead of only saying that PDFium could not be loaded.

### Build and packaging

- Building CresoEdit on Linux no longer needs OpenSSL (`libssl-dev` on Debian and Ubuntu): the build-time download of ONNX Runtime for Read aloud now uses the same built-in TLS as the rest of CresoEdit.
- The third-party notices in the macOS app and the Linux packages now include the license and third-party notices of Microsoft ONNX Runtime, which Read aloud's Piper voices use (`onnxruntime.txt` in the Third-Party-Notices folder).
- `scripts/try-build.sh` now stops right away on macOS with a pointer to `scripts/bundle-macos.sh` (with `CRESO_BUNDLE_DIR`), instead of building for minutes, failing to start the app, and still reporting that it started. On macOS its "throwaway profile" would also have used your real settings.

## 2.8.1

- Fixed a crash (`SIGILL`) when transcribing voice dictation with Local Whisper in packaged builds on CPUs without the build machine's newer instruction sets (for example Intel Core / Core Ultra and AMD Zen 1–3 CPUs without AVX-512 on Linux, or older Apple Silicon Macs when built on newer hardware).
- On Linux, the **What's Changed** dialog with the release notes now opens on the first launch after an update, like on macOS (AppImage, `.tar.gz`, `.deb`, and distribution packages).
- Renaming a file or folder in the Explorer only in letter case (for example `readme.md` to `README.md`) now works on macOS and other case-insensitive volumes instead of failing with "already exists", and undoing the rename works too.

## 2.8.0

### Note from the maintainer

I've been living on Linux to catch and fix issues for you. Feedback welcome on GitHub or Discord (`#kurbinagarban`).

### Explorer

- Files matched by a `.ignore` file now count as ignored files everywhere, like in the Explorer: with ignored files shown they appear in Quick Open and `@` mentions, and project search and replace include them when their ignore toggle is off. Go to Definition follows the Explorer setting too: it finds symbols in ignored files while they are shown, and in folders outside Git it skips `.gitignore`d files while they are hidden.
- Deleting, moving, duplicating, copying, or undoing a symlink in the Explorer now acts on the symlink itself rather than its target, including symlinks to directories, external targets, and dangling links.
- Undoing a delete in the Explorer restores file and folder permissions, so executable scripts stay executable. Duplicating, copying, or importing a folder keeps the symlinks inside it.
- **New File** accepts relative paths and creates missing parent folders before opening the file.
- On Linux, temporary Codex sandbox folders such as `.agents` and `.aws` no longer flash in the file sidebar.
- On Linux, open tabs, the split layout, search history, and the project list are saved again when a file, folder, or project name is not valid UTF-8; only that one entry is left out.
- A `projects.toml` that cannot be read no longer replaces your project list with an empty one: a damaged project is skipped while the others load, the damaged file is kept as `projects-recovery-*.toml` beside it, and a file that could not be read at all (for example a permission problem) is left untouched.

### Agents

- On Linux, dictation no longer fails with "speech input is not supported" after a restart when the speech engine in the config is set to **System** (for example a `config.toml` shared with a Mac); it now uses Local Whisper right away.
- Approval mode **Auto** now checks structured tool kinds, workspace-bounded file paths, and a hardened shell command allowlist instead of matching keywords in tool titles or approving unverified paths and dangerous command flags.
- Ordinary agent chats (on desktop and in the Remote Companion, as well as non-Pilot unattended runs like PR reviews) now automatically wait and send `continue` in the same chat when they hit a usage limit with a known reset time (from provider quota telemetry or parsed from the agent's error or reply). While waiting, both desktop and Companion show when the chat will continue with a button to cancel it, and the wait survives closing the project's window while CresoEdit runs. Configurable via **Continue after usage limit** in Settings → Agents (on by default).
- Live account usage and rate-limit windows now appear in the chat footer (with reset countdowns and a manual refresh button — including on parked or restored chats, and for custom Claude Code `CLAUDE_CONFIG_DIR` Keychain profiles on macOS) for Antigravity (`agy -p /usage`), Claude Code, Cursor, GitHub Copilot, Grok, and OpenCode Go alongside Codex, and Codex now also displays multi-bucket model limits and Business spend caps.
- Claude Code installs and updates its ACP adapter (`claude-agent-acp`) directly from official standalone GitHub releases instead of requiring `npm` / Node.js. When the `claude` CLI is already installed on your system, Settings → Agents detects your existing Claude sign-in immediately, lets you sign in via `claude`, and explains that only the ACP adapter needs to be installed.
- Pi installs and updates its `pi-acp` adapter directly from the npm registry without requiring `npm` (using `node` and your existing `pi` CLI when installed), and shows when `pi` is already detected.
- Agent CLIs installed through an OS system package manager (such as `/usr/bin/agy` on Linux/Omarchy) are now recognized as **System Package** installations instead of failing with permission errors when clicking Update or Update All.
- Chat search now finds upper-case Greek words that end in a sigma (such as `ΟΔΟΣ`).
- A tool call that waits for permission or has already finished no longer jumps back to **Running** when the agent only updates its title or content.
- On Linux, a Codex chat in a folder whose name is not valid UTF-8 no longer hangs at the start.

### Git

- Stage, unstage, and discard individual hunks in files with CRLF line endings.
- CresoEdit recognizes signed-in accounts on older GitHub CLI versions that do not support `gh auth status --active`.
- The Git profile picker now shows a **Save Current** button next to the active repository identity and pre-fills `user.name` and `user.email` when the current identity is not saved yet, so you can save it in one click without retyping your name and email (profile label is optional and defaults to your name).
- Generating a commit message can now shorten a long diff that contains accented letters, emoji, or other multibyte characters without crashing.
- Staging, unstaging, viewing diffs, and choosing a conflict side now affect only the selected file, even when its name contains Git wildcard characters like `[id].tsx`.
- When CresoEdit is started from Finder, the Dock, or a desktop launcher, Git hooks, Git LFS, `gpg` for signed commits, and credential helpers installed with Homebrew, Nix, or in `~/.local/bin` are now found, just like in a terminal. The GitHub CLI, agent CLIs, and formatters also keep the tool you put first in your `PATH` instead of preferring the common install folders.
- The diff view, hunk staging, commit diffs, and generated commit messages now work when Git is set up with an external diff tool (`diff.external` or `GIT_EXTERNAL_DIFF`, such as difftastic). Hunks of files with a textconv driver can be staged and discarded again.
- A large push, pull, or fetch in a repository with a Git hook (such as the `pre-push` hook Git LFS and husky install) or Git LFS is no longer stopped after 10 minutes with "Did not finish within 10 minutes" while it is still making progress. It now stops only after 10 minutes without any output, so a quiet hook still gets 10 minutes.
- Saving a resolved merge conflict or opening blame now refuses file paths that lead outside the repository, such as `missing/../../file` or a path through a symlink that points elsewhere, instead of writing or reading outside the project.
- The pull request file list now shows the diff of files whose names contain accented letters, quotes, tabs, or backslashes, and of renamed files whose old name contains ` b/`.
- Gutter change markers, blame, and the agent's changed-file diffs now work for files whose names contain a backslash (such as `a\b.txt`), and submodules with a backslash in their path are found, instead of looking up a wrong path like `a/b.txt`.

### Editor

- Projects inside folders named `build`, `dist`, or `target` now pick up disk changes in the editor, Quick Open, and local history.
- `config.toml` now stores settings such as `ui_scale = 1.1` instead of `1.100000023841858`.
- An `.editorconfig` with very deeply nested braces in a section name no longer crashes CresoEdit.
- Go to Definition, `@`/`#` symbol search, and symbol completions no longer offer symbols from a folder that was renamed, moved, or deleted, and they pick up the folder's files at the new place right away. Files ignored by `.gitignore` also stay out of the symbol index when they change on disk.

### Local history

- Undoing an agent turn preserves existing files inside nested Git repositories and submodules when no earlier version was recorded.
- Local history skips damaged log entries and keeps recording new versions after an interrupted write.
- Local history keeps saving new versions after changing its size or age limits fails (for example on a read-only disk) instead of losing them on restart, and a stored version damaged by a crash becomes restorable again once the same content is saved again.
- Local history no longer keeps ignored files (such as build output) whose names contain quotes, backslashes, or tabs, or when another changed path lies behind a symlink or inside a submodule.

### Terminal

- Resizing the terminal panel, sidebar, or window no longer drops the colors and bold, italic, underline, or inverse text of earlier output. The cursor stays where it was (also when a program put it above the last line), a hidden cursor stays hidden, and a color the program set before the resize still applies to the next text it prints.
- In the Linux AppImage, shells, tasks, agents, formatters, and external terminals no longer inherit the AppImage runtime variables (`ARGV0`, `APPIMAGE`, `APPDIR`, `OWD`), so `cargo`, `rustc`, and other `argv[0]`-sensitive shims work properly in `zsh` and agent subshells while in-app AppImage updates continue to detect the running package.
- With Linux Ctrl shortcuts, `Ctrl+V` (and `Shift+Insert`) now pastes into the integrated terminal, and `Ctrl+C` (plus `Ctrl+Insert`) copies when text is selected while still sending `SIGINT` when nothing is selected — so both standard `Ctrl+C`/`Ctrl+V` and desktop universal copy/paste shortcuts (like Omarchy's `Super+C`/`Super+V`) work alongside `Ctrl+Shift+C`/`Ctrl+Shift+V`.

### Remote Companion

- On Linux, Settings → Remote now detects when `ufw` or `firewalld` may block incoming LAN connections to the Remote Companion port and shows the exact firewall command with **Copy** and **Recheck** buttons.
- Turning off Remote Companion, changing its settings, or quitting CresoEdit no longer freezes the app when a client has an unanswered request or an incomplete HTTP connection.
- Plan messages for later from the phone: while you type in a chat, a **Plan for later** button above the keyboard lets you pick a time, and Send then plans the message instead of sending it now. Planned messages appear in the chat's scheduled strip and follow **Planned messages** in Settings → Agents.
- A project whose only pending work is a planned message stays in the Companion until the message is sent or removed, and the message is sent on time while CresoEdit runs, even with no window open for that project and no Creso Pilot queue running.
- The Companion shows the computer's name instead of "CresoEdit", also when CresoEdit was started from Finder, the Dock, or a desktop launcher.
- Pairing attempts from many different addresses no longer make memory use grow for as long as the app runs.
- A web page served from another port of the same computer can no longer cancel turns, archive or restore chats, change queued or planned messages, or log out a paired device: actions that change something are now refused unless they come from the Companion itself or the configured public URL.
- **Restore Chat to Active** in an archived Companion chat now shows an error when the restore fails (for example when the agent CLI is unavailable), and the button is disabled while the request runs so repeated taps send it only once.

### Updates

- On Linux, in-app updates now finish on slow connections: the package download is no longer cut off after a fixed total time, and only fails when the server sends nothing for 30 seconds.

### Logs

- CresoEdit now starts even when its log file cannot be created (for example a read-only or full logs folder); it then logs to the terminal only.
- Only the last 14 daily log files are kept; older `cresoedit.log.*` files are deleted at startup and when the day changes.

### Creso Pilot

- In the Pilot settings, long model or account names no longer push the reorder arrows and the remove button out of the provider box; the names are shortened with an ellipsis and shown in full on hover.
- The Pilot settings now show **Cancel** and **Save** at the top as well, so saving no longer needs scrolling to the end.
- **Play**, **Pause**, and **Stop** are hidden while the Pilot settings are open, so the queue can no longer be started from the settings by accident.
- A long Pilot queue now lists the first 25 issues with a **Show more** button instead of every issue at once.
- Rapidly changing Creso Pilot settings no longer corrupts `settings.json` or overwrites newer settings with older ones.
- On Linux, when `notify-send` is not installed, Creso Pilot notifications now log a warning that says which package to install. The `.deb` recommends `libnotify-bin` and the AUR package lists `libnotify` as an optional dependency.
- Creso Pilot no longer hangs in **Preparing** or **Finishing** when the remote stops answering (VPN drop, stuck SSH): fetching and pushing the issue branch now give up after the network stall timeout, so **Stop** finishes. Deleting a remote branch from the branch picker is covered the same way.

### Extensions

- The **Install all** button in the Extensions **Languages** section is now always shown instead of only when filtering by `type:language`.
- The Color Picker no longer slows down on files with many non-ASCII characters, such as Chinese, Japanese, or German text.
- Files written by PDF **Save As…** and the Image Editor's **Save Copy** are now readable by other users like any other new file, instead of only by you. Saving over an existing PDF keeps that file's permissions.
- On Linux, PDFs can be saved (in place and with **Save As…**) in folders whose name is not valid UTF-8, instead of failing with "The extension returned invalid JSON". When the editor cannot send a request to an extension, the error now says so instead of blaming the extension.

## 2.7.0

### Shortcuts

- Cursor movement and basic editing can be rebound in Settings → Keyboard Shortcuts under **Cursor Movement**: move by character, line, and word, to the line start and end, to the start and end of the file, Page Up and Page Down, and Delete to End of Line. Their default keys stay the same.
- New **Keymap preset** setting in Settings → Keyboard Shortcuts (Default or Emacs). Emacs adds `C-f` `C-b` `C-n` `C-p`, `M-f` `M-b`, `C-a` `C-e`, `C-v` `M-v`, `M-<` `M->`, `C-k`, `C-x C-s` to save, `C-x o` to switch split panes, and `M-x` for the command search. Cmd and Super shortcuts stay as they are. With the Linux Ctrl shortcuts, the actions whose keys Emacs takes move to Emacs's own keys (Find `C-s`, Close Tab `C-x k`, Quick Open `C-x b`, Toggle Sidebar `C-x d`, Cut `C-w`, Copy `M-w`, Paste `C-y`, Select All `C-x h`). Terminal panes keep sending these keys to the shell. Your own shortcut changes stay when you switch presets.
- New rebindable actions **Focus Other Split Pane** and **Command Search** (Quick Open with `>` typed).

### Editor

- On Linux, resizing the sidebar or the Agent Dock next to a soft-wrapped file, like a Markdown changelog, is smooth now. Every installed monospace font (DejaVu Sans Mono, Hack, Liberation Mono, Adwaita Mono, …) failed the check that lets long lines be measured without the text shaper, so every new width measured each long line through it again, character by character.

### Remote Companion

- The Creso Pilot screen in the Companion has a **Refresh** button that reloads the queue from GitHub, so issues labeled `agent:ready` on the phone or on GitHub show up without going to the desktop. Opening the screen reloads a queue that is older than a minute on its own. The screen shows when the queue was last loaded, and errors like a signed-out `gh` appear like they do on the desktop.
- Start in the Companion's Pilot screen no longer stays greyed out with "The GitHub CLI (gh) must be installed and signed in." when `gh` is signed in. The phone kept that message if the Pilot settings loaded before CresoEdit finished checking `gh`.

### Extensions

- On Linux, the Color Picker, Image Editor, PDF Viewer, and Joplin extensions can be installed from the Extensions view (x86_64 and ARM64). An extension without a package for your system shows "Not available on this platform." instead of an Install button that fails.

## 2.6.0

### Agents

- Sign in to Antigravity with Google from Settings or chat. Open the sign-in link in your browser, then paste the authorization code or callback URL back into CresoEdit.
- When an agent hands work to a subagent, the chat shows one **Subagent** block instead of a plain tool row: which agent it is, its task, how many tool calls it made, and whether it is still running. Expand it to see the prompt, the subagent's own tool calls, and its answer. This works for Claude Code, Codex, Grok Build, OpenCode, GitHub Copilot, Antigravity, Qwen Code, and Cursor (Cursor reports nothing from inside the subagent, so its block only has the prompt and status). The Remote Companion shows the same blocks.
- What a subagent writes or thinks no longer appears in the middle of the main agent's reply (Grok Build, GitHub Copilot, Codex), and a Codex subagent that finishes no longer ends the main agent's turn while it is still working.
- Opening a tool call, subagent, thinking, or long message in the newest reply while the chat is scrolled to the bottom opens it downward, like everywhere else. Before, the chat stayed pinned to the bottom and pushed the opened content up out of view.

### Editor

- Resizing the Agent Dock or the sidebar by dragging its edge is smooth again. Before, every mouse movement redrew the whole window, including the file tree, the terminal, and every visible chat message.
- Resizing the Agent Dock or the sidebar next to a soft-wrapped file, like a Markdown changelog, is smooth again with JetBrains Mono and other fonts whose character width is not a round number at the chosen size. Every new width measured each long line through the text shaper again; lines with arrows or key symbols (`→`, `⌘`, `▶`) did so in every font.
- Find in File and Find in Terminal remember recent searches, like Project Search: `↑` and `↓` in the find field walk back through earlier queries, and `↓` past the newest one brings back what you were typing. A query is remembered when you step through matches (`Enter`, the arrows) or close the bar with it. Find in File's Replace field keeps its own list of replacements. The history belongs to the project, is shared by all its files (and by all terminal tabs), and is still there after a restart.

### Terminal

- Selecting text with the mouse in the terminal now highlights exactly the characters under the pointer. Before, the highlight fell behind the pointer more and more towards the right end of long lines (about ten characters at column 150), and the selected characters were squeezed together. Cmd-click links and mouse clicks sent to programs like `vim` and `htop` use the same character positions.

## 2.5.0

### Agents

- Background commands of Codex, GitHub Copilot, and Qwen Code now show in the chat's **Running in background** strip, like those of Claude Code, and the agent stays open until they end. A Codex command keeps its **Open in terminal** button and can be stopped from the strip. Copilot and Qwen Code do not share the output or take a stop request, so their commands only show while they run. Cursor and OpenCode still show nothing: their CLIs do not report when a background command ends (Cursor does not report starting one either).

### Git

- The Git diff preview stays usable in a narrow tab or split: the close button (`×`) is always visible, the file title and scope label shorten with an ellipsis (hover the title for the full path), and header actions that no longer fit move into a `…` menu next to the close button. Wide panes look as before.
- Inline blame now follows changes made on disk while a file is open, by an agent, another editor, a formatter, or `git checkout -- file`: after the reload, changed and new lines show **You, Uncommitted changes** instead of the commit that last touched the line, and unchanged lines keep their commit. The gutter's change marks are redrawn for the new text too, instead of disappearing until the next commit.

### Speech

- Read aloud no longer drops file names and numbers. A file name is spoken with its dot (`Cargo.toml` → "Cargo dot toml", in German "Cargo Punkt toml"), a path is spoken as its last part (`crates/creso-speech/src/synthesize.rs` → "synthesize dot R S"), and numbers, versions, and short terms in backticks (`42`, `v1.2.0`, `#141`, `200 ms`, `gpt-5`) are read instead of skipped. Long code is still left out, and an "and" or "or" next to it goes with it, so a sentence no longer ends up as "I changed and."
- New voice **German · Kerstin**, a female German voice, in Settings → Speech → Read aloud. Thorsten stays the default German voice.

### Performance

- Clicking no longer redraws the whole window. A press and release on a button, a chat tab, or an empty spot in the Agent Dock now only redraws what shows the click (the pressed button and whatever the click changes), so clicks stay light in large windows with the editor, Explorer, and agent chat open side by side.

### Remote Companion

- Finished agent replies in the Remote Companion chat have a **Read aloud** button: tap it to hear the reply with your phone's own voice (code blocks, paths, and links are skipped, like on the desktop), and tap **Stop** to end it. Only one reply plays at a time, and CresoEdit sends nothing anywhere for it.
- The Remote Companion shows when an agent is still busy in the background. In the chat, a strip above the message box lists the running background commands, monitors, and subagents (**Running in background (N)**) and the time of a scheduled wake-up, like the desktop, and **Stop** ends a task the agent can stop. In the chat list, a small badge with the task count marks such a chat without opening it. A project without an open window also stays in the companion while its agent works in the background.

### Creso Pilot

- The Creso Pilot indicator in the sidebar now belongs to the window's current project. When a window switches from a project whose Pilot runs to another project, the indicator disappears (or shows that project's own Pilot), and it comes back with the right state and issue number when you switch back. Clicking it always opens the Pilot it shows, instead of an empty Pilot page of the other project.

### Editor

- Typing a quote or an opening bracket (`"`, `'`, `(`, `[`, `{`) with text selected now wraps the selection in the pair instead of replacing it, and the text stays selected inside, so typing again wraps it once more or nests another pair. It works with several cursors at once, also across lines, and one Undo reverts it. Closing brackets and other characters still replace the selection. Turn it off in Settings → Editor → **Surround selection with quotes and brackets**.

## 2.4.0

### Creso Pilot

- When a provider runs out of usage while Creso Pilot works on an issue, the Pilot now continues the same chat once that provider can run again, instead of opening a new chat on every attempt, so one issue on one provider stays in one chat with its history. If that chat cannot be continued (deleted or gone), the new chat is told that an earlier run was interrupted and the worktree may already contain work. The recorded result and the Pilot's chat link point to the chat that finished the issue.
- Open Creso Pilot from the keyboard with `Cmd+Alt+P` (`Ctrl+Alt+P` or `Super+Alt+P` on Linux): it shows the Pilot of the window's project in the fullscreen AI workspace, and pressing it again while the Pilot is shown closes the workspace. The shortcut can be changed in Settings → Shortcuts, and **Creso Pilot: Open** is also in Quick Open's `>` commands.
- Settings → **Open config.toml in editor** now shows the file while Creso Pilot or another fullscreen AI workspace view is open: it leaves the AI workspace and brings `config.toml` to the front as the focused tab, instead of opening it hidden behind the Pilot. Reopening the AI workspace still shows Creso Pilot.
- The **Manual tests** list in Creso Pilot is now selectable: select a heading or a test step with the mouse and copy it with `Cmd+C` (`Ctrl+C` on Linux) or Edit → Copy. The notes show as Markdown like in the agent chat (numbered steps, inline code, code blocks, clickable links), and every code block has a **Copy** button that copies just the command.

### Shortcuts

- Give an action several keys in Settings → Shortcuts. Each row shows every key of the action as its own badge: click a badge to record that key again, × removes it (also a default key), and **+** adds another key. An action can also have no key at all. ↺ brings back the action's full list of default keys, and a conflict names the key that clashes. Second keys that were hidden before are now listed and can be changed: `Cmd+P` for Quick Open, `Cmd+=` and `Cmd+Shift+=` for Zoom In, `Cmd+Shift+/` and `Cmd+Shift+7` for Toggle Line Comment, `Delete` for deleting in the Explorer, and the extra Next/Previous Tab keys. Pressing a key in the Settings search finds an action by any of its keys. A shortcut you changed before keeps your key, and that key now replaces all of the action's default keys, so an action you had customized loses its former extra keys (for example `Delete` in the Explorer); add them back with **+**. Several keys are saved so that older CresoEdit versions still read the first key of each action.

### Agents

- Search your agent chats by what was said in them. Type a few words into the **Search chats** field above the chat list in the fullscreen AI workspace, or above the archive in the Agent Dock's archive drawer: the results list every chat of the project, active or archived, whose prompts, replies, or title contain all the words (case does not matter), with the provider, date, and a snippet with the words marked. Results show as they are found, and the archive is only read while you search. Opening a result shows the chat at the matching message; an archived chat opens read-only with a **Restore** button and stays archived until you restore it. Clear the field or press `Esc` to get the chat list back.
- Attach files and folders by typing `@` in the agent composer: a menu lists the project's files and folders, your open and recently closed files first, and narrows as you type (fuzzy, like Quick Open). `↑`/`↓` pick an entry, `Enter` or `Tab` attaches it as the same chip as a dragged file, and `Esc` closes the menu and keeps the `@`. It also works while editing a queued or sent message. An `@` inside a word or an e-mail address opens nothing. Turn it off in Settings → Agents → Preferences → **File menu on @**.
- AI Workspace: the chat sidebar lists your active chats newest first, so a chat you just started or restored from the archive shows at the top (the list scrolls to it). The order stays put while you chat and comes back the same after a restart, also for the tabs in the Agent Dock. With many open chats, the **Active** list scrolls on its own and keeps its header in view, and the **Archive** below always keeps room for its filters and chats instead of being pushed out of the sidebar.
- Agent Dock: the dock can be dragged a little wider, so four chat tabs fit side by side in one row at its widest, in the Expanded view next to the chevron and in the Compact row, at every interface zoom. Dock widths you saved before stay as they are.
- Agent Dock: when the chat tabs in the **Compact** row do not fit, arrow buttons at both ends of the row page through the hidden tabs, so you can reach them without a trackpad or a sideways scroll wheel. An arrow is greyed out once there are no more tabs on its side, and the arrows disappear when every tab fits.
- AI Workspace: select several active chats in the chat sidebar with Shift-click (a range) or `Cmd`-click (`Ctrl`-click on Linux, one chat at a time) and archive them all with the archive button of any selected chat. The info line says how many chats were archived. A plain click still opens a chat, and the archive button of a chat outside the selection archives only that chat.
- Dictation no longer inserts "you" (or "Thank you.", "Untertitel …" and similar phrases) when you start and stop it without saying anything: a silent take leaves the composer unchanged, and stopping it is instant because the speech model does not run. Short words like "yes" or "ja" are still transcribed.
- Reading a message aloud is much easier to understand. The German voice now pronounces "ei", "au", and "ich" correctly, both voices pause at commas and between sentences and raise their pitch for questions, and every sentence plays at the same volume. Code blocks, inline code, file paths, URLs, tables, emoji, commit hashes, and code identifiers are left out instead of being spelled out; links are read by their label, and headings and list items each end with a short pause. A new install reads aloud with the voice that matches the system language (German on a German system, English otherwise); a voice you picked in Settings → Speech stays.
- Scrolling up quickly in an agent chat no longer jumps almost to the start of the chat at a long answer (for example one with a table and many tool calls), also right after a restart. Every message is passed through, and long answers are no longer prepared again each time they scroll back into view.
- A terminal tab that reads along with an agent's background command (a `●` tab) now says "No output yet. The command is still running." while the command has not printed anything, instead of showing an empty area. The hint goes away with the first output.
- GitHub Copilot no longer shows an available update when the installed CLI is already the newest version.

### Remote Companion

- **New Agent Chat** on the phone now has a **Model** dropdown with the provider's models instead of a text field, and a **Thinking** dropdown with the levels the provider offers for that model (hidden when it offers none). The chosen level is used when the chat starts. The sheet remembers the provider, profile, model, and thinking level of the last chat you started from that device in the project and preselects them next time; switching the provider brings back what you last used with it, or the desktop's preferred model and level. A remembered choice that no longer exists falls back to the default without a message.
- **Model & Options** in a chat now always offers the model and thinking level, also before the chat has connected: the choice is used as soon as the chat connects, instead of asking you to connect or send a message first.
- Steer a queued message into the agent's running turn from the phone: while the agent works, each queued message has a **Steer** button next to Edit and **Stop & Send**, like on the desktop. The agent picks the message up at its next step without stopping, and it shows in the conversation where it was taken. If the turn ends first, the message goes back to the top of the queue. The button only shows for CLIs that support steering and is greyed out while the agent waits for an approval or another message is being sent.
- Remove a queued message from the phone before it is sent: each queued message, and the message waiting for the agent to connect, now has a **Remove** button next to Edit and Send, like the trash button on the desktop. It needs no confirmation, and the message disappears from the desktop queue right away; if the desktop had it open for editing, the editor closes and the queue goes on. A message that is already being sent can't be removed.
- **Revoke** in Settings → Remote now cuts the device off at once: an open connection is closed right away, so the phone stops receiving chats and can no longer send prompts or approve anything, and it shows the pairing screen instead of trying to reconnect. **Revoke all** does the same for every device. **Disconnect This Device** on the phone also removes the device from the paired list. Connections opened from another site on the same machine are refused.

### Editor

- Remove the Outline from the sidebar if you do not use it: turn off **Outline in sidebar** in Settings → Editor. Its button leaves the sidebar's tab row, and **Outline: Show Sidebar** and **Outline: Toggle Sidebar** (`Cmd+Shift+E`, `Ctrl+Shift+E` with the Linux shortcut style) are gone until you turn it back on, which works right away in every open window. It is on by default.
- **Edit with Agent** (`Cmd+Shift+I`, `Ctrl+Shift+I` with the Linux shortcut style) rewrites the selection, or the current line without one, as you describe it: a prompt field opens above the lines, `Enter` sends the instruction, and `Esc` closes it. While the agent works the editor stays usable and **Cancel** (`Esc`) stops the request. The proposal shows right in the editor as a diff, with the removed lines in red and the new lines in green below them; **Accept** (`Cmd+Enter`, `Ctrl+Enter` on Linux) applies it as one undo step and **Reject** (`Esc`) leaves the file untouched. You can also type a new instruction to try again. If you edit those lines before accepting, the proposal is dropped with a note. Only the selected text changes, and the agent may not use tools, so it cannot write files or run commands. Errors such as a missing CLI, a missing sign-in, or a usage limit show under the prompt field. The command is in the Edit menu, the command palette, and Settings → Shortcuts. Pick the agent and model under Settings → Agents → **Inline edit agent** and **Inline edit model**; left empty, it picks an installed agent and a small, fast model.
- Open and save files that are not UTF-8: Windows-1252, ISO-8859-1, ISO-8859-15, UTF-16 LE/BE, and UTF-8 with BOM. Such files used to fail to open; now CresoEdit detects the encoding, shows it in the status bar instead of the fixed "UTF-8", and saves the file back in it, byte for byte for unchanged text and keeping a byte order mark. Click the encoding in the status bar for **Reopen with Encoding** (asks first when the tab has unsaved changes) and **Save with Encoding**. A character the encoding cannot hold stops the save with a message that names it and its line instead of writing `?`. Binary files still do not open as text. The Git gutter, the Git diff (including staging a hunk), and conflict views show the same characters as the editor; local history keeps recording only UTF-8 files and says so for others.
- Unsaved work is no longer lost when you quit, close a window, switch the window to another project, or CresoEdit crashes. CresoEdit quits and closes without asking and brings the unsaved tabs back, still marked unsaved, the next time it starts or the project opens: untitled tabs with their names, and edited files when autosave is off or a save failed. A file that changed on disk in the meantime shows your unsaved version and asks for Save As when you save it. A quit waits for a running save to finish first. After a crash, at most the last two seconds of typing are missing. The backups stay in CresoEdit's data folder, readable only by you, and are removed when the tab is saved or closed with Don't Save; backups of projects you never open again are removed after 30 days.
- The completion menu now also offers functions, classes, types, and constants from the whole project, not only words from open tabs and snippets. Each one shows its kind and the file it comes from (`fn · src/app.rs`, with `+2` when more files define the same name). Snippets come first, then words from your open files, then project symbols; a word that is also a project symbol is listed once, with its kind and file. Code files only get symbols of their own language (TypeScript and JavaScript count as one, as do C and C++). Turn it off under Settings → Editor → **Project symbols in completions**. Nothing extra shows while the project is still being indexed, with **Symbol search & Go to Definition** off, in files outside the project, or in files too large for completions.
- **Go Back** and **Go Forward** return to where the cursor was before a jump and undo that again, like in a browser: after Go to Definition (`F12`, `Cmd`-click), Quick Open (a file, `:line`, `@symbol`, `#symbol`), a Project Search result, the Outline, a breadcrumb symbol, a sticky scroll line, a `file:line` link in the terminal or an agent chat, and a click or Find step that moves the cursor 10 or more lines in the same file. The defaults are `Ctrl+-` and `Ctrl+Shift+-` on macOS (`Alt+←` and `Alt+→` with the Linux shortcut style), plus the mouse's back and forward buttons; both commands are in the Edit menu, in Quick Open's `>` commands, and in Settings → Shortcuts. Going back to a file whose tab was closed reopens it. Each window keeps its own history of up to 100 places, across split panes; jumping somewhere new after going back drops the forward places, and places a few lines apart in the same file count as one.
- Reopening CresoEdit or switching back to a project shows the editor as you left it: the same split panes with their sizes, the same tabs in each pane with each pane's active tab, and every file at its cursor (or selection) and scroll position, instead of every file at line 1 in one pane. A tab reopened with `Cmd+Shift+W` also comes back at its cursor and scroll position. A file that got shorter in the meantime opens at the nearest line that still exists, and files that no longer exist are skipped as before. Positions are saved when you open or close a tab, switch projects or windows, close a window, or quit, not while you type or scroll. Older CresoEdit versions still open the saved tabs.
- Saving a file keeps its permissions: an executable script stays executable after `Cmd+S`, autosave, Save & Close, or Format on save, and Project Search → Replace All keeps them too. A file opened through a symlink is now saved into the link's target and the symlink stays a symlink, instead of being replaced by a regular file. Saving through a symlink whose target is missing shows an error and changes nothing.
- Project Search → Replace All now says when it could not change files that have matches: the result message counts them, and the Search panel lists each file with the reason (read-only, permission denied, removed in the meantime). Click a file to open it, or × to dismiss the list. Read-only files are left untouched instead of being overwritten. Binary, non-UTF-8, and filtered-out files do not count as failures.
- Find in File and Project Search can search with a regular expression or for whole words only: the **Regex** and **Whole word** toggles sit next to **Match case** (`Cmd+Alt+R`, `Cmd+Alt+W`, and `Cmd+Alt+C` while the find bar or the Search panel has focus; `Alt+R`, `Alt+W`, and `Alt+C` with the Linux shortcut style). Matches stay within one line. Whole word counts letters of every script as word characters, so `über` does not match inside `überall`. An invalid regex shows its error under the search field instead of "No matches". Replace and Replace All use the same options, and with Regex on, `$1` and `${name}` insert capture groups (`$$` inserts a `$`). The editor highlights and the minimap mark the same matches. Project Search remembers Match case, Regex, and Whole word for each project. With both new toggles off, search works as before.
- Move Line Up/Down, Duplicate Line Up/Down, Toggle Line Comment, and Cut Line (`Cmd+X` with nothing selected) stay instant in multi-megabyte files: they now only touch the lines they change instead of copying the whole file on every key press. Project Search → Replace All no longer freezes the window while it searches large open tabs.
- Long lines in syntax-highlighted files no longer risk gaps, overlapping text, or a jumping cursor when the theme or a fallback font draws some tokens wider than the regular font (for example in bold or italic). Such lines are now laid out in full, like before long lines were sped up; lines in the regular font keep scrolling fast.

### Terminal

- Search the terminal, including its scrollback: `Cmd+F` in a focused terminal tab opens a find bar (`Ctrl+Shift+F` with the Linux shortcut style, so `Ctrl+F` stays with the shell, and `Super+F` with the macOS layout on Linux). It works like Find in File: the match count, `Enter` / `Shift+Enter` for the next and previous match, a **Match case** toggle, and `Esc` closes it and puts the focus back in the terminal. Matches are highlighted, the current one stronger, and stepping to a match in the scrollback scrolls it into view. A match can run across a wrapped line. It also works in task tabs and in the read-only tabs of agent background commands, and new output updates the matches while the bar is open. The shortcut can be changed in Settings → Shortcuts (**Find in Terminal**), and **Terminal: Find** is in Quick Open's `>` commands.
- Programs in the terminal that use the mouse now get it: clicks, drags, and the scroll wheel reach vim, htop, lazygit, tmux, Claude Code, and other programs that turn on mouse support, at the cell under the pointer and with `Ctrl` and `Alt` held. Hold `Shift` to select text as before; `Cmd`-click still opens a link (`Shift`+`Ctrl`-click on Linux, where `Ctrl`-click goes to the program). Full-screen programs without mouse support, such as `less`, `man`, and `git log`, now scroll with the wheel. At the shell prompt nothing changes: the wheel scrolls the scrollback and dragging selects text.
- `Option+←` / `Option+→` (`Alt` on Linux) in the terminal now move the cursor one word at a time in bash, zsh, and fish, instead of one character, and `Option+Backspace` deletes the word before the cursor. Arrow, `Home`, and `End` keys pressed with `Ctrl`, `Shift`, or `Alt` now reach programs with their modifiers (for example `Ctrl+←` jumps a word in shells set up for it, and vim and tmux see the combination).

### Git

- A push, pull, fetch, sync, or publish that hangs no longer blocks every other Git action. While one runs, **Cancel** sits next to its status in the Git panel ("Pushing…", "Pulling…", "Synchronizing…") and a ✕ next to the Sync button in the status bar: it stops the `git` process together with `ssh` and other helpers, the status says "Cancelled", and the next queued Git action starts. An operation that shows no progress for 2 minutes (an unreachable remote, a dropped VPN, an SSH prompt nobody can answer) stops on its own with a message that says so. Large transfers that keep making progress are never cut off. When a Git hook (such as `pre-push`) or Git LFS can run quietly during the operation, it gets 10 minutes in total instead. Local actions such as commit or stage have no time limit, and closing the project stops a Git operation that is still running. After a cancelled pull or sync, the Git panel shows the repository as Git left it, for example an unfinished merge.

### Explorer

- Dragging files or folders in the Explorer now shows them as cards under the cursor, with the same icon and name as in the tree. Several entries gather into a stack of up to three cards with the grabbed one on top, and a count badge on the top card when there are more. The cards slide from their rows into the stack as the drag starts; turn this off in Settings → Sidebar layout → **Animate file drags** to show the stack at once. Dropping works as before.
- Dropping a selection of folders onto one of the selected folders in the Explorer no longer moves the other folders into it: the drop does nothing, as when dropping a folder onto itself. When a move stops partway (for example because a name already exists in the target folder), the entries already moved now show up right away and `Cmd+Z` puts them back.

### Settings

- A typo or an unknown value in `config.toml` (a hand edit, or a value written by a newer CresoEdit) now only resets that one setting instead of all of them: your theme, shortcuts, Git profiles, and Remote settings stay, and the setup wizard does not show again. After launch the status bar names the ignored settings with an **Open config.toml** link. A file that is not valid TOML or has an unsupported `schema_version` still starts with default settings, but the status bar now says so and names the backup copy. Saving `config.toml` in the editor with an invalid value shows the same message, and a file that is not valid TOML says that it was not applied instead of silently keeping the old settings.
- The "CresoEdit recovered from a crash." notice with its **Report a Crash…** link now stays in the status bar after launch instead of being replaced at once by "Opened …" when the last project is restored.
- A `session.toml` written by a newer CresoEdit now restores the windows, projects, and tabs this version understands instead of starting with no windows restored.
- Settings → Files & Folders has a **Local History** section. Turn recording off, choose how long versions are kept (**Keep for**, 14 days by default) and how much space each project may use (**Maximum size per project**, 512 MB by default). The section shows how much disk space Local History takes for the open project and in total, and **Clear for this project** and **Clear all** delete it after asking. While Local History is off, nothing is recorded, **Local History…** in the context menus and **Undo changes** on agent messages are greyed out, and what was already stored stays until you clear it. Smaller limits take effect right away, without a restart.

## 2.3.0

### Creso Pilot

- Creso Pilot says why it stopped right after Play instead of quietly going back to idle. The **Now** section names the reason, for example "No open issues labeled agent:ready in owner/repo.", every labeled issue still waiting on `Depends on #N` (with the issues it waits on), `gh` not signed in, no GitHub repository found for the project, or a base branch that is not pushed. While the Pilot waits for a provider, it lists each provider and why it cannot run (turned off, CLI not installed, usage limit reached, …). The notice shows whether desktop notifications are on or off and stays until the next Play or until the queue changes. The desktop notification carries the same reason.
- The Pilot only works on issues this machine can do. An issue labeled `platform:linux` is not picked up on a Mac, and `platform:macos` not on Linux (an issue with both labels needs both machines, so neither starts it). Such issues stay in the queue, greyed out with "Needs Linux" or "Needs macOS", and the Pilot never starts, retries, or relabels them, so they keep their pickup label. **Retry** on an earlier failed run of such an issue says so instead of queuing it again. When Play finds nothing else, the Pilot stops and says which issues need another platform. The Remote Companion's queue shows the same hint.
- Pick the pickup label from the repository's labels instead of typing it. The **Pickup label** setting opens a list of the repo's labels with how many open issues carry each; typing filters the list, and a name that is not in it can still be used (Enter). A label no issue has yet shows a hint and is not created on GitHub. The queue header shows the active label as a chip (for example `agent:ready · 12`); clicking it opens the same picker, so you can switch the filter from the queue and it reloads right away.
- Choose the thinking level (reasoning effort) the agent runs with. Each provider in the Pilot settings has a **Thinking** menu next to the model with the levels its CLI offers, and each issue in the queue can get its own level, alone or together with a provider. The issue's level wins over the provider's, and the run uses it from the first turn, also when another provider takes over or the Pilot retries. "Default" keeps today's behavior.
- Clear old runs from the results list. **Archive all** in the Results section moves every result to the archive (it asks first when a result still needs you: failed, blocked, or with an open pull request), and each row has its own archive button. **Archived (N)** below the results lists the archived ones, newest first, with their finish date, and **Restore** moves one back. Archived results survive restarts (the newest 500 are kept) and no longer show in the Remote Companion. Branches, worktrees, pull requests, and chats stay as they are.

### Agents

- Steer a queued message into the agent's running turn: while Claude Code, OpenCode, or Codex is working, each queued message has a **Steer** button, and `Cmd+Enter` (`Ctrl+Enter` on Linux) in the message box steers what you typed. The agent reads it at its next step and changes course without stopping, and the message shows up in the chat where the agent took it. If the turn ended first, the message is sent as the next prompt instead. The shortcut can be changed under Settings → Keybindings.
- Read along with an agent's background commands: in the chat's **Running in background** strip, a command Claude Code runs in the background has an **Open in terminal** button. It opens a terminal tab named after the command with its output so far and follows new output live. When the command ends, the tab says so and keeps the output. Opening it again focuses the same tab, and closing the tab does not stop the command. Codex and Cursor do not report background commands, so they have no button.
- Agent chats keep their conversation after a restart. Opening an older CresoEdit version no longer resets your agent accounts and settings or drops chats of agents that version does not know. A chat whose account profile is gone no longer quietly continues under another account: it asks you to pick an account first. When an agent cannot continue the earlier conversation, the chat says so and sends the conversation so far with your next message, instead of carrying on with an agent that forgot everything.
- Agent Dock: keep many open chats from pushing the conversation down. The new **Chat tabs: Compact** setting (Settings → Agents → Preferences) puts the chat tabs on one row that scrolls sideways with the trackpad or mouse wheel; faint fades at the edges show that more tabs are hidden, and the selected chat scrolls into view. When the tabs do not fit into one row, a chevron at the end of the strip switches between the compact row and the full list, and the choice is remembered. **Expanded** (the default) keeps today's layout, with all chats wrapped onto several lines.
- Agent Dock: a new **Creso Pilot** button (▶) in the dock header opens the fullscreen AI workspace straight on the Pilot. In a narrow dock, the header buttons move to their own line instead of covering the new-chat provider buttons.
- A chat message that is only Markdown syntax, such as `1.`, `-`, `#`, `>`, or `---`, now shows in your message exactly as you typed it instead of as an empty bubble. Messages with real Markdown content look as before.
- macOS: Reading a message aloud with a Piper voice works on every Mac. The app now brings the speech data the voices need instead of looking for it on the Mac that built it.

### Remote Companion

- Coming back to the phone after a while now shows what happened in the meantime. When the page becomes visible again, it checks the connection and reconnects at once if it went stale, then reloads the open chat (including the agent's full last reply and whether it is still working), the chat list, Git, and Pilot. The chat keeps its scroll position when nothing changed, and a half-typed prompt stays in the composer.

### Editor

- LESS and SCSS files get their own languages: `.less` and `.scss` files are highlighted by real LESS and SCSS grammars (variables, nesting, mixins, `@include`/`@use`, placeholders, interpolation, and `//` comments), show "LESS" or "SCSS" in the status bar and language picker, and toggle `//` line comments. Install the new **LESS** and **SCSS** language extensions (also part of **Install all languages**); until then these files open as plain text and offer the install. Prettier formats them, and `less`/`scss` snippets apply. PostCSS files (`.pcss`, `.postcss`) open with the CSS grammar. Indented Sass (`.sass`) and Stylus (`.styl`) still open as plain text.
- An open Markdown preview now follows its file when the file changes without typing: when an agent or another program writes it, after a Git checkout, discard, or branch switch, after project search & replace, a local history restore, or an agent rewind. Before, the preview only updated while you typed and stayed stale otherwise. It keeps its scroll position.
- Editor tabs show their `×` close button by default on a fresh installation. If you already chose a setting for **Tab close button** (Settings → Editor), it stays as it is.
- macOS: Open one link after another while holding ⌘. After a ⌘-click opens a link in the browser, the next link under the pointer gets the link highlight and opens on ⌘-click again, without releasing and pressing ⌘ first, also while the browser is in front.

### Terminal

- Pasting a command with ⌘V (Ctrl+Shift+V on Linux) no longer runs it right away, even when the copied text ends with a line break. In zsh, bash, fish, and other programs that support bracketed paste, the text lands on the command line so you can edit it, and Enter runs it. Programs like vim, Claude Code, or Codex receive the whole paste as one paste. The terminal also keeps this mode after you resize or clear it.

### Git

- The Sync button in the status bar now shows incoming and outgoing commits (`↻ 1↓`) even while the Git tab is closed. CresoEdit checks the current branch's remote shortly after opening a project and then every five minutes. Before, it only checked while the Git tab was open, so new commits on GitHub stayed invisible until you synced.

### Files, Finder, and the command line

- macOS: Open files and folders in CresoEdit from the Terminal. **CresoEdit → Install "cresoedit" Command…** (also in the Command Palette) puts a `cresoedit` command in `/usr/local/bin`; `cresoedit .`, `cresoedit <file or folder>`, or several paths open them in the running app, or start it. The command keeps working after an update or when you move the app. **Uninstall "cresoedit" Command…** removes it again. Both are also under Settings → Application → **Terminal Command**, and the last step of the first-run setup offers to install the command (on by default; macOS asks for your password when you finish).
- `cresoedit notes.txt` for a file that does not exist yet opens an empty tab for it (macOS and Linux); the file is created when you save. A path whose folder does not exist still shows "Cannot open …".
- macOS: CresoEdit now shows up under **Open With** in Finder for text and source files and for folders, without becoming the default app for any of them. Dropping files or folders on the Dock icon and `open -a CresoEdit <path>` open them, too.
- Files and folders copied in the Explorer now paste as files in Finder and in Linux file managers (Dolphin, Files, and others). Pasted into the agent composer, they become attachments as if dragged in; pasted into a text field, they still insert their paths.

### Window, shortcuts, and onboarding

- The first-run onboarding stays open until you finish it, press **Skip**, or press Escape. Maximizing the window, going fullscreen, or clicking outside the card no longer closes it, and if it closes any other way (for example a crash), it shows again on the next start. On Linux, the title bar (window buttons, dragging, double-click to maximize, and the menu button) stays usable while any dialog is open.
- Shortcuts keep working after you hide the sidebar while typing in it (for example in the Project Manager's filter): the focus moves to the editor instead of getting lost until the next click. If anything else holding the focus disappears, the focus falls back to the window, so shortcuts stay available.
- Long status bar messages, such as a multi-line Git error, stay on one line inside the bar and end with "…" when they do not fit. They no longer spill over the bar or push the controls on the right out of the window; the message gives up its room before the Git branch, identity, and file path do. Hover it to read the full message.

### Linux

- GNOME Software, KDE Discover, and other software centers now show Linux screenshots of CresoEdit, links to help and contributing, and a link to the release notes of each version, instead of only the icon.
- Mac keyboards work better with the macOS shortcut style. Settings → Keyboard Shortcuts and the onboarding explain what to do when Cmd acts like Alt, and the new **Capture desktop shortcuts** setting (off by default, Wayland) lets `Super+I`, `Super+P`, `Super+L`, `Super+V` and other combinations the desktop keeps for itself reach CresoEdit while its window is focused.
- Installs from a distribution package, such as the AUR package `cresoedit-bin`, still check for updates once a day, but no longer try to replace their files: the notice says to update with your package manager and links to the release notes. **Check for Updates…** shows the same notice.

## 2.2.0

### Linux

- CresoEdit now runs on Linux (Wayland and X11, x86_64 and aarch64). Download it as an AppImage, a `.deb` package, or a `.tar.gz` archive from the release page.
- On first start you choose a shortcut style: the usual Linux shortcuts on Ctrl, or the macOS layout with the Super key in place of Cmd. Change it later under Settings → Keybindings.
- The window has its own title bar with the window buttons and a menu button for the app menus.
- Files and screenshots copied in a file manager paste into the Explorer and the agent composer.
- `cresoedit <file or folder>` in a terminal opens it in the running window.
- Updates come from inside the app: CresoEdit looks for a new release once a day (Settings → Application → Updates, or **Check for Updates…** in the menu). An AppImage or `.tar.gz` install updates itself and offers a restart; a `.deb` install downloads the new package for the system's installer.
- Settings, data, and logs follow the XDG folders (`~/.config/cresoedit`, `~/.local/share/cresoedit`, `~/.local/state/cresoedit`).
- Dictation uses a local Whisper model, because Linux has no system dictation. Native extensions (Color Picker, Image Editor, Joplin, PDF Viewer) are not available on Linux yet.

### License

- CresoEdit is now licensed under the GNU General Public License v3.0 or later (previously MIT). The license notices now name espeak-ng, the speech engine behind Piper read-aloud voices.

### Agents

- Claude now cancels a wake-up it scheduled only as a fallback ("in 30 minutes or when the task finishes") once the background work is done. The chat stops showing "Waiting · wakes …", and Creso Pilot and agent reviews no longer wait for a wake-up that is not needed anymore.
- Agent CLIs you turned off under Settings → Agents no longer trigger the "CLI update available" notice or count toward **Update All**.

## 2.1.0

### PDF Viewer

- New **PDF Viewer** extension: after installing it under **Extensions** (search `pdf`), `.pdf` files open in their own tab. Scroll and zoom (⌘+, ⌘−, ⌘0 fits the width, or pinch), type a page number to jump, drag to select text and copy it with ⌘C, Select All with ⌘A, and search with ⌘F in the same find bar as text tabs. **Pages** shows thumbnails where you rotate, delete, and drag pages into a new order (⌘/Shift-click selects several); **Highlight** (⌘⇧H) marks the selected text in one of four colors. Edits show at once and can be undone; ⌘S saves them into the PDF and **Save As…** writes a copy. Instant autosave does not apply to PDFs. If the file changed on disk in the meantime, saving keeps your edits and offers **Save As…**. Password-protected PDFs show a clear message.
- Without the extension, a PDF tab shows a button that opens **Extensions** filtered to PDF Viewer instead of unreadable text.
- Image and PDF tabs share one preview toolbar; Settings → Editor → **Previews** → **Preview toolbar position** moves it for both.

### Agents

- New agent providers: **GitHub Copilot CLI**, **Qwen Code**, and **xAI Grok Build**. Install and update them under Settings → Agents, chat with them like any other agent, switch models, and keep several accounts as separate profiles. Copilot and Grok sign in from the app through the browser; Qwen Code signs in with `/auth` in a terminal. A different `grok` program (the community `grok-cli`) is reported as such instead of being used.
- Picking a slash command in the `/` menu with Enter now puts it into the prompt so you can describe what you want after it (for example `/work-issue fix the login bug`); press Enter again to send. Shift+Enter still runs a command without arguments right away.
- Claude now comes back on its own like in its CLI: a wake-up it schedules (for example with a self-paced `/loop`) and background work it said it would report on (background commands, monitors) keep the chat's agent running until they are done, also for chats without an open window. Instead of "Ready", such a chat shows "Background · 1 task" or "Waiting · wakes 21:36" with its own status color (also in the chat list), and above the composer a highlighted box lists "Wakes up at 21:36 · reason" and the running background tasks with a Stop button. When Claude starts a turn by itself, the chat shows why ("Scheduled wake-up", "Background task finished") and works as usual; Stop interrupts that turn too. Chats with no pending work are still closed after their turn.
- Creso Pilot, agent PR reviews, and "Fix and merge with agent" no longer give up when the agent ends a turn to wait for a background task or its own wake-up: they wait until the agent comes back with its answer. An error or pressing Stop still ends the run right away, and a wake-up that never fires stops the wait 10 minutes after its time.

### Creso Pilot

- Replying to a Creso Pilot chat after its run ended works again instead of failing with "No such file or directory". The Pilot recreates the issue's worktree at the same place: on the issue branch if it still exists or was pushed, otherwise on a fresh issue branch from the base branch. The chat keeps its history. The same applies to "Fix and merge with agent" chats. Other chats whose folder is gone now say so plainly.
- Failed Creso Pilot issues have a **Retry** button in Results (**Retry failed** for several at once). The issue goes back to the front of the queue, and when the Pilot takes it, the agent continues in the chat of the failed run on the same branch: it is told why the run stopped and asked to finish the issue, not to leave work running in the background, and to report when it is done. If that chat was archived, the Pilot restores it first and continues it there, so the agent keeps its history. A continued chat runs without approval prompts again, also after a restart of CresoEdit. Only if the chat was deleted (or another provider is first in line) does a new chat start with the full workflow and the reason. A failed run now keeps its local issue branch, so commits that were not pushed are still there for the retry.
- Stopping Creso Pilot while an agent works no longer throws the run away: the issue goes back to the front of the queue with its chat, worktree, and branch, and the next Play continues in the same chat (restored first if you archived it), telling the agent it was stopped and asking it to finish and report.
- Pressing Play in Creso Pilot with a base branch that is not on `origin` yet now stops right away with "The base branch … is not on origin. Push it, then press Play again." No issue is taken or labeled.

### Editor

- When **Format Document** or Format on save finds that the formatter is not installed (Biome, Prettier, Ruff, shfmt, clang-format, rustfmt, or gofmt), a dialog names the tool and offers **Install**: it installs it with Homebrew (or `rustup` for rustfmt, Go for gofmt), shows the progress and any error, and formats the document right away. Without Homebrew it shows the command to copy and a link to the tool's install page. On save the dialog has **Don't show again** per tool; Settings → Editor → **Missing formatter prompts** → **Reset** asks again.
- New **Fold** (⌥⌘[), **Unfold** (⌥⌘]), **Fold All** (⌘K ⌘0), and **Unfold All** (⌘K ⌘J) commands, also in the command palette and Settings → Keybindings. They work in every language with fold toggles in the gutter, including multi-line JSON objects and arrays. Fold again to fold the block around the current one.

## 2.0.0

### Creso Pilot and pull requests

- New **Pull requests** view in the fullscreen AI workspace (rail entry above the chats): the repository's open PRs with author, branches, checks, review state, and draft flag. Open a PR to read its description, checks, reviews, and comments, open its changed files in the diff view, comment, approve, request changes, merge (squash, merge commit, or rebase, optionally deleting the branch), or check out its branch (open editors with unsaved edits are protected). Everything goes through the GitHub CLI (`gh`); nothing runs while the view is closed.
- When merging a PR fails (for example because of conflicts), **Fix and merge with agent** starts an agent chat in a separate worktree of the PR branch: it resolves what blocks the merge, runs the checks, pushes, and merges. The worktree is removed once the PR is merged or closed. Error messages in the PR and Pilot views have a **Copy** button.
- **Review with agent** on a PR starts a normal agent chat that reviews it (Codex uses its `/review`). When the review is done, its findings are posted to the PR as one review comment marked as written by an agent. Turn this off under Settings → Agents → GitHub → **Post agent reviews to GitHub** (on by default). Clicking it again for the same PR and agent reuses that review chat. Approve and Request changes are disabled on your own pull requests, which GitHub does not allow.
- Settings → Agents → GitHub shows whether `gh` is installed and signed in, installs it with Homebrew, and runs `gh auth login` in the built-in terminal.
- New **Creso Pilot** view in the fullscreen AI workspace works through a project's agent-ready GitHub issues on its own, one at a time: press Play and it picks issues labeled `agent:ready` (`priority` first, then oldest, waiting for `Depends on #N`), runs each in its own Git worktree outside the project as a normal full-auto agent chat you can follow live, and ends with an open PR (default) or a merge into the base branch. Agents post product questions on the issue and label it `agent:blocked`; the Pilot then moves on. Results, the queue, and a per-project manual test list written by the agent are shown in the view.
- Pilot settings per project (Pilot view → Settings): ordered provider list (each with an account and a model picked from the list the provider's CLI reports, fetched automatically) with fallback when a provider fails or hits its usage limit (retry every 5 minutes when none is available), per-issue provider override from the queue, pickup label, base branch (picked from the repository's branches), what happens when an issue is done, environment variables for runs (e.g. a shared `CARGO_TARGET_DIR`), and an editable workflow prompt (**Edit in editor** opens it as a file; **Reset to default**). The settings are laid out in labeled sections. See the new guide `docs/creso-pilot.md` (Docs button in both views). A warning must be confirmed once per project before agents run without asking; it can be revoked in the settings.
- Desktop notifications when an issue is done, the queue is empty, or no provider is available (can be turned off), and a small status indicator in the sidebar while the Pilot runs or is paused.
- The Remote Companion has a **Pilot** tab per workspace: state, the current issue with phase, provider, and elapsed time (linking to its live chat), the queue, recent results with GitHub links, and the manual test list. Finished issues and "no provider available" show up as alerts. Once the Pilot is set up on the desktop, it can be started, paused, and stopped from the phone.

### Performance

- Typing in one split pane really no longer redraws the other panes. Typing with instant autosave also no longer redraws the workspace and the Git sidebar on every keystroke.
- Typing with the Git sidebar open no longer redraws the sidebar on every keystroke; it redraws only when the Git state it shows changes.

### Editor

- New **Show whitespace** setting (Settings → Editor, off by default) draws faint markers for spaces and tabs. Toggle it from the View menu or with **Editor: Toggle Show Whitespace** in Quick Open (`>`).
- Code editors show indent guides: a faint vertical line per indentation level that follows the file's indentation width and runs through blank lines, with the guide of the block at the cursor drawn stronger. Turn them off under Settings → Editor → Indent guides.
- New setting **Bracket pair colors** (Settings → Editor, off by default): matching `()`, `[]` and `{}` in code are colored by nesting depth using the theme's colors, and a closing bracket with no opener stands out. Brackets in strings and comments are left alone. Large files are skipped.
- A minimap at the right edge of each editor shows the whole file in syntax colors, with the visible area, Git changes, Find in File matches, and the selection. Click it to jump, or drag the visible area to scroll. Turn it off or change its width in Settings → Editor, or use **Toggle Minimap**. Very large files and files with very long lines don't show it.
- Sticky scroll: while you scroll through a long function or class, its first line stays pinned at the top of the editor, outermost scope first. Click a pinned line to jump to it. Turn it on in Settings → Editor (**Sticky scroll**), and set how many lines can be pinned with **Sticky scroll max lines** (default 5).
- Select All Occurrences (⌃⌘G) puts a cursor on every match of the selection, or of the word under the cursor. It is in the Edit menu and in Quick Open (`>`), and the status bar says so when it stops at 500 cursors.
- Add Cursor Above / Below and Select Next Occurrence are now in the Edit menu, and you can rebind them in Settings → Keybindings. A changed shortcut keeps working after a restart.
- The editor follows a project's `.editorconfig`: indentation (spaces or tabs, and width) per file, line endings on every save, and trailing whitespace and the final newline when you save with Cmd+S or Save & Close. Turn it off under Settings → Editor → EditorConfig.
- The Tab size setting now applies to the editor; before, the editor always indented with 2 spaces.
- Format Document now formats C and C++ with clang-format (using the project's `.clang-format`) and CSS, SCSS, HTML, Markdown, and YAML with Prettier, using the project's own Prettier from `node_modules` when there is one.
- JavaScript, TypeScript, and JSON are formatted with Prettier when the project has a Prettier config and no Biome config; Biome is still the default.
- New **Format on save** setting (Settings → Editor, off by default): ⌘S and Save & Close format the file first, while autosave never does. If the formatter is missing, slow, or fails, the file is saved unformatted and the status bar says why.
- The status bar names the formatter that ran, for example "Formatted with rustfmt" or "Saved: main.rs (formatted with rustfmt)".
- Escape in the editor collapses extra cursors back to one again, after ⌘D, Select All Occurrences, or Alt-click.
- New Outline sidebar tab (Cmd+Shift+E, or "Outline: Show Sidebar" in the command palette): it lists the classes, functions, methods, and constants of the active file, highlights the one the cursor is in, filters by name, and jumps to a symbol on click.

### Tasks

- Save commands such as `cargo test` or `npm run dev` as named tasks for each project and run them with Run Task (⌘⌥R, the command palette, or the ▶ Run Task button in the terminal panel). Add, edit, rename, and delete tasks right in the picker; they are stored in `.cresoedit/tasks.toml` in the project.
- Each task runs in its own terminal tab with its working directory and environment variables. The tab shows whether the task is running or how it ended (with the exit code), Stop ends it, and running it again restarts it in the same tab.
- Settings → Tasks lists the project's tasks and can open the tasks file in the editor or copy its path.
- Snippets from your snippet files and the project's `.vscode/*.code-snippets` appear in the completion menu. Accepting one inserts it with placeholders: Tab and Shift-Tab move between them, and Esc ends the snippet. Use **Snippets: Configure Snippets** to edit the snippet file for the current language, or turn snippets off under Settings → Editor.

### Security

- Updated the WebAssembly runtime used by language packs and Wasm extensions to fix nine security advisories.

## 1.6.0

### Editor

- Markdown preview keeps its scroll position when you switch tabs and come back.
- Open Local History to compare earlier versions of a file and restore a version.
- Hovering over a URL shows a compact shortcut tooltip right away, just above the link; it stays put instead of trailing the pointer.
- The URL tooltip follows the hovered link while holding Cmd/Ctrl.
- Cmd/Ctrl-click opens only the URL you clicked, even when the text cursor is on another link.

### Agents

- AI commit messages with Cursor are much faster: they now use a small, fast model (such as Luna, Haiku, or Flash) instead of the first high-effort model in Cursor's list.
- Pasted text, terminal selections, code snippets, and plan checklists show their icons again instead of an empty space.
- Skills inserted with `/` show a skill icon in the prompt and the chat instead of a file icon.
- Agent tab tooltips stay on one short line while a long, multi-line tool call (such as a shell script) is running.
- Stopping a running agent turn leaves a “Stopped by user.” note in the chat that is kept after reopening it.
- The chat sidebar in the fullscreen AI Workspace can be collapsed; hovering the left edge slides it back out until you move away.
- Hovering a chat tab shows its title on one line, cut after 64 characters by default; change the length under Settings → Agents → Chat tooltip length.
- Archived chats show the date and time of their last change. Settings → Agents → Clock format picks a 12- or 24-hour clock or follows your system.
- Delete all archived chats in the archive view (or only those for the selected provider filter) after a confirmation.
- Planned messages survive closing and reopening CresoEdit. Any whose send time passed while the app was closed are sent right after you reopen the project.
- Queued messages survive closing and reopening CresoEdit. If the agent was still working through the queue, it picks up where it left off; a paused queue stays paused until you send it.
- Scheduled prompts reconnect to idle agent chats before sending and wait their turn if the agent is busy.
- Planned messages now also send when the project's window is closed, as long as CresoEdit is running (for example for projects pinned for Remote Companion).
- Undo the file changes from a single agent message across all providers, preserving later edits where possible.
- Composer buttons no longer flicker on hover while a voice dictation is recording.
- Claude and other ACP agent chats no longer get stuck showing "working" after a reply finishes; Stop now also releases a chat that is stuck this way, so queued and Send now messages go out again.
- Typing `/` in the agent composer now also lists the agent's own slash commands (for example Claude Code's `/compact` or `/review`, including custom commands); Enter runs a command, or inserts it when it needs arguments.
- Slash commands keep working when files are attached to the message.
- Codex chats now offer `/compact`, `/review` (uncommitted changes, or what you describe after it) and your Codex skills in the `/` menu.
- The `/` menu lists an agent's commands right away in new or reconnecting chats, using the list that agent last reported in the project.

### Remote Companion

- Scheduled agent prompts (clock / send-at time) now appear in the Remote Companion chat, with Send now and Remove.

### Performance

- Typing in the editor triggers fewer redraws of the open agent chat.
- Scrolling the agent chat in the side dock no longer redraws the editor panes next to it, and typing or moving the cursor in one split pane no longer redraws the other panes.
- Typing in the editor and scrolling the agent dock no longer redraw the sidebar, and scrolling the Explorer no longer redraws the editor.
- Agent chats scroll more smoothly, and typing in the chat input no longer redraws the messages above it.
- With interface zoom other than 100%, tooltips and the sidebars no longer flicker between a small and a large text size.

- Closing a terminal tab no longer freezes the window briefly while the shell shuts down, and closed shells no longer linger as zombie processes.
- Open files outside the project folder (for example on a network drive or in iCloud) are checked for outside changes in the background, so a slow drive can no longer stall the editor.
- Color swatches stay in place while you type instead of flickering on every keystroke.
- Typing stays smooth when the active file lives outside the project folder or behind a symlink, and the agent composer no longer checks the dictation model file on every frame.
- Remote Companion uses less CPU while a phone is connected to a repository with many changed files, and typing no longer updates the window title on every keystroke.

## 1.5.0

### Updates

- Automatic update checks now run every hour while CresoEdit is open (was every 4 hours).

### Performance

- Updated the UI toolkit to gpui-kit 0.12, which brings editor fixes for code folding, hover popovers and IME input, and keeps screen-reader support fast in large files.
- Scrolling files with very long lines (such as SQL dumps or minified bundles) stays smooth, even with a free-spinning mouse wheel. CresoEdit now lays out only the visible part of each long line instead of the whole line on every frame.
- Typing in very large files no longer drops frames, and each open file keeps one copy of its text in memory instead of three. Saving writes large files straight to disk without building them in memory first.
- Large agent chat archives use less memory at startup. The archive list loads from metadata, and CresoEdit reads a chat's messages when you open it on desktop or in Remote Companion.
- Eliminated multi-second editor freezes while scrolling or typing with multiple windows and active agents by batching/yielding agent stream events, checking persistence throttle before cloning chat stores, coalescing background chat saves into compact JSON, offloading Remote Companion snapshot syncing with shared `Arc` messages, and removing full-file string copies on editor scroll/render and keystroke completions.
- Split active and archived agent chats into separate per-workspace files (`<hash>.json` and `<hash>.archive.json`) with automatic migration so live chat saves only write active conversations instead of rewriting unchanged archived history.
- Made opening, scrolling, hovering, and editing very large files (such as multi-megabyte SQL dumps) smooth by automatically switching oversized or very-long-line buffers to plain text without soft wrap, bounding URL/color/symbol/completion/selection-occurrence work, culling color-swatch and URL-cursor overlays to the visible viewport, and moving hover/definition copies off the UI thread.
- Eliminated per-frame filesystem syscalls in inline Git blame, the Explorer tree, and the Projects panel, stopped `Shift` keystrokes from re-rendering the full workspace, eliminated redundant `projects.toml` writes and watcher self-reload echoes on autosave, and gated periodic Git status polls so unchanged ticks do zero UI work or redundant gutter/blame diffs.

### Editor

- Added a **Color picker file extensions** setting (under Settings → Editor) to restrict inline color previews and the color picker to specific file formats (e.g. `json, css`), or leave empty for all files.
- Added a **Symbol search & Go to Definition** toggle (under Settings → Editor) to disable project symbol indexing, Quick Open symbol search (`@` / `#`), symbol hover previews, and `⌘Click` / `F12` Go-to-Definition.
- Clicking a Project Search result centers the match in the editor even when the file is already open.

### Agents

- Plan agent prompts for later with a clock in the composer (desktop): type hour and minute, or nudge with ↑/↓. Scheduled messages send automatically while CresoEdit stays open; turn the feature off under Settings → Agents.
- Switch providers from the chat header and keep working in the same tab. Your next message includes recent conversation history to give the new provider context.
- The first prompt appears in the chat while the agent connects, on desktop and in the Remote Companion. Later prompts wait in the queue.
- Long own prompts in agent chat start collapsed (~5 lines) with Show more / Show less, on desktop and in the mobile Remote Companion.

### Explorer

- Clicking the first folder in a compacted path (`folder/nested`) collapses the chain again when it is expanded.
- Right-click a file or folder in the Explorer (or an editor tab) to copy its absolute or project-relative path.
- Right-click a file or folder in the Explorer, or a terminal session tab, to open Terminal.app or a new integrated terminal tab in that folder.

### Git

- Switching or merging branches now matches standard Git (and Cursor / VS Code) by allowing tracked files on the target branch to overwrite locally gitignored files (such as build artifacts like `mix-manifest.json` after removing them from Git and adding them to `.gitignore`), while still protecting modified and non-ignored untracked files.

### Themes

- Added six low-glare **Matte** light themes (Creso Linen, Creso Mist, Creso Sage, Creso Dusk Rose, Creso E-Ink, and Creso Sand) with a `Matte` category badge and category filtering in the theme picker.

## 1.4.0

### Performance

- Keep typing and editing normally while the integrated terminal streams output. Terminal frames are prepared in the background, the terminal refreshes up to about 30 times per second, and plain text is drawn in runs.
- In three 15-second `seq` runs on an Apple M3 Pro with the CresoEdit project open, the new build used about 383 MiB of macOS memory footprint under load, down from 427–428 MiB in 1.3.0. App CPU use fell from 109–110% to 105–106% of one core. Both builds processed about 22 million numbers in the final run.
- Reduced editor and sidebar redraws by updating streaming replies and the elapsed timer directly in the Agent Dock and fullscreen chat.
- Cut language-pack startup memory by ~98% (~334 MB down to ~5 MB when all 28 language packs are installed) and startup loading time from ~2 s to ~10 ms by loading Tree-sitter grammars on demand when you first open a language, while also sharing one WebAssembly engine across editor add-ons.
- Reduced the macOS ARM64 app binary from 97.0 MiB to 58.7 MiB (39% smaller) and logo texture memory from ~16 MB to ~256 KB by moving unused branding variants out of the bundle and optimizing the embedded app icon.
- Made typing in large files noticeably smoother by moving symbol updates, Git gutter/blame diffs, and URL link scanning off the UI thread with a single shared buffer snapshot, and cutting unnecessary full-window re-renders.
- Made project symbol indexing more memory-efficient and incremental on file edits, limited automatic disk reloads to only the open tabs that actually changed, and eliminated idle Remote Companion background cloning and diffing when nothing changed or no device is connected.

### Extensions

- The sidebar shows a flush-left Languages heading and compact rows with file types, installed versions, and Remove in the row menu.

### Agents

- Pressing ⌘L once in the fullscreen AI workspace returns to the editor with the Agent Dock open.
- Codex rewind shows when only the chat can be rewound and warns about unrecorded file changes. Codex prefers edits that CresoEdit can restore.
- Desktop agent chats now show a collapsible “Changed files” bar above the composer listing files edited in that chat with live Git `+added / -removed` counts; click a file to open its Git diff in the center viewer (or open the file directly in the editor).
- After switching Codex/Cursor/Claude accounts mid-chat, the next message (e.g. “continue”) includes the prior conversation so the new CLI session still has context.
- Agent chats keep recent in-progress replies across app crashes by checkpointing while a turn is still streaming.
- Desktop tool-call groups use less indentation. Expand a row to read the full command, and scroll its details independently of the chat.
- In desktop chats, short sequences of tool calls appear directly and longer ones show a compact progress summary. Expand a call to see its output and open affected files.

### Remote Companion

- In Settings → Remote, the project-add buttons sit together on the right below the Always-Available Projects description.
- Keep the newest chats at the top of the mobile chat list after restarting CresoEdit.
- Pin projects as always-available in Settings → Remote (or via the globe toggle in the Projects sidebar) so you can start chats, send prompts, approve plans/permissions, and inspect Git status from your phone even when no desktop window is open for that project — with seamless live handover when opening or closing desktop windows.
- Send any queued message immediately from the phone, stopping the current agent turn if needed.
- See every waiting message in the mobile queue and edit it before it sends.
- Agent replies display local file references with compact filenames and line ranges on mobile.
- Numbered and nested checklists show their checkboxes and hierarchy on mobile.
- The mobile chat stays responsive while streaming code blocks with extra formatting information.

## 1.3.0

### Settings

- `config.toml` is saved as one contiguous `# share` block (nested prefs inline) then `# don't share` (identities, paths, layout). Settings → Application can copy shareable settings or the full file to the clipboard.

### Help

- Report a bug from Help, Quick Open, or Settings → Application and review optional app diagnostics before sharing. After a crash, open the report directly from the recovery notice.

### Agents

- Paste files copied in Finder or screenshots from the macOS clipboard into the agent prompt with ⌘V or Ctrl+V.
- Type `/` in agent chat to find saved skills or create one. Press Enter to add a compact skill chip or Shift+Enter to insert editable text.
- Open Skills settings from Quick Open with `⌘T` → `>Skills`.
- All agent provider logos share the same 64×64 frame and padding, so OpenCode/Pi no longer look oversized.

### Explorer

- Paste Finder files or folders and clipboard screenshots into the selected Explorer folder with ⌘V.
- Switching to a tab whose file is off-screen in the sidebar scrolls that file to the middle of the tree (instead of only to the edge).

### Git

- Background auto-fetch now refreshes the current branch’s upstream often, and runs a full `fetch --all` only about every 5 minutes (and when opening the branch picker). That keeps ahead/behind on other branches useful without spamming “Automatic git fetch failed” on remotes with case-colliding branch names (common on macOS).
- Clicking a changed image in the Git sidebar shows a before/after preview instead of a binary-file stub. New or deleted images open a single-side preview.
- Repository/submodule reorder arrows (`↑`/`↓`) only appear when you hover the section header, with “Move section up/down” tooltips, so they are less easy to mistake for sync ahead/behind markers.
- The collapsible **SUBMODULES** list under the root repository always shows every initialized submodule (with **Open**), even when clean; full submodule Git sections still appear only when that submodule has changes or other activity.
- The Git branch switcher and create-branch modals now open centered in the window like every other modal.
- The commit-actions dropdown caret (`▾`) is slightly larger so it reads more clearly next to the commit button.

### Editor

- Open tabs whose files live outside the project folder also reload when those files change on disk (same automatic refresh as in-project tabs).
- Cmd-click or press `F12` on classes, traits, interfaces, functions, methods, or imports/paths to jump straight to their definition across the project without a language server (with full PHP `namespace`, `use`, and `composer.json` PSR-4 support alongside Rust, TypeScript/JavaScript, Python, Go, and more), plus hover signature previews and a picker when multiple definitions match.
- Jump to `:line`, `file:line`, `@symbol` (current file), or `#symbol` (whole project) directly from Quick Open (`⌘T`).
- A compact breadcrumb bar above the editor shows the current file path and enclosing class/method; click a folder to reveal it in the Explorer or click a symbol to jump within the file.
- Toggle line comments on the current line or selection with `⌘/` (including `⇧⌘7` on German keyboards).
- Reopen recently closed tabs with `⌘⇧W` (`Close Window` moves to `⌥⌘W`), switch tabs with `⌥⌘←` / `⌥⌘→`, scroll overflowing tab bars with `‹` / `›` arrows or the open-tabs menu (`▾`), and keep the active tab scrolled into view. The redundant `✦ AI` button in the tab bar has been removed.
- Cmd-click `file:line` paths (including PHP stack traces) in the integrated terminal to jump straight to that file and line in the editor.
- Replacing an image file on disk (same path) refreshes the preview after reload or reopen, instead of keeping the old cached pixels until restart.

## 1.2.2

### Agents

- Start OpenCode and Pi chats from CresoEdit and install their CLIs in Settings → Agents.
- OpenCode and Pi show their logos alongside the other agent providers, with clearer model setup instructions.
- Last-used model, thinking/effort, and approval mode (Ask / Auto / Full Auto) are
  remembered per project (and still per provider), so private and work workspaces
  can keep different defaults.

### Git

- Staging or unstaging a file (`+` / `−`) moves it in the Changes list immediately;
  if the Git command fails, the list rolls back.
- After `git init` / `git clone` in the open folder, the repository (and any bound
  Git profile) is picked up automatically — no workspace switch required. Ongoing
  Git status refreshes no longer tear down and rebuild the Git UI.
- The AI commit-message button is wider so its loading spinner is no longer clipped.
- ↑/↓ in the commit message field recalls recent messages for that repository from
  saved history and, when needed, from the repo’s own git log — not from other
  projects.

### Editor

- The empty-editor welcome actions (`Open Project Folder`, `Project Manager`) stay
  inside the editor column and wrap when space is tight, so they no longer draw
  over the agent dock.

### Explorer

- Dragging files or folders from Finder onto the sidebar copies them into the
  hovered project folder (or the parent of a hovered file) instead of only
  opening them in the editor.
- The Explorer toolbar has a Collapse All Folders button (also available as
  Files: Collapse All Folders in the command palette) that folds every open
  directory in the current project.

## 1.2.1

### Quick Open

- Quick Open (`⌘T`) keeps matching files when the query contains uppercase
  letters (search is always case-insensitive).

### Updates

- The bottom-right update toast stays open with a loading spinner while an update
  downloads and installs, instead of disappearing until relaunch.

### macOS

- Release builds are now signed with an Apple Developer ID certificate and
  notarized, so macOS opens CresoEdit without a Gatekeeper warning and preserves
  microphone permissions across updates.

## 1.2.0

### Git

- Opening a change from the Git sidebar now live-updates when an agent or other
  process edits that file on disk (same automatic refresh as open editor tabs).

### Agents

- Agent chat titles from providers or rename are capped at 255 characters and truncated when longer.
- Agent dock chat tabs use a compact equal title width with slightly smaller type; longer names truncate instead of stretching the tab.
- New installs open the agent dock a bit narrower by default (still resizable).
- Sending a follow-up message while a Cursor plan is waiting for Accept/Reject
  dismisses the plan and sends the prompt instead of quietly queueing it forever.

### Remote

- Connect a phone or mobile browser in **Settings → Remote** via QR-code pairing to monitor live agent chats across all open projects, approve permissions and plans, switch models, start new chats, browse archived chats, and view uncommitted Git files over your local network or an optional HTTPS reverse proxy.

### Onboarding

- First launch opens a short setup wizard: welcome, color theme, open a project, agents and shortcuts, then tips for speech, settings, Remote Companion, and starring the GitHub repo.

### Updates

- See what's changed when CresoEdit relaunches after an update, with a direct link
  to the release on GitHub.

### Image Editor

- Install the Image Editor add-on to select and crop part of a PNG or JPEG
  directly in the image preview, then save the result as a new file.
- Crop starts with the entire image selected and lets you drag any edge or corner.
- Resize PNG and JPEG images proportionally in the Image Editor. Compress PNGs
  losslessly or adjust JPEG quality, then see the file size after saving a copy.
- Resize & Compress shows the original image at full detail while you adjust
  the export settings.
- Add colored arrows, rectangles, and circles to images with Annotate.

## 1.1.5

### Agents

- Press ⌘I repeatedly to switch between the Fullscreen AI Workspace and an
  open Git diff without closing the diff.
- Pasted text, editor/terminal selections, and attached files now insert as
  inline chips at the cursor position inside the agent prompt, expand in place
  when sent, and stay inline in the chat history (while screenshots remain as
  thumbnail previews above the composer).

### Terminal

- Long terminal lines wrap at the visible panel width again: column count now
  accounts for the sidebar, agent dock, and panel padding instead of clipping
  text past the right edge.
- Narrowing and then widening the terminal reflows soft-wrapped lines instead of
  permanently truncating text that no longer fit.

### Git

- Browse recent commit messages with ↑ and ↓ in the Source Control commit
  field. Each repository and submodule remembers its own history across branch
  switches and app restarts.
- Opening a change, conflict, or commit from the Git sidebar leaves the
  Fullscreen AI Workspace so the diff pane is visible again (same as opening a
  file from the explorer).
- Submodules with local changes, unpushed/unpulled commits, unpublished
  branches, merges/rebases, or stashes now appear as full collapsible
  repository sections in the Source Control sidebar (with Commit, Publish
  Branch, Sync, Branch Switcher, History, Stashes, and AI commit messages),
  detected directly inside each submodule regardless of `.gitmodules` ignore
  rules.
- Each workspace now remembers which Git repository/submodule sections,
  `STASHES`, and `SUBMODULES` drawers are collapsed, and lets you reorder
  repository and submodule sections via drag-and-drop or `↑`/`↓` controls
  (persisted per workspace across restarts).
- Staging a submodule update (`+`) now moves it into **STAGED CHANGES** (and
  conflicted submodules appear in **CONFLICTS**), while **SUBMODULES** only
  lists unstaged/untracked submodule entries — avoiding duplicate staged and
  unstaged rows in the same group.
- Clicking **Open** on a submodule entry (or in a submodule repository header)
  now switches to the Files sidebar and reveals and expands that submodule
  folder instead of trying to open it as a text file.
- Fixed right-click context menu actions (**Discard…**, **Stage**, **Unstage**,
  **Ours**, **Theirs**, **Open**) in the Git sidebar silently doing nothing
  because the sidebar focus handle was only mounted in the Files tab.
- Fixed a Git operation queue deadlock where queueing a Discard, Branch Switch,
  or Pull behind a background refresh left the panel stuck indefinitely (and
  falsely displayed **Publishing…** on branches without an upstream); automatic
  background fetches now run only on their periodic interval with a 15-second
  timeout and never block on stdin.

### Quick Open

- Quick Open (`⌘T`) includes Git-tracked files even when their path is listed in
  `.gitignore`, and keeps those tracked files when the index hits its size cap
  so searches like `LocalConfiguration` still work in large TYPO3 trees.
- Quick Open result rows use the full card width for the path and truncate with
  an ellipsis instead of wrapping early and leaving empty space on the right.

## 1.1.4

### Agents

- Pasting more than 40 lines into an agent prompt attaches the text as a
  context chip named from the first word (e.g. `@error (52 lines)`) instead of
  dumping it into the input; `⌘⇧V` still pastes plain text.
- Right-click an agent chat tab to rename it; the name is saved with the
  workspace chat and won’t be overwritten by later provider title updates.
- Switching projects unloads the previous workspace’s agent chats and restores
  only that project’s tabs, so the dock no longer keeps showing the old
  conversation.

### Editor

- Switching projects replaces open editor tabs with that project’s saved files
  instead of keeping the previous workspace’s tabs open.
- Opening a file updates the tab multi-select to that tab, so the previous file
  is no longer left highlighted and Shift-click ranges from the newly opened
  tab instead of jumping back.

### Explorer

- Multi-selected Explorer rows show the accent again, and the open file stays
  marked. Switching tabs syncs the Explorer selection to the active file so a
  leftover selection cannot leave a second file highlighted.

### Project Search

- Clicking a Project Search result selects the match in the editor and keeps
  that result highlighted in the sidebar.
- Project Search can show Replace (same toggle as in-file Find) with a
  Replace All action that updates open editors and writes matching files on
  disk after confirmation. The Replace All button matches the replace field
  height.

### Git

- Inline Git blame shows the author, relative date, and commit summary at the
  end of the active cursor line in tracked files (marking unsaved or new lines
  as uncommitted). Toggle it in Settings → Editor, the Git panel menu, or the
  command palette (`Git: Toggle Inline Blame`).
- Git Sync, Pull, Push, and Commit now match VS Code / Cursor behavior: Sync
  runs `git pull` cleanly (respecting Git config, optional Auto-Stash and Rebase
  when Sync), skips pushing when already up to date, auto-publishes branches
  without an upstream, retries transient Git locks, and queues operations so
  background auto-fetch never collides with user actions.
- Added VS Code / Cursor-style error and confirmation modals (with expandable
  full Git command output, Smart Commit, Confirm Sync, and rebased-branch
  warnings), and unsaved editor tabs no longer block Pull or Sync.
- Added a clickable Sync / Publish button with incoming/outgoing arrows
  (`↻ ↓N ↑M` / `☁↑`) beside the branch name in the bottom status bar.
- Cleaned up the Git sidebar header into a single compact row (branch pill,
  Changes / History toggle, refresh, and `···` More Actions menu including
  Create Branch From…), aligned the AI and Commit action buttons, expanded
  untracked folders to show individual files (`-uall`), made Stashes and
  Submodules collapsible, and fixed full-row hover highlights in the branch
  switcher.
- Fixed Git Changes context-menu actions (such as right-click → Discard…) not
  firing until the sidebar had focus, and clicking `+`, `−`, or `↶` on any
  selected row now stages, unstages, or discards all selected files in that
  group.

## 1.1.3

### Git

- Branch switcher ··· menu can delete a remote branch (`git push --delete`).

### Terminal

- Shrinking the bottom terminal keeps history: lines above the prompt move into
  scrollback instead of being deleted, and row count follows the real panel
  chrome so the last visible line is not clipped.
- Text selection in the terminal tracks the mouse again: cells use the measured
  monospace width for painting and hit-testing, so the highlight no longer runs
  ahead of the cursor.
- Click an underlined `http(s)` or `www.` link in the terminal to open it in
  your browser (**⌘-click** / Ctrl-click also works).

### Explorer

- The Explorer accent highlight follows only the file open in the active
  editor. Multi-select still works for drag and delete, but no longer paints
  extra selected rows beside the current file.
- The Explorer `.gitignore` toggle is remembered across restarts.
- Saving a file no longer briefly flashes the internal `.creso-tmp-` write
  copy in the Explorer.

## 1.1.1

- Fixed a Sparkle error that prevented manual and automatic update checks on macOS.
- If you use CresoEdit 1.0.0 or 1.1.0, download the macOS ZIP below, quit
  CresoEdit, and replace `CresoEdit.app` in Applications. Future update checks
  work from CresoEdit 1.1.1 onward.

## 1.1.0

CresoEdit 1.1.0 brings multi-cursor editing, a faster Explorer and Project
Search, and redesigned Settings with search across categories.

### Editor

- Press **⌘D** to select the next occurrence of the current selection and edit
  matches together. Matching text is highlighted, and **Esc** returns to the
  primary cursor.
- **Shift-click** to select a range of tabs in a split and close them together.
  CresoEdit still prompts for unsaved changes as needed.
- **⌘-click** links in Markdown and plain-text files to open them in your browser.
- Open `.xml`, `.xlf`, and `.xliff` files with XML syntax highlighting available
  through the XML language add-on.
- Instant autosave now saves Joplin notes and other editable extension documents.
- Switching from a preview to an already-open tab dismisses the preview and
  highlights the active file in the Explorer.

### Explorer and Project Search

- The Explorer loads folders as you expand them and puts **New File** and
  **New Folder** in its toolbar.
- Create and rename items directly in the file tree. Press **Return** to rename
  a selected file with its base name highlighted. The inline field scrolls with
  the tree and keeps your place in the list. Drag items onto a file to move them
  into that file’s folder.
- Project Search shows matches as it finds them and remembers each project's
  last query, include and exclude filters, and recent search history. Use the
  up and down arrow keys in the search fields to revisit earlier entries.
- The Explorer and Project Search have separate `.gitignore` toggles. Project
  indexing skips large build directories even when ignored files are shown.

### Settings and workspace

- Search all Settings categories from one field. The new **Files** category
  groups autosave, deletion confirmation, and file labels.
- Choose relative paths or file names for the Git changes list and Project Search
  in **Settings → Files**. Right-click the status bar to show the **File Labels**
  toggle or the **Git Profile** indicator.
- Sidebar and agent dock visibility are tracked per window. The integrated
  terminal keeps its bottom line visible.

### Git and agents

- The Git panel groups submodule changes. Open editors refresh more reliably
  after Git operations update files on disk.
- AI commit-message generation gathers staged changes in fewer Git calls.
- Codex sends command and file-change approval requests to CresoEdit. **Auto**
  prompts for requests that cross the sandbox boundary. **Full Auto** approves
  permission requests without prompting.
- **⌘⇧V** pastes plain text into the agent composer. Idle agent processes can
  shut down and restart when needed.
- File links in agent chats open project files in the editor and reveal folders,
  app bundles, and files outside the project in Finder.

## 1.0.0

First stable release for Apple Silicon on macOS 13+.

- Native editor with split view, tabs, quick open, project search, Git panel,
  and integrated terminal.
- AI agents for Codex, Antigravity, Cursor, and Claude Code with CLI management,
  chat history, and speech input.
- Signed extension catalog for syntax highlighting and add-ons. The color
  picker ships with the app bundle.
- Versioned settings, sessions, chat data, and agent profiles. Pre-1.0 `0.x`
  formats are not migrated.
- File and crash logs for debugging, plus signed app updates via Sparkle.
