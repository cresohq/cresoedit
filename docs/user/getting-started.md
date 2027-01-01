# Getting started

CresoEdit is a native code editor for macOS (Apple Silicon, macOS 13 or later), Linux (x86_64 and aarch64, Wayland and X11), and Windows (x64) with built-in agent chats for Claude Code, Codex, and other agent CLIs. It has no telemetry. Shortcuts on this page are the macOS ones; on Linux and Windows use Ctrl in place of `⌘` (see the `keyboard-shortcuts` topic).

## Install

- **macOS:** `brew install --cask cresohq/tap/cresoedit`, or download the ZIP from the latest GitHub release and move `CresoEdit.app` to Applications.
- **Linux:** download the AppImage, the `.deb`, the pacman package (`.pkg.tar.zst`, for Arch-based systems), or the `.tar.gz` from the latest GitHub release. Install the pacman package with `sudo pacman -U ./cresoedit-X.Y.Z-1-x86_64.pkg.tar.zst` (with the name of the downloaded file). The packages need glibc 2.39 or later and a Vulkan or OpenGL ES driver.
- **Linux, `.tar.gz`:** after unpacking, quit any running CresoEdit and start it once from a terminal (`~/.local/bin/cresoedit` when unpacked into `~/.local`). It then writes its full path into the menu entry, so the launcher works even when that folder is not in the `PATH` of your desktop session. Use the full path in keybinds of your desktop (for example Hyprland), too.
- **Windows (x64):** download the setup program or the portable ZIP from the latest GitHub release. Neither needs admin rights or a Visual C++ runtime. Neither has a Windows publisher certificate, so Windows SmartScreen may show **Windows protected your PC** at the first start: choose **More info → Run anyway**. **Smart App Control**, which is often on by default on newer Windows 11 PCs, can block CresoEdit completely, without a **Run anyway** button. Windows has no exception for single apps: CresoEdit then runs only with Smart App Control turned off (**Windows Security → App & browser control → Smart App Control settings**), which lowers the protection for every app on the PC. On an up-to-date Windows 11 you can turn it on again later without reinstalling. If you are not sure, leave it on.
  - **Setup** (`cresoedit-X.Y.Z-windows-x86_64-setup.exe`) installs for your Windows user into `%LOCALAPPDATA%\Programs\CresoEdit`, adds a Start menu entry, and lists CresoEdit under **Installed apps** in Windows Settings. It asks two questions: whether to add **Open with CresoEdit** to the Explorer menu of files and folders, and whether to add `cresoedit` to your `PATH` for terminals. Press Enter for yes, or type `n`. When you install over an earlier version, Enter keeps what you chose then. Afterwards CresoEdit opens and the setup window closes; it stays open only if there is an error or a warning to read. `--no-launch` installs without opening CresoEdit. Without questions: `cresoedit-…-setup.exe --quiet` leaves both off and opens nothing, unless you add `--explorer`, `--path`, or `--launch` (see `--help`).
    Setup uses the Windows registry for your user account only. It still uses Windows PowerShell for Start menu shortcuts and to notify Explorer of environment changes.
  - **Portable ZIP** (`cresoedit-X.Y.Z-windows-x86_64.zip`): a folder to unpack anywhere. Start `CresoEdit\cresoedit.exe`. To use `cresoedit` in a terminal, add the `CresoEdit\bin` folder to your `PATH` yourself. The ZIP changes nothing outside its folder.
