# Keyboard shortcuts

Every shortcut can be changed under **Settings → Keyboard Shortcuts** (`⌘,` then **Keyboard Shortcuts**). This page lists the defaults.

## How shortcuts work

- **macOS** uses Cmd (`⌘`). On **Linux** you pick a **shortcut style** on first start and under **Settings → Keyboard Shortcuts**: the usual Linux shortcuts on Ctrl (the **Linux** column below), or the macOS layout with the Super key in place of `⌘` (the **macOS** column, with Super for `⌘`). The terminal then copies and pastes with `Ctrl+Shift+C` / `Ctrl+Shift+V`. **Windows** always uses the Ctrl shortcuts of the **Linux** column.
- **Change a shortcut:** click a key in **Settings → Keyboard Shortcuts** and press the new keys (Esc cancels). An action can have several keys: **+** adds another key and **×** removes one. Changed actions are marked **Custom** and can be reset to their defaults; **Reset all** resets every shortcut. Keys another action already uses are pointed out.
- **Find what a key does:** **Record keys** at the top of the page, then press the keys: the list shows every action that uses them, also built-in ones like Copy and Paste. Esc returns without changing anything.
- **Chords** are two keystrokes in a row, for example `⌘K ⌘0` (Fold All): press `⌘K`, release, then `⌘0`.
- Actions without a default key (`—` below, **Unassigned** in Settings) run from Quick Open with `>`, or give them a key.
- Your changes are saved in `config.toml` under `keybindings` (see the `settings` topic) and apply on top of the keymap preset. Workspace Profiles can carry their own shortcuts and keymap.

## Capture desktop shortcuts (Linux)

With the macOS shortcut style, the desktop keeps many Super shortcuts for itself (on KDE Plasma `Super+L` locks the screen, `Super+E` opens Dolphin, …). Move them in the desktop's shortcut settings, or turn on **Capture desktop shortcuts** under **Settings → Keyboard Shortcuts** (off by default). On Wayland the compositor then sends every key combination to a focused CresoEdit window; click another window to get the desktop shortcuts back. It needs Wayland and a compositor that supports it; under X11 it is disabled.

Mac keyboards in Windows mode swap Cmd and Option, so the key labeled Cmd sends Alt. Switch the keyboard to its macOS mode or swap Alt and Super in the desktop settings ("Alt is swapped with Win", XKB option `altwin:swap_alt_win`).

## Other keys

- **Quick Open** (`⌘T` or `⌘P`) also takes `:42` (go to line), `@name` (symbol in this file), `#name` (symbol in the project), `!` (TODO markers), and `>` (commands).
- **Go to Definition:** `⌘`-click (`Ctrl`-click on Linux) or `F12`.
- **Edit with Agent** (`⌘⇧I`): `Enter` sends the instruction, `⌘Enter` (`Ctrl+Enter`) accepts the proposal, `Esc` rejects or cancels. The last two also work on an agent's proposal for the merge conflict at the cursor.
- **Agent message box:** `Enter` sends, `Shift+Enter` adds a line, `⌘Enter` (`Ctrl+Enter`) steers a message into the running turn, `/` opens skills and agent commands, `@` mentions files, `Tab` inserts a suggested next message when one is shown.
- **Zoom:** `⌘+`, `⌘-`, and `⌘0` zoom the whole window (interface zoom), not only the editor text.

## Default shortcuts

The tables below are generated from the app's shortcut list. **Id** is the action's key in `config.toml`.

<!-- generated shortcuts: begin -->

### Navigation

