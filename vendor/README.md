# Patched upstream crates

Crates in this directory replace their crates.io release through `[patch.crates-io]` in the root
`Cargo.toml`. They are excluded from the workspace, so workspace lints, the file-size ratchet, and
the anti-shortcut audit do not apply to them. Keep every change minimal, marked with a
`CresoEdit patch` comment, and listed here, so the crate can be re-synced with (or upstreamed to)
a newer release.

When re-vendoring, copy the release's files without `Cargo.lock`, `.cargo-ok`,
`.cargo_vcs_info.json` and `Cargo.toml.orig`. `Cargo.toml.orig` is the manifest before `cargo
package` normalized it; Cargo never reads it and it would not carry our manifest changes, so it
is not kept.

Delete a vendored crate only when **every** row of its table below is either in the new release
or no longer used by CresoEdit. A patch that only exists here (marked *local only* or *not
proposed upstream*) has to be re-applied, not dropped.

## `espeak-rs` 0.2.0 (`thewh1teagle/piper-rs`, MIT)

Safe bindings to espeak-ng, which phonemizes text for the Piper read-aloud voices
(`crates/creso-speech/src/piper/phonemize.rs`). Files that differ from the published crate:

| File | Change |
|---|---|
| `src/lib.rs` (`init_with_data_dir`) | New: initializes espeak-ng with an explicit data directory (the folder that holds `espeak-ng-data`), or espeak-ng's own defaults for `None`, without any lookup. CresoEdit passes the executable's folder when the data is there (`crates/creso-speech/src/piper/espeak_data.rs`). |
| `src/lib.rs` (`locate_espeak_data`) | The implicit lookup of `text_to_phonemes` no longer searches the current working directory, only `$PIPER_ESPEAKNG_DATA_DIRECTORY` and the executable's folder. |