- Optional tools: `git` for the Git panel, `gh` (GitHub CLI) for pull requests and Creso Pilot, `ffmpeg` for video and sound playback (the tab [offers to install it](#videos-and-sound-files)), and the agent CLIs you want to use.

## First start

Choose **Agent** to start with the conversation in the middle of the window, or **Editor** (the default) to start with the code in the middle and your agents beside it. Both have all features. Switch at any time with **Agent | Editor** at the top of the chat list, with the current view at the bottom right, or with `⌘I` (`Ctrl+I` with Linux or Windows shortcuts). Each window remembers its view, and new windows start with the one you chose last. In Agent, opening a file shows the editor for the time being, and closing the last editor tab brings the conversation back. Saved tabs stay available when you restart in Agent.

In Agent, the terminal opens directly below the conversation. The chat list and archive keep their full height. Collapse the chat list to give both the conversation and the terminal more room.

The first-run setup opens in the language of your system when CresoEdit has it (English or Simplified Chinese), otherwise in English; choose another one on its first page. Select the coding agents to enable, install missing tools, and choose what agents can read or suggest. Sign in under **Settings → Providers**. Setup also covers Git identity, extensions, dictation and reading replies aloud.

The optional **Remote Companion** step lets you pair a phone or another computer. Turning it on opens a network port immediately and saves the choice. **Automatically connect my devices** is checked: [devices you pair then also reach your other computers](remote-companion.md#connect-all-your-devices). Uncheck it to pair only with this one. Choose **Pair device** for a one-time code or leave it off and continue. You can change this later in **Settings → Remote**.

On the Project step it also lists existing local project folders found in Claude Code, Codex, and Antigravity (most recently used first, excluding your home folder, temporary folders, and linked Git worktrees); finishing the setup adds the selected projects, imports their earlier chats in the background, and opens the most recently used one if you did not open a folder by hand. Skipping the setup adds and imports nothing. Run it again any time with **Help → Run Setup Again**.

## Opening projects and files

- **Open a folder** with `⌘⇧O` (Open Project Folder) or from a terminal with `cresoedit .` or `cresoedit <file or folder>`. On macOS, install the command once with **CresoEdit → Install "cresoedit" Command…** or **Settings → Application → Terminal Command**. `cresoedit --help` lists the options and `cresoedit --version` prints the version; if these bring up the app on macOS instead, install the command again once to update it. On Linux and Windows, a file or folder opened while CresoEdit runs (`cresoedit <path>`, the file manager, or the Explorer) opens in the running app instead of starting a second one; paths with spaces and non-ASCII characters work. On Windows, the running window may only flash in the taskbar instead of coming to the front.
- **Open a file** with `⌘O`, from the Explorer, or with Quick Open.
- **New window:** `⌘⇧N`. Each window shows one project at a time. **All projects** (`⌘⇧P`) lists them all with their chats, see [All projects](#all-projects).
- **Rename a project:** choose **Rename project and folder…** in the **…** menu of the project under **All projects**. This renames the folder on disk, too, and gives the project the same name. Open tabs (with unsaved edits), chats, Local History, Creso Pilot data, environments, and project settings stay with it, and linked Git worktrees keep working. Agents that are running, Creso Pilot, saves, and Git operations have to finish first. Open terminals keep running, but their shell still shows the old path until you change the folder. An agent may start a new session in an older chat; it then gets the earlier conversation from CresoEdit. On Windows, close the project's terminals first, because Windows does not rename a folder a program works in. Projects on an SSH host cannot be renamed here.
- **Import chats from Claude Code, Codex, and Antigravity:** adding a new local folder imports its earlier chats from those tools into the project's archive in the background (turn this off under **Settings → Agents → Automation → Import chats when adding a project**). A corner notice lists the imported count per tool with **Show** (opens the archive) and **Undo** (removes the imported chats except any you have continued since). For a project you already have, choose **Import chats…** in its **…** menu under **All projects** to pick which chats to bring in.
- **Remote folders:** **File → Connect to SSH Host…** (see the `ssh-projects` topic).

## All projects

**All projects** at the top of the chat list (`⌘⇧P`) shows your projects, those of [connected computers](remote-companion.md#open-projects-of-another-computer), and the chats of each. It is the same list in Agent and Editor. In Editor, it takes the place of the chat beside the code, also when the dock is hidden.

- **Click a project** to see its open chats. The window stays with its current project. A dot shows that an agent works there or waits for your approval.
- **Click a chat** to open it. The files, tabs, Git, terminal, and status bar of the window change to its project. In Agent, the list stays open; in Editor, the chat opens beside the code.
- **Right-click a chat** to rename, mark, or archive it. The button that shows while the mouse is over a chat archives it, too. Both work for the chats of every project and leave the window where it is. Marked chats have a colored background and a line at the left edge. A speaker beside a chat shows that this window reads one of its replies aloud.
- **Focus project** (the folder button) shows only this project, with the chat you used last. **All projects** brings the list back as you left it.
- **`⌘`-click a project**, or choose **Open in new window** in its **…** menu, to keep the current window as it is. The menu also pins a project to the top, sets it aside, renames it, imports its chats, and removes it from the list.
- **Set aside** projects you rarely need with the **…** menu. They wait in a folder below your other projects, which opens with a click. Search still finds them, and the project of the window always stays in sight. **Move back to the other projects** or pinning brings one back.
- The **folder** and **…** buttons show while the mouse is over a project. A right click on the project opens the **…** menu, too.
- Projects of connected computers are below yours, under **Remote**.
- **Type to search** by name or path. With the keyboard, `↑` and `↓` choose a row, `→` and `←` expand and collapse a project, `Enter` opens the chosen chat or focuses the project, and `Esc` goes back.

When you come back to a project, its tabs, split view, cursor positions, previews, expanded folders, terminals, unsaved text, and message drafts are as you left them. CresoEdit asks before it leaves a project only for changes that it cannot back up.

## The window

Hover over the search icon in the sidebar to see the project search shortcut. In a narrow sidebar, the heading shortens to leave room for the search options.

- **Editor** in the middle, with tabs and an optional split view (`⌘\`).
- **App menu:** in the menu bar on macOS. On Linux and Windows, the menu button in the top-left corner of the window opens it (**File**, **Edit**, **View**, **Window**, **Help**, and **Settings…**). There is no separate title bar: drag the window by the empty space next to the tabs or above a side panel, and double-click there to maximize or restore it. The buttons to minimize, maximize, and close are in the top-right corner. Tiling window managers and desktops that draw their own title bar get none.
- **Sidebar** (`⌘B`) with the Explorer, Git (`⌘⇧G`), Outline (`⌘⇧E`), project search (`⌘⇧F`), and the panels of extensions such as Joplin. It docks right by default; the agent dock sits on the other side. Project search says below the search fields how many files or folders it could not read, and Replace All lists every file it could not change with the reason, for example a file that is read-only or not UTF-8 text.
- **Chat sidebar** (`⌘L`) with your agent chats next to the code. `⌘L` hides and shows it in both views, and it comes back with what it showed. **Agent** (`⌘I`) puts the conversation in the middle; there you also find Creso Pilot, Routines, Pull requests, and Actions (see the `agents` topic).
- **Terminal panel** (`⌘Y`, `Ctrl+J` on Linux) with tabs and saved tasks (`⌘⌥R`).
- **Status bar** with the Git branch, commit identity, environment, and optional items. Right-click it to choose items.

## Quick Open and commands

`⌘T` or `⌘P` opens Quick Open:

| Type | Finds |
|---|---|
| a name | files in the project, and open tabs |
| `:42` | line 42 of the current file |
| `@name` | a symbol in the current file |
| `#name` | a symbol anywhere in the project |
| `!` | `TODO`, `FIXME`, and `HACK` markers in the project |
| `>` | commands, for example `>Settings`, `>Skills`, `>Global Instructions`, `>Environment`, or `>Workspace Profile: Use …` |

## Editing

- Multi-cursor: `⌘D` selects the next occurrence, `⌘⌃G` all occurrences, `⌘⌥↑`/`⌘⌥↓` add cursors.
- `⌘/` toggles comments, `⌥⇧F` formats the file, `⌥↑`/`⌥↓` move lines, folding with `⌥⌘[` and `⌥⌘]`.
- When a search hit or a jump (for example `:42`, Go to Definition, or a Project Search result) leads into folded lines, the folds around it open. Other folds stay closed.
- Go to Definition with `⌘`-click or `F12`, Find References with `⇧F12`, Rename Symbol with `F2`. They work without a language server through the project symbol index; extensions can add language tools.
- **Edit with Agent** (`⌘⇧I`) rewrites the selection (or the current line) as you describe and shows the proposal as a diff to accept or reject.
- Autosave is on by default; see `autosave` in the `settings` topic.
- On Windows, a save keeps the file's own permissions, its creation date, and extra data Windows attaches to it (such as the "downloaded from the internet" mark). If a save fails halfway, the previous version stays in place. On drives where Windows cannot replace files (some network shares), CresoEdit writes into the existing file instead; if the connection breaks during such a save, save again. New files, new folders, and renamed entries cannot use names Windows reserves (such as `nul`, `con`, or `com1`, also with an extension) or the characters `< > : " | ? *`.
- On Windows, CresoEdit asks before overwriting a read-only file and preserves its read-only attribute. If another program blocks replacement, the status bar reports the file as locked and the tab keeps your changes. Try saving again after the other program releases the file. When your permissions do not allow the save (for example a folder you may not change), the status bar reports "Access is denied" instead.
- Previews for Markdown, images, SVG, and PDF; videos and sound files play through the system `ffmpeg` (see [Videos and sound files](#videos-and-sound-files)). Large files (multi-megabyte logs, SQL dumps, minified bundles) open and scroll smoothly. Files over 2 MB and minified bundles are shown without syntax colors; in other files only very long lines (such as an image embedded in HTML) stay uncolored.
- Right-click in a Markdown file and choose **Open Markdown Preview**. The preview opens at the part of the file you see in the editor; choose it again to bring an open preview there. It follows edits to the file and rewraps the visible text as you drag the sidebar or Agent Dock.
- Image and SVG previews: scroll up to zoom in at the pointer and down to zoom out (or pinch on a trackpad), and drag to move an enlarged image. The percentage in the toolbar fits the image to the pane again.

## Videos and sound files

Videos (`.mp4`, `.m4v`, `.webm`, `.mov`, `.mkv`) and sound files (`.mp3`, `.wav`, `.flac`, `.ogg`, `.oga`, `.opus`, `.m4a`, `.aac`, `.aif`, `.aiff`, `.wma`) open in a tab with Play/Pause, a seek bar, and Mute. With the tab focused, `Space` or `K` plays and pauses, `←`/`→` jump 5 seconds, and `M` mutes. A video pauses when you switch to another tab; a sound file keeps playing until you pause it or close its tab. They cannot be played from SSH projects yet.

These tabs play through `ffmpeg` and `ffprobe` on your computer. When they are not installed, the tab shows how to get them:

- With Homebrew (macOS, Linux) or WinGet (Windows), **Install FFmpeg** runs the shown command (`brew install ffmpeg`, or `winget install --id Gyan.FFmpeg -e --source winget` with the agreements accepted). It can take a few minutes; **Cancel** or closing the tab stops it. Afterwards every open tab that was waiting for FFmpeg loads by itself, without a restart. If the install fails, the tab shows the end of the output and **Try Again**.
- Without them, the tab shows the command for your system to copy (for example `sudo apt install ffmpeg`, `sudo dnf install ffmpeg`, or `sudo pacman -S ffmpeg`) and a link to FFmpeg's download page. CresoEdit never runs `sudo` itself. Choose **Retry** once FFmpeg is installed.

**Open in System Player** opens the file in your default player instead. To start videos as soon as their tab is shown, turn on `autoplay_videos` (see the `settings` topic). Sound files always wait for Play.

## Themes and look

19 built-in themes. Preview and pick one with `⌘⇧K`; switch between your light and dark theme with `⌘⇧T`. Put your own theme JSON in **Settings → Appearance → Open themes folder**; CresoEdit picks up changes to that folder. The file format, including editor and syntax colors, is in the `themes` topic. The interface is also available in Simplified Chinese (Beta): choose it under **Settings → Application → Language**. Zoom the whole window with `⌘+`, `⌘-`, and `⌘0`.

## Where CresoEdit keeps its files

| What | macOS | Linux | Windows |
|---|---|---|---|
| Settings (`config.toml`) | `~/Library/Application Support/cresoedit/` | `~/.config/cresoedit/` | `%APPDATA%\cresoedit\` |
| Local History, extensions | `~/Library/Application Support/cresoedit/` | `~/.local/share/cresoedit/` | `%APPDATA%\cresoedit\` |
| Logs, window session, Pilot runs, paired devices | `~/Library/Application Support/cresoedit/` | `~/.local/state/cresoedit/` | `%APPDATA%\cresoedit\` |

Crash reports stay in the logs folder. **Help → Report a Bug…** drafts a report you review and paste into GitHub yourself.

## When the display fails

CresoEdit goes on when a monitor is connected or removed, the scale changes, the computer wakes up, or the graphics driver restarts. The window may stay still for a moment. A damaged font or picture is left out.

If no graphics device can draw the windows, or the connection to the display ends, CresoEdit backs up your unsaved text at once and shows a desktop notification. Without a connection to the display (Linux) it has to close; your unsaved text comes back at the next start, and the status bar says what happened. Unsaved changes in a PDF or an extension's editor cannot be backed up this way.

## Getting help

Agents in CresoEdit chats can look up this documentation and the extension developer guide with the built-in `cresoedit` MCP server (`search_docs` and `get_doc`) when **Settings → MCP Servers → Let agents see the editor and other agents** is on. Ask questions and report bugs on GitHub (`cresohq/cresoedit`, Discussions and Issues).
