# Settings

Open Settings with `⌘,` (`Ctrl+,` on Linux and Windows), the gear in the status bar, or `>Settings` in Quick Open. The left column groups the pages into **General** (Editor, Appearance, Files & Folders, Keyboard Shortcuts), **Workspace** (Workspace Profiles, Git & GitHub, Terminal, Tasks, Environments), **AI** (Providers, Agents, Delegation, Creso Pilot, MCP Servers, Skills, Speech), and **System** (Extensions, Languages, Remote, Application).

- **Search** at the top filters every page at once. Click a page in the left column to see only its results; **All results** goes back. In a small window or with a large interface zoom, the search field has a row of its own, and long page names in the left column are shortened with `…`.
- **Modified** lists the common preferences you changed, next to their defaults, with a reset button for each.
- Changes apply at once and are saved to `config.toml`. Every open window picks them up; window layout (sidebar, agent dock, terminal height, zoom) stays per window.

This page lists every setting with its key in `config.toml` and its default. Defaults are written the way they appear in the file.

## The config file

`config.toml` lives in `~/Library/Application Support/cresoedit/` on macOS and in `~/.config/cresoedit/` on Linux. You can edit it by hand or with another program (an editor, a script, dotfile sync) while CresoEdit runs: within about a second every window uses the new values, the same way as after saving the file in CresoEdit's own editor. A setting you change in CresoEdit afterwards, or quitting, keeps the outside edit. When an outside edit leaves the file unusable (not valid TOML), the current settings stay, CresoEdit tells you, and it does not write over your text, not even when you change a setting or quit. Once the file is valid again, it applies, and settings you changed in the meantime are saved into it. An invalid value (for example a word where a number belongs) uses its default, and CresoEdit names the key.

- An invalid value falls back to its default and keeps every other setting. A file that is not valid TOML, or has an unsupported `schema_version`, is backed up next to it and replaced with the defaults. CresoEdit tells you in both cases.
- The file is written in two blocks: settings that are safe to share come first, then identities, paths, and window layout under `# don't share`.
- **Settings → Application → Config** has **Copy shareable** (only the first block, for sharing your setup) and **Copy all**.
- Nested settings are tables, for example `git = { inline_blame = true }` or a `[git]` section. Their keys are written here as `git.inline_blame`.
- Secrets (API keys, secret environment variables of MCP servers and extensions) are never stored in `config.toml`.

| Key | Default | Meaning |
|---|---|---|
| `schema_version` | `1` | Format version of the file. Do not change it. |
| `onboarding_completed` | `false` | Whether the first-run setup was finished or skipped. **Skip** takes you straight to the editor, including on Windows with the Microsoft Basic Display Adapter. **Help → Run Setup Again** shows it again. |

## Editor

**Settings → Editor**: text, tabs, previews, and extension editors.