| Action | Id | macOS | Linux |
|---|---|---|---|
| Quick Open / Switch Tab | `quick_open` | `⌘T`, `⌘P` | `Ctrl+T`, `Ctrl+P` |
| Command Search | `command_search` | — | — |
| Go Back | `go_back` | `⌃-` | `Alt+←` |
| Go Forward | `go_forward` | `⌃⇧-` | `Alt+→` |
| Find in Project | `focus_project_search` | `⌘⇧F` | `Ctrl+Shift+F` |
| Projects Sidebar | `toggle_project_manager` | `⌘⇧P` | `Ctrl+Shift+P` |
| Git: Toggle Sidebar | `toggle_git_panel` | `⌘⇧G` | `Ctrl+Shift+G` |
| Outline: Toggle Sidebar | `toggle_outline_panel` | `⌘⇧E` | `Ctrl+Shift+E` |
| Problems: Show | `show_problems` | — | — |
| Git: Switch Branch | `open_branch_switcher` | `⌘⇧B` | `Ctrl+Shift+B` |
| Open Settings | `open_settings` | `⌘,` | `Ctrl+,` |
| Color Theme Picker | `open_theme_picker` | `⌘⇧K` | `Ctrl+Shift+K` |
| Toggle Light / Dark Theme | `toggle_theme` | `⌘⇧T` | `Ctrl+Shift+T` |

### Files & Tabs

| Action | Id | macOS | Linux |
|---|---|---|---|
| New Window | `new_window` | `⌘⇧N` | `Ctrl+Shift+N` |
| New File | `new_tab` | `⌘N` | `Ctrl+N` |
| Open File | `open_file` | `⌘O` | `Ctrl+O` |
| Open Project Folder | `open_folder` | `⌘⇧O` | `Ctrl+Shift+O` |
| Connect to SSH Host | `connect_ssh_host` | — | — |
| Save File | `save_file` | `⌘S` | `Ctrl+S` |
| Save File As | `save_file_as` | `⌘⇧S` | `Ctrl+Shift+S` |
| Close Tab | `close_tab` | `⌘W` | `Ctrl+W` |
| Reopen Closed Tab | `reopen_closed_tab` | `⌘⇧W` | `Ctrl+Shift+W` |
| Close Window | `close_window` | `⌘⌥W` | `Ctrl+Alt+W` |
| Next Tab | `next_tab` | `⌃⇥`, `⌘⌥→` | `Ctrl+Tab`, `Ctrl+PgDn` |
| Previous Tab | `prev_tab` | `⌃⇧⇥`, `⌘⌥←` | `Ctrl+Shift+Tab`, `Ctrl+PgUp` |

### Editor

| Action | Id | macOS | Linux |
|---|---|---|---|
| Select Next Occurrence | `select_next_occurrence` | `⌘D` | `Ctrl+D` |
| Select All Occurrences | `select_all_occurrences` | `⌘⌃G` | `Ctrl+F2` |
| Add Cursor Above | `add_cursor_above` | `⌘⌥↑` | `Ctrl+Shift+↑` |
| Add Cursor Below | `add_cursor_below` | `⌘⌥↓` | `Ctrl+Shift+↓` |
| Edit with Agent | `edit_with_agent` | `⌘⇧I` | `Ctrl+Shift+I` |
| Format Document | `format_document` | `⌥⇧F` | `Alt+Shift+F` |
| Fold | `fold` | `⌥⌘[` | `Ctrl+Alt+[` |
| Unfold | `unfold` | `⌥⌘]` | `Ctrl+Alt+]` |
| Fold All | `fold_all` | `⌘K ⌘0` | `Ctrl+K Ctrl+0` |
| Unfold All | `unfold_all` | `⌘K ⌘J` | `Ctrl+K Ctrl+J` |
| Toggle Line Comment | `toggle_line_comment` | `⌘/`, `⌘⇧/`, `⌘⇧7` | `Ctrl+/`, `Ctrl+Shift+/`, `Ctrl+Shift+7` |
| Go to Definition | `go_to_definition` | `F12` | `F12` |
| Find References | `find_references` | `⇧F12` | `Shift+F12` |
| Rename Symbol | `rename_symbol` | `F2` | `F2` |
| Next Conflict | `next_conflict` | — | — |
| Previous Conflict | `previous_conflict` | — | — |
| Accept Current | `accept_current` | — | — |
| Accept Incoming | `accept_incoming` | — | — |
| Accept Both | `accept_both` | — | — |
| Resolve Conflict with Agent | `resolve_conflict` | — | — |
| Resolve All Conflicts with Agent | `resolve_all_conflicts` | — | — |
| Edit Color Under Cursor | `edit_color_at_cursor` | `⌘⇧C` | `Ctrl+Shift+C` |
| Trigger Suggest | `show_completions` | `⌃Space` | `Ctrl+Space` |
| Find in File | `find_in_file` | `⌘F` | `Ctrl+F` |
| Move Line Up | `move_line_up` | `⌥↑` | `Alt+↑` |
| Move Line Down | `move_line_down` | `⌥↓` | `Alt+↓` |
| Duplicate Line Up | `duplicate_line_up` | `⌥⇧↑` | `Alt+Shift+↑` |
| Duplicate Line Down | `duplicate_line_down` | `⌥⇧↓` | `Alt+Shift+↓` |
| Toggle Soft Wrap | `toggle_soft_wrap` | `⌥Z` | `Alt+Z` |
| Toggle Show Whitespace | `toggle_show_whitespace` | — | — |
| Toggle Minimap | `toggle_minimap` | — | — |
| Toggle Autosave | `toggle_autosave` | — | — |