**Why:** upstream looked for `espeak-ng-data` in the working directory before the executable's
folder. Starting CresoEdit inside a folder with such a directory (`cresoedit .` in a cloned
repository) made espeak-ng's C code parse those untrusted phoneme tables and dictionaries, and
broke read-aloud for the rest of the session (#225). Exporting `PIPER_ESPEAKNG_DATA_DIRECTORY` is
not an option: `std::env::set_var` is `unsafe` in edition 2024.

**Testing:** `crates/creso-speech/tests/espeak_working_dir.rs` phonemizes with an empty
`espeak-ng-data` folder in the working directory; it fails with the upstream lookup.

```bash
cargo test --locked -p creso-speech
```

By hand: read aloud works in the macOS bundle and the Linux packages, also when started from a
folder that contains an empty `espeak-ng-data` directory.

**Upgrading:** copy the new release over `vendor/espeak-rs` (without `Cargo.lock`, `.cargo-ok`,
`.cargo_vcs_info.json`, `Cargo.toml.orig`), commit it unmodified, then re-apply the hunks marked
`CresoEdit patch`. If the new release takes an explicit data path and no longer searches the
working directory, delete the directory, the `[patch.crates-io]` entry, the `exclude` entry and this section instead.

## `gpui-base` 0.12.0 (`longbridge/gpui-kit`, Apache-2.0)

Files that differ from the published crate:

| File | Change |
|---|---|
| `src/input/editor/display_map/cell_index.rs` (new) | Per-line column ↔ byte ↔ x index, per-font verified monospace cell widths, and `glyphs_on_grid` (a shaped window must sit exactly on the cell grid). |
| `src/input/base/long_lines.rs` (new) | Per-editor cache of cell indexes for long visible lines (reused across frames and edits by content, capped at 8 MB of line text), the shaped-window calculation, and `check_window`: a window shaped with bold, italic, or fallback faces that leave the cell grid sends its line back to full shaping. |
| `src/input/editor/display_map/inline_line.rs` | `InputLine::windowed`: a row whose visible window is shaped while the rest stays measured on the cell grid (`InlineFragment::cells`). |
| `src/input/base/element.rs` | `layout_lines` shapes long monospace lines only around the visible x range; prepaint relayouts in the same frame when caret-follow scrolls past the window; the longest line is measured from its cell index instead of being shaped. |
| `src/input/editor/display_map/text_wrapper.rs` | Whitespace indicators of a windowed row only cover its shaped window. |
| `src/input/base/state.rs` | `long_lines` cache field, `EditorState::default_rope` (O(1) shared initial text), and integration tests for line windowing, modifier-hover and modifier-click navigation. |
| `src/input/mod.rs`, `src/input/editor/display_map/mod.rs` | Module registration. |
| `src/input/editor/lsp/hover.rs`, `src/input/editor/lsp/overlay.rs` | Let hover providers opt into a host-managed tooltip for short mouse hints, and show hovers they know at once (`immediate_hover`, links) without the mouse delay. |
| `src/input/editor/indent_guides.rs` (new), `src/input/editor/indent.rs`, `src/input/base/mode.rs`, `src/input/base/element.rs` | Indent guides: GPUI-free row layout (whitespace-only and `\r` lines bridge a block, guides cover wrapped rows), the active guide of the block at the cursor painted stronger, the Explorer's guide color (`border.opacity(0.65)`), an optional guide width (`indent_guide_size` / `set_indent_guide_size`, falls back to the tab size), and `indent_guides_enabled`. |
| `src/input/editor/lsp/definitions.rs`, `src/input/editor/mod.rs` | Resolve immediate links at the mouse click offset and let providers show compact tooltips on modifier-hover. |
| `src/input/editor/visible_styles.rs` (new), `src/input/base/kind.rs`, `src/input/editor/mod.rs`, `src/input/base/element.rs` | `VisibleStyleProvider`: application text styles asked during layout for the visible lines only (also without a highlighter), composed over syntax and semantic styles. Used for bracket pair colors. Test: `visible_style_provider_is_asked_for_the_visible_lines_only`. |
| `src/input/base/state.rs` (`syntax_styles`) | Read-only access to the highlighter's style runs for a byte range, so the minimap beside the editor can color its rows by syntax. |
| `src/input/base/sticky_scroll.rs` (new) | Sticky scroll: `EditorState::set_sticky_scroll` takes a provider that picks the pinned lines from the rows at the top of the viewport; the editor shapes them with the highlighter's styles, paints them over the text with line numbers and a separator, and moves the caret to a pinned line when it is clicked. `sticky_line_at` tells the host which pinned line a position is on (Go Back records a click there). Does nothing without a provider. |
| `src/input/base/element.rs`, `src/input/base/state.rs`, `src/input/mod.rs` | Sticky scroll hooks: layout in prepaint (above the text's hitbox), paint after the text, click handling at the start of `on_mouse_down`, module registration and exports. |
| `src/input/editor/display_map/display_map.rs` | `DisplayMap::fold_candidates_version`, so caches can tell when the fold candidates changed (sticky scroll). |
| `src/input/mod.rs`, `src/input/editor/lsp/mod.rs`, `src/input/editor/lsp/overlay.rs` | `Lsp::completion_insert_handler`: the host can expand an accepted completion item itself (text plus selections, one undo step), used for snippets. `CompletionInsertion::range` replaces another range than the completed word (completions from extensions with their own replace range); invalid ranges fall back. Tests: `completion_insert_handler_expands_in_one_undo_step`, `completion_insert_handler_replaces_its_own_range`. |
| `src/input/editor/indent.rs` | `indent_tab_size()`: public getter for the editor's indent settings. |
| `src/input/editor/lsp/pointer_modifiers.rs` (new), `src/input/editor/lsp/{hover.rs,definitions.rs,mod.rs}`, `src/input/mod.rs`, `Cargo.toml` (`NSEvent` feature), `src/input/base/state.rs` (test) | `pointer_modifiers`: while the window is inactive, modifier-hover and modifier-click read the current keyboard state from AppKit (`+[NSEvent modifierFlags]`) instead of the mouse event, whose flags lack the held Cmd key once another app (the browser opened by a Cmd-click) is active. Unchanged for active windows and on other platforms. Tests: `pointer_modifiers::tests`, `modifier_hover_follows_links_while_the_window_is_inactive`. |
| `src/input/editor/search.rs`, `src/input/mod.rs` | `SearchQueryMatcher`: a host matcher that finds the search matches instead of the built-in literal search (`set_search_query_with_matcher`; `set_search_query` keeps it), and `replace_all_search_matches_with` for a replacement per match. Find in File uses them for regex and whole-word search with `$1` replacements; highlights and the minimap read the same matches. Test: `a_host_matcher_replaces_the_literal_search_until_removed`. |
| `src/input/base/surround.rs` (new), `src/input/base/state.rs`, `src/input/base/mode.rs`, `src/input/mod.rs` | Surround selection: with `surround_selection` / `set_surround_selection` on (off by default), typing the opener of a closing pair from the language config with a non-empty selection wraps every selection in the pair and keeps it selected inside; empty cursors in the same keystroke get the usual automatic closing. One undo step. Silent replacements, IME composition, and explicit ranges other than the selection never wrap. `auto_close_target` is split so `auto_close_pair_at` checks the pairing rules at any offset. Tests: `state::tests::surround_selection`. |
| `src/input/editor/display_map/text_wrapper/char_widths.rs` | `is_fast_char` also takes arrows, math operators, key symbols (`⌘ ⌥ ⌃ ⏎`), and box drawing and geometric shapes (without the characters drawn as emoji by default). A soft-wrapped line with one of them was measured prefix by prefix through the shaper at every new wrap width: resizing a panel next to a Markdown changelog spent nearly all its frame time in CoreText. Each character is still measured and each line checked against the shaper once, so breaks do not move. Test: `lines_with_arrows_and_key_symbols_are_summed`. `CharWidths` reads the ASCII advance from the table entry for 256 characters (`ASCII_ADVANCE_CHARS`) instead of the last one: cosmic-text's drift inside the 4096-character run made it 6e-5 too wide, so on Linux every line with a non-ASCII character missed the line check and was shaped prefix by prefix. Test: `the_ascii_advance_ignores_a_table_that_drifts_at_its_end`. |
| `src/input/editor/display_map/text_wrapper/monospace.rs` | `MonospaceWidths::detect` compares table and shaped widths up to the shaper's rounding (`same_width`: one `f32::EPSILON` of the width per character, at least 16) instead of bit for bit, for the glyph starts of the printable line as well as the line widths. JetBrains Mono's line widths in CoreText are a few `f32` steps off the glyph positions of the long run (783.3596 against 783.36005), and cosmic-text (Linux) runs ahead inside one very long word (2.1px after 4096 characters of DejaVu Sans Mono), so those fonts, and every monospace font on Linux, were rejected and every long soft-wrapped line was shaped prefix by prefix at every new wrap width. Kerning, ligatures, and snapped grids still differ by far more on the short samples and are rejected. Tests: `line_widths_that_differ_only_by_f32_rounding_are_accepted`, `a_run_that_drifts_inside_one_long_word_is_accepted`, `line_widths_that_differ_by_more_than_f32_rounding_are_rejected`. |
| `src/input/base/state.rs` (`is_gutter_hit`, `on_mouse_down`, `handle_right_click_menu`), `src/input/base/element.rs` (test) | A right-click on the gutter keeps the selection and asks for no definition hover; the menu still learns the row from `context_menu_hit()`. Before, it moved the caret to the start of the row, so Copy Path with Line in CresoEdit's gutter menu lost the selection. Tests: `a_right_click_on_the_gutter_tells_the_menu_its_row`, and in CresoEdit `vendor_patch_tests::gutter_menu`. *Not proposed upstream.* |
| `src/input/base/state.rs` (`apply_edits`, `undo_edit`, `redo_edit`) | Public entry points to `replace_text_in_ranges` and history replay, so the CSV table view edits, undoes, and redoes the text of an editor that is not on screen (its own grid has the focus). Test: `apply_edits_is_one_undo_step_and_replays_without_focus`. *Not proposed upstream.* |
| `src/input/editor/inline_hints.rs` (new), `src/input/editor/inline_hints/tests.rs` (new), `src/input/editor/display_map/hinted_line.rs` (new), `src/input/editor/display_map/{inline_line.rs,mod.rs,text_wrapper.rs}`, `src/input/base/{element.rs,kind.rs}`, `src/input/editor/mod.rs`, `src/input/mod.rs` | Inline hints: `EditorState::set_inline_hint_provider` takes an `InlineHintProvider` that is asked during layout, once per run of contiguous visible lines, for `InlineHint`s (display-only text at a buffer byte offset, `After` or `Before` the text there, with a color, an optional rounded background and an app id). A row with hints keeps its one `ShapedLine`, shaped from the buffer text alone, so tab stops (which `expand_tabs` measures from the start of the shaped line), ligatures and kerning are unchanged; `InputLine`'s new `Hinted` content adds the widths of the hints before an index to every x (`x_for_index`, `closest_index_for_x`, `index_for_x`, `width`), so carets, selections, decorations and clicks follow, and paints the text once per run of bytes between hints, shifted and clipped with `with_content_mask`, so no glyph, underline or background reaches into a hint. Shaping the runs separately was rejected because it restarts tab stops and breaks shaping across the hint. A click inside a hint resolves to its offset; `inline_hint_at` hit-tests the last layout's hint boxes. Whitespace indicators use the character's own cell (`InputLine::char_x_range`). Without a provider, or with no hint on a row, the row is laid out as before. Hints are not drawn in single-line inputs, the placeholder, token lines, windowed long lines or unshaped rows; soft wrap ignores them. Tests: `inline_hints::tests`. *Not proposed upstream.* |
| `src/text/state.rs` | `TextViewState::is_parsing` (a full replacement over the synchronous limit waits for its background parse) and a public `MAX_SYNC_FULL_REPLACE_BYTES`, so the agent chat timeline keeps a long answer's height provisional until its Markdown is parsed. Test: `is_parsing_covers_only_pending_large_replacements`. |

**Why:** without soft wrap, every visible line was shaped in full every frame, and painting walked
every glyph. In a SQL dump with 6–69 KB lines that is ~400,000 glyphs per frame for ~200 visible
columns per row. The window now shapes ~512 columns per line regardless of line length. Lines
with tabs, wide, combining, or right-to-left characters, proportional fonts, soft wrap, and lines
under 2 KB keep the original full-shaping path.

**Testing:** run the crate's own suite against the shared target directory:

```bash
CARGO_TARGET_DIR="$PWD/target" cargo test --manifest-path vendor/gpui-base/Cargo.toml --features test-support --lib
```

**History:** patched 0.11.0 (`152a88d` → `cfcfb08`), re-applied to 0.12.0. The 0.12 re-apply
needed hand-resolving only the import, relayout, module and state-field hunks.

**Upstream:** the windowing change was merged as
[longbridge/gpui-kit#4348](https://github.com/longbridge/gpui-kit/pull/4348) on 2026-12-09
(without `default_rope`, including the cell-grid check `28d3d36`, which is applied here too).
Once a release contains it, the windowing hunks can go.

Other patches merged upstream on 2026-12-09 (after `v0.13.0`, so not in a release yet):

- `indent_tab_size()`: [longbridge/gpui-kit#4473](https://github.com/longbridge/gpui-kit/pull/4473)
  (the name may still change before the release).
  `syntax_styles` was taken out of that PR after review (upstream prefers no resolved-style
  API) and stays local.
- `TextViewState::is_parsing`: [longbridge/gpui-kit#4474](https://github.com/longbridge/gpui-kit/pull/4474).
  Upstream keeps `MAX_SYNC_FULL_REPLACE_BYTES` private, so making it `pub` stays local.
- Indent guides through blank and wrapped lines:
  [longbridge/gpui-kit#4485](https://github.com/longbridge/gpui-kit/pull/4485).
- Active indent guide of the block at the cursor:
  [longbridge/gpui-kit#4488](https://github.com/longbridge/gpui-kit/pull/4488). Upstream paints
  it with its own colors; our guide color (`border.opacity(0.65)`) and `indent_guide_size`
  stay local for now.
- `pointer_modifiers` (modifier-hover and modifier-click while the window is inactive, macOS):
  [longbridge/gpui-kit#4489](https://github.com/longbridge/gpui-kit/pull/4489).

Merged upstream on 2026-12-10 (also not in a release yet):

- Monospace detection up to `f32` rounding (`monospace.rs`):
  [longbridge/gpui-kit#4572](https://github.com/longbridge/gpui-kit/pull/4572).
- Arrows, key symbols and box drawing in `is_fast_char` (`char_widths.rs`):
  [longbridge/gpui-kit#4573](https://github.com/longbridge/gpui-kit/pull/4573).

Local only for now (2026-12-10), a follow-up to those two for cosmic-text on Linux:

- `same_width` allowing one `f32` step per character, also for the printable line's glyph
  starts (`monospace.rs`), and the ASCII advance read from `ASCII_ADVANCE_CHARS`
  (`char_widths.rs`).

## `gpui-fast` 0.1.20 (`longbridge/gpui-fast`, Apache-2.0)

GPUI with the retained (`gpui-fast`) renderer. Files that differ from the published crate:

| File | Change |
|---|---|
| `src/elements/div.rs` (`paint_mouse_listeners`) | A press and its release no longer call `window.refresh()`. The pending press of an element with click or drag listeners is not painted, so it redraws nothing; a hover listener is told on release whether the pointer is still over it (what the refreshed frame's paint used to tell it). The pressed state (`clicked_state`) redraws only the element's own view and the retained subtrees around it (`ActiveRedraw`, the same invalidation a hover style uses), and only when the element has an `active` or `group_active` style. |
| `Cargo.toml` (`gpui_macros`, `scheduler`) | `gpui-fast-macros` and `gpui-fast-scheduler` are required as `=0.1.20` instead of `^0.1.20`. The family is released in lockstep, and these two do not depend on `gpui-fast`, so a plain `cargo update` moved them to a newer release than the vendored core (#261). |
| `src/window/prompts.rs` (`FallbackPromptRenderer`) | The title and detail of the drawn prompt (Linux confirm dialogs) wrap inside the card instead of running past its right edge (`min_w_0` on both text boxes; #286, #312). *Not proposed upstream.* |
| `src/fast/splice.rs` (`forget_states_read_only_in_gaps`) | A view drawn from the last frame around nested views that are built again no longer keeps a scroll or list state as it was before, when only those nested views read it. It takes the state as they read it in this frame. A state the view read itself, or that a nested view that is copied read, is kept as before. |

**Why:** a frame drawn after `window.refresh()` bypasses every retained view, so each press and
each release anywhere in the window rendered every view once (#155). Any element with an id
registered the pressed-state handlers, so even a click on a plain element inside one did.

The scroll state patch: a list told to scroll to an item and then notified (the Explorer
revealing the active file) is built again inside the cached view around it (the sidebar). That
view kept the scroll state from before the scroll, so the next time it was reached it was built
again in full, although nothing in it had changed. In CI this failed the render-count check
(`SidebarView` 1 instead of 0 in the scroll scenarios), depending on when the Explorer finished
loading.

**Testing:** the crate's own suite needs files from its upstream repository and does not build
here. The press patch is covered by `crates/creso-ui/src/vendor_patch_tests.rs` and the
`paging_the_chat_tabs` / `clicking_beside_the_chat_tab_arrow` render-count scenarios, the scroll
state patch by `crates/creso-ui/src/vendor_patch_tests/scroll_state.rs` and the scroll scenarios:

```bash
cargo test --locked -p creso-ui --lib vendor_patch_tests
./scripts/perf-check.sh
```

By hand: buttons show their pressed look while held; clicks, double clicks, drags (tabs, files),
text selection, menus, and tooltips work as before.

**Upstream:**

- Press patch (`div.rs`): merged as [longbridge/gpui-fast#246](https://github.com/longbridge/gpui-fast/pull/246)
  on 2026-12-10 (after `v0.1.22`, logic in `fast/press.rs`). Once a release contains it, drop
  only this row.
- Scroll state patch (`splice.rs`, `forget_states_read_only_in_gaps`): local only, not proposed
  upstream. Re-apply it on every upgrade. Dropping it does not break the build; it only shows up
  as a render-count regression (`SidebarView` 1 instead of 0 in the scroll scenarios of
  `./scripts/perf-check.sh`).
- Exact `=` pins in `Cargo.toml`: local only, needed as long as the crate is vendored.

**Upgrading:** `gpui-kit`, `gpui-base`, and `gpui-component` depend on `gpui-fast`; the vendored copy
must have exactly the version the new release asks for (`./scripts/check.sh` fails with "vendor/gpui-fast is not
used" otherwise). Copy the new release over `vendor/gpui-fast` (without `Cargo.lock`, `.cargo-ok`,
`.cargo_vcs_info.json`, `Cargo.toml.orig`), commit it unmodified, then re-apply the hunks marked
`CresoEdit patch` (both the press and the scroll state patch).
Pin the `gpui-fast-*` requirements in `Cargo.toml` to the new exact version again
(`./scripts/check.sh` fails with "the gpui-fast crates in Cargo.lock have mixed versions" when a
sibling drifts).
Delete the directory, the `[patch.crates-io]` entry, the `exclude` entry and this section only when
the new release no longer refreshes the window on presses **and** keeps a cached view's scroll and
list states the way `forget_states_read_only_in_gaps` does (the scroll scenarios of
`./scripts/perf-check.sh` pass without it). Otherwise keep the scroll state patch.

## `gpui-component` 0.12.0 (`longbridge/gpui-kit`, Apache-2.0)

Files that differ from the published crate:

| File | Change |
|---|---|
| `src/root.rs` (`press_tooltip_trigger`, `tooltip_press_listener`) | A press on an element with a managed tooltip (every `Button` with `.tooltip(…)`) records the pressed trigger without notifying `WindowState`. The listener that ends the press when the pointer leaves the trigger is always mounted and reads the pressed trigger itself, so neither the press nor its end re-renders anything. |
| `src/menu/popup_menu.rs` (`render_item`, `DISABLED_ITEM_OPACITY`) | A disabled item (with its icon and key binding) is drawn at half opacity. Before, only its text took `muted_foreground`, which equals `foreground` in many themes (Creso One Dark), so disabled items in the drawn menus (the Linux context menus) looked enabled (#299, #300). *Not proposed upstream.* |
| `src/highlighter/highlighter.rs` (`SyntaxHighlighter::update_edits`) | Stops eagerly calling `self.parser.parse("", None).unwrap()` on every edit (passes `old_tree.as_ref()` directly) and calls `self.parser.reset()` whenever a synchronous parse times out or returns `None`. Without resetting, Tree-sitter kept an outstanding parse and resumed it on the next edit against different text; for WASM grammars (`ts_wasm_store_reset_heap`), that invalidated the external scanner's heap and either panicked on `parse("", None).unwrap()` or hung. Tests: `vendor_patch_tests::highlighter_timeout`, `language_addons::tests::wasm_grammar_recovers_after_timed_out_parse`. *Not proposed upstream.* |

**Why:** the notify re-rendered every view that reads the window state (views with an editor or
an input, the Agent Dock, the editor panes) on every press of such a button (#155).

**Testing:** as for `gpui-fast` above; `vendor_patch_tests` also checks that a press keeps the
tooltip dismissed until the pointer leaves, and that a press on a button its click removed ends
when the pointer moves away.

**Upstream:** merged as [longbridge/gpui-kit#4475](https://github.com/longbridge/gpui-kit/pull/4475)
on 2026-12-09. Drop this patch with the first `gpui-kit` release that contains it.

**Upgrading:** `gpui-component`, `gpui-kit` and the vendored `gpui-base` must have the same version
(see the checklist below). Copy the new release over `vendor/gpui-component` (without the
files listed at the top), commit it unmodified, then re-apply the hunks marked `CresoEdit patch`,
or drop the patch when upstream no longer notifies on a tooltip press.

## `gpui-fast-linux` 0.1.20 (`longbridge/gpui-fast`, Apache-2.0)

The Linux platform layer of GPUI (Wayland and X11). Files that differ from the published crate:

| File | Change |
|---|---|
| `src/linux/file_list.rs` (new) | Parses the clipboard formats of copied files (`text/uri-list`, `x-special/gnome-copied-files`) into `ExternalPaths` and adds them to a clipboard item; builds the same formats from the `ExternalPaths` of a written item (`offered_mime_types`, `encode`: percent-encoded `file://` URIs, the GNOME format with the `copy` verb). Unit tests. |
| `src/linux/wayland/clipboard.rs` | `Clipboard::read` adds the copied files after the text or image (`DataOffer::read_file_list`). `Clipboard::send` answers a file list mime type with the encoded files instead of the text. |
| `src/linux/wayland/client.rs` | `write_to_clipboard` offers the file list mime types before the text ones when the item holds `ExternalPaths`. |
| `src/linux/x11/clipboard.rs` | The same for X11: `URI_LIST` / `GNOME_COPIED_FILES` atoms, `Inner::read_file_list`, and `get_any` wraps the upstream reader (now `get_text_or_image`). The file list is asked for on a connection of its own, which costs one more `TARGETS` request per read; sharing it would mean changing the upstream `read`. `Clipboard::set_text_and_files` stores the encoded files next to the text, so `TARGETS` lists them and requests for them are served. |
| `src/linux/x11/client.rs` | `write_to_clipboard` calls `set_text_and_files` instead of `set_text`. |
| `src/linux.rs` | Module registration. |
| `Cargo.toml` (`gpui`, `gpui_wgpu`) | `gpui-fast` and `gpui-fast-wgpu` are required as `=0.1.20` instead of `^0.1.20`, like the siblings in `vendor/gpui-fast` (#261). |
| `src/linux/keyboard_shortcuts_inhibit.rs` (new) | Public API, re-exported from the crate root: `set_enabled` (the application's switch, a thread-local flag) and `support` (`Available` / `Unsupported` / `NotWayland`). |
| `src/linux/wayland/shortcuts_inhibit_state.rs` (new) | Pure rules for when to request and release inhibitors (requested when a surface gains focus while enabled and supported; released when the feature is turned off or the surface is destroyed, not on focus loss, so GNOME's permission prompt is not cancelled), with unit tests. |
| `src/linux/wayland/shortcuts_inhibit.rs` (new) | Wayland glue for `zwp_keyboard_shortcuts_inhibit_manager_v1`: requests inhibitors for focused surfaces and destroys them; registers the live connection so `set_enabled` applies on the next idle turn of the event loop. |
| `src/linux/wayland/client.rs` | Binds the inhibit manager, keeps a `ShortcutsInhibitor` in the client state, registers the connection in `attach`, and tells it about keyboard `Enter`/`Leave`. |
| `src/linux/wayland/window.rs` | `WaylandWindow::drop` releases the window's inhibitor before destroying its `wl_surface`. |
| `src/linux/wayland.rs`, `src/linux.rs`, `src/gpui_linux.rs` | Module registration and the `keyboard_shortcuts_inhibit` export. |
| `src/linux/external_activation.rs` (new) | Public API, re-exported from the crate root: `set_pending` hands the next activation the `XDG_ACTIVATION_TOKEN` / `DESKTOP_STARTUP_ID` of another process (a thread-local, used once). Parses the time from a startup id. Unit tests. |
| `src/linux/wayland/window.rs` (`activate`), `src/linux/wayland/client.rs` (`consume_startup_activation_token`) | `activate` passes a pending external token to `xdg_activation_v1.activate` instead of requesting a new token; a new toplevel without a startup token of its own uses a pending one. |
| `src/linux/x11/window.rs` (`activate`) | `_NET_ACTIVE_WINDOW` carries the time from a pending startup id instead of `CurrentTime`. |
| `src/linux.rs`, `src/gpui_linux.rs` | Module registration and the `external_activation` export. |

**Why (clipboard):** upstream reads only text and images from the clipboard. A file manager offers copied
files as a file list; under Wayland, Qt file managers (Dolphin) offer nothing else, so
`cx.read_from_clipboard()` returned `None` and files could not be pasted into the Explorer or the
agent composer. Upstream also writes only text, so files copied in the Explorer could not be
pasted in a file manager. The application cannot read or offer another clipboard format itself,
because the Wayland selection belongs to GPUI's connection. Text and image reading and writing
are unchanged for items without `ExternalPaths`; the primary selection is not touched.

**Why (keyboard shortcuts inhibit):** with the macOS shortcut style, Super stands for Cmd, and
desktops such as KDE Plasma bind many Super combinations globally, so `Super+I`, `Super+P`, … never
reach the app. The protocol request has to be made on GPUI's own Wayland connection and surfaces.
Nothing is bound to a surface while the application's switch is off. X11 is untouched.

**Testing:** the crate cannot be resolved on its own (an optional upstream dependency conflicts),
so run its tests through the workspace lockfile:

```bash
cargo test --locked -p gpui-fast-linux --lib -- file_list shortcuts_inhibit external_activation
```

`shortcuts_inhibit_state.rs` has no dependencies, so its tests also run on any OS with
`rustc --edition 2024 --test vendor/gpui-fast-linux/src/linux/wayland/shortcuts_inhibit_state.rs`.

By hand: copy files in Dolphin and in a GTK file manager and paste them into the Explorer, and
copy files in the Explorer and paste them in both file managers, under Wayland and X11
(`docs/linux-port.md`). With the macOS shortcut style and **Capture desktop shortcuts** on, under
KDE Plasma (Wayland): `Super+I`, `Super+P`, `Super+L` reach CresoEdit, and clicking another window
gives them back to the desktop.

**Why (external activation):** a file opened from the file manager starts a second `cresoedit`
that hands its launch to the running instance over the instance socket. The launcher's token is
in the second process's environment, but only the running instance has windows, and upstream
reads the token only from its own environment at start. Without it, GNOME Shell keeps the window
behind ("CresoEdit is ready"). Nothing changes while no token is pending (#266).

**Upstream:** the clipboard part belongs in Zed's GPUI (gpui-fast only takes retained-mode
changes) and is open there: [zed-industries/zed#66625](https://github.com/zed-industries/zed/pull/66625)
(reading copied files) and [zed-industries/zed#53825](https://github.com/zed-industries/zed/pull/53825)
(writing them). The keyboard shortcuts inhibit and the external activation are not proposed upstream.

**Upgrading:** `gpui-kit` pulls `gpui-fast-linux` through `gpui-fast`; the vendored copy must have
exactly the version the new release asks for (`./scripts/check.sh` fails with "vendor/gpui-fast-linux
is not used" otherwise). Copy the new release over `vendor/gpui-fast-linux` (without `Cargo.lock`,
`.cargo-ok`, `.cargo_vcs_info.json`, `Cargo.toml.orig`), commit it unmodified, then re-apply the
files above. Pin its `gpui-fast-*` requirements to the new exact version again. The clipboard,
keyboard shortcuts inhibit and external activation patches are independent: when the new release reads `text/uri-list` from the clipboard itself,
drop only the clipboard rows. The keyboard shortcuts inhibit and the external activation are not
proposed upstream and must be re-applied. Delete the directory, the `[patch.crates-io]` entry,
the `exclude` entry and this section only when every row of the table is in the release or no
longer used.

## Upgrading `gpui-kit` / `gpui-base` (checklist)

1. **Check which patches are still needed.** Go through every row of the `gpui-base` table
   above, not only the line windowing (#4348): a row can go when the target release contains it
   (see **Upstream**) or CresoEdit no longer uses it. Delete `vendor/gpui-base`, the
   `[patch.crates-io]` entry and the `exclude` line in the root `Cargo.toml`, and this section
   only when **no** row is left. Patches that are local only must be re-applied, among them:
   `default_rope` (O(1) editor from a `Rope`), `syntax_styles`, the public
   `MAX_SYNC_FULL_REPLACE_BYTES`, the indent guide color and `indent_guide_size`, the
   `same_width` / `ASCII_ADVANCE_CHARS` follow-up, and every row without an upstream PR (sticky
   scroll, surround selection, `VisibleStyleProvider`, `SearchQueryMatcher`,
   `completion_insert_handler`, the host-managed hover tooltips and immediate links).
   Removing an API patch breaks the build at its callers; removing a behavior patch (windowing,
   `char_widths.rs`, `monospace.rs`) only shows up as slower drawing, so check those against
   the release's source.
2. **Re-vendor:** copy the new release over `vendor/gpui-base` (without `Cargo.lock`,
   `.cargo-ok`, `.cargo_vcs_info.json`, `Cargo.toml.orig`) and commit that copy unmodified first,
   so the patch stays a reviewable diff. Then re-apply the files listed above
   (`git diff <pristine-commit> <patched-commit> -- vendor/gpui-base` of the previous upgrade is
   the patch; `git apply --reject` and resolving the `.rej` hunks by hand usually suffices).
3. **Bump the versions together.** `gpui-kit`, `gpui-component` and the vendored `gpui-base`
   must have the same version. Otherwise Cargo ignores the patch with only a
   `patch ... was not used` warning, and long-line scrolling silently becomes slow again.
   `./scripts/check.sh` fails in that case ("vendor/gpui-base is not used"). Re-vendor
   `vendor/gpui-component` and `vendor/gpui-fast` in the same upgrade (see their sections).
4. **Keep `ropey` identical.** `creso-core` pins `ropey = "=2.0.0-beta.1"` because documents
   share the editor's rope type (O(1) sync, one copy of the text in memory). If the new
   `gpui-base` uses another `ropey`, update the root `Cargo.toml` pin to exactly that version.
   A mismatch shows up as type errors at `Document::sync_rope` / `default_rope` callers.
   Re-check the `try_slice` bounds workaround in
   `crates/creso-ui/src/workspace/editor_sync.rs` against the new ropey.
5. **Check `InputEditsEvent`.** The editor → document sync (`editor_sync.rs`) relies on every
   `InputEvent::Change` being preceded by an `InputEditsEvent` listing the inserted ranges. If
   upstream changes that contract, the sync falls back to a full `\r` scan (slower but correct).
6. **Test:**
   - `./scripts/check.sh`
   - the vendored suite (command above), including
     `long_monospace_lines_shape_only_their_visible_window`
   - by hand: fast scrolling, `End`/`Home`, clicking, selecting and search far right in a file
     with very long lines; saving a large file and a CRLF file and diffing the result on disk.