| Key | Default | Meaning |
|---|---|---|
| `editor_font_family` | `"Geist Mono"` | **Editor font**: any installed monospace font. |
| `font_size` | `14.0` | **Editor font size** in pixels, 10–28. `⌘+`/`⌘-` zoom the whole window instead (see `ui_scale`). |
| `tab_size` | `4` | **Tab size**: columns per indentation level, 1–16. |
| `indent_with_tabs` | `false` | **Indentation**: tabs (`true`) or spaces (`false`) for files without a project rule. A file's `.editorconfig` wins. |
| `editorconfig` | `true` | **EditorConfig**: a project's `.editorconfig` sets indentation per file and the line endings, final newline, and trailing whitespace on save. |
| `soft_wrap` | `false` | **Soft wrap**: wrap long lines in every file. Toggle with `⌥Z` (`Alt+Z`). |
| `soft_wrap_extensions` | `["md", "txt"]` | **Always wrap file extensions**: files with these extensions wrap even with `soft_wrap` off. |
| `format_on_save` | `false` | **Format on save**: explicit saves (`⌘S`, Save & Close) run the formatter first. Autosave never formats. |
| `formatter_prompts_dismissed` | `[]` | **Missing formatter prompts**: formatters whose "not installed" prompt you turned off with "Don't show again"; saves skip them silently. |
| `suggest_language_packs` | `true` | **Install missing languages automatically** (Settings → Languages): opening a file whose language pack is missing downloads it. Turning on the switch in Settings also clears `language_prompts_dismissed`. |
| `language_prompts_dismissed` | `[]` | Language packs that are not installed automatically: you removed them, or chose **Don't ask again** when one failed. |
| `formatters` | none | **Formatters**: the formatter picked per language, `"builtin"` or `"<extension>/<tool>"`, for example `formatters = { rust = "builtin" }`. Languages without an entry use the default. |
| `local_formatters` | none | Per project folder: whether the project's own formatter (for example `node_modules/.bin/prettier`) may run. Asked the first time. |
| `show_whitespace` | `false` | **Show whitespace**: faint markers for spaces and tabs. |
| `indent_guides` | `true` | **Indent guides**: a vertical line per indentation level. |
| `sticky_scroll` | `false` | **Sticky scroll**: the first lines of the scopes around the top line stay pinned while scrolling. |
| `sticky_scroll_max_lines` | `5` | **Sticky scroll max lines**: most pinned lines, 1–10. |
| `bracket_pair_colors` | `false` | **Bracket pair colors**: color brackets by nesting depth. |
| `surround_selection` | `true` | **Surround selection with quotes and brackets**: typing a quote or opening bracket with text selected wraps the selection instead of replacing it. |
| `snippets` | `true` | **Snippets in completion**: offer user and project snippets in the completion menu. |
| `color_picker_extensions` | `[]` | **Color picker file extensions**: only files with these extensions show inline color previews and the color picker. Empty means every file. |
| `symbol_navigation` | `true` | **Symbol search & Go to Definition**: index project symbols for Quick Open `@` and `#`, hover previews, and Go to Definition (`⌘`-click or `F12`). |
| `symbol_completions` | `true` | **Project symbols in completions**: also offer functions, classes, types, and constants from the project. Needs `symbol_navigation`. |
| `outline_sidebar` | `true` | **Outline in sidebar**: offer the Outline tab with the active file's symbols. |
| `minimap` | `true` | **Minimap**: a small overview of the file at the right edge. |
| `minimap_width` | `80.0` | **Minimap width** in pixels, 40–200. |
| `extension_language_tools` | `true` | **Extension language tools**: extensions may check open files and show problems, hover text, and quick fixes. |
| `extension_decorations` | `true` | **Extension decorations**: language tools may draw gutter icons, highlights, and inline hints. |
| `extension_decorations_hidden` | none | Decoration sets (`extension/set`) you turned off one by one. |
| `find_mode` | `"find_and_replace"` | Whether Find in File (`⌘F`) opens with the replace field (`"find_and_replace"`) or without it (`"find_only"`). Remembered from the last use. |

### Tabs

| Key | Default | Meaning |
|---|---|---|
| `preview_tabs` | `true` | **Preview tabs**: opening a file while browsing reuses one preview tab until you edit the file or double-click its tab. Off: every open file gets its own tab. |
| `show_tab_icons` | `true` | **Tab icons**: file icons on editor tabs. |
| `show_tab_close_button` | `true` | **Tab close button**: the `×` on editor tabs. |
| `show_tab_bar_new_button` | `false` | **New tab button**: a `+` button in the tab bar. |

### Previews and extension editors

| Key | Default | Meaning |
|---|---|---|
| `image_toolbar_position` | `"top"` | **Preview toolbar position** of image and SVG previews: `"top"` or `"bottom"`. |
| `autoplay_videos` | `false` | **Autoplay videos**: a video tab starts playing as soon as it is shown. Sound files always wait for Play. Video needs `ffmpeg`; the tab offers to install it when it is missing. |
| `extension_editor_recovery` | `false` | **Recover unsaved edits**: keep edits in extension editor tabs (Hex Editor, Creso Tables, Image Editor) in memory in case the extension stops. Applies to newly opened tabs. |