### View & Panels

| Action | Id | macOS | Linux |
|---|---|---|---|
| Toggle Sidebar | `toggle_sidebar` | `⌘B` | `Ctrl+B` |
| Switch Sidebar Side | `toggle_sidebar_position` | — | — |
| Toggle AI Agent Dock | `toggle_agent_dock` | `⌘L` | `Ctrl+L` |
| Toggle Fullscreen AI Workspace | `toggle_agent_fullscreen` | `⌘I` | `Ctrl+I` |
| Open Creso Pilot | `open_creso_pilot` | `⌘⌥P` | `Ctrl+Alt+P` |
| Attach File / Selection to AI Agent | `attach_selection_to_agent` | `⌘⇧L` | `Ctrl+Shift+L` |
| Steer Message into Running Agent Turn | `steer_agent_prompt` | `⌘↩` | `Ctrl+Enter` |
| Toggle Terminal | `toggle_terminal` | `⌘Y` | `Ctrl+J` |
| Run Task | `run_task` | `⌘⌥R` | `Ctrl+Alt+R` |
| Find in Terminal | `find_in_terminal` | `⌘F` | `Ctrl+Shift+F` |
| Toggle Split Editor | `toggle_split_editor` | `⌘\` | `Ctrl+\` |
| Focus Other Split Pane | `focus_other_pane` | — | — |
| Zoom In | `zoom_in` | `⌘+`, `⌘=`, `⌘⇧=` | `Ctrl++`, `Ctrl+=`, `Ctrl+Shift+=` |
| Zoom Out | `zoom_out` | `⌘-` | `Ctrl+-` |
| Reset Zoom (100%) | `zoom_reset` | `⌘0` | `Ctrl+0` |
| Refresh Explorer | `refresh_explorer` | `⌘⇧R` | `Ctrl+Shift+R` |

### Sidebar Explorer

| Action | Id | macOS | Linux |
|---|---|---|---|
| Rename Selected | `sidebar_rename` | `↩` | `Enter` |
| Delete Selected | `sidebar_delete` | `⌘⌫`, `⌦` | `Ctrl+Backspace`, `Delete` |
| Duplicate Selected | `sidebar_duplicate` | `⌘D` | `Ctrl+D` |
| Copy Selected | `sidebar_copy` | `⌘C` | `Ctrl+C` |
| Paste Files | `sidebar_paste` | `⌘V` | `Ctrl+V` |

### Cursor Movement

| Action | Id | macOS | Linux |
|---|---|---|---|
| Move Left | `move_left` | `←` | `←` |
| Move Right | `move_right` | `→` | `→` |
| Move Up | `move_up` | `↑` | `↑` |
| Move Down | `move_down` | `↓` | `↓` |
| Move to Previous Word | `move_word_left` | `⌥←` | `Ctrl+←` |
| Move to Next Word | `move_word_right` | `⌥→` | `Ctrl+→` |
| Move to Line Start | `move_line_start` | `⌘←`, `HOME`, `⌃A` | `Home` |
| Move to Line End | `move_line_end` | `⌘→`, `END`, `⌃E` | `End` |
| Move to Start of File | `move_buffer_start` | `⌘↑` | `Ctrl+Home` |
| Move to End of File | `move_buffer_end` | `⌘↓` | `Ctrl+End` |
| Page Up | `page_up` | `PAGEUP` | `PgUp` |
| Page Down | `page_down` | `PAGEDOWN` | `PgDn` |
| Delete to End of Line | `delete_to_end_of_line` | `⌘⌦` | — |

## Emacs keymap preset

With **Keymap preset → Emacs** these actions get these keys (all other actions keep their defaults). `M-` is Alt (Option on a Mac). Terminal panes keep sending these keys to the shell.

| Action | Id | macOS | Linux |
|---|---|---|---|
| Quick Open / Switch Tab | `quick_open` | `⌘T`, `⌘P` | `Ctrl+T`, `Ctrl+X B` |
| Command Search | `command_search` | `⌥X` | `Alt+X` |
| New File | `new_tab` | `⌘N` | `Ctrl+X Ctrl+N` |
| Save File | `save_file` | `⌘S`, `⌃X ⌃S` | `Ctrl+X Ctrl+S` |
| Close Tab | `close_tab` | `⌘W` | `Ctrl+X K` |
| Fold All | `fold_all` | `⌘K ⌘0` | `Ctrl+X Ctrl+0` |
| Unfold All | `unfold_all` | `⌘K ⌘J` | `Ctrl+X Ctrl+J` |
| Find in File | `find_in_file` | `⌘F` | `Ctrl+S` |
| Toggle Sidebar | `toggle_sidebar` | `⌘B` | `Ctrl+X D` |
| Focus Other Split Pane | `focus_other_pane` | `⌃X O` | `Ctrl+X O` |
| Move Left | `move_left` | `←`, `⌃B` | `←`, `Ctrl+B` |
| Move Right | `move_right` | `→`, `⌃F` | `→`, `Ctrl+F` |
| Move Up | `move_up` | `↑`, `⌃P` | `↑`, `Ctrl+P` |
| Move Down | `move_down` | `↓`, `⌃N` | `↓`, `Ctrl+N` |
| Move to Previous Word | `move_word_left` | `⌥←`, `⌥B` | `Ctrl+←`, `Alt+B` |
| Move to Next Word | `move_word_right` | `⌥→`, `⌥F` | `Ctrl+→`, `Alt+F` |
| Move to Line Start | `move_line_start` | `⌘←`, `HOME`, `⌃A` | `Home`, `Ctrl+A` |
| Move to Line End | `move_line_end` | `⌘→`, `END`, `⌃E` | `End`, `Ctrl+E` |
| Move to Start of File | `move_buffer_start` | `⌘↑`, `⌥<` | `Ctrl+Home`, `Alt+<` |
| Move to End of File | `move_buffer_end` | `⌘↓`, `⌥>` | `Ctrl+End`, `Alt+>` |
| Page Up | `page_up` | `PAGEUP`, `⌥V` | `PgUp`, `Alt+V` |
| Page Down | `page_down` | `PAGEDOWN`, `⌃V` | `PgDn`, `Ctrl+V` |
| Delete to End of Line | `delete_to_end_of_line` | `⌘⌦`, `⌃K` | `Ctrl+K` |
<!-- generated shortcuts: end -->
