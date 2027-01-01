# CresoEdit user documentation

How to use CresoEdit, written for users. Agents in CresoEdit chats read these files through the built-in `cresoedit` MCP server (`search_docs` and `get_doc`), so keep them accurate.

| Topic | Covers |
|---|---|
| [getting-started](getting-started.md) | Install, first start, opening projects, the window, Quick Open, editing, where files are kept |
| [settings](settings.md) | Every setting with its Settings page, `config.toml` key, and default |
| [themes](themes.md) | Creating your own color theme: the theme JSON format, editor and syntax colors, defaults |
| [keyboard-shortcuts](keyboard-shortcuts.md) | Changing shortcuts, keymap presets, every default key |
| [agents](agents.md) | Agent and Editor, the dock, providers and accounts, approvals, changed files, delegation, MCP servers |
| [cli](cli.md) | Agent chat in the terminal with `cresocli`, without the app: install, update, use |
| [creso-pilot](creso-pilot.md) | Turning `agent:ready` issues into pull requests |
| [routines-and-tasks](routines-and-tasks.md) | Scheduled agent prompts, saved tasks, environments, the terminal |
| [extensions](extensions.md) | Installing extensions, language packs, extension settings and MCP servers |
| [git-and-github](git-and-github.md) | Git panel, branches, Git profiles, pull requests, Actions |
| [local-history](local-history.md) | Restoring earlier versions and undoing an agent message |
| [remote-companion](remote-companion.md) | Using CresoEdit from your phone |
| [own-relay](own-relay.md) | Running your own relay for Smart Connect, and why you do not need one |
| [ssh-projects](ssh-projects.md) | Working in folders on other machines |
| [speech-input](speech-input.md) | Dictation with a local Whisper model, reading replies aloud |
| [updates](updates.md) | App, agent CLI, and extension updates |

## Keeping the docs current

- A change users notice (a new or changed setting, shortcut, or feature, or a removed one) updates these files in the same change (`AGENTS.md` §5).
- Tests fail when a `config.toml` key has no row (with its default) in `settings.md`, or when the generated shortcut tables in `keyboard-shortcuts.md` differ from the app's defaults. Regenerate the tables with `CRESO_UPDATE_DOCS=1 cargo test -p creso-ui-shared shortcut_docs`.
- A new file here also needs an entry in `SOURCES` in `crates/creso-agents/src/creso_mcp/docs/sources.rs`.