Languages have their own page, **Settings → Languages** (see [Language packs](extensions.md#language-packs)).

## Appearance

**Settings → Appearance**: theme, zoom, icons, sidebar, and status bar.

| Key | Default | Meaning |
|---|---|---|
| `theme_id` | `"creso-espresso"` | **Color scheme**: the active theme. Preview themes with `⌘⇧K` (`Ctrl+Shift+K`). Your own theme JSON files go in **Open themes folder** (file format: `themes` topic). |
| `last_dark_theme` | `"creso-espresso"` | Dark theme that Toggle Light / Dark Theme (`⌘⇧T`) switches to. |
| `last_light_theme` | `"creso-daylight"` | Light theme that Toggle Light / Dark Theme switches to. |
| `app_icon` | `"creso-sand"` | **App icon** in the Dock (macOS) and inside the app: a theme id for that theme's icon, `"legacy"` for the old `</>` icon, or `"theme"` to follow the active theme. |
| `ui_scale` | `1.0` | **Interface zoom** of the window, 0.7–2.0 in steps of 0.1. `⌘+`, `⌘-`, and `⌘0` change it. Kept per window. |
| `icon_pack` | `"vscode-icons-mac"` | **Icon pack** for files and folders. Extra packs go in **Open icon packs folder**. |
| `folder_icon_style` | `"uniform"` | **Folder icons**: `"uniform"` (one folder icon) or `"semantic"` (icons by folder name, like `src` or `tests`). |
| `sidebar_visible` | `false` | **Show sidebar**. Toggle with `⌘B` (`Ctrl+B`). Kept per window. |
| `sidebar_position` | `"right"` | **Sidebar position**: `"left"` or `"right"`. The agent dock always sits on the other side. Kept per window. |
| `sidebar_width` | `276.0` | **Sidebar width** in pixels, 180–560. Drag the sidebar edge to change it. Kept per window. |
| `explorer_animate_drags` | `true` | **Animate file drags**: dragged Explorer entries slide into the card stack under the cursor. |

### Status bar items

**Visible items** under **Status bar** turns each item on or off. Right-click the status bar for the same list.

| Key | Default | Meaning |
|---|---|---|
| `status_bar.git_branch` | `true` | Git branch and change count. |
| `status_bar.git_identity` | `true` | Commit identity (Git profile) of the repository. |
| `status_bar.environment` | `true` | Active project environment (only when the project has environments). |
| `status_bar.file_path` | `true` | Path of the active file or the project name. |
| `status_bar.status_message` | `true` | Short status messages. |
| `status_bar.cursor_position` | `false` | `Ln X, Col Y`. |
| `status_bar.zoom_level` | `false` | Window zoom in percent. |
| `status_bar.encoding` | `false` | Text encoding of the file (`UTF-8`). Click it to reopen with another encoding. |
| `status_bar.line_ending` | `false` | `LF` / `CRLF`; click to switch. |
| `status_bar.language` | `false` | Syntax language; click to pick another. |
| `status_bar.autosave` | `false` | `Auto: On` / `Off` toggle. |
| `status_bar.soft_wrap` | `false` | `Wrap: On` / `Off` toggle. |
| `status_bar.file_display` | `false` | `Labels: Path` / `Name` toggle for file lists. |
| `status_bar.theme` | `false` | Theme picker. |
| `status_bar.settings` | `true` | Settings button. |

## Files & Folders

| Key | Default | Meaning |
|---|---|---|
| `autosave` | `true` | **Autosave**: save edits to files that already exist on disk. New, unsaved files still need Save. |
| `autosave_timing` | `"immediate"` | **Autosave timing**: `"immediate"` (right after each edit), `"after_delay"` (after a one-second pause), or `"focus_loss"` (when the editor or window loses focus). |
| `confirm_delete` | `true` | **Confirm file deletion**: deleting in the Explorer asks first. Files with unsaved edits always ask. |
| `file_display` | `"path"` | **File labels in Git and Search**: `"path"` (relative path) or `"name"` (file name only). |
| `todo_markers` | `["TODO", "FIXME", "HACK"]` | **Markers**: words that `!` in Quick Open finds in comments, Markdown, and text files (case-sensitive). |
| `explorer_respect_gitignore` | `true` | The Explorer and Quick Open hide files matched by `.gitignore`. Toggle it with the eye button in the Explorer header. |

### Local History

| Key | Default | Meaning |
|---|---|---|
| `local_history.enabled` | `true` | **Local History**: record every file change so you can restore earlier versions and undo the changes of an agent message. |
| `local_history.keep_days` | `14` | **Keep for**: versions older than this many days are deleted (1, 2, 3, 7, 14, 30, 60, 90, 180, or 365). |
| `local_history.max_size_mb` | `512` | **Maximum size per project** in MB: beyond it the oldest versions are deleted (64 MB to 16 GB). |

The section also shows the space used and has **Clear for this project** and **Clear all**. See the `local-history` topic.

## Keyboard Shortcuts

**Settings → Keyboard Shortcuts** lists every action with its keys. Click a key to change it, add more keys to an action, remove one, or reset the action. **Record keys** shows what a key combination does today. See the `keyboard-shortcuts` topic for every default.

| Key | Default | Meaning |
|---|---|---|
| `keymap_preset` | `"default"` | **Keymap preset**: `"default"` or `"emacs"` (adds Emacs keys like `C-f`, `M-f`, `C-x C-s`, `M-x`). Your own changes apply on top of either. |
| `keybindings` | none | Your changed shortcuts: action id → key, for example `keybindings = { quick_open = "cmd-k", zoom_in = "" }`. `""` unbinds the action; actions without an entry keep their default. `cmd` stands for the main modifier (Ctrl on Linux and Windows, Cmd on macOS). |
| `extra_keybindings` | none | Further keys of actions with more than one, for example `extra_keybindings = { quick_open = ["cmd-p"] }`. |

## Workspace Profiles

**Settings → Workspace Profiles** saves the current layout (sidebar and agent dock, terminal panel, theme, editor font and size, shortcuts and keymap, and the agents for commit messages and Edit with Agent) as a named profile. Switch profiles there or with `>Workspace Profile: Use …` in Quick Open; a project window remembers its profile. Profiles are stored in their own file, not in `config.toml`.

## Git & GitHub

| Key | Default | Meaning |
|---|---|---|
| `git_profiles` | `[]` | **Git profiles**: saved commit identities (`id`, `label`, `name`, `email`). **Manage…** adds and edits them. |
| `git_profile_bindings` | none | Which profile each repository uses (repository folder → profile id). The status bar chip switches it. |
| `git.inline_blame` | `true` | **Git inline blame**: author, date, and commit summary at the end of the cursor line. |
| `github_post_agent_reviews` | `true` | **Post agent reviews to GitHub**: a pull request review by an agent posts its findings to the pull request. Off: they stay in the chat. |

The section also shows whether the GitHub CLI (`gh`) is installed and signed in.

### Git panel options

These are set in the Git panel's **More Actions** (`···`) menu.

| Key | Default | Meaning |
|---|---|---|
| `git.rebase_when_sync` | `false` | Sync pulls with `--rebase`. |
| `git.auto_stash` | `false` | Stash local changes before pull or sync (`--autostash`). |
| `git.fetch_on_pull` | `false` | Fetch all remotes before pull or sync. |
| `git.prune_on_fetch` | `false` | Prune deleted remote branches on a manual fetch (`--prune`). |
| `git.pull_tags` | `false` | Fetch tags when pulling (`--tags`). |
| `git.follow_tags_when_sync` | `false` | Push annotated tags when syncing (`--follow-tags`). |
| `git.confirm_sync` | `true` | Ask before syncing with the upstream branch. |
| `git.enable_smart_commit` | `false` | Smart Commit: commit all changes when nothing is staged. |
| `git.suggest_smart_commit` | `true` | Offer to stage all changes when you commit with nothing staged. |
| `git.post_commit_command` | `"none"` | After a commit: `"none"`, `"push"`, or `"sync"`. |
| `git.ignore_rebase_warning` | `false` | Do not warn when the branch looks rebased before pull or sync. |
| `git.allow_force_push` | `false` | **Allow Force Push**: show the force push item in the menu. |
| `git.use_force_push_with_lease` | `true` | Force push with `--force-with-lease` instead of `--force`. |
| `git.enable_status_bar_sync` | `true` | Show the Sync / Publish button next to the branch in the status bar. |

## Terminal

| Key | Default | Meaning |
|---|---|---|
| `terminal_shell` | `""` | **Shell**: absolute path of the shell new terminals start. Windows tasks also use this shell. Empty uses the system default shell; on Windows that is PowerShell for terminals and Command Prompt for tasks. |
| `terminal.font_size` | `12.5` | **Terminal font size** in pixels, before the window zoom (up to 23). |
| `terminal.scrollback` | `5000` | **Scrollback**: history lines per terminal (up to 50000). |
| `terminal_height` | `260.0` | Height of the terminal panel in pixels, 120–600. Drag the panel edge to change it. Kept per window. |

## Tasks and Environments

**Settings → Tasks** lists the project's saved commands and opens or copies the path of the tasks file (`.cresoedit/tasks.toml` in the project). **Settings → Environments** creates and edits named sets of environment variables per project. Neither is stored in `config.toml`; see the `routines-and-tasks` topic.

## Providers

**Settings → Providers** lists the agent CLIs (Codex, Claude Code, Cursor, OpenCode, Pi, GitHub Copilot, Qwen Code, Antigravity, Grok). Install, update, turn on or off, and expand a provider to manage its accounts, sign in, and see where it is installed. Claude Code can store an Anthropic API key here. **Local models** sets up Ollama. **Custom servers** adds your own OpenAI-compatible servers, such as LM Studio or llama.cpp, as accounts of Codex, Claude Code, OpenCode, GitHub Copilot, and Qwen Code (see the `agents` topic). Provider state is kept outside `config.toml`.

## Agents

### Chat

| Key | Default | Meaning |
|---|---|---|
| `agent_input_font_size` | `14.0` | **Chat input font size** of the message box, 10–28. |
| `agent_tooltip_title_chars` | `64` | **Chat tooltip length**: characters of a chat title in tab tooltips, 16–256. |
| `agent_chat_tabs_compact` | `false` | **Chat tabs**: one row that scrolls sideways (`true`) instead of wrapping onto several lines. |
| `agent_message_times` | `true` | **Message times**: chat messages show when they were sent next to the author (only the time for today, otherwise **Yesterday** or the date), using the clock format below. |
| `agent_chat_tips` | `true` | **Tips in new chats**: at most once a day, a new chat shows a prompt to try above the message box, such as creating a theme. Each tip shows once, and tips for features that are off are left out. |
| `chat_tips.last_day` | none | Day the last tip was shown. |
| `chat_tips.seen` | none | Tips you have already seen. Remove the `chat_tips` entry to see them again. |
| `clock_format` | `"system"` | **Clock format** of times of day: `"system"`, `"twelve_hour"`, or `"twenty_four_hour"`. |
| `agent_file_mentions` | `true` | **File menu on @**: typing `@` in the message box opens a menu of project files and folders. |
| `agent_prompt_suggestions` | `false` | **Suggest the next message**: show a suggested follow-up in the empty message box after a finished turn (`Tab` or click to insert). Uses a little of your account's limit. |

### Automation

| Key | Default | Meaning |
|---|---|---|
| `planned_messages_enabled` | `true` | **Planned messages**: the clock in the message box schedules a message for later. |
| `continue_after_usage_limit` | `true` | **Continue after usage limit**: a chat sends `continue` on its own when the provider's usage limit resets. |
| `handoff_changed_files` | `true` | **Tell the new agent which files were already changed** when a chat continues in a new agent session. |
| `import_chats_on_add` | `true` | **Import chats when adding a project**: automatically search for and import earlier chats from Claude Code, Codex, and Antigravity when adding a new local project. Controls automatic import only; **Import chats…** in the menu of a project and first-run setup always work. |
| `notify_agent_questions` | `true` | **Notify when an agent asks**: a system notification when an agent needs your answer and no program shows its chats, neither CresoEdit nor [`cresocli`](cli.md) (macOS and Linux). In CresoEdit's notification, a click opens the chat; the one of `cresocli` names the command that does. |
| `confirm_quit_with_agents` | `true` | **Ask before quitting while agents work**: agents [go on after you quit](agents.md#agents-go-on-while-cresoedit-is-closed) (macOS and Linux); the question lets you stop them instead. |
| `agent_lower_priority` | `true` | **Run agents with lower priority**: agents, and the builds and tests they run, start with a slightly lower CPU priority than CresoEdit, so the window and the Remote Companion keep responding when the processor is busy. Applies to agents started from then on, not to agents on an SSH host. |
| `routines_enabled` | `true` | **Routines**: prompts an agent runs on a schedule. Off stops running routines too. |

### Models and agents

| Key | Default | Meaning |
|---|---|---|
| `commit_message_agent` | `""` | **Commit message agent**: provider id (`claude`, `codex`, …) that writes commit messages. Empty picks one: the only installed one, else the default agent. |
| `inline_edit_agent` | `""` | **Inline edit agent** for Edit with Agent (`⌘⇧I`) and for resolving merge conflicts. Empty picks one like above. |
| `inline_edit_model` | `""` | **Inline edit model**, used only with an inline edit agent set. Empty uses the provider's small fast model. |

### Agent layout

| Key | Default | Meaning |
|---|---|---|
| `agent_dock_visible` | `false` | Whether the chats are open beside the code (`⌘L` in Editor). Kept per window. |
| `agent_dock_width` | `320.0` | Agent dock width in pixels, 260–780. Kept per window. |
| `ai_workspace.pull_requests` | `true` | **Pull requests** in the agent view (`⌘I`). Off removes the entry. |
| `ai_workspace.actions` | `true` | **GitHub Actions** in the agent view. Off removes the entry. |
| `ai_workspace.pilot` | `true` | **Creso Pilot**. Off removes it from the agent view, the dock, and Quick Open, and stops a running Pilot. |
| `ai_workspace.chat_width` | `"normal"` | **Chat width**: how wide a chat gets in the agent view: `"narrow"`, `"normal"`, `"wide"`, or `"full"`. |
| `ai_workspace.chat_tabs` | `true` | **Chats as tabs**: while the chat list of the agent view is collapsed, the open chats show as a row of tabs above the chat. |
| `agent_fullscreen_start` | `false` | What a new window starts with: **Agent** (`true`), the conversation in the middle, or **Editor** (`false`), the code in the middle. Follows your last choice in setup, with **Agent \| Editor**, the status bar, or `⌘I`. Each window remembers its own view. |
| `agent_fullscreen_split` | `false` | The agent view (`⌘I`) shows two chats side by side. |
| `agent_rail_collapsed` | `false` | The chat list of the agent view collapses into an edge that opens on hover (`⌘L` in Agent). Kept per window. |
| `agent_rail_width` | `16.0` | Chat list width in rems, 12–30. Drag its inner edge to resize it. The pinned list uses at most 45% of the chat area. Kept per window. |

## Delegation

Open **Settings → AI → Delegation**, just below **Agents**. Use **General** to enable delegation and set limits. Under **Agents**, add an account, choose a model and an effort, and toggle up to eight roles per agent. A dimmed agent keeps its settings but cannot receive tasks.

The effort menu lists the levels the provider's CLI reported for the chosen model. If it does not know any yet, open the model menu next to it once to load them. **Default effort** leaves the choice to the provider. If the chosen model does not offer a saved effort, the menu shows **Default effort** and subagents run with it. You can add the same account and model more than once with different efforts.

Under **Roles**, choose **Add role** to define a name, a one-line description and whether tasks must be read-only. Choose **Edit** to rename a role or remove it from all agents. Built-in roles are `fast`, `review`, `explore`, `implement` and `docs`. Both `review` and `explore` require read-only access. Older role tags without a definition still work and have no description. See [Subagents and delegation](agents.md#subagents-and-delegation).

| Key | Default | Meaning |
|---|---|---|
| `agent_delegation.enabled` | `false` | **Let chats delegate to other agents**. Then turn it on with the **Delegation** icon in the header of each chat that should use it. |
| `agent_delegation.max_parallel` | `2` | **Parallel subagents** across all chats, 1–4. |
| `agent_delegation.timeout_minutes` | `15` | **Time limit** of one subtask or follow-up in minutes (2, 5, 10, 15, 20, 30, 45, or 60). |
| `agent_delegation.wake_on_finish` | `true` | **Wake the chat when a background subagent finishes**. CresoEdit starts a turn when the last background task finishes or one fails. Tasks the agent is waiting for do not wake the chat. |
| `agent_delegation.targets` | `[]` | **Allowed agents** with a `provider`, optional `profile`, `model` and `effort`, and a list of `roles`. The effort is the provider's option and its value, for example `effort = { option = "reasoning_effort", value = "high" }`; without it, the provider's default applies. Set `agent_delegation.targets[].enabled` (default `true`) to `false` to turn a single agent off without removing it. |
| `agent_delegation.roles` | `[]` | Custom roles only. Each has a `name` (1–24 lowercase letters a–z, digits, hyphens or underscores), `description` and `read_only` flag. |

## MCP Servers

| Key | Default | Meaning |
|---|---|---|
| `cresoedit_mcp_server` | `true` | **Let agents see the editor and other agents (CresoEdit MCP server)**: new chats get CresoEdit's read-only tools (other agents in the repository, the open editor, diagnostics, and this documentation). |
| `agent_setup_changes` | `false` | **Allow agents to propose changes to CresoEdit** (Settings → Agents → Setup changes): new chats can propose settings, shortcut, extension, snippet, skill, account, task, routine, and Pilot changes. Nothing changes until you apply them, in a dialog or in the phone app. Needs `cresoedit_mcp_server`. |
| `agent_setup_mcp_servers` | `false` | **Allow agents to propose MCP servers** (Settings → Agents → Setup changes): proposals from new chats can also add new command-based MCP servers. Each one shows its full command and starts unchecked in the dialog; agents never change existing servers or set secret values. Needs `agent_setup_changes`. Agents cannot change this setting. |
| `user_mcp_servers` | none | **MCP servers** you added: `key` (name), `command`, `args`, `env` (with `secret = true` for values stored outside the file), `enabled`, and an optional `project` folder. New chats get the enabled ones. |

## Skills

| Key | Default | Meaning |
|---|---|---|
| `prompt_skills` | none | Your saved prompt skills: name → text. Type `/` in the message box to insert one. Manage them under **Settings → Skills**. |

## Speech

| Key | Default | Meaning |
|---|---|---|
| `speech_model` | `"base-q5_1"` | Whisper model: `"tiny-q5_1"`, `"base-q5_1"`, `"small-q5_1"`, or `"large-v3-turbo-q5_0"`. Download it under **Whisper models**. |
| `speech_locale` | none | **Dictation language**, for example `"en-US"` or `"de-DE"`. Not set: Whisper detects the language. |
| `speech_vocabulary` | `[]` | **Vocabulary**: names and technical terms Whisper should expect, for example `["Tauri", "Hyprland"]`. |
| `read_aloud` | `false` | **Read replies aloud** lets you [listen to replies](speech-input.md#read-replies-aloud) on the desktop and in the phone app. Requires a downloaded voice. When off, the desktop speaker opens Speech settings and the phone app hides its speaker. |
| `voice` | none | **Speaking voice**: who speaks in Live and reads replies aloud, on the desktop and in the phone app: `serena` (the default), `vivian`, `sohee`, `ono_anna`, `ryan`, `aiden`, `eric`, `dylan`, or `uncle_fu`. |
| `voice_speed` | `100` | **Speaking speed**: how fast the [voice](speech-input.md#voice) talks in Live and when it reads replies aloud, on the desktop and in the phone app, in percent (`50` to `200`). |

## Extensions

| Key | Default | Meaning |
|---|---|---|
| `extension_settings` | none | Settings of installed extensions, globally and per project, changed in the details of an extension under **Settings → Extensions**. Secret values are stored in a private file instead. |
| `extension_status_hidden` | none | Per project folder: extension status bar items you hid (right-click the status bar). |
| `auto_check_extension_updates` | `true` | **Check extensions for updates automatically** (Settings → Extensions → Updates): each start compares your installed catalog extensions and language packs with the online catalog once and shows a corner toast when newer versions are available. Off: no catalog request at start; **Update all** on that page still works after you open it. |

## Remote

| Key | Default | Meaning |
|---|---|---|
| `remote.enabled` | `false` | **Enable Remote Companion**. Off opens no port. |
| `remote.connect_devices` | `true` | **Automatically connect my devices**: has to be on on every computer that should take part. Devices you pair from now on can reach your other participating computers, and those computers can reach each other ([details](remote-companion.md#connect-all-your-devices)). `true` for a new setup; missing in a file from an older version, it is off. |
| `remote.bind_mode` | `"lan"` | **Network access**: `"lan"` (all interfaces, for phones on your Wi-Fi) or `"localhost"` (only `127.0.0.1`, behind a reverse proxy). |
| `remote.port` | `4789` | **Server port** (1024 or higher). |
| `remote.public_url` | `""` | **Public URL (optional)**: the `http(s)://` address pairing QR codes point to behind a reverse proxy or Tailscale Serve. |
| `remote.allow_approvals` | `true` | **Allow remote approvals**: paired devices may approve or reject tool permissions and plans, and create, edit, resume, and run routines. |
| `remote.pinned_projects` | `[]` | **Always-Available Projects**: project folders the Companion can reach while CresoEdit runs, even with their window closed. |
| `remote.stay_reachable` | `false` | **Stay reachable while CresoEdit is closed** (macOS and Linux): a small background program keeps serving paired devices after you quit CresoEdit. `cresocli remote` turns this and `remote.enabled` on, `cresocli remote off` turns both off. |
| `remote.smart_connect` | none | **Smart Connect**: paired devices reach this computer from other networks. Devices paired before have to be paired once more (see [Remote Companion](remote-companion.md#smart-connect-beta)). Not set counts as off. |
| `remote.smart_connect_relay` | `""` | The address of [a relay of your own](own-relay.md) for Smart Connect. Almost nobody needs one: empty uses `https://relay.creso.dev`. |
| `remote_helper_declined` | none | SSH hosts where you answered **Not Now** to installing the remote watch helper. |

## Application

| Key | Default | Meaning |
|---|---|---|
| `auto_check_updates` | `true` | **Check for updates automatically**: hourly while open on macOS, at most once a day on Linux and Windows. Also turns the update notice of the [`cresocli` command](cli.md#updates) on or off. |
| `auto_update_agent_clis` | `true` | **Update agent CLIs automatically**: installs new versions of Claude Code, Codex, and the other agent CLIs as soon as the four-hourly check finds them. Off: a toast offers the updates instead. |
| `language` | `"en"` | **Interface language**: the language of menus, buttons, and messages: `"en"` (**English**) or `"zh-CN"` (**简体中文 (Beta)**, Simplified Chinese). Applies at once. Agent replies, error details, and this documentation stay in their own language. An unknown value uses English. On the first start, before `config.toml` exists, CresoEdit uses the language of your system when it has it. |
| `keep_awake` | `"agents_and_remote"` | **Keep computer awake** (under **Power**): `"off"`, `"agents"` (**While agents or Creso Pilot work**), or `"agents_and_remote"` (**While agents or Creso Pilot work, or Remote Companion is on**). Stops the computer from going to sleep on its own, only on external power. See below. |
| `log_level` | `"info"` | **Log level**: `"error"`, `"warn"`, `"info"`, `"debug"`, or `"trace"`. Applies at the next start; `CRESO_LOG` or `RUST_LOG` override it. |

The page also has **Report a Bug…**, **Terminal Command** (installs or removes the [`cresocli` program](cli.md#from-the-cresoedit-app), and on macOS the `cresoedit` command, which opens files in the editor), and the **Config** copy buttons.

### Keep computer awake

With the default, the computer does not go to sleep on its own while there is something to do:

- An agent works in any project, with or without an open window or editor: a turn runs or waits for your approval, background tasks run, or the agent waits for a wake-up it scheduled. A chat that is only open does not count.
- A routine runs, or Creso Pilot is on, also while it waits, for example for a usage limit to reset. A paused Pilot counts only until its running issues are finished.
- The Remote Companion is on. The computer then stays awake as long as the Companion is reachable, so you can use it from your phone at any time. With **Stay reachable while CresoEdit is closed**, that includes the time after you quit.

It needs external power: on battery the computer sleeps as usual, and CresoEdit notices within half a minute when you plug in or unplug. The display still turns off and locks as usual, and you can always put the computer to sleep yourself. A closed laptop without an external display still sleeps; no app can reliably prevent that.

On Linux this works where the desktop has a power manager that can be asked (KDE Plasma, Xfce), and where systemd-logind suspends the idle computer itself (`IdleAction=suspend` in `logind.conf`). Elsewhere CresoEdit notes in its log that it cannot keep the computer awake, and you change the desktop's own setting:

- **GNOME:** turn off **Automatic Suspend** for **When Plugged In** under **Settings → Power**.
- **Hyprland with `hypridle`:** let the rule that suspends do so only on battery: `on-timeout = systemd-ac-power || systemctl suspend`. CresoEdit does not block `hypridle`, because that would also stop it from locking the screen.
