# Everything CresoEdit can do

The checklist for changes to the UI kit ([`kit/`](../../kit/README.md)): what has to work afterwards as it does today, and how to see that it does.

- **Before the change:** take the [reference screenshots](screenshots.md) and keep the program they
  were taken with, to compare behavior side by side.
- **After the change:** compare the screenshots, then go through the areas the change touches.
  [The parts of the kit we use](#parts-of-the-kit-we-use) says where a control is used.
- Keys are the ones on Linux and Windows. On macOS use Cmd for Ctrl, except where the
  [shortcut tables](../user/keyboard-shortcuts.md) say otherwise.
- **Sources** names the setting, shortcut, command (`>` in Quick Open), menu item, or documentation a
  row comes from. `scripts/check-features.py` (part of `check.sh`) fails when one of them appears
  nowhere in this file, or when this file names one that is gone. A new feature therefore needs a row
  here, and a new row needs a way to check it.
- What only macOS or Windows can show says so.

Contents: [Editor](#editor) · [Other text fields](#other-text-fields) · [Tabs and panes](#tabs-and-panes) ·
[Files](#files) · [Window](#window) · [Sidebar](#sidebar) · [Quick Open and dialogs](#quick-open-and-dialogs) ·
[Previews](#previews) · [Git](#git) · [GitHub](#github) · [Terminal and tasks](#terminal-and-tasks) ·
[Agent chats](#agent-chats) · [Creso Pilot and routines](#creso-pilot-and-routines) · [Speech](#speech) ·
[Extensions](#extensions) · [Settings](#settings) · [SSH projects](#ssh-projects) ·
[Remote Companion](#remote-companion) · [Updates and install](#updates-and-install) ·
[Parts of the kit we use](#parts-of-the-kit-we-use)

## Editor

Complete enough to test another text field against it. Unless a row says otherwise, use a Rust file
with its language pack installed, and repeat the row with soft wrap on, with several cursors, and in a
file with CRLF line ends.

### Text and typing

| Feature | How to check | Sources |
|---|---|---|
| Typing, Enter, Backspace, Delete | Type fast in a 5,000-line file. No character is late, lost, or doubled. Backspace at the start of a line joins it with the one before; with CRLF both bytes go. | [Editing](../user/getting-started.md#editing) |
| Characters of several code points | Move through and delete `é` (e + accent), `👩‍✈️`, `👍🏽`, `🇩🇪`: one key press per visible character, never half of one. | |
| Delete by word and line | Ctrl+Backspace and Ctrl+Delete stop at word borders and punctuation. The macOS and Emacs keys delete to the start or end of the line. | `shortcut:delete_to_end_of_line` |
| Indentation | Tab and Shift+Tab with a caret, inside a line, and with several lines selected. With tabs on, Tab writes a tab. Tab width 2, 4, and 8 moves the text. An existing file keeps the indentation it has. | `setting:tab_size` `setting:indent_with_tabs` |
| Smart indentation | Enter after `{` indents, Enter between `{}` makes three lines, Enter before a deeper line keeps its indentation. Not inside strings. | |
| Closing brackets and quotes | `(`, `[`, `{`, `"` insert the pair; typing the closing one steps over it; Backspace between them deletes both. No pair inside a word, after a backslash, or in a comment where the language says so. | |
| Surround a selection | Select a word, type `(` or `"`: the selection is wrapped and stays selected. Again with several selections. Off: the selection is replaced. One undo takes the wrap back. | `setting:surround_selection` |
| Toggle comment | Ctrl+/ on one line, on several with blank lines, and again to undo it. In Rust, HTML, and CSS. | `shortcut:toggle_line_comment` `menu:toggle_line_comment` |
| Move and duplicate lines | Alt+↑/↓ and Alt+Shift+↑/↓ with a caret, a selection over several lines, several cursors, at the first and the last line, and in a file without a final line break. | `shortcut:move_line_up` `shortcut:move_line_down` `shortcut:duplicate_line_up` `shortcut:duplicate_line_down` `menu:move_line_up` `menu:move_line_down` `menu:duplicate_line_up` `menu:duplicate_line_down` |
| Tab stops | A file with tabs between words of different length: the columns line up, and caret, clicks, and selection follow the drawn text. | |

### Cursors and selection

| Feature | How to check | Sources |
|---|---|---|
| Move by character, word, line, page, file | Every key of the section. Up and Down keep the column across short lines. On a wrapped line, Home and End stop at the visible row. | [Cursor Movement](../user/keyboard-shortcuts.md#cursor-movement) `shortcut:move_left` `shortcut:move_right` `shortcut:move_up` `shortcut:move_down` `shortcut:move_word_left` `shortcut:move_word_right` `shortcut:move_line_start` `shortcut:move_line_end` `shortcut:page_up` `shortcut:page_down` `shortcut:move_buffer_start` `shortcut:move_buffer_end` |
| First and last row | Up on the first row and Down on the last: on macOS the caret goes to the start or end of the text, elsewhere it stays. | |
| Select with the keyboard | Shift with each of these keys, forwards and back over the start. Ctrl+A selects all. Left and Right leave a selection at its edge. | `menu:select_all` |
| Select with the mouse | Drag, Shift+click, double-click (word), triple-click (line). Dragging on after a double- or triple-click grows by words or lines. Dragging past the edge scrolls. Letting go outside the window ends it. | |
| More cursors | Alt+click adds one. Ctrl+Shift+↑/↓ adds one above or below and keeps the column over short lines. Two that meet become one. Escape goes back to one. | `shortcut:add_cursor_above` `shortcut:add_cursor_below` `menu:add_cursor_above` `menu:add_cursor_below` |
| Column selection | Alt+drag and Alt+Shift+drag (on Linux also Ctrl+Alt+drag) select a block. It keeps its width over short lines and never cuts a character. | |
| Next and all occurrences | Select a word, then Ctrl+D again and again, past the end of the file. Ctrl+F2 selects all of them. A very large file says why it does not. | `shortcut:select_next_occurrence` `shortcut:select_all_occurrences` `command:editor_select_all_occurrences` `menu:select_next_occurrence` `menu:select_all_occurrences` |
| Other occurrences are marked | Select a word: the same words in view get a background, and the minimap shows them. Clear the selection: gone. | |
| Editing with several cursors | Type, delete, paste, indent, and move lines with 3 and with 1,000 cursors. All carets blink together and stay in place. | |
| Caret | Blinks when idle, is solid while typing or moving, and hides when the window loses the focus. It is always scrolled into view after a key. | |
| Current line | The line of the caret has its background; its number is brighter. | |

### Undo, clipboard, and drag

| Feature | How to check | Sources |
|---|---|---|
| Undo and redo | Type a sentence, move the caret, type again: two steps. Paste, Enter, cut, each line command, each completion, and a whole IME word are one step each. Typing over a selection is one step. | `menu:undo` `menu:redo` |
| Cursors come back | Undo and redo restore the selections of all cursors, not only the text. | |
| Undo from outside | Format, Replace All, accepting an agent's edit, resolving a conflict, and a quick fix are one step each. | |
| Reload | Change the open file on disk (`echo >> file`): the tab shows the new text and keeps the caret and the scroll position. | |
| Copy, cut, paste | With a selection, without one, and with several cursors (as many lines as cursors: one line each). Text from another program with CRLF or tabs. | `menu:copy` `menu:cut` `menu:paste` |
| Drop files | Drag a file from the file manager and from the Explorer over an editor: the edges offer to split, the middle opens it. | [Opening projects and files](../user/getting-started.md#opening-projects-and-files) |
| Read-only text | A diff or a file without write permission: caret, selection, copy, and search work; typing changes nothing or asks to overwrite. | |

### Lines on screen

| Feature | How to check | Sources |
|---|---|---|
| Soft wrap | Alt+Z. Wraps at the window edge, at words, long words and URLs in the middle. The rest of a line keeps its place while resizing the window. `.md` and `.txt` always wrap. | `setting:soft_wrap` `setting:soft_wrap_extensions` `shortcut:toggle_soft_wrap` `menu:toggle_soft_wrap` |
| Folding | Click the arrow in the gutter, Ctrl+Alt+[ and ], fold and unfold all. The first and the last line of a block stay visible. The caret steps over the hidden lines. Typing above keeps folds. Fold all, then find a hidden word or go to a hidden line with `:42`: only the folds around it open, and the place is shown. | `shortcut:fold` `shortcut:unfold` `shortcut:fold_all` `shortcut:unfold_all` `command:editor_fold` `command:editor_unfold` `command:editor_fold_all` `command:editor_unfold_all` |
| Line numbers | Right-aligned; the gutter grows from line 999 to 1000 without shifting the text twice. Folds leave out numbers, wrapped rows have none. | |
| Whitespace markers | Spaces and tabs get faint marks that do not move the text. | `setting:show_whitespace` `shortcut:toggle_show_whitespace` `command:editor_toggle_show_whitespace` `menu:toggle_show_whitespace` |
| Indent guides | One line per level, through blank and wrapped lines. The one around the caret is stronger. In a file with 2 spaces they sit at 2. | `setting:indent_guides` |
| Sticky scroll | Scroll into a long function: its first lines stay on top, at most as many as set. A click on one goes there. Text is not drawn behind it. | `setting:sticky_scroll` `setting:sticky_scroll_max_lines` |
| Bracket colors | Each depth has its color, also after an edit far above. | `setting:bracket_pair_colors` |
| Font and size | Another monospace font, sizes 10 and 28, a font that is not installed. Bold and italic of the theme show. Ligatures as today. | `setting:editor_font_family` `setting:font_size` |
| Zoom | Ctrl++, Ctrl+-, Ctrl+0 zoom the window. The caret, wrapping, and clicks stay exact at 70 % and 200 %. | `setting:ui_scale` `shortcut:zoom_in` `shortcut:zoom_out` `shortcut:zoom_reset` `menu:zoom_in` `menu:zoom_out` `menu:actual_size_100` |
| Scrolling | Wheel, touchpad, bar, and keys. Shift+wheel and long lines scroll sideways. The last line can be scrolled up as far as today. On macOS the end bounces. | |
| Minimap | Shows the file in its colors, the visible part, Git changes, search hits, and the selection. Click jumps, dragging scrolls. Width 40 and 200. | `setting:minimap` `setting:minimap_width` `shortcut:toggle_minimap` `command:editor_toggle_minimap` `menu:toggle_minimap` |
| Large files | A log of 100 MB and a minified file with one line of 5 MB open, scroll, and take typing without a pause. Over 2 MB there are no syntax colors. | [Editing](../user/getting-started.md#editing) |

### Color, hints, and marks

| Feature | How to check | Sources |
|---|---|---|
| Syntax colors | Rust, Markdown with a Rust block, HTML with CSS and JavaScript. They follow typing without a flash of uncolored text and change with the theme. | [Syntax colors](../user/themes.md#syntax-colors) |
| Editor colors | A theme with its own background, gutter, active line, caret, and selection color. | [Editor colors](../user/themes.md#editor-colors) |
| Hover | Rest the pointer on a type, and on a problem: a card with code and Markdown. The pointer can move into it, scroll it, and select text. It closes on typing and scrolling. | `setting:symbol_navigation` |
| Links in the text | Ctrl+hover underlines a URL and shows the hint; Ctrl+click opens it. Without Ctrl a click only sets the caret. Also in an inactive window. | |
| Color previews | `#e08a4b` shows a small square in the blank before it; the text does not move. A click, or Ctrl+Shift+C, opens the picker; it changes the text as one undo step. Limited to the set file extensions. | `setting:color_picker_extensions` `shortcut:edit_color_at_cursor` |
| Problems | With an extension that checks files: wavy underline in the color of its severity, message on hover, and the list with `>Problems`. | `shortcut:show_problems` `command:problems_show` `setting:extension_language_tools` |
| Quick fixes | Ctrl+. on a problem opens the list; arrows, Enter, Escape. One undo step. | |
| Gutter icons, highlights, inline hints of extensions | An extension with decorations: icons beside the number, backgrounds, and gray text inside a line. The caret steps over a hint, copying leaves it out, clicks beside it hit the right character. | `setting:extension_decorations` `setting:extension_decorations_hidden` [Language tools and decorations](../user/extensions.md#language-tools-and-decorations) |
| Git marks in the gutter | Added, changed, and deleted lines have their colors, while typing and after a commit. | [In the editor](../user/git-and-github.md#in-the-editor) |
| Inline blame | The caret line ends with author, age, and summary. It wraps or cuts as today and is not part of the text. | `setting:git.inline_blame` `command:git_toggle_inline_blame` |
| Rows between lines | The bars of a merge conflict and the box of Edit with Agent take rows of their own. Lines, numbers, clicks, scrolling, and the minimap below them are right. | |

### Completion and navigation

| Feature | How to check | Sources |
|---|---|---|
| Completion menu | Type three letters of a word in the file, or press Ctrl+Space. Arrows, Page keys, Enter, Tab, mouse, Escape. After Escape it does not come back at the same place. Matching letters are marked. A long menu opens above the line near the bottom of the window. | `shortcut:show_completions` |
| What it offers | Words of the file, symbols of the project, snippets, and suggestions of extensions. | `setting:symbol_completions` `setting:snippets` |
| Snippets | A snippet with `$1`, `$2`, and a default text: Tab and Shift+Tab move between the places, the same number changes together, Escape ends it. | `command:snippets_configure_snippets` |
| Go to Definition | F12 and Ctrl+click, in the same file, another file, and with several targets. Go Back returns to the caret and scroll position. | `shortcut:go_to_definition` `shortcut:go_back` `shortcut:go_forward` `command:navigation_go_back` `command:navigation_go_forward` `menu:go_back` `menu:go_forward` |
| Find References | Shift+F12 lists them with a preview; Enter opens one. | `shortcut:find_references` `command:editor_find_references` |
| Rename Symbol | F2 asks for the name in place, shows all changes, and applies them; open files stay unsaved. | `shortcut:rename_symbol` `command:editor_rename_symbol` |
| Path of symbols | The bar above the text names the folder, the file, and the function around the caret; a click on a part jumps or lists. | |

### Find in File

| Feature | How to check | Sources |
|---|---|---|
| Find | Ctrl+F takes the selected word. All hits are marked, the count is right, Enter and Shift+Enter step and wrap around, a hit far to the right is shown. Escape closes the row and gives the focus back. | `shortcut:find_in_file` `command:search_find_in_file` `menu:find_in_file` |
| Case, whole word, regular expression | Each switch alone and together. A wrong pattern shows its error and marks nothing. | |
| Replace and Replace All | With `$1` in a regular expression. Replace All is one undo step. The row can be hidden, and that is remembered. | `setting:find_mode` |
| Earlier searches | ↑ and ↓ in the field go through them. | |
| Changes while it is open | Typing in the text updates hits, count, and minimap. | |

### Writing systems and input

| Feature | How to check | Sources |
|---|---|---|
| Input methods (IME) | Type Japanese or Chinese (fcitx or ibus; the system's on macOS and Windows): the unfinished text is underlined at the caret, the list of candidates sits below it, also at the end of a wrapped line and near the window edge. Escape drops it, a click elsewhere commits it, one undo removes the word. Also over a selection and with several cursors. | |
| Dead keys, Compose, emoji | `´` + `e`, a Compose sequence, the emoji picker of the system (macOS: Ctrl+Cmd+Space). | |
| Right-to-left text | Open the file with Arabic and Hebrew lines of the reference pictures (`src/notes/scripts.txt`): it is drawn from right to left, the arrow keys move as the eye sees it, the caret sits at the right edge, clicks and selections over mixed text are right. | |
| Wide and missing glyphs | Chinese, Thai, and symbols that the editor font lacks come from other fonts, without cut tops, and later columns stay right. | |
| Touch | On a touch screen: tap sets the caret, long press selects a word with two handles and the menu, dragging a handle moves that end, a swipe scrolls with momentum and selects nothing. | |
| Pen and touchpad | Pinch, two-finger scroll, tap to click, three-finger drag on macOS. | |
| Focus | Tab leaves a single-line field but indents in the editor. A closed menu or dialog gives the focus back to the text. Keys never reach a hidden editor. | |

### Accessibility

| Feature | How to check | Sources |
|---|---|---|
| Screen reader | Orca on Linux, VoiceOver on macOS, Narrator on Windows: reads the field, its text line by line, the selection, and what is typed; a masked field does not read its value. | |
| Large file with a reader | With a reader on, typing in a file of 50,000 lines stays quick: only the changed lines are sent. | |
| Reader sets the text | An assistive tool can set the caret, the selection, and the text; a read-only field refuses. | |
| Buttons and menus | Every button without a text has a name. Tab reaches the controls of a dialog in their order, and the focus ring shows. | |
| Reduced motion | With the system option on, nothing slides or bounces. | |

### The editor as a part of the app

| Feature | How to check | Sources |
|---|---|---|
| Context menu | Right-click text, a selection, and the gutter: each has its own items; unavailable ones are gray. Paste goes to where it should. In Markdown it offers the preview. | |
| Copy the path with the line | Right-click a line number: absolute and relative. | |
| Edit with Agent | Ctrl+Shift+I with a selection and on an empty line: a box opens below, Enter sends, the proposal shows as a diff, Ctrl+Enter accepts, Escape rejects. Editing the lines meanwhile drops the proposal and says so. | `shortcut:edit_with_agent` `command:editor_edit_with_agent` `menu:edit_with_agent` `setting:inline_edit_agent` `setting:inline_edit_model` |
| Merge conflicts | Both sides have their color, the bar above has its buttons, each choice is one undo step. Next and previous conflict jump. Resolving the last one and saving stages the file. | [Resolving conflicts](../user/git-and-github.md#resolving-conflicts) `shortcut:next_conflict` `shortcut:previous_conflict` `shortcut:accept_current` `shortcut:accept_incoming` `shortcut:accept_both` `shortcut:resolve_conflict` `shortcut:resolve_all_conflicts` `command:git_next_conflict` `command:git_previous_conflict` `command:git_accept_current` `command:git_accept_incoming` `command:git_accept_both` `command:git_resolve_conflict_with_agent` `command:git_resolve_all_conflicts_with_agent` |
| Attach to a chat | Ctrl+Shift+L adds the file, or the selected lines, to the open chat. | `shortcut:attach_selection_to_agent` `menu:attach_selection_to_ai_agent` |
| Format | Alt+Shift+F with a built-in formatter, one of an extension, and one that is not installed. The caret stays at its code. | `shortcut:format_document` `menu:format_document` `setting:formatters` `setting:local_formatters` `setting:formatter_prompts_dismissed` |
| One file in two panes | Only the active pane shows the text; the other one says so and offers **Open here**. | |
| Speed | `./scripts/perf-check.sh` for the renders per key press, `scripts/bench-app.py` for start, memory, and typing ([performance](../performance.md)). | |

## Other text fields

Single-line fields and text areas share the engine of the editor. Check typing, selection, undo,
IME, clipboard, context menu, right-to-left text, and the screen reader in one of each kind.

| Feature | How to check | Sources |
|---|---|---|
| Single-line field | The filter of the outline: Enter never adds a line, pasted line breaks become spaces, long text scrolls to the caret, the placeholder shows when empty. | |
| Text area that grows | The message box of a chat and the commit message: grow up to their limit, then scroll. Shift+Enter adds a line. | |
| Chat input tokens | Skills, files, and commands in the message box behave as one character: select, delete, undo, click, wrap at the edge. | [Writing messages](../user/agents.md#writing-messages) |
| Masked field | An API key or a secret variable: dots instead of the text, and copying is off while it is hidden. The eye, where there is one, shows it. | |
| Number field | The font size in the settings: buttons, typing, limits, Enter, leaving the field with a wrong number. | |
| Shortcut recorder | Click a key in **Settings → Keyboard Shortcuts**, press a chord and one with two strokes; Escape cancels. | [How shortcuts work](../user/keyboard-shortcuts.md#how-shortcuts-work) |
| Selectable text | Chat replies, hover cards, and Markdown previews: select over several paragraphs, code, and tables; copy; links; the selection stays while text streams in. | |

## Tabs and panes

| Feature | How to check | Sources |
|---|---|---|
| Open, close, reopen tabs | Click, middle-click, ×, Ctrl+W, Ctrl+Shift+W. Many tabs scroll; the active one is in view. | `shortcut:close_tab` `shortcut:reopen_closed_tab` `command:tabs_reopen_closed_tab` `menu:close_tab` `menu:reopen_closed_tab` `setting:show_tab_close_button` |
| Switch tabs | Ctrl+Tab and Ctrl+Shift+Tab. | `shortcut:next_tab` `shortcut:prev_tab` |
| Preview tab | A file clicked in the Explorer reuses the tab with the slanted name until it is edited or double-clicked. | `setting:preview_tabs` |
| New tab | Ctrl+N, and the + button when it is on. | `shortcut:new_tab` `menu:new_file` `setting:show_tab_bar_new_button` |
| Look of a tab | Icon, unsaved mark, accent on the active one, weaker in the pane without focus. | [Tabs](../user/settings.md#tabs) `setting:show_tab_icons` |
| Drag tabs | Reorder, to the other pane, to an edge to split, onto the message box of a chat. The drop place is marked. | |
| Tab menu | Right-click: copy paths, Local History, open with another editor, tab options. | |
| Split view | Ctrl+\ and dragging. Drag the divider, move the focus to the other pane, close the last tab of one. | `shortcut:toggle_split_editor` `shortcut:focus_other_pane` `command:editor_toggle_split` `command:editor_focus_other_split_pane` `menu:toggle_split_view` |
| Extension editor or text | A `.csv` in the table and as text. | `command:toggle_extension_editor_text` |

## Files

| Feature | How to check | Sources |
|---|---|---|
| Open a file or folder | Dialog, `cresoedit <path>`, drag into the window, a second start hands over to the running app. | `shortcut:open_file` `shortcut:open_folder` `command:projects_open_folder` `menu:open_file` `menu:open_project_folder` `menu:open_project_folder_in_new_window` |
| Save and Save As | A new file, an existing one, one that cannot be written (the tab keeps its text and says why). | `shortcut:save_file` `shortcut:save_file_as` `menu:save` `menu:save_as` |
| Autosave | The three timings; the unsaved mark; new files are left out. | `setting:autosave` `setting:autosave_timing` `shortcut:toggle_autosave` `command:editor_toggle_autosave` `menu:toggle_autosave` |
| Unsaved changes | With autosave off: close a tab, the window, and the app. The question names the files; Cancel keeps everything. Kill the app: the text is back at the next start. | |
| Format on save | On: Ctrl+S formats, autosave does not. | `setting:format_on_save` |
| EditorConfig | A project with tabs, CRLF, no final line break, and trailing blanks removed on save. | `setting:editorconfig` |
| Encoding and line ends | Open UTF-16 and Windows-1252 files; reopen and save with another encoding; switch LF and CRLF in the status bar. | |
| Changes from outside | Edit, rename, and delete an open file in a terminal, with and without unsaved changes. | |
| Local History | List, comparison, and restore of an earlier version; undo the changes of one agent message; delete what is stored. | [Restoring](../user/local-history.md#restoring-an-earlier-version) [Undoing an agent message](../user/local-history.md#undoing-an-agent-message) [Settings](../user/local-history.md#settings) [Local History](../user/settings.md#local-history) `command:files_show_local_history` `setting:local_history.enabled` `setting:local_history.keep_days` `setting:local_history.max_size_mb` |
| Folders of the app | Settings, themes, and logs are where the table says. | [Where files are kept](../user/getting-started.md#where-cresoedit-keeps-its-files) |
| Display trouble | End the compositor (or the X server) of a test session with unsaved text: CresoEdit closes, and the next start brings the text back and says why in the status bar. Unplug and plug a monitor, change the scale, suspend and resume: the window goes on. | [When the display fails](../user/getting-started.md#when-the-display-fails) |

## Window

| Feature | How to check | Sources |
|---|---|---|
| Layout | Editor, sidebar, agent dock, terminal, and status bar. Drag each divider to its limits, resize the window to its smallest size, close and reopen it: all is back. | [The window](../user/getting-started.md#the-window) `setting:sidebar_width` `setting:agent_dock_width` `setting:terminal_height` |
| Window buttons and moving | Minimize, maximize, close; drag by the empty space beside the tabs, double-click it; resize at every edge and corner; tiled by the desktop. | `menu:minimize` `menu:zoom` `menu:toggle_full_screen` |
| App menu | The menu button (Linux, Windows) and the menu bar (macOS): submenus, keys beside the items, checks, gray items, arrows and Escape. | `menu:settings` `menu:quit` |
| Several windows | A second project in its own window; settings and themes change in both. | `shortcut:new_window` `shortcut:close_window` `menu:new_window` `menu:close_window` |
| Status bar | Turn each item on and off by right-click; click the ones that act: branch, sync, identity, environment, encoding, line ends, language, autosave, wrap, labels, theme, settings. Long texts shorten first. | [Status bar items](../user/settings.md#status-bar-items) `setting:status_bar.git_branch` `setting:status_bar.git_identity` `setting:status_bar.environment` `setting:status_bar.file_path` `setting:status_bar.status_message` `setting:status_bar.cursor_position` `setting:status_bar.zoom_level` `setting:status_bar.encoding` `setting:status_bar.line_ending` `setting:status_bar.language` `setting:status_bar.autosave` `setting:status_bar.soft_wrap` `setting:status_bar.file_display` `setting:status_bar.theme` `setting:status_bar.settings` |
| Themes | Ctrl+Shift+K previews while moving through the list, Escape goes back. Ctrl+Shift+T switches light and dark. | [Themes and look](../user/getting-started.md#themes-and-look) `shortcut:open_theme_picker` `shortcut:toggle_theme` `command:theme_choose_color` `menu:color_theme` `menu:switch_light_dark_theme` `setting:theme_id` `setting:last_dark_theme` `setting:last_light_theme` |
| Own themes | Save a theme file: it appears, and updates the window while it is active. Leave values out: the defaults of the page apply. | [Create](../user/themes.md#create-a-theme) [Format](../user/themes.md#theme-file-format) [Colors](../user/themes.md#colors) [Defaults](../user/themes.md#missing-values-and-defaults) [Example](../user/themes.md#example) |
| Icons | Each icon pack, folder icons, the app icon. | `setting:icon_pack` `setting:folder_icon_style` `setting:app_icon` |
| Language | Switch to Simplified Chinese and back: every text changes at once and none is cut off. | `setting:language` |
| Toasts | Several at once in the corner: stack, buttons, ×, no text behind them clickable. | |
| Tooltips | Rest on icon buttons: after a moment, inside the window, gone on click. | |
| First start | Check the agent checkboxes and installation actions. Continue past Remote Companion and verify it stays off. Go back, enable it and generate a pairing code. Try Skip, Back and `>Help: Run Setup Again`. | [First start](../user/getting-started.md#first-start) `setting:onboarding_completed` `command:help_run_setup_again` `menu:run_setup_again` |
| Terminal command | macOS: install and remove `cresoedit`. | `command:shell_command_install_cresoedit` `command:shell_command_uninstall_cresoedit` `menu:install_cresoedit_command` `menu:uninstall_cresoedit_command` |
| `cresocli` from the app | Settings → Application → Terminal Command. Without one: Install, then Remove. With one from elsewhere: its version and place, no button. With `~/.local/bin` missing in the `PATH`: the line to add, and Copy. On Windows: Add to PATH, and a new terminal finds it; Remove also takes the entry out. The palette command opens the page and installs. | `command:install_cresocli` [From the app](../user/cli.md#from-the-cresoedit-app) |
| Report a bug | The draft opens, can be edited and copied. | `command:help_report_a_bug` `menu:report_a_bug` [Getting help](../user/getting-started.md#getting-help) |

## Sidebar

| Feature | How to check | Sources |
|---|---|---|
| Show, hide, change sides | Ctrl+B; the dock sits on the other side. | `shortcut:toggle_sidebar` `shortcut:toggle_sidebar_position` `command:view_switch_sidebar_side` `menu:toggle_sidebar` `menu:switch_sidebar_side` `setting:sidebar_visible` `setting:sidebar_position` |
| Explorer | A folder with 10,000 files scrolls. Arrows open and close folders and the open file is marked. | `command:files_show_explorer` `command:files_collapse_all_folders` `shortcut:refresh_explorer` `setting:explorer_respect_gitignore` |
| Change files | New file and folder, rename in place, duplicate, copy, paste (also images), delete with its question; several at once; undo. | [Sidebar Explorer](../user/keyboard-shortcuts.md#sidebar-explorer) `shortcut:sidebar_rename` `shortcut:sidebar_delete` `shortcut:sidebar_duplicate` `shortcut:sidebar_copy` `shortcut:sidebar_paste` `setting:confirm_delete` |
| Drag files | Within the tree, onto a pane, onto a chat, and in from the file manager. The dragged cards stack under the pointer. | `setting:explorer_animate_drags` |
| Explorer menu | Every item, on a file, a folder, several, and the empty space. | |
| Find in Project | Results arrive while it searches; include and exclude; case, word, regular expression; a click opens the line; Replace All asks first and lists what it could not change. | `shortcut:focus_project_search` `command:search_find_in_project` `menu:find_in_project` `setting:file_display` |
| Outline | Symbols of the file; the one around the caret is marked; the filter; a click jumps. | `shortcut:toggle_outline_panel` `command:outline_show_sidebar` `menu:toggle_outline` `setting:outline_sidebar` |
| All projects | Ctrl+Shift+P in Agent and in Editor, with the dock shown and hidden. Filter, arrow keys, Enter, Esc; expand a project, open a chat of another project, focus a project and come back to the same place. Pin, set aside into the folder at the end and back, rename (moves the folder), import chats, remove, open in a new window; the same menu with a right click, and Esc closes it. Chats of another project: archive with the button under the mouse; rename, mark, and archive with a right click; the window keeps its project. Marked chats stand out, a speaker shows at the chat that is read aloud, and other computers are under "Remote". | [All projects](../user/getting-started.md#all-projects) `shortcut:toggle_project_manager` `command:projects_show_sidebar` `menu:project_manager` |

## Quick Open and dialogs

| Feature | How to check | Sources |
|---|---|---|
| Quick Open | Ctrl+P: names, `:42`, `@`, `#`, `!`, `>`. The list follows typing, arrows and mouse agree, the matching letters are marked, Escape gives the focus back. | [Quick Open and commands](../user/getting-started.md#quick-open-and-commands) [Other keys](../user/keyboard-shortcuts.md#other-keys) `shortcut:quick_open` `shortcut:command_search` `menu:find_file_in_repository` |
| Markers | `!` lists TODO, FIXME, HACK, or the words that are set. | `setting:todo_markers` |
| Dialogs | Enter confirms, Escape cancels, Tab stays inside, the background takes no clicks, a long text scrolls, the danger button is red. Check delete, unsaved changes, and trust of an extension. | |
| Pickers | Branches, tasks, themes, SSH hosts: filter, arrows, Enter, mouse. | |
| Menus and drop-downs | Near each window edge; submenus; scroll a long one; keys. | |

## Previews

| Feature | How to check | Sources |
|---|---|---|
| Markdown | Right-click → Open Markdown Preview: headings, lists, tasks, tables, code with colors, images, links. Opens where the editor is, also in a long list. Follows the text while typing. | |
| Images and SVG | Zoom at the pointer, drag, fit, toolbar above or below, SVG as code. | `setting:image_toolbar_position` [Previews and extension editors](../user/settings.md#previews-and-extension-editors) |
| Video and sound | Play, seek bar, mute, keys, another tab pauses the video, the offer to install FFmpeg. | [Videos and sound files](../user/getting-started.md#videos-and-sound-files) `setting:autoplay_videos` |
| PDF, tables, hex, image editor | With the official extensions: scroll, zoom, edit a cell, save, undo; the text field over a cell sits exactly on it. | [Official extensions](../user/extensions.md#official-extensions) `setting:extension_editor_recovery` |

## Git

| Feature | How to check | Sources |
|---|---|---|
| Git panel | Staged, changed, untracked, and conflicted files with their counts; stage, unstage, discard one, several, and all; menu of a file; several repositories and submodules. | [The Git panel](../user/git-and-github.md#the-git-panel) `shortcut:toggle_git_panel` `command:git_show_sidebar` `menu:toggle_git_panel` |
| Commit | Typed and written by an agent; Commit, & Push, & Sync; nothing staged; Undo Last Commit; a hook that fails shows its output. | `setting:commit_message_agent` `setting:git.enable_smart_commit` `setting:git.suggest_smart_commit` `setting:git.post_commit_command` |
| Sync, publish, pull, push, fetch | With a local bare repository as `origin`. Questions and warnings appear; force push only when allowed. | [Git panel options](../user/settings.md#git-panel-options) `setting:git.rebase_when_sync` `setting:git.auto_stash` `setting:git.fetch_on_pull` `setting:git.prune_on_fetch` `setting:git.pull_tags` `setting:git.follow_tags_when_sync` `setting:git.confirm_sync` `setting:git.ignore_rebase_warning` `setting:git.allow_force_push` `setting:git.use_force_push_with_lease` `setting:git.enable_status_bar_sync` |
| Diff | Unified and side by side, words marked, colors, staging a part, images, a file of 20,000 changed lines scrolls and does not stick at its end. | |
| History and stashes | Commits with their files; create, apply, and drop a stash. | |
| Branches | Search, switch with changed files, create, delete. | [Branches](../user/git-and-github.md#branches) `shortcut:open_branch_switcher` `command:git_switch_branch` `menu:git_branches` |
| Commit identities | Add two, switch in the status bar, the commit has the right one. | [Commit identities](../user/git-and-github.md#commit-identities-git-profiles) `setting:git_profiles` `setting:git_profile_bindings` |
| Folder Git does not trust | A repository of another user: the panel shows the command. | [Trust](../user/git-and-github.md#git-does-not-trust-this-folder-yet) |
| Windows | Line ends in the gutter, renames that only change case. | [Git on Windows](../user/git-and-github.md#git-on-windows) |

## GitHub

| Feature | How to check | Sources |
|---|---|---|
| Pull requests | List with badges; open one: text, files, checks, reviews; comment, approve, check out, merge; review with an agent. | [Pull requests](../user/git-and-github.md#pull-requests) `setting:github_post_agent_reviews` `setting:ai_workspace.pull_requests` |
| Actions | Runs, jobs, a log of 10,000 lines, rerun, cancel, start a workflow with inputs. | [Actions](../user/git-and-github.md#actions) `setting:ai_workspace.actions` |

## Terminal and tasks

| Feature | How to check | Sources |
|---|---|---|
| Terminal | Tabs, `htop`, `vim`, 256 colors, wide characters, IME, mouse in programs, resizing while a program runs, `yes` stays smooth. | [Terminal](../user/routines-and-tasks.md#terminal) `shortcut:toggle_terminal` `command:terminal_toggle` `menu:toggle_terminal` |
| Text in the terminal | Select with the mouse over the edge, copy, paste several lines, find, Ctrl+click on `file:line` and links, the context menu. | `shortcut:find_in_terminal` `command:terminal_find` |
| Terminal settings | Shell, size, history. | [Settings](../user/settings.md#terminal) `setting:terminal_shell` `setting:terminal.font_size` `setting:terminal.scrollback` |
| Tasks | Pick, run, add, edit, delete; the tab shows whether it runs, ended, or failed; Enter runs it again. | [Tasks](../user/routines-and-tasks.md#tasks) `shortcut:run_task` `command:tasks_run_task` |
| Environments | Create, import `.env`, masked secrets, switch in the status bar, Production asks first. | [Environments](../user/routines-and-tasks.md#environments) [Settings](../user/settings.md#tasks-and-environments) |
| Windows | Command Prompt and PowerShell. | [Windows](../user/routines-and-tasks.md#windows-terminals-and-tasks) |

## Agent chats

| Feature | How to check | Sources |
|---|---|---|
| Agent or Editor at startup | Select the Agent card in setup, restart with saved tabs, open a file and close the last tab. Check the return to Agent and switch back to Editor at the top of the chat list, from the status bar, and with Ctrl+I. Two windows with different views restart as they were. | [First start](../user/getting-started.md#first-start) `setting:agent_fullscreen_start` |
| Agent and Editor | Ctrl+L hides and shows the chat sidebar in both views, also with All projects in it; Ctrl+I; the top row of the dock on both sides, narrow and wide; new chat, also with the + beside Chats in Agent (the agent of the last chat, also after that one was archived), switch, two side by side, move the file sidebar to either side, drag the opposite chat list wider and narrower, collapse it and hover at its edge. | [Agent and Editor](../user/agents.md#agent-and-editor) [Layout](../user/settings.md#agent-layout) `shortcut:toggle_agent_dock` `shortcut:toggle_agent_fullscreen` `menu:toggle_ai_agent_dock` `menu:toggle_fullscreen_ai_workspace` `setting:agent_dock_visible` `setting:agent_fullscreen_split` `setting:agent_rail_collapsed` `setting:agent_rail_width` `setting:ai_workspace.chat_width` `setting:ai_workspace.chat_tabs` `setting:agent_chat_tabs_compact` `setting:agent_tooltip_title_chars` |
| A long chat | 500 messages scroll smoothly. Text streams in without a jump; the view follows only at the end. A change of the width keeps the place. | |
| Replies | Markdown, code with its copy button, wide tables, thinking, tool calls that open and close, images, links to files. | |
| Message box | Enter, Shift+Enter, Ctrl+Enter steers, `@`, `/`, Tab takes over a suggested next message, paste and drop images and files, attached items. | `setting:agent_file_mentions` `setting:agent_prompt_suggestions` `setting:agent_input_font_size` `shortcut:steer_agent_prompt` |
| Planned messages, limits, tips | The clock with its date field, the list of limits, continue after a limit, the daily tip. | [Chat](../user/settings.md#chat) [Automation](../user/settings.md#automation) `setting:planned_messages_enabled` `setting:continue_after_usage_limit` `setting:agent_chat_tips` `setting:chat_tips.last_day` `setting:chat_tips.seen` |
| Message times | Today, yesterday, older; 12 and 24 hours. | `setting:agent_message_times` `setting:clock_format` |
| Approvals and plans | Each mode; one request after the other; the answer keys; a plan to accept. | [Approvals](../user/agents.md#approvals) |
| Agent modes | Switch Antigravity from Default to Plan and back in the approval menu. Only Plan appears on the button beside the approval level. Check that OpenCode keeps Build and Plan beside the model. | [Approvals](../user/agents.md#approvals) |
| Changed files | The bar above the message box, the diff, undo of one message, rewind. | [Reviewing](../user/agents.md#reviewing-what-an-agent-changed) |
| Providers and accounts | Install, update, sign in, several accounts, change the agent of a chat. | [Providers and accounts](../user/agents.md#providers-and-accounts) [Settings](../user/settings.md#providers) [Updates](../user/updates.md#agent-clis) `setting:auto_update_agent_clis` `setting:handoff_changed_files` |
| Import external chats | First-run project discovery, automatic import on adding a new local project with Show/Undo notice, and Import chats… in the menu of a project. | [Agents](../user/agents.md#other-agent-features) [Settings](../user/settings.md#automation) `setting:import_chats_on_add` |
| CPU priority of agents | A new agent has a higher nice value than CresoEdit (`ps -o nice`), and with the setting off the same one. | [Automation](../user/settings.md#automation) [Busy processor](../user/remote-companion.md#while-agents-use-the-whole-processor) `setting:agent_lower_priority` |
| Custom servers | Add, check, edit, choose in a chat. | [Custom servers](../user/agents.md#custom-servers) |
| Subagents | The delegation icon in the chat header: off, on, no agents; a card per run with its state and answer; stop one; roles, model, effort and limits in the settings. | [Subagents](../user/agents.md#subagents-and-delegation) [Delegation](../user/settings.md#delegation) `setting:agent_delegation.enabled` `setting:agent_delegation.max_parallel` `setting:agent_delegation.timeout_minutes` `setting:agent_delegation.wake_on_finish` `setting:agent_delegation.targets` `setting:agent_delegation.roles` |
| Background work | The state **Background**, the wake-up time and its Stop. | [Background work](../user/agents.md#background-work-and-wake-ups) |
| Instructions and skills | Open the global file; add, edit, and insert a skill. | [Global instructions](../user/agents.md#global-instructions) [Skills](../user/settings.md#skills) `command:agents_open_global_instructions_agents` `command:skills_open_settings` `setting:prompt_skills` |
| MCP servers | Add one with a secret, for one project, turn it off; tool calls show in the chat. | [MCP servers](../user/agents.md#mcp-servers) [Settings](../user/settings.md#mcp-servers) `setting:cresoedit_mcp_server` `setting:user_mcp_servers` |
| Setup from a chat | A proposal opens the dialog with every change and its check box. | [Setup](../user/agents.md#setting-up-cresoedit-from-a-chat) `setting:agent_setup_changes` `setting:agent_setup_mcp_servers` |
| Several windows and editors | Two windows and a second editor show the same chats; answer a permission in one of them. | [Agent and Editor](../user/agents.md#agent-and-editor) |
| Chat manager | `ps` shows one `cresoedit --chat-manager` for all editors and none after the last one closed while nothing works. End it while an agent answers: the chat marks the interrupted answer, no agent stays behind, and the next message works. | [The chat manager](../user/agents.md#the-chat-manager) |
| Agents without the editor | Quit while an agent works: the question names the chat, and both its buttons do what they say. Open CresoEdit again: the answer is complete and **Undo changes** works. Replace the program while an agent works: the notice names the chat, and **Stop and update now** changes at once. | [Agents go on](../user/agents.md#agents-go-on-while-cresoedit-is-closed) [After an update](../user/agents.md#after-an-update) [Updates](../user/updates.md#agents-that-work-during-an-update) `setting:confirm_quit_with_agents` |
| Notification of an agent | Quit, and let an agent ask: after a few seconds the system shows a notification, and a click opens the chat. | [Agents go on](../user/agents.md#agents-go-on-while-cresoedit-is-closed) `setting:notify_agent_questions` |
| Saved chats | Open a project with chats of 4.6: they are there, waiting messages are paused with **Send them**, and `agent-chats` is unchanged. Damage a file in `chats`: a notice names it. | [Where chats are saved](../user/agents.md#where-chats-are-saved) |
| Mark, archive, search | Mark a chat, archive it, find it, read it, bring it back. | [Other agent features](../user/agents.md#other-agent-features) |
| `cresocli` in a terminal | Does not use the kit. After a change to shared crates: start a chat, answer a permission, step through the modes with `Shift+Tab`, set `/effort`, pick a `/` command and an `@` file from the list, take over a suggested next message with `Tab`, read a reply with a table, switch the provider with `/provider`, start with `--delegate`, change a setting with `cresocli config` while the app is open, `/quit`. With the app open: a chat started here appears there within a second and the other way round, a question answered in one closes in the other. `/quit` while the agent works, then `cresocli --continue`. `/archive` moves the chat out of `/chats` into `/archived`, and opening it there moves it back. On Windows in Windows Terminal and in the classic console: umlauts, `@` with AltGr, an emoji, several pasted lines, `Shift+Enter`, a resized window, a closed window. | [Install](../user/cli.md#install) [Homebrew](../user/cli.md#homebrew-macos-and-linux) [Download](../user/cli.md#download) [Windows](../user/cli.md#windows) [Source](../user/cli.md#from-source) [Updates](../user/cli.md#updates) [Chat](../user/cli.md#start-a-chat) [Same chats](../user/cli.md#the-same-chats-in-the-app) [Projects](../user/cli.md#which-project-a-chat-belongs-to) [Go on](../user/cli.md#go-on-with-a-chat) [Closing](../user/cli.md#closing-the-terminal) [Keys](../user/cli.md#commands-and-keys) [Modes](../user/cli.md#modes) [Full Auto](../user/cli.md#full-auto-or---dangerously-skip-permissions) [Effort](../user/cli.md#model-and-effort) [Permissions](../user/cli.md#permissions-and-plans) [Settings](../user/cli.md#settings) [Accounts](../user/cli.md#accounts) [Providers](../user/cli.md#providers) [Delegation](../user/cli.md#delegation) [Subagents](../user/cli.md#subagents) [Old name](../user/cli.md#switch-from-creso) [Missing](../user/cli.md#still-missing) |

## Creso Pilot and routines

| Feature | How to check | Sources |
|---|---|---|
| Pilot view | Queue, running issues, results, manual tests, left behind; the menus for agent and thinking of an issue. | [Pilot](../user/git-and-github.md#creso-pilot) [Quick start](../user/creso-pilot.md#quick-start) [Requirements](../user/creso-pilot.md#requirements) [Results](../user/creso-pilot.md#results-and-manual-tests) `shortcut:open_creso_pilot` `command:creso_pilot_open` `setting:ai_workspace.pilot` |
| Play, Pause, Stop | In a test repository with one small issue; quit while it runs and look at **Left behind**. | [Controls](../user/creso-pilot.md#controls) [How an issue is worked on](../user/creso-pilot.md#how-an-issue-is-worked-on) [After a crash](../user/creso-pilot.md#after-a-crash) [Fallback](../user/creso-pilot.md#providers-and-fallback) [Troubleshooting](../user/creso-pilot.md#troubleshooting) |
| Pilot settings | The five pages, label picker, templates, save and leave with changes. | [Settings](../user/creso-pilot.md#settings) [Safety](../user/creso-pilot.md#safety) [Windows checks](../user/creso-pilot.md#windows-checks) |
| Routines | New, edit, schedule with its own rhythm, run now, pause, last chat, delete. | [Routines](../user/routines-and-tasks.md#routines) `command:routines_open` `setting:routines_enabled` |

## Speech

| Feature | How to check | Sources |
|---|---|---|
| Dictation | The bar with level and clock moves smoothly, the text lands at the caret. | [Language](../user/speech-input.md#language) [Vocabulary](../user/speech-input.md#vocabulary) [Privacy](../user/speech-input.md#privacy) `setting:speech_locale` `setting:speech_vocabulary` |
| Models | Download with progress, cancel, choose, remove. | [Whisper models](../user/speech-input.md#whisper-models) [Settings](../user/settings.md#speech) `setting:speech_model` |
| Read aloud | With reading off or the voice missing, click the speaker on a finished reply to open Speech settings. Once set up, start and stop playback; the chat has a speaker in the chat list of Agent and under All projects meanwhile. Choose another speaking voice: the next reply and the next Live call use it. | [Read replies aloud](../user/speech-input.md#read-replies-aloud) [Voice](../user/speech-input.md#voice) [In chats](../user/agents.md#listening-to-replies) `setting:read_aloud` `setting:voice` `setting:voice_speed` |

## Extensions

| Feature | How to check | Sources |
|---|---|---|
| Settings → Extensions | Installed and Discover, search across both, open the details and go back, install with the trust dialog, the **⋯** menu, turn off and on with the switch, **Open in sidebar**, remove. With updates: the number on the gear, the version arrows, and **Update all** for a language pack and an extension together. | [Finding and installing](../user/extensions.md#finding-and-installing) [Updating](../user/extensions.md#updating) [Updates](../user/updates.md#extensions) `setting:auto_check_extension_updates` |
| Joplin sidebar | Create a notebook, a sub-notebook and a note. Rename the open note, move it, cancel a trash request, then confirm and restore in Joplin. Check that nonempty notebooks stay put. | [Organizing Joplin notes](../user/extensions.md#organizing-joplin-notes) |
| Language packs | A missing language installs when a file opens and colors it at once; a removed one stays away; offline, the toast offers **Try again**. Settings → Languages: search by file type, install, remove, **Install all**. Install and remove Blood with a .blood file open and check the icon in tabs and the Explorer. | [Language packs](../user/extensions.md#language-packs) `setting:suggest_language_packs` `setting:language_prompts_dismissed` |
| Languages added through the catalog | Search for a new pack by extension, install with a matching file open, restart offline, then remove the pack. Check that edits survive and an explicit plain-text choice stays in effect. | [Language packs](../user/extensions.md#language-packs) |
| Settings of extensions | Text, number, switch, list, and secret; for one project. | [Extension settings](../user/extensions.md#extension-settings) [Settings](../user/settings.md#extensions) `setting:extension_settings` |
| Views, editors, status items | Trees, buttons, forms, canvas, and menus of an example in `crates/creso-extension-api/examples/`; hide a status item. | [Status bar items, views, and editors](../user/extensions.md#status-bar-items-views-and-editors) `setting:extension_status_hidden` |
| MCP servers of extensions | Turn one on and use it in a new chat. | [MCP servers](../user/extensions.md#mcp-servers-from-extensions) |
| Building one | `scripts/check-extension-template.py` passes and the template runs. | [Building your own](../user/extensions.md#building-your-own) |

## Settings

| Feature | How to check | Sources |
|---|---|---|
| Settings window | Search over all pages, one page of the results, **Modified** with reset, keys only, at 200 % zoom. | `shortcut:open_settings` `command:settings_open` |
| Every page | Open each: Editor, Appearance, Files & Folders, Keyboard Shortcuts, Git & GitHub, Agents, Remote, Application. Each switch, choice, number, and text field takes effect at once and is there after a restart. | [Editor](../user/settings.md#editor) [Appearance](../user/settings.md#appearance) [Files](../user/settings.md#files--folders) [Shortcuts](../user/settings.md#keyboard-shortcuts) [Git](../user/settings.md#git--github) [Agents](../user/settings.md#agents) [Models](../user/settings.md#models-and-agents) [Remote](../user/settings.md#remote) [Application](../user/settings.md#application) |
| Shortcuts | Change, add, remove, reset, record; a conflict is named; the Emacs preset and a custom Super shortcut on Linux. The default keys of every table work. | [Default shortcuts](../user/keyboard-shortcuts.md#default-shortcuts) [Navigation](../user/keyboard-shortcuts.md#navigation) [Files & Tabs](../user/keyboard-shortcuts.md#files--tabs) [Editor](../user/keyboard-shortcuts.md#editor) [View & Panels](../user/keyboard-shortcuts.md#view--panels) [Emacs](../user/keyboard-shortcuts.md#emacs-keymap-preset) `setting:keybindings` `setting:extra_keybindings` `setting:keymap_preset` |
| Workspace profiles | Save, use, update, and remove one; panels, theme, font, and keys follow. | [Workspace Profiles](../user/settings.md#workspace-profiles) |
| `config.toml` | Edit it by hand while the app runs; a wrong value and a broken file are reported; both copy buttons. | [The config file](../user/settings.md#the-config-file) `setting:schema_version` `setting:log_level` |
| Keep awake | The setting changes, and the system lists or drops the request. | [Keep computer awake](../user/settings.md#keep-computer-awake) `setting:keep_awake` |

## SSH projects

| Feature | How to check | Sources |
|---|---|---|
| Connect | The dialog with hosts of the SSH config, password and host key questions, the folder. | [Connecting](../user/ssh-projects.md#connecting) [Requirements](../user/ssh-projects.md#requirements) [Windows](../user/ssh-projects.md#on-windows) `shortcut:connect_ssh_host` `command:remote_connect_to_ssh_host` `menu:connect_to_ssh_host` |
| Work in it | Edit, save, search, Git, terminal, and a chat run on the host. | [What runs where](../user/ssh-projects.md#what-runs-where) |
| Lost connection | Stop the connection: the status bar turns red, tabs keep their text, a click connects again. | [Connection status](../user/ssh-projects.md#connection-status) `command:remote_reconnect` `command:remote_disconnect` |
| Changes on the host | The offer of the helper, and a file changed there. | [Watching](../user/ssh-projects.md#watching-for-outside-changes) `command:remote_install_watch_helper` `setting:remote_helper_declined` |

## Remote Companion

The phone app does not use the kit. Check their settings page and that a chat follows.

| Feature | How to check | Sources |
|---|---|---|
| Page for browsers | Open the address of the Companion in a browser: a page links to the phone app and to the download. | [Remote Companion](../user/remote-companion.md) |
| Settings page | Turn on, pair with the QR code, list and revoke devices, add projects, the network fields. | [Turning it on](../user/remote-companion.md#turning-it-on) [Pairing](../user/remote-companion.md#pairing-a-device) [Network options](../user/remote-companion.md#network-options) [Away from home](../user/remote-companion.md#using-it-away-from-home) [Firewall](../user/remote-companion.md#linux-firewall) [Several windows](../user/remote-companion.md#several-cresoedit-windows) [Security](../user/remote-companion.md#security) `setting:remote.enabled` `setting:remote.bind_mode` `setting:remote.port` `setting:remote.public_url` `setting:remote.allow_approvals` `setting:remote.pinned_projects` |
| Connect my devices | New profile: **Automatically connect my devices** is checked below **Enable Remote Companion**, in the setup and under **Settings → Remote**. Uncheck it in one, restart: unchecked in both. With a `config.toml` without the key it is unchecked. Two computers with it on, a phone, and a tablet: scan the first and the second with the phone, then the first with the tablet. All projects shows the other computer on both, the tablet has both. Revoke one: it is gone from **Paired devices** and **All projects** on both computers and does not come back, until both are scanned again. With Smart Connect on, the same works for computers in different networks. | [Connect all](../user/remote-companion.md#connect-all-your-devices) `setting:remote.connect_devices` |
| Smart Connect | Turn it on, pair with the invitation from another network, and watch the label next to the computer change between **Relay** and a straight way. **Use only the relay** keeps it on the relay. With a device that was paired before, a line names it until it is scanned again. **How It Works** opens the guide for a relay of your own, which replaces the built-in one. Turn it off: the connection ends. | [Smart Connect](../user/remote-companion.md#smart-connect-beta) [What a relay is](../user/own-relay.md#what-a-relay-is) [Own relay](../user/own-relay.md#set-it-up) [Needs](../user/own-relay.md#what-you-need) [Change it](../user/own-relay.md#update-change-or-remove-it) `setting:remote.smart_connect` `setting:remote.smart_connect_relay` |
| `cresocli remote` | Does not use the kit. In a dark and a light terminal: scan the QR code with a phone, then in a small one (text only). The phone opens a chat of the terminal, answers a question, and starts a chat. Close the terminal: the phone stays connected (on Windows only while the command runs). With the app open: **Settings → Remote** follows, and a device revoked in one is gone in the other. `cresocli remote off`: the port is closed. | [Terminal](../user/cli.md#your-phone-without-the-app) |
| Without the editor | With the setting on, quit: the phone stays connected, routines and Live are gone, and the Pilot tab says that it needs CresoEdit, until it is open again. | [While closed](../user/remote-companion.md#while-cresoedit-is-closed) `setting:remote.stay_reachable` |
| Fold computer projects | Connect a computer and fold each list independently. Check counts, status and menu in two windows. Search for a hidden project, clear the search and restart. Disconnect the last computer and check that local projects reappear. | [Projects](../user/remote-companion.md#open-projects-of-another-computer) |
| Connect another computer | Two CresoEdit with their own profiles: under All projects of one, connect to the other with a wrong and then the right code. Its section shows name, state, and projects. Rename, pair again, and remove it; revoke it on the other side: the window says so at once. | [Connect](../user/remote-companion.md#connect-to-a-computer) [Chats there](../user/agents.md#chats-on-another-computer) |
| Project of another computer | Open one: chat in full size, no files, the computer in title and status bar. It opens in the same window; the local project comes back with its tabs, split view, and terminal. Close every other window and restart: All projects leads to a local one. Send a message and an image, answer an approval on either side, run a routine. Cut the connection during an answer: what was typed stays, and the rest of the answer comes when it is back. A click on a file and Ctrl+T say where the files are. | [Overview](../user/remote-companion.md#open-projects-of-another-computer) [Work there](../user/remote-companion.md#work-with-a-project) [Exceptions](../user/remote-companion.md#what-works-only-on-the-other-computer) |
| Follow a chat | Send from the phone app: the desktop shows it, and the other way round. An approval answered there closes here. | [From the phone](../user/remote-companion.md#what-you-can-do-from-the-phone) [Awake](../user/remote-companion.md#keeping-the-computer-awake) |
| Share to the phone app | Only after changes to the phone app: on Android and the iPhone, share a text and several images from other apps to an existing and to a new chat. | [Share](../user/remote-companion.md#share-from-other-apps-on-the-phone) |
| Chat search of the phone app | Only after changes to the phone app or `creso-remote`: search for a word of an archived chat, open the result at its message, and go back to the list. | [Search](../user/remote-companion.md#search-chats-on-the-phone) |
| Notifications of the phone app | Only after changes to the phone app, `creso-remote`, or `push/`: pair a phone, tap **Turn On** when the app asks (it asks once for each computer), close the app, and let an agent ask. The notification opens the chat, the lock screen shows no names, and answering on the computer and opening the app takes it away. With the app open there is none. | [Notifications](../user/remote-companion.md#notifications-on-the-phone) |
| Dictation of the phone app | Only after changes to the phone app, `creso-remote`, or the speech crates: dictate a message, stop into the field and stop and send. The text is there, and the answer is read aloud, without the notes before it. Turn off the Wi-Fi before stopping: the recording stays and works later. A recording goes on after five minutes and ends at ten. Without a model the app says what to do. | [Dictate](../user/remote-companion.md#dictate-messages-on-the-phone) |
| Phone app and Live | Only after changes to `creso-remote` or `creso-live`. Rename a chat on the phone: the desktop shows the title. Reject a plan with a reason: the chat shows it and the agent answers it. Let an agent propose a setting and confirm it on the phone: the dialog closes and the setting changes. Send a message with a skill (`/`) and a file (`@`) from the phone: the desktop shows both. Tap Live in a chat, talk, hang up, and type on. The desktop shows all of it in the same chat. Interrupt during work and check that the agent goes on until you tap Stop Work. Lock the phone during a call: the lock screen shows the state and the time, and Hang Up ends the call there. | [Phone app](../user/remote-companion.md#phone-app-for-android-and-iphone) [Testers](../user/remote-companion.md#get-the-android-app-as-a-tester) [Use it](../user/remote-companion.md#use-the-phone-app) [Live](../user/remote-companion.md#talk-to-your-agents-live) [Read aloud](../user/remote-companion.md#read-replies-aloud-on-the-phone) |

## Updates and install

| Feature | How to check | Sources |
|---|---|---|
| Check for updates | Each state in **Settings → Application**, the toast, download, restart. | [Update status](../user/updates.md#update-status) [macOS](../user/updates.md#macos) [Linux](../user/updates.md#linux) [Windows](../user/updates.md#windows) `setting:auto_check_updates` `menu:check_for_updates` |
| What's Changed | The dialog after an update scrolls, its links open. After skipped versions (write an older one into `last-launched-release`), it has all of them, the oldest first. | [Release notes](../user/updates.md#release-notes) |
| Packages | Each package starts on a clean system. | [Install](../user/getting-started.md#install) |

## Parts of the kit we use

Every view, control, function, and type of `creso-kit-base` and `creso-kit-component` that our code names, and
where (`crate/module`, without tests). Written by `python3 -I scripts/check-features.py --update` from
the sources; do not edit it by hand.

- `WindowExt::open_dialog` is the method `open_dialog` of the trait `WindowExt`. The script finds
  methods by their name only, so a module that imports the trait and calls a method of the same name
  on something else is listed, too.
- The engine (`creso-kit-engine`: elements such as `div` and `list`, windows, events) is not in the table.

<!-- generated kit parts: begin -->
| Module | Part | Used in |
|---|---|---|
| `base` | `ColorPickerState` | creso-ui/color_preview, creso-ui/modals |
| `base` | `ElementExt` | creso-ui-git/git_panel, creso-ui-terminal/terminal_panel, creso-ui/split_view, creso-ui/workspace |
| `base` | `ElementExt::keep_text_selection` | creso-ui-git/git_panel |
| `base` | `ElementExt::on_prepaint` | creso-ui-terminal/terminal_panel, creso-ui/split_view, creso-ui/workspace |
| `base` | `HslaSliders` | creso-ui/color_preview |
| `base` | `Root` | creso-ui/ui_scale |
| `base` | `RootPlugin` | creso-ui/ui_scale |
| `base` | `TextSelection` | creso-ui-shared/window_chrome |
| `base::actions` | `Cancel` | creso-ui/overview |
| `base::input` | `AddCursorAbove` | creso-ui-shared/actions, creso-ui/menu |
| `base::input` | `AddCursorBelow` | creso-ui-shared/actions, creso-ui/menu |
| `base::input` | `CompletionInsertHandler` | creso-ui/snippets |
| `base::input` | `CompletionInsertion` | creso-ui/language_tools, creso-ui/snippets |
| `base::input` | `Copy` | creso-ui-shared/actions |
| `base::input` | `Cut` | creso-ui-shared/actions |
| `base::input` | `DeleteToEndOfLine` | creso-ui-shared/actions |
| `base::input` | `FoldRange` | creso-ui/fold_targets, creso-ui/sticky_scroll |
| `base::input` | `InlineHint` | creso-ui/language_tools |
| `base::input` | `InlineHintProvider` | creso-ui/language_tools |
| `base::input` | `InlineHintSide` | creso-ui/language_tools |
| `base::input` | `MoveDown` | creso-ui-shared/actions |
| `base::input` | `MoveEnd` | creso-ui-shared/actions |
| `base::input` | `MoveHome` | creso-ui-shared/actions |
| `base::input` | `MoveLeft` | creso-ui-shared/actions |
| `base::input` | `MovePageDown` | creso-ui-shared/actions |
| `base::input` | `MovePageUp` | creso-ui-shared/actions |
| `base::input` | `MoveRight` | creso-ui-shared/actions |
| `base::input` | `MoveToEnd` | creso-ui-shared/actions |
| `base::input` | `MoveToNextWord` | creso-ui-shared/actions |
| `base::input` | `MoveToPreviousWord` | creso-ui-shared/actions |
| `base::input` | `MoveToStart` | creso-ui-shared/actions |
| `base::input` | `MoveUp` | creso-ui-shared/actions |
| `base::input` | `Rope` | creso-ui/file_find |
| `base::input` | `RopeExt` | creso-ui/file_find |
| `base::input` | `RopeExt::line_start_offset` | creso-ui/file_find |
| `base::input` | `RopeExt::offset_to_point` | creso-ui/file_find |
| `base::input` | `RopeExt::slice_line` | creso-ui/file_find |
| `base::input` | `SearchQueryMatcher` | creso-ui/file_find |
| `base::input` | `SearchQueryMatcher::find_ranges` | creso-ui/file_find |
| `base::input` | `SelectAll` | creso-ui-shared/actions |
| `base::input` | `StickyLine` | creso-ui/sticky_scroll |
| `base::input` | `StickyScroll` | creso-ui/sticky_scroll, creso-ui/workspace |
| `base::input` | `StickyScrollKey` | creso-ui/sticky_scroll |
| `base::input` | `StickyScrollProvider` | creso-ui/sticky_scroll |
| `base::input` | `StickyScrollQuery` | creso-ui/sticky_scroll |
| `base::input` | `VisibleStyleProvider` | creso-ui/bracket_colors, creso-ui/workspace |
| `base::input` | `pointer_modifiers` | creso-ui/editor_urls |
| `base::text` | `CodeBlock` | creso-ui-shared/selectable_markdown |
| `base::text` | `MAX_SYNC_FULL_REPLACE_BYTES` | creso-ui-chat/conversation |
| `base::text` | `MeasuredBlocks` | creso-ui-chat/conversation |
| `component` | `ActiveTheme` | creso-ui-chat/api_key, creso-ui-chat/archive, creso-ui-chat/archive_clear, creso-ui-chat/archive_preview, creso-ui-chat/chat_search, creso-ui-chat/conversation, creso-ui-chat/dictation_waveform, creso-ui-chat/dock, creso-ui-chat/file_picker, creso-ui-chat/fullscreen_rail, creso-ui-chat/navigation, creso-ui-chat/notices, creso-ui-chat/option_picker, creso-ui-chat/session_tab, creso-ui-chat/settings_view, creso-ui-chat/skills, creso-ui-chat/stage, creso-ui-chat/tab_strip, creso-ui-chat/view, creso-ui-extensions/extension_dialogs, creso-ui-extensions/extension_panel, creso-ui-extensions/form, creso-ui-git/git_panel, creso-ui-git/github_actions, creso-ui-git/pull_requests, creso-ui-pilot/away, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui-shared/confirm_dialog, creso-ui-shared/count_badge, creso-ui-shared/drag, creso-ui-shared/file_icon_view, creso-ui-shared/selectable_markdown, creso-ui-shared/toast_card, creso-ui-shared/view_helpers, creso-ui-shared/window_chrome, creso-ui-terminal/terminal_panel, creso-ui/agent_setup, creso-ui/breadcrumbs, creso-ui/bug_report, creso-ui/color_preview, creso-ui/editor_urls, creso-ui/environments, creso-ui/extension_settings, creso-ui/file_find, creso-ui/formatter_install, creso-ui/git_blame, creso-ui/import_chats, creso-ui/inline_edit, creso-ui/install_prompt, creso-ui/language_tools, creso-ui/local_history, creso-ui/minimap, creso-ui/modals, creso-ui/onboarding, creso-ui/overview, creso-ui/preview_toolbar, creso-ui/project_rename, creso-ui/quick_open_query, creso-ui/remote_bridge, creso-ui/search_panel, creso-ui/settings_modal, creso-ui/sidebar, creso-ui/split_view, creso-ui/ssh_remote, creso-ui/symbol_navigation, creso-ui/tasks, creso-ui/theme_picker, creso-ui/todo_explorer, creso-ui/updater, creso-ui/workspace, creso-ui/workspace_profiles |
| `component` | `ActiveTheme::theme` | creso-ui-chat/api_key, creso-ui-chat/archive, creso-ui-chat/archive_clear, creso-ui-chat/archive_preview, creso-ui-chat/chat_search, creso-ui-chat/conversation, creso-ui-chat/dictation_waveform, creso-ui-chat/dock, creso-ui-chat/file_picker, creso-ui-chat/fullscreen_rail, creso-ui-chat/navigation, creso-ui-chat/notices, creso-ui-chat/option_picker, creso-ui-chat/session_tab, creso-ui-chat/settings_view, creso-ui-chat/skills, creso-ui-chat/stage, creso-ui-chat/tab_strip, creso-ui-chat/view, creso-ui-extensions/extension_dialogs, creso-ui-extensions/extension_panel, creso-ui-extensions/form, creso-ui-git/git_panel, creso-ui-git/github_actions, creso-ui-git/pull_requests, creso-ui-pilot/away, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui-shared/confirm_dialog, creso-ui-shared/count_badge, creso-ui-shared/drag, creso-ui-shared/file_icon_view, creso-ui-shared/selectable_markdown, creso-ui-shared/toast_card, creso-ui-shared/view_helpers, creso-ui-shared/window_chrome, creso-ui-terminal/terminal_panel, creso-ui/agent_setup, creso-ui/breadcrumbs, creso-ui/bug_report, creso-ui/color_preview, creso-ui/editor_urls, creso-ui/environments, creso-ui/extension_settings, creso-ui/file_find, creso-ui/formatter_install, creso-ui/git_blame, creso-ui/import_chats, creso-ui/inline_edit, creso-ui/install_prompt, creso-ui/language_tools, creso-ui/local_history, creso-ui/minimap, creso-ui/modals, creso-ui/onboarding, creso-ui/overview, creso-ui/preview_toolbar, creso-ui/project_rename, creso-ui/quick_open_query, creso-ui/remote_bridge, creso-ui/search_panel, creso-ui/settings_modal, creso-ui/sidebar, creso-ui/split_view, creso-ui/ssh_remote, creso-ui/symbol_navigation, creso-ui/tasks, creso-ui/theme_picker, creso-ui/todo_explorer, creso-ui/updater, creso-ui/workspace, creso-ui/workspace_profiles |
| `component` | `Colorize` | creso-ui/remote_bridge |
| `component` | `Colorize::to_hex` | creso-ui/remote_bridge |
| `component` | `Disableable` | creso-ui-chat/api_key, creso-ui-chat/archive, creso-ui-chat/archive_preview, creso-ui-chat/conversation, creso-ui-chat/navigation, creso-ui-chat/settings_view, creso-ui-chat/tab_strip, creso-ui-git/git_panel, creso-ui-git/github_actions, creso-ui-git/pull_requests, creso-ui-pilot/away, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui-shared/file_find, creso-ui/agent_setup, creso-ui/bug_report, creso-ui/file_find, creso-ui/formatter_install, creso-ui/import_chats, creso-ui/local_history, creso-ui/modals, creso-ui/onboarding, creso-ui/overview, creso-ui/project_rename, creso-ui/search_panel, creso-ui/settings_modal, creso-ui/tasks, creso-ui/workspace |
| `component` | `Disableable::disabled` | creso-ui-chat/api_key, creso-ui-chat/archive, creso-ui-chat/archive_preview, creso-ui-chat/conversation, creso-ui-chat/navigation, creso-ui-chat/settings_view, creso-ui-chat/tab_strip, creso-ui-git/git_panel, creso-ui-git/github_actions, creso-ui-git/pull_requests, creso-ui-pilot/away, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui-shared/file_find, creso-ui/agent_setup, creso-ui/bug_report, creso-ui/file_find, creso-ui/formatter_install, creso-ui/import_chats, creso-ui/local_history, creso-ui/modals, creso-ui/onboarding, creso-ui/overview, creso-ui/project_rename, creso-ui/search_panel, creso-ui/settings_modal, creso-ui/tasks, creso-ui/workspace |
| `component` | `GlobalState` | creso-ui-shared/window_chrome |
| `component` | `Icon` | creso-ui-chat/api_key, creso-ui-chat/archive_clear, creso-ui-chat/archive_preview, creso-ui-chat/conversation, creso-ui-chat/dock, creso-ui-chat/file_picker, creso-ui-chat/fullscreen_rail, creso-ui-chat/navigation, creso-ui-chat/next_chat, creso-ui-chat/notices, creso-ui-chat/option_picker, creso-ui-chat/session_tab, creso-ui-chat/settings_view, creso-ui-chat/stage, creso-ui-chat/tab_strip, creso-ui-chat/view, creso-ui-extensions/extension_panel, creso-ui-git/github_actions, creso-ui-git/pull_requests, creso-ui-pilot/away, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui-shared/documentation, creso-ui-shared/file_icon_view, creso-ui-shared/selectable_markdown, creso-ui-shared/view_helpers, creso-ui-shared/window_chrome, creso-ui-terminal/terminal_panel, creso-ui/modals, creso-ui/onboarding, creso-ui/overview, creso-ui/search_panel, creso-ui/settings_modal, creso-ui/sidebar, creso-ui/workspace |
| `component` | `IconName` | creso-ui-chat/conversation, creso-ui-shared/file_icon_view, creso-ui-shared/icon_pack_registry, creso-ui-shared/window_chrome, creso-ui-terminal/terminal_panel, creso-ui/file_find, creso-ui/inline_edit, creso-ui/modals, creso-ui/overview, creso-ui/search_panel, creso-ui/workspace |
| `component` | `InteractiveElementExt` | creso-ui/split_view |
| `component` | `InteractiveElementExt::lock_scroll_axis` | creso-ui/split_view |
| `component` | `RopeExt` | creso-ui/workspace |
| `component` | `RopeExt::offset_to_position` | creso-ui/workspace |
| `component` | `Selectable` | creso-ui-chat/conversation, creso-ui-chat/navigation, creso-ui-git/github_actions, creso-ui-pilot/routines, creso-ui-shared/file_find, creso-ui/file_find, creso-ui/search_panel, creso-ui/settings_modal, creso-ui/sidebar, creso-ui/split_view, creso-ui/workspace |
| `component` | `Selectable::selected` | creso-ui-chat/conversation, creso-ui-chat/navigation, creso-ui-git/github_actions, creso-ui-pilot/routines, creso-ui-shared/file_find, creso-ui/file_find, creso-ui/search_panel, creso-ui/settings_modal, creso-ui/sidebar, creso-ui/split_view, creso-ui/workspace |
| `component` | `Sizable` | creso-ui-chat/account_login, creso-ui-chat/api_key, creso-ui-chat/archive, creso-ui-chat/archive_clear, creso-ui-chat/archive_preview, creso-ui-chat/chat_search, creso-ui-chat/conversation, creso-ui-chat/dictation_waveform, creso-ui-chat/dock, creso-ui-chat/file_picker, creso-ui-chat/fullscreen_rail, creso-ui-chat/navigation, creso-ui-chat/next_chat, creso-ui-chat/notices, creso-ui-chat/option_picker, creso-ui-chat/session_tab, creso-ui-chat/settings_view, creso-ui-chat/stage, creso-ui-chat/tab_strip, creso-ui-chat/targets, creso-ui-chat/view, creso-ui-extensions/extension_dialogs, creso-ui-extensions/extension_panel, creso-ui-extensions/form, creso-ui-git/gh_setup, creso-ui-git/git_panel, creso-ui-git/github_actions, creso-ui-git/pull_requests, creso-ui-pilot/away, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui-shared/documentation, creso-ui-shared/file_find, creso-ui-shared/selectable_markdown, creso-ui-shared/view_helpers, creso-ui-shared/window_chrome, creso-ui-terminal/terminal_panel, creso-ui/color_preview, creso-ui/environments, creso-ui/extension_settings, creso-ui/file_find, creso-ui/formatter_install, creso-ui/import_chats, creso-ui/inline_edit, creso-ui/install_prompt, creso-ui/language_tools, creso-ui/local_history, creso-ui/modals, creso-ui/onboarding, creso-ui/overview, creso-ui/preview_toolbar, creso-ui/project_rename, creso-ui/search_panel, creso-ui/settings_modal, creso-ui/sidebar, creso-ui/split_view, creso-ui/ssh_remote, creso-ui/tasks, creso-ui/updater, creso-ui/workspace, creso-ui/workspace_profiles |
| `component` | `Sizable::small` | creso-ui-chat/account_login, creso-ui-chat/api_key, creso-ui-chat/chat_search, creso-ui-chat/conversation, creso-ui-chat/dictation_waveform, creso-ui-chat/settings_view, creso-ui-extensions/extension_dialogs, creso-ui-extensions/extension_panel, creso-ui-git/gh_setup, creso-ui-git/git_panel, creso-ui-git/github_actions, creso-ui-git/pull_requests, creso-ui-pilot/away, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui-shared/file_find, creso-ui-shared/view_helpers, creso-ui-shared/window_chrome, creso-ui/color_preview, creso-ui/environments, creso-ui/extension_settings, creso-ui/file_find, creso-ui/formatter_install, creso-ui/import_chats, creso-ui/inline_edit, creso-ui/language_tools, creso-ui/local_history, creso-ui/modals, creso-ui/onboarding, creso-ui/overview, creso-ui/project_rename, creso-ui/settings_modal, creso-ui/sidebar, creso-ui/ssh_remote, creso-ui/tasks, creso-ui/workspace, creso-ui/workspace_profiles |
| `component` | `Sizable::xsmall` | creso-ui-chat/api_key, creso-ui-chat/archive, creso-ui-chat/archive_clear, creso-ui-chat/archive_preview, creso-ui-chat/conversation, creso-ui-chat/dock, creso-ui-chat/file_picker, creso-ui-chat/fullscreen_rail, creso-ui-chat/navigation, creso-ui-chat/next_chat, creso-ui-chat/notices, creso-ui-chat/option_picker, creso-ui-chat/session_tab, creso-ui-chat/settings_view, creso-ui-chat/stage, creso-ui-chat/tab_strip, creso-ui-chat/targets, creso-ui-chat/view, creso-ui-extensions/extension_panel, creso-ui-extensions/form, creso-ui-git/git_panel, creso-ui-git/github_actions, creso-ui-git/pull_requests, creso-ui-pilot/away, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui-shared/documentation, creso-ui-shared/file_find, creso-ui-shared/selectable_markdown, creso-ui-terminal/terminal_panel, creso-ui/environments, creso-ui/extension_settings, creso-ui/file_find, creso-ui/inline_edit, creso-ui/install_prompt, creso-ui/local_history, creso-ui/modals, creso-ui/onboarding, creso-ui/overview, creso-ui/preview_toolbar, creso-ui/search_panel, creso-ui/settings_modal, creso-ui/sidebar, creso-ui/split_view, creso-ui/ssh_remote, creso-ui/tasks, creso-ui/updater, creso-ui/workspace |
| `component` | `Theme` | creso-ui-chat/conversation, creso-ui-chat/fullscreen_rail, creso-ui/language_tools, creso-ui/minimap, creso-ui/remote_bridge, creso-ui/theme, creso-ui/workspace |
| `component` | `ThemeColor` | creso-ui/remote_bridge |
| `component` | `ThemeConfig` | creso-ui/remote_bridge, creso-ui/theme |
| `component` | `ThemeConfigColors` | creso-ui/theme |
| `component` | `ThemeRegistry` | creso-ui/theme |
| `component` | `ThemeSet` | creso-ui/theme |
| `component` | `ThemeStyled` | creso-ui-chat/conversation |
| `component` | `ThemeStyled::popover_style` | creso-ui-chat/conversation |
| `component` | `TitleBar` | creso-ui-shared/window_chrome |
| `component` | `WindowExt` | creso-ui-chat/archive_clear, creso-ui-chat/conversation, creso-ui-chat/view, creso-ui-shared/confirm_dialog, creso-ui/agent_setup, creso-ui/bug_report, creso-ui/overview, creso-ui/updater, creso-ui/workspace |
| `component` | `WindowExt::active_dialog_id` | creso-ui/agent_setup |
| `component` | `WindowExt::close_dialog` | creso-ui-chat/archive_clear, creso-ui-shared/confirm_dialog, creso-ui/agent_setup, creso-ui/overview, creso-ui/updater, creso-ui/workspace |
| `component` | `WindowExt::close_dialog_by_id` | creso-ui/agent_setup |
| `component` | `WindowExt::has_active_dialog` | creso-ui-chat/archive_clear, creso-ui/bug_report, creso-ui/overview |
| `component` | `WindowExt::open_dialog` | creso-ui-chat/archive_clear, creso-ui-chat/conversation, creso-ui-chat/view, creso-ui-shared/confirm_dialog, creso-ui/agent_setup, creso-ui/bug_report, creso-ui/overview, creso-ui/updater, creso-ui/workspace |
| `component` | `h_flex` | creso-ui/settings_modal |
| `component` | `set_locale` | creso-ui/interface_language |
| `component` | `try_parse_color` | creso-ui/theme |
| `component` | `v_flex` | creso-ui-shared/confirm_dialog, creso-ui/agent_setup, creso-ui/settings_modal |
| `component::button` | `Button` | creso-ui-chat/account_login, creso-ui-chat/api_key, creso-ui-chat/archive, creso-ui-chat/archive_clear, creso-ui-chat/archive_preview, creso-ui-chat/conversation, creso-ui-chat/dock, creso-ui-chat/fullscreen_rail, creso-ui-chat/navigation, creso-ui-chat/next_chat, creso-ui-chat/notices, creso-ui-chat/session_tab, creso-ui-chat/settings_view, creso-ui-chat/tab_strip, creso-ui-chat/targets, creso-ui-chat/view, creso-ui-extensions/extension_dialogs, creso-ui-extensions/extension_panel, creso-ui-extensions/form, creso-ui-git/gh_setup, creso-ui-git/git_panel, creso-ui-git/github_actions, creso-ui-git/pull_requests, creso-ui-pilot/away, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui-shared/confirm_dialog, creso-ui-shared/documentation, creso-ui-shared/file_find, creso-ui-shared/selectable_markdown, creso-ui/agent_setup, creso-ui/bug_report, creso-ui/color_preview, creso-ui/environments, creso-ui/extension_settings, creso-ui/file_find, creso-ui/formatter_install, creso-ui/import_chats, creso-ui/inline_edit, creso-ui/install_prompt, creso-ui/language_tools, creso-ui/local_history, creso-ui/modals, creso-ui/onboarding, creso-ui/overview, creso-ui/preview_toolbar, creso-ui/project_rename, creso-ui/search_panel, creso-ui/settings_modal, creso-ui/sidebar, creso-ui/split_view, creso-ui/ssh_remote, creso-ui/tasks, creso-ui/updater, creso-ui/workspace, creso-ui/workspace_profiles |
| `component::button` | `ButtonVariants` | creso-ui-chat/api_key, creso-ui-chat/archive, creso-ui-chat/archive_clear, creso-ui-chat/archive_preview, creso-ui-chat/conversation, creso-ui-chat/dock, creso-ui-chat/fullscreen_rail, creso-ui-chat/navigation, creso-ui-chat/next_chat, creso-ui-chat/notices, creso-ui-chat/session_tab, creso-ui-chat/tab_strip, creso-ui-chat/targets, creso-ui-chat/view, creso-ui-extensions/extension_dialogs, creso-ui-extensions/extension_panel, creso-ui-extensions/form, creso-ui-git/gh_setup, creso-ui-git/git_panel, creso-ui-git/github_actions, creso-ui-git/pull_requests, creso-ui-pilot/away, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui-shared/confirm_dialog, creso-ui-shared/documentation, creso-ui-shared/file_find, creso-ui-shared/selectable_markdown, creso-ui/agent_setup, creso-ui/bug_report, creso-ui/color_preview, creso-ui/environments, creso-ui/extension_settings, creso-ui/file_find, creso-ui/formatter_install, creso-ui/import_chats, creso-ui/inline_edit, creso-ui/install_prompt, creso-ui/language_tools, creso-ui/local_history, creso-ui/modals, creso-ui/onboarding, creso-ui/overview, creso-ui/preview_toolbar, creso-ui/project_rename, creso-ui/search_panel, creso-ui/settings_modal, creso-ui/sidebar, creso-ui/split_view, creso-ui/ssh_remote, creso-ui/tasks, creso-ui/updater, creso-ui/workspace, creso-ui/workspace_profiles |
| `component::button` | `ButtonVariants::danger` | creso-ui-chat/api_key, creso-ui-chat/archive_clear, creso-ui-pilot/away, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui-shared/confirm_dialog, creso-ui/local_history, creso-ui/overview, creso-ui/settings_modal, creso-ui/workspace, creso-ui/workspace_profiles |
| `component::button` | `ButtonVariants::ghost` | creso-ui-chat/archive, creso-ui-chat/archive_clear, creso-ui-chat/archive_preview, creso-ui-chat/conversation, creso-ui-chat/dock, creso-ui-chat/fullscreen_rail, creso-ui-chat/navigation, creso-ui-chat/next_chat, creso-ui-chat/notices, creso-ui-chat/session_tab, creso-ui-chat/tab_strip, creso-ui-chat/targets, creso-ui-chat/view, creso-ui-extensions/extension_dialogs, creso-ui-extensions/extension_panel, creso-ui-extensions/form, creso-ui-git/gh_setup, creso-ui-git/git_panel, creso-ui-git/github_actions, creso-ui-git/pull_requests, creso-ui-pilot/away, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui-shared/documentation, creso-ui-shared/file_find, creso-ui-shared/selectable_markdown, creso-ui/color_preview, creso-ui/environments, creso-ui/extension_settings, creso-ui/file_find, creso-ui/formatter_install, creso-ui/import_chats, creso-ui/inline_edit, creso-ui/install_prompt, creso-ui/language_tools, creso-ui/local_history, creso-ui/modals, creso-ui/onboarding, creso-ui/overview, creso-ui/preview_toolbar, creso-ui/project_rename, creso-ui/search_panel, creso-ui/settings_modal, creso-ui/sidebar, creso-ui/split_view, creso-ui/ssh_remote, creso-ui/tasks, creso-ui/workspace, creso-ui/workspace_profiles |
| `component::button` | `ButtonVariants::link` | creso-ui/formatter_install, creso-ui/workspace |
| `component::button` | `ButtonVariants::primary` | creso-ui-chat/archive_preview, creso-ui-chat/conversation, creso-ui-extensions/extension_dialogs, creso-ui-extensions/extension_panel, creso-ui-extensions/form, creso-ui-git/gh_setup, creso-ui-git/git_panel, creso-ui-git/github_actions, creso-ui-git/pull_requests, creso-ui-pilot/away, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui-shared/confirm_dialog, creso-ui/agent_setup, creso-ui/bug_report, creso-ui/color_preview, creso-ui/environments, creso-ui/extension_settings, creso-ui/formatter_install, creso-ui/import_chats, creso-ui/inline_edit, creso-ui/language_tools, creso-ui/local_history, creso-ui/modals, creso-ui/onboarding, creso-ui/overview, creso-ui/project_rename, creso-ui/settings_modal, creso-ui/ssh_remote, creso-ui/tasks, creso-ui/updater, creso-ui/workspace, creso-ui/workspace_profiles |
| `component::button` | `ButtonVariants::secondary` | creso-ui-chat/api_key, creso-ui-chat/targets, creso-ui-git/git_panel, creso-ui/local_history, creso-ui/modals, creso-ui/overview, creso-ui/workspace |
| `component::button` | `ButtonVariants::text` | creso-ui-chat/api_key, creso-ui-chat/archive_preview, creso-ui-chat/conversation, creso-ui-chat/dock, creso-ui-chat/targets, creso-ui-pilot/away, creso-ui-pilot/pilot, creso-ui/color_preview, creso-ui/file_find, creso-ui/import_chats, creso-ui/local_history, creso-ui/settings_modal, creso-ui/ssh_remote, creso-ui/workspace |
| `component::checkbox` | `Checkbox` | creso-ui-extensions/form, creso-ui/agent_setup, creso-ui/formatter_install, creso-ui/import_chats, creso-ui/onboarding |
| `component::dialog` | `Dialog` | creso-ui-shared/confirm_dialog |
| `component::dialog` | `DialogFooter` | creso-ui-chat/archive_clear, creso-ui-shared/confirm_dialog, creso-ui/overview, creso-ui/updater, creso-ui/workspace |
| `component::diff` | `Diff` | creso-ui-git/git_panel, creso-ui/local_history |
| `component::diff` | `DiffFile` | creso-ui-chat/host, creso-ui-chat/targets, creso-ui/local_history, creso-ui/workspace |
| `component::diff` | `DiffLineRange` | creso-ui-git/git_panel, creso-ui/git_panel, creso-ui/workspace |
| `component::diff` | `DiffMode` | creso-ui-git/git_panel, creso-ui/local_history, creso-ui/workspace |
| `component::diff` | `DiffSide` | creso-ui/workspace |
| `component::diff` | `DiffState` | creso-ui-git/git_panel, creso-ui/local_history, creso-ui/workspace |
| `component::highlighter` | `GrammarConfig` | creso-ui/language_addons |
| `component::highlighter` | `LanguageRegistry` | creso-ui/language_addons |
| `component::input` | `BufferPoint` | creso-ui/file_find, creso-ui/minimap, creso-ui/workspace |
| `component::input` | `CodeActionProvider` | creso-ui/language_tools |
| `component::input` | `CodeActionProvider::id` | creso-ui/language_tools |
| `component::input` | `CompletionProvider` | creso-ui/completion |
| `component::input` | `Copy` | creso-ui/menu, creso-ui/split_view, creso-ui/workspace |
| `component::input` | `Cut` | creso-ui/menu, creso-ui/split_view, creso-ui/workspace |
| `component::input` | `DefinitionProvider` | creso-ui/symbol_navigation |
| `component::input` | `DefinitionProvider::immediate_definition` | creso-ui/symbol_navigation |
| `component::input` | `DisplayPoint` | creso-ui/minimap |
| `component::input` | `Editor` | creso-ui/split_view, creso-ui/workspace |
| `component::input` | `EditorState` | creso-ui-chat/host, creso-ui/chat_host, creso-ui/color_preview, creso-ui/editor_urls, creso-ui/file_find, creso-ui/git_blame, creso-ui/inline_edit, creso-ui/language_tools, creso-ui/minimap, creso-ui/sidebar, creso-ui/snippets, creso-ui/split_view, creso-ui/workspace |
| `component::input` | `Enter` | creso-ui-chat/conversation, creso-ui-chat/file_picker, creso-ui/inline_edit, creso-ui/split_view, creso-ui/workspace |
| `component::input` | `Escape` | creso-ui-chat/conversation, creso-ui-chat/file_picker, creso-ui/inline_edit, creso-ui/split_view, creso-ui/workspace |
| `component::input` | `GoToDefinition` | creso-ui-shared/actions, creso-ui/workspace |
| `component::input` | `GutterColumn` | creso-ui/language_tools |
| `component::input` | `GutterDecoration` | creso-ui/language_tools, creso-ui/workspace |
| `component::input` | `GutterDecorationCollection` | creso-ui/language_tools, creso-ui/workspace |
| `component::input` | `HoverProvider` | creso-ui/symbol_navigation |
| `component::input` | `HoverProvider::hover` | creso-ui/symbol_navigation |
| `component::input` | `IndentInline` | creso-ui-chat/conversation, creso-ui-chat/file_picker, creso-ui/split_view |
| `component::input` | `InlineToken` | creso-ui-chat/inline_attachments |
| `component::input` | `InlineTokenClickEvent` | creso-ui-chat/conversation |
| `component::input` | `InlineTokenContext` | creso-ui-chat/conversation |
| `component::input` | `InlineTokenError` | creso-ui-chat/file_picker, creso-ui-chat/input |
| `component::input` | `InlineTokenSpan` | creso-ui-chat/file_picker, creso-ui-chat/input |
| `component::input` | `Input` | creso-ui-chat/account_login, creso-ui-chat/api_key, creso-ui-chat/chat_search, creso-ui-chat/conversation, creso-ui-chat/option_picker, creso-ui-chat/settings_view, creso-ui-extensions/extension_dialogs, creso-ui-extensions/extension_panel, creso-ui-extensions/form, creso-ui-git/github_actions, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui-shared/file_find, creso-ui/color_preview, creso-ui/environments, creso-ui/extension_settings, creso-ui/file_find, creso-ui/inline_edit, creso-ui/language_tools, creso-ui/modals, creso-ui/onboarding, creso-ui/overview, creso-ui/project_rename, creso-ui/search_panel, creso-ui/settings_modal, creso-ui/sidebar, creso-ui/ssh_remote, creso-ui/tasks, creso-ui/theme_picker, creso-ui/workspace, creso-ui/workspace_profiles |
| `component::input` | `InputContent` | creso-ui-chat/dictation_text, creso-ui-chat/inline_attachments, creso-ui-chat/input, creso-ui-chat/perf_support |
| `component::input` | `InputEdit` | creso-ui/bracket_colors, creso-ui/inline_edit, creso-ui/language_tools, creso-ui/snippets, creso-ui/workspace |
| `component::input` | `InputEditsEvent` | creso-ui/language_tools, creso-ui/workspace |
| `component::input` | `InputEvent` | creso-ui-chat/account_login, creso-ui-chat/api_key, creso-ui-chat/chat_search, creso-ui-chat/option_picker, creso-ui-chat/sessions, creso-ui-chat/surface, creso-ui-extensions/extension_dialogs, creso-ui-extensions/extension_panel, creso-ui-extensions/form, creso-ui-git/pull_requests, creso-ui-pilot/pilot, creso-ui-terminal/terminal_panel, creso-ui/environments, creso-ui/extension_settings, creso-ui/file_find, creso-ui/inline_edit, creso-ui/language_tools, creso-ui/modals, creso-ui/overview, creso-ui/project_rename, creso-ui/settings_modal, creso-ui/sidebar, creso-ui/ssh_remote, creso-ui/tasks, creso-ui/theme_picker, creso-ui/todo_explorer, creso-ui/workspace, creso-ui/workspace_profiles |
| `component::input` | `InputHit` | creso-ui/workspace |
| `component::input` | `InputHitArea` | creso-ui/editor_urls, creso-ui/language_tools, creso-ui/workspace |
| `component::input` | `InputState` | creso-ui-chat/account_login, creso-ui-chat/api_key, creso-ui-chat/chat_search, creso-ui-chat/conversation, creso-ui-chat/host, creso-ui-chat/input, creso-ui-chat/lib, creso-ui-chat/option_picker, creso-ui-chat/schedule, creso-ui-chat/sessions, creso-ui-chat/surface, creso-ui-extensions/extension_dialogs, creso-ui-extensions/extension_panel, creso-ui-extensions/form, creso-ui-git/github_actions, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui-shared/file_find, creso-ui-shared/localized_input, creso-ui-terminal/terminal_panel, creso-ui/chat_host, creso-ui/color_preview, creso-ui/environments, creso-ui/extension_settings, creso-ui/file_find, creso-ui/inline_edit, creso-ui/language_tools, creso-ui/modals, creso-ui/onboarding, creso-ui/overview, creso-ui/project_rename, creso-ui/search_panel, creso-ui/settings_modal, creso-ui/sidebar, creso-ui/ssh_remote, creso-ui/tasks, creso-ui/theme_picker, creso-ui/todo_explorer, creso-ui/workspace, creso-ui/workspace_profiles |
| `component::input` | `InputToken` | creso-ui-chat/conversation |
| `component::input` | `LineDecoration` | creso-ui/inline_edit, creso-ui/language_tools, creso-ui/workspace |
| `component::input` | `LineDecorationCollection` | creso-ui/inline_edit, creso-ui/language_tools, creso-ui/workspace |
| `component::input` | `LineDecorationProvider` | creso-ui/inline_edit, creso-ui/language_tools, creso-ui/workspace |
| `component::input` | `MoveDown` | creso-ui-chat/conversation, creso-ui-chat/file_picker, creso-ui-git/git_panel, creso-ui-terminal/terminal_panel, creso-ui/file_find, creso-ui/overview, creso-ui/search_panel |
| `component::input` | `MoveLeft` | creso-ui/overview |
| `component::input` | `MoveRight` | creso-ui/overview |
| `component::input` | `MoveUp` | creso-ui-chat/conversation, creso-ui-chat/file_picker, creso-ui-git/git_panel, creso-ui-terminal/terminal_panel, creso-ui/file_find, creso-ui/overview, creso-ui/search_panel |
| `component::input` | `OutdentInline` | creso-ui/split_view |
| `component::input` | `Paste` | creso-ui-chat/conversation, creso-ui-shared/actions, creso-ui/menu, creso-ui/sidebar, creso-ui/workspace |
| `component::input` | `Position` | creso-ui/file_find, creso-ui/quick_open_query, creso-ui/workspace |
| `component::input` | `RangeDecoration` | creso-ui/workspace |
| `component::input` | `RangeDecorationCollection` | creso-ui/workspace |
| `component::input` | `Redo` | creso-ui-shared/actions, creso-ui/menu, creso-ui/sidebar, creso-ui/split_view, creso-ui/workspace |
| `component::input` | `Rope` | creso-ui-chat/file_mention, creso-ui/color_preview, creso-ui/completion, creso-ui/editor_urls, creso-ui/file_find, creso-ui/inline_edit, creso-ui/language_tools, creso-ui/snippets, creso-ui/symbol_navigation |
| `component::input` | `RopeExt` | creso-ui/breadcrumbs, creso-ui/completion, creso-ui/creso_mcp, creso-ui/editor_urls, creso-ui/file_find, creso-ui/git_blame, creso-ui/inline_edit, creso-ui/language_tools, creso-ui/minimap, creso-ui/sidebar, creso-ui/snippets, creso-ui/symbol_navigation, creso-ui/workspace |
| `component::input` | `RopeExt::char_at` | creso-ui/inline_edit |
| `component::input` | `RopeExt::line_end_offset` | creso-ui/editor_urls, creso-ui/git_blame, creso-ui/inline_edit, creso-ui/language_tools, creso-ui/workspace |
| `component::input` | `RopeExt::line_start_offset` | creso-ui/completion, creso-ui/editor_urls, creso-ui/git_blame, creso-ui/inline_edit, creso-ui/language_tools, creso-ui/minimap, creso-ui/snippets |
| `component::input` | `RopeExt::lines_len` | creso-ui/language_tools, creso-ui/minimap, creso-ui/workspace |
| `component::input` | `RopeExt::offset_to_offset_utf16` | creso-ui/inline_edit, creso-ui/workspace |
| `component::input` | `RopeExt::offset_to_point` | creso-ui/breadcrumbs, creso-ui/completion, creso-ui/editor_urls, creso-ui/file_find, creso-ui/git_blame, creso-ui/inline_edit, creso-ui/language_tools, creso-ui/minimap, creso-ui/sidebar, creso-ui/snippets, creso-ui/workspace |
| `component::input` | `RopeExt::offset_to_position` | creso-ui/creso_mcp, creso-ui/language_tools, creso-ui/symbol_navigation, creso-ui/workspace |
| `component::input` | `RopeExt::position_to_offset` | creso-ui/file_find, creso-ui/workspace |
| `component::input` | `RopeExt::replace` | creso-ui/language_tools, creso-ui/minimap, creso-ui/symbol_navigation, creso-ui/workspace |
| `component::input` | `RopeExt::slice_line` | creso-ui/minimap |
| `component::input` | `RopeExt::word_at` | creso-ui/language_tools |
| `component::input` | `RopeExt::word_range` | creso-ui/language_tools |
| `component::input` | `Search` | creso-ui-shared/actions, creso-ui/menu, creso-ui/split_view, creso-ui/workspace |
| `component::input` | `SelectAll` | creso-ui/menu, creso-ui/workspace |
| `component::input` | `SelectToEndOfLine` | creso-ui-shared/actions |
| `component::input` | `SelectToNextWordEnd` | creso-ui-shared/actions |
| `component::input` | `SelectToPreviousWordStart` | creso-ui-shared/actions |
| `component::input` | `SelectToStartOfLine` | creso-ui-shared/actions |
| `component::input` | `ShowCompletions` | creso-ui-shared/actions |
| `component::input` | `ShowDocumentHandler` | creso-ui/symbol_navigation |
| `component::input` | `Spacer` | creso-ui/workspace |
| `component::input` | `SpacerProvider` | creso-ui/workspace |
| `component::input` | `TabSize` | creso-ui/workspace |
| `component::input` | `TextDecoration` | creso-ui/editor_urls, creso-ui/language_tools |
| `component::input` | `TextDecorationCollection` | creso-ui/language_tools, creso-ui/workspace |
| `component::input` | `Textarea` | creso-ui-chat/conversation, creso-ui-extensions/form, creso-ui-git/git_panel, creso-ui-git/pull_requests, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui/bug_report, creso-ui/settings_modal, creso-ui/workspace |
| `component::input` | `TextareaState` | creso-ui-chat/conversation, creso-ui-chat/dictation_text, creso-ui-chat/file_picker, creso-ui-chat/input, creso-ui-chat/lib, creso-ui-chat/prompt_suggestion, creso-ui-chat/rewind, creso-ui-chat/skills, creso-ui-extensions/form, creso-ui-git/git_panel, creso-ui-git/pull_requests, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui-shared/localized_input, creso-ui/bug_report, creso-ui/settings_modal, creso-ui/workspace |
| `component::input` | `ToggleCodeActions` | creso-ui/workspace |
| `component::input` | `Undo` | creso-ui-shared/actions, creso-ui/menu, creso-ui/sidebar, creso-ui/split_view, creso-ui/workspace |
| `component::input` | `default_context_menu` | creso-ui/workspace |
| `component::menu` | `DropdownMenu` | creso-ui-chat/conversation, creso-ui-git/git_panel, creso-ui-git/pull_requests, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui/modals, creso-ui/overview, creso-ui/settings_modal, creso-ui/split_view, creso-ui/workspace, creso-ui/workspace_profiles |
| `component::menu` | `DropdownMenu::dropdown_menu` | creso-ui-chat/conversation, creso-ui-git/git_panel, creso-ui-git/pull_requests, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui/modals, creso-ui/overview, creso-ui/settings_modal, creso-ui/split_view, creso-ui/workspace_profiles |
| `component::menu` | `DropdownMenu::dropdown_menu_with_anchor` | creso-ui-git/git_panel, creso-ui/workspace |
| `component::menu` | `PopupMenu` | creso-ui-agents/live_menu, creso-ui-chat/api_key_choice, creso-ui-chat/conversation, creso-ui-git/git_panel, creso-ui-pilot/pilot, creso-ui/overview, creso-ui/settings_modal |
| `component::menu` | `PopupMenuItem` | creso-ui-agents/live_menu, creso-ui-chat/api_key_choice, creso-ui-chat/conversation, creso-ui-git/git_panel, creso-ui-git/pull_requests, creso-ui-pilot/pilot, creso-ui/modals, creso-ui/overview, creso-ui/settings_modal, creso-ui/split_view, creso-ui/workspace, creso-ui/workspace_profiles |
| `component::native_menu` | `NativeMenu` | creso-ui-chat/sessions, creso-ui-terminal/terminal_panel, creso-ui/environments, creso-ui/language_tools, creso-ui/menu, creso-ui/workspace |
| `component::popover` | `Popover` | creso-ui-chat/conversation, creso-ui-pilot/pilot |
| `component::scroll` | `ScrollableElement` | creso-ui/workspace |
| `component::scroll` | `ScrollableElement::overflow_y_scrollbar` | creso-ui/workspace |
| `component::scroll` | `ScrollableMask` | creso-ui/split_view |
| `component::slider` | `Slider` | creso-ui/color_preview |
| `component::speech` | `AudioFormat` | creso-ui-chat/whisper_recognizer |
| `component::speech` | `RecognitionSession` | creso-ui-chat/whisper_recognizer |
| `component::speech` | `RecognitionSession::finish` | creso-ui-chat/whisper_recognizer |
| `component::speech` | `SpeechError` | creso-ui-chat/whisper_recognizer |
| `component::speech` | `SpeechEvent` | creso-ui-chat/speech |
| `component::speech` | `SpeechRecognizer` | creso-ui-chat/whisper_recognizer |
| `component::speech` | `SpeechSink` | creso-ui-chat/whisper_recognizer |
| `component::speech` | `SpeechState` | creso-ui-chat/conversation, creso-ui-chat/dictation_waveform, creso-ui-chat/lib, creso-ui-chat/speech, creso-ui-chat/surface |
| `component::speech` | `SpeechStatus` | creso-ui-chat/conversation, creso-ui-chat/dictation_waveform |
| `component::speech` | `SpeechWaveform` | creso-ui-chat/dictation_waveform |
| `component::spinner` | `Spinner` | creso-ui/inline_edit, creso-ui/updater, creso-ui/workspace |
| `component::switch` | `Switch` | creso-ui-chat/api_key, creso-ui-chat/settings_view, creso-ui-pilot/pilot, creso-ui-pilot/routines, creso-ui/environments, creso-ui/settings_modal, creso-ui/workspace |
| `component::text` | `TextView` | creso-ui-chat/selectable_markdown, creso-ui-chat/settings_view, creso-ui-git/pull_requests, creso-ui-shared/selectable_markdown, creso-ui/updater, creso-ui/workspace |
| `component::text` | `TextViewState` | creso-ui-chat/conversation, creso-ui-chat/perf_support, creso-ui-chat/selectable_markdown, creso-ui-shared/selectable_markdown, creso-ui/workspace |
| `component::tooltip` | `Tooltip` | creso-ui-chat/archive, creso-ui-chat/conversation, creso-ui-chat/session_tab, creso-ui-git/git_panel, creso-ui-shared/window_chrome, creso-ui/editor_urls, creso-ui/environments, creso-ui/language_tools, creso-ui/overview, creso-ui/settings_modal, creso-ui/workspace |
<!-- generated kit parts: end -->
