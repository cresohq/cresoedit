# Upstream crates

Crates in this directory replace their crates.io release through `[patch.crates-io]` in the root
`Cargo.toml`. Some carry patches of ours, the others are unchanged copies. The whole directory is
excluded from the workspace, so workspace lints, the file-size ratchet, and the anti-shortcut audit
do not apply to it; debug builds optimize it like every dependency
(`[profile.dev.package."*"]`). Keep every change minimal, marked with a `CresoEdit patch` comment,
and listed here, so the crate can be re-synced with (or upstreamed to) a newer release.

When re-vendoring, copy the release's files without `Cargo.lock`, `.cargo-ok`,
`.cargo_vcs_info.json` and `Cargo.toml.orig`. `Cargo.toml.orig` is the manifest before `cargo
package` normalized it; Cargo never reads it and it would not carry our manifest changes, so it
is not kept.

The GPUI crates stay here also without a patch, because none may come from crates.io. Drop our
changes to a crate only where the new release has them or CresoEdit no longer uses them. A patch
that only exists here (marked *local only* or *not proposed upstream*) has to be re-applied, not
dropped.

## Origin of every crate

Every GPUI crate that `Cargo.lock` names is in this directory, for all platforms; none is
downloaded. A crate that no target of CresoEdit builds (Linux on x86_64 and aarch64, macOS,
Windows, or the tests in `./scripts/check-vendor-tests.sh`) does not belong here. `./scripts/check.sh`
fails when a GPUI crate comes from crates.io again. Each was copied from its crates.io archive, whose SHA-256 is below (`https://static.crates.io/crates/<name>/<name>-<version>.crate`).
A crate with "no" under **Changed** equals its archive, apart from the four files named above. The
licence text and the copyright notice are in each crate's `LICENSE` or `LICENSE-APACHE`.

- `gpui-kit` and `gpui-kit-assets` were published without a licence text; their `LICENSE-APACHE` is
  the one of their repository at the same commit. The Lucide icons in `gpui-kit-assets` are under
  the licences in its `LICENSE-LUCIDE` (ISC, partly MIT).
- The 0.3.0 crates belong to the upstream engine `gpui`, which `gpui-fast` replaces. Only the small
  ones `gpui-fast` builds on are here.
- `zed-font-kit` and the `zed-xim` crates are Zed's forks of general libraries, not
  part of GPUI. They and `rust-i18n` still come from crates.io.

| Crate | Version | Origin | Licence | SHA-256 of the archive | Changed |
|---|---|---|---|---|---|
| `gpui-fast` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`) | Apache-2.0 | `f7124dfc2d1ac20f672de5723b8bbe9d13e25e7c099854c80f9e8f9a86324c69` | yes |
| `gpui-fast-apple` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`) | Apache-2.0 | `2b5d220867f350a7c9c2360efb2029d02e5e0db20dacd6a8581e2e839a74c63b` | yes |
| `gpui-fast-d3d11` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`) | Apache-2.0 | `aa510f3e9f7fab0440928a7e65b9e41547fc415a99ab2b195e1eb5161a9f5393` | yes |
| `gpui-fast-linux` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`) | Apache-2.0 | `6cc51a31e5e6ced7a24010af692016d99c3748c5aaa00873e6f9179dd94e24ec` | yes |
| `gpui-fast-macos` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`) | Apache-2.0 | `3e15462c66a6e085ed8456618f5f4d0d5747d436eb6ee7731dd1397af796b28d` | yes |
| `gpui-fast-macros` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`) | Apache-2.0 | `7f2827bfd92abc7d10017522ed5cc37a687fc6cad7b35692cd0d222754c0cf3c` | yes |
| `gpui-fast-platform` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`) | Apache-2.0 | `6a53b139b48bb16be453ca55c592533226a985eaa88fcfed084dc37da3be7e63` | yes |
| `gpui-fast-scheduler` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`) | Apache-2.0 | `a973a9a7b4d5636358692691f50fb5026ef2660a2882cd929687bd50d30fad08` | yes |
| `gpui-fast-wgpu` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`) | Apache-2.0 | `7df1e27a9689cb0d26b5107473baacd1210dae6ef12913b98f5f253a683731e9` | yes |
| `gpui-fast-windows` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`) | Apache-2.0 | `43c0ec15494d9264a6e012b932775a330b58fa58b16bcd85e4c615f3b3037e6e` | yes |
| `gpui-base` | 1.1.0 | `longbridge/gpui-kit`, release 1.1.0 | Apache-2.0 | `3de2f30a2c48143ede7656e7aab45684e39734f2f9eb087f4df2c71ac520c594` | yes |
| `gpui-component` | 1.1.0 | `longbridge/gpui-kit`, release 1.1.0 | Apache-2.0 | `fc086c257e6fe82d2b71bcd895ed95fe45439878b3bc4978ed1f5498188c7920` | yes |
| `gpui-kit` | 1.1.0 | `longbridge/gpui-kit`, `69b14e8f`, `crates/kit` | Apache-2.0 | `431e4389c1a6e6b03f0b0f594c23e414071e800cf7a4b0c5c9ae44de20ac2ce7` | yes, licence text added |
| `gpui-kit-assets` | 1.1.0 | `longbridge/gpui-kit`, `69b14e8f`, `crates/assets` | Apache-2.0 | `55fdd445b22974572102383c9d6ece249fb9344f78f90094412903b1aa06f984` | yes, licence text added |
| `gpui-pre-macros` | 0.3.16 | `zed-industries/zed`, `344bcda0`, `crates/gpui_macros` (snapshot published as `gpui-pre`) | Apache-2.0 | `75d0e322cf805ccb7863004917281eb636dbf56d5645a3367cf384dd4f494f7c` | yes |
| `gpui_derive_refineable` | 0.3.0 | `zed-industries/gpui`, `531fd5df`, `crates/refineable/derive_refineable` | Apache-2.0 | `f0b133cb9d3240776386a31856e5d91c719bad71decc729a76a5ff71082aa902` | yes |
| `gpui_refineable` | 0.3.0 | `zed-industries/gpui`, `531fd5df`, `crates/refineable` | Apache-2.0 | `924741e3deba138f55e8801224f068d6a9c9c5241f05b641d29e1a5589f9c40f` | yes |
| `gpui_shared_string` | 0.3.0 | `zed-industries/gpui`, `531fd5df`, `crates/gpui_shared_string` | Apache-2.0 | `4c978d41b4790e369ce7b8162a99d4a37eca58e289058caeef73f3d5fe1a2d4c` | yes |
| `gpui_sum_tree` | 0.3.0 | `zed-industries/gpui`, `531fd5df`, `crates/sum_tree` | Apache-2.0 | `5cdf681a11f7069d6824434fc2a8e58fb24b3f65e69a1ffdc74142536e70d986` | yes |
| `gpui_util` | 0.3.0 | `zed-industries/gpui`, `531fd5df`, `crates/gpui_util` | Apache-2.0 | `a095d367b36e56d5923ca5fbae008dc35a9b59d18469e00b5847a1a1ca5d90aa` | yes |
| `zbus` | 5.19.0 | `z-galaxy/zbus`, release 5.19.0 | MIT | `5db4be7c075cb421e4b7ee645541604239bd243ba7c357511f4ff3a74b555907` | yes |

## One engine, desktop only (#734)

Upstream, the kit chooses between the engines `gpui` (feature `gpui-pre`) and `gpui-fast` (feature
`gpui-fast`), and both also run in a browser, on iOS, and on Android. CresoEdit needs one engine on
three desktops, so this is cut from every GPUI crate marked "yes" under **Changed**. It is not
marked in the code and not repeated in the tables below. *Local only.*

| Where | What is gone |
|---|---|
| `gpui-kit`, `gpui-base`, `gpui-component`, `gpui-kit-assets` | The features `gpui-pre`, `gpui-fast`, and `web-threads`, and the code behind them. The dependency keys are `gpui` and `gpui_platform` (packages `gpui-fast` and `gpui-fast-platform`), so nothing renames an engine with `extern crate`. `gpui_kit::is_mobile` and `gpui_kit::GPUI_FAST`. |
| All crates | Code and dependencies for `wasm32`, iOS, Android, and OpenHarmony; `std::time` instead of `web_time`. |
| `gpui-fast` | What only a phone or a browser called: app lifecycle and memory warnings, safe areas and the visual viewport (`Window::insets`, `fully_visible_bounds`), the back gesture, the asynchronous clipboard read, native gesture recognizers, the Android fling, and `OperatingSystem::{Ios, Android}` with `PlatformTarget`. |
| `gpui-fast-wgpu` | `WgpuBackend`, the canvas format choice, and the `wgpu` features for browsers. |
| `gpui-fast-apple` | `MetalRenderer::from_layer` and the iOS targets in `build.rs`. |

Touch input stays, for Windows and Linux touch screens: taps, long presses, flings, pinches, and the
calls for an on-screen keyboard. So do the shaders named `webgl`: they serve OpenGL ES drivers
without storage buffers.

**Upgrading:** commit the new release unmodified first, as below, then cut the same parts again:

1. Remove the crates of the old engine, the web, and the phones, and their `[patch.crates-io]`
   entries. `cargo tree --target <target> -e normal,build,dev` for each target names what is built.
2. Rewrite the manifests of the four kit crates as in the table.
3. `git diff <pristine-commit> <patched-commit> -- vendor/<crate>` of the previous upgrade is the
   patch. In new code, search for `wasm`, `ios`, `android`, `ohos`, and `gpui-pre`.

## Only what CresoEdit uses (#735)

What neither CresoEdit nor a remaining part of the kit reaches is cut from every GPUI crate, on all
three systems. It is not marked in the code and not repeated in the tables below. *Local only.*

| Where | What is gone |
|---|---|
| `gpui-kit` | The examples, the remote driver for tests, the inspector, and the build features for them, for `decimal`, and for the tree-sitter grammars. |
| `gpui-component` | Charts, docks, tabs, tables, trees, forms, selects, date pickers, settings pages, sheets, notifications, alert dialogs, and every other control and option without a user; the bundled grammars (CresoEdit loads its own); the search panel of the editor; its spell check; theme colors and texts nothing shows. The derive macros, with the crate `gpui-component-macros`. |
| `gpui-base` | The unstyled controls and the motion, text view, editor, and list options without a user; the benches, with the crate `gpui_bench_metrics`. |
| `gpui-kit-assets` | Every icon nothing shows. `tests/` compares what is bundled with what the crates name. |
| `gpui-fast` and its platform crates | The action registry by name, the HTTP client (with the crate `gpui_http_client`; an image from a URL shows its fallback), credentials, the jump list, native child views and window composition, popup, floating, dialog, and layer shell windows, the video surface element of macOS, and every other function, platform call, and option without a caller. |

What stays although no code names it: accessibility, input methods, right-to-left text, touch, and
reduced motion. Popups drawn outside their window (`fast/popup_host`) use parts of the former window
composition, which is why some of their files are in `fast/composition/`.

**Before using a part that is not here,** look at the release named above: copy the control from there,
with its tests, instead of writing it again.

**Upgrading:** after the cut of #734, delete the same files again (`git diff --diff-filter=D --name-only
<pristine-commit> <patched-commit> -- vendor/<crate>` of the previous upgrade), apply the rest of that
diff, and let the compiler name what is left: `cargo check` reports private code without a caller, and
`#[deprecated]` on a public item shows who calls it. A `cfg` hides callers, so check all three systems,
the tests, and a `--release` build before deleting.

## `gpui-base` 1.1.0 (`longbridge/gpui-kit`, Apache-2.0)

Files that differ from the published crate:

| File | Change |
|---|---|
| `src/input/base/state.rs` | `EditorState::default_rope` (O(1) shared initial text), `syntax_styles` (read-only access to the highlighter's style runs for a byte range, used by the minimap), `apply_edits` / `undo_edit` / `redo_edit` (public entry points to `replace_text_in_ranges` and history replay so off-screen editors such as the CSV table view can edit, undo, and redo without focus), gutter right-click selection preservation (`is_gutter_hit`, `on_mouse_down`, `handle_right_click_menu`), surround-selection wiring, sticky-scroll click handling, and integration tests for these local patches. *Not proposed upstream.* |
| `src/input/editor/lsp/hover.rs`, `src/input/editor/lsp/overlay.rs` | Let hover providers opt into a host-managed tooltip for short mouse hints, and show hovers they know at once (`immediate_hover`, links) without the mouse delay. *Not proposed upstream.* |
| `src/input/editor/lsp/definitions.rs`, `src/input/editor/mod.rs` | Resolve immediate links at the mouse click offset and let providers show compact tooltips on modifier-hover. *Not proposed upstream.* |
| `src/input/editor/lsp/pointer_modifiers.rs`, `src/input/editor/lsp/mod.rs`, `src/input/mod.rs` | Export `pointer_modifiers` publicly (`pub fn pointer_modifiers` and re-export from `input`) so CresoEdit's URL hover/click handler (`crates/creso-ui/src/editor_urls.rs`) reads inactive-window modifiers the same way the editor does. (The macOS `+[NSEvent modifierFlags]` implementation itself is upstream in 1.0.0.) |
| `src/input/editor/indent.rs`, `src/input/base/mode.rs`, `src/input/base/element.rs` | Optional guide width (`indent_guide_size` / `set_indent_guide_size`, falls back to the tab size), `indent_guides_enabled`, and the Explorer's normal guide color (`border.opacity(0.65)`). (Core indent guides through blank/wrapped lines and the active guide are upstream in 1.0.0.) |
| `src/input/editor/visible_styles.rs` (new), `src/input/base/kind.rs`, `src/input/editor/mod.rs`, `src/input/base/element.rs` | `VisibleStyleProvider`: application text styles asked during layout for the visible lines only (also without a highlighter), composed over syntax and semantic styles. Used for bracket pair colors. Test: `visible_style_provider_is_asked_for_the_visible_lines_only`. *Not proposed upstream.* |
| `src/input/base/sticky_scroll.rs` (new), `src/input/base/element.rs`, `src/input/base/state.rs`, `src/input/mod.rs` | Sticky scroll: `EditorState::set_sticky_scroll` takes a provider that picks the pinned lines from the rows at the top of the viewport; the editor shapes them with the highlighter's styles, paints them over the text with line numbers and a separator, and moves the caret to a pinned line when it is clicked. `sticky_line_at` tells the host which pinned line a position is on (Go Back records a click there). Does nothing without a provider. *Not proposed upstream.* |
| `src/input/editor/display_map/display_map.rs` | `DisplayMap::fold_candidates_version`, so caches can tell when the fold candidates changed (sticky scroll). *Not proposed upstream.* |
| `src/input/mod.rs`, `src/input/editor/lsp/mod.rs`, `src/input/editor/lsp/overlay.rs` | `Lsp::completion_insert_handler`: the host can expand an accepted completion item itself (text plus selections, one undo step), used for snippets. `CompletionInsertion::range` replaces another range than the completed word (completions from extensions with their own replace range); invalid ranges fall back. Tests: `completion_insert_handler_expands_in_one_undo_step`, `completion_insert_handler_replaces_its_own_range`. *Not proposed upstream.* |
| `src/input/editor/search.rs`, `src/input/mod.rs` | `SearchQueryMatcher`: a host matcher that finds the search matches instead of the built-in literal search (`set_search_query_with_matcher`; `set_search_query` keeps it), and `replace_all_search_matches_with` for a replacement per match. Find in File uses them for regex and whole-word search with `$1` replacements; highlights and the minimap read the same matches. Test: `a_host_matcher_replaces_the_literal_search_until_removed`. *Not proposed upstream.* |
| `src/input/base/surround.rs` (new), `src/input/base/state.rs`, `src/input/base/mode.rs`, `src/input/mod.rs` | Surround selection: with `surround_selection` / `set_surround_selection` on (off by default), typing the opener of a closing pair from the language config with a non-empty selection wraps every selection in the pair and keeps it selected inside; empty cursors in the same keystroke get the usual automatic closing. One undo step. Silent replacements, IME composition, and explicit ranges other than the selection never wrap. `auto_close_target` is split so `auto_close_pair_at` checks the pairing rules at any offset. Tests: `state::tests::surround_selection`. *Not proposed upstream.* |
| `src/input/editor/display_map/text_wrapper/char_widths.rs`, `src/input/editor/display_map/text_wrapper/char_widths/tests.rs` | `CharWidths` reads the ASCII advance from the table entry for 256 characters (`ASCII_ADVANCE_CHARS`) instead of the last one: cosmic-text's drift inside the 4096-character run made it 6e-5 too wide, so on Linux every line with a non-ASCII character missed the line check and was shaped prefix by prefix. Test: `the_ascii_advance_ignores_a_table_that_drifts_at_its_end`. *Local follow-up to #4572/#4573.* |
| `src/input/editor/display_map/text_wrapper/monospace.rs`, `src/input/editor/display_map/text_wrapper/monospace/tests.rs` | `MonospaceWidths::detect` scales `same_width` by the character count (one `f32::EPSILON` of the width per character, at least 16) for the printable line's glyph starts as well as the line widths, because cosmic-text on Linux drifts inside one 4096-character word (2.1 px in DejaVu Sans Mono) and was rejecting every monospace font on Linux. Test: `a_run_that_drifts_inside_one_long_word_is_accepted`. *Local follow-up to #4572.* |
| `src/input/editor/inline_hints.rs` (new), `src/input/editor/inline_hints/tests.rs` (new), `src/input/editor/display_map/hinted_line.rs` (new), `src/input/editor/display_map/{inline_line.rs,mod.rs}`, `src/input/base/{element.rs,kind.rs}`, `src/input/editor/mod.rs`, `src/input/mod.rs` | Inline hints: `EditorState::set_inline_hint_provider` takes an `InlineHintProvider` that is asked during layout, once per run of contiguous visible lines, for `InlineHint`s (display-only text at a buffer byte offset, `After` or `Before` the text there, with a color, an optional rounded background and an app id). Upstream's own inlay hints of the language server are cut (#735). A row with hints keeps its single full-row `ShapedLine` (on the `from == to` path), so tab stops (measured by `expand_tabs` from line start), ligatures and kerning are unchanged; `InputLine::Hinted` shifts x coordinates by preceding hint widths (`x_for_index`, `closest_index_for_x`, `index_for_x`, `width`) and paints runs clipped with `with_content_mask`. A click inside a hint resolves to its offset; `inline_hint_at` hit-tests the last layout's hint boxes. Hinted rows keep the logical caret lookups and skip upstream's right-to-left `BidiCaretMap` (1.1.0, #4792), because hint widths shift x. Tests: `inline_hints::tests`. *Not proposed upstream.* |
| `src/input/base/element.rs` (test) | Gutter right-click test (`a_right_click_on_the_gutter_tells_the_menu_its_row`, companion to `vendor_patch_tests::gutter_menu`). |
| `src/text/node.rs` (`table_cell_padding_x`, `device_ceil`, `table_column_max_width`, `render_table`), `src/text/node/table_fit_tests.rs` (new), `src/text/inline.rs` (test-only `record_painted_lines`) | Markdown table columns are sized with the cell padding the cell really draws: `px_3` resolved with the window's `rem_size` (instead of a fixed 24 px), each side rounded up to a device pixel as layout rounds it, plus the content rounded up to a device pixel and one device pixel of slack. Narrow columns (`**#157**`, short numbers and headers) no longer wrap mid-token at zoom levels other than 100% (#502). Tests: `table_fit_tests`. *Not proposed upstream.* |
| `src/text/node.rs` (`code_block_top_padding`), `src/text/node/code_block_actions_tests.rs` (new) | A code block with custom `code_block_actions` reserves `2rem` of top padding (the actions' `top_2` offset, one `xsmall` control row, and a small gap) instead of the plain `14px`, so the actions in the top-right corner never cover the first code line, at every `rem_size` and also in `Overflow::Scroll` blocks (#504). Test: `the_first_code_line_starts_below_the_actions`. *Not proposed upstream.* |
| `src/text/state.rs` | Makes `MAX_SYNC_FULL_REPLACE_BYTES` `pub` so the agent chat timeline uses the same synchronous parse threshold as `TextViewState::is_parsing` (which is upstream in 1.0.0). *Local only.* |
| `src/scroll_bounce.rs` (`Physics::pull`, `Physics::travel_for`, `Physics::saturated_travel`, `SATURATED_STRETCH`) | A drag past an edge keeps its finger travel only up to the point where the stretch is within 0.5 px of its limit. A trackpad reports accelerated travel without bound, so one long gesture pushing past the end of a bouncing list (the Git diff preview) stored tens of thousands of pixels; the list stood still at its end and the same gesture had to travel all of it back before the list scrolled again. The visible stretch is unchanged. Tests: `travel_past_a_full_stretch_is_not_kept`, `vendor_patch_tests::overscroll_return`. *Not proposed upstream.* |
| `src/input/base/a11y_text.rs` | A multi-line editor's accessibility text keeps a number and a built node per line. An edit builds only the nodes of the lines it touched, and lines below an inserted or removed line keep their ids, so the update sent to the platform (`window/a11y/delta.rs` in `vendor/gpui-fast`) holds a few lines instead of the whole file. The old and new text are compared in blocks. Tests: the file's own, `vendor_patch_tests::a11y_updates`. *Not proposed upstream.* |
| `src/text/offscreen_blocks.rs` (new), `src/text/state.rs` (`prepare_block_heights`, `commit_parsed_update`), `src/text/text_view.rs` (`TextView::skip_offscreen_blocks`), `src/text/selection_adapter.rs` (`has_selected_range`), `src/text/mod.rs` | Opt-in (default off): a `TextView` that fits its content in a `list` row lays out and paints only the blocks in view. Each block's height is remembered after its first layout, until its text, the row width, the text style, or the theme's fonts change. All blocks are drawn while text is selected or revealed, while a control in a block has the focus, and with `max_lines`, hit testing, or scrollable code and tables. Without it, each piece of a streamed answer laid out the whole answer again. Needs the `gpui-fast` patch in `src/fast/layout_key.rs`. Tests: `vendor_patch_tests::offscreen_blocks`. *Not proposed upstream.* |
| `src/text/offscreen_blocks.rs` (`MeasuredBlocks`, `measured_blocks`, `set_measured_blocks`, `is_in_selection`), `src/text/state.rs` (`finish_parsing`, `apply_parsed_update`) | For a host that drops the state of a `TextView` far out of view and makes another one for the same text later (the chat timeline, #731): the block heights move to the new state, a pending background parse can be finished in the call that is about to draw the view, and the host can see that a state is part of a selection. The text style of moved heights is compared by value, because the new state has its own copy. Tests: `vendor_patch_tests::offscreen_blocks`, `timeline::kept_rows_tests`. *Not proposed upstream.* |
| `src/text/text_view.rs` (`DocumentView`) | A `TextView` places its document as a view without a rebuild handle. The retained renderer rebuilt the document alone when only its state changed, without the `TextView` around it that tells the text which state it belongs to, so a selection, a link's focus, and its preview were lost until the next full redraw (#715; seen in the tests, not in the app's Markdown preview). Tests: the long press, triple click, link preview, and link tab stop tests in the file, and `a_changed_document_builds_only_the_view_around_it`. *Not proposed upstream.* |
| `src/virtual_list.rs` (`scroll_to_item`, `scroll_to_bottom`) | A scroll request marks the handle changed, as those of `gpui-fast`'s own handles do; otherwise a retained list ignored it until something else rebuilt the list (#715). Needs `ScrollHandle::note_scroll_request` in `vendor/gpui-fast`. *Not proposed upstream.* |
| `src/input/editor/mod.rs` (`Editor::has_props`) | An editor with a line number renderer from its parent is built again with its parent, so a new renderer shows at once (#715). Needs `View::has_props` in `vendor/gpui-fast`. Test: `gutter_typography_updates_wrapping_scrollbars_and_pointer_coordinates`. *Not proposed upstream.* |
| `src/test_frame.rs` (new), tests in `src/input/base/`, `src/popover.rs`, `src/popup.rs`, `src/scroll_bounce.rs`, `src/scrollbar.rs`, `src/selectable_text.rs`, `src/text/` | The suite also holds with the retained renderer; see **Testing** below. Upstream runs it with plain GPUI only. *Not proposed upstream.* |

**Dropped in 1.0.0 (now upstream):** long-line windowing (#4348: `cell_index.rs`, `long_lines.rs`,
`InputLine::windowed`, `text_wrapper.rs`), `indent_tab_size()` (#4473), `TextViewState::is_parsing`
(#4474), core indent guides & active guide (#4485, #4488), macOS `pointer_modifiers` internals and
`Cargo.toml` `NSEvent` feature (#4489), `is_fast_char` symbols (#4573), and base `same_width`
tolerance (#4572).

**Testing:** `./scripts/check-vendor-tests.sh [test filter]` runs the crate's own suite with the
renderer the app uses and our patches of it. The full `./scripts/check.sh` runs it, and
`--changed` does when a file in `vendor/` changed. On Linux every test passes, so a
failure is a regression; CI also runs it on macOS and Windows.

Upstream runs the suite with plain GPUI, which builds every view on every draw. The retained
renderer draws an unchanged view again from the last frame, which 40 tests did not expect (#715).
A new upstream test that fails here most likely has one of these causes:

| Cause | What the test does now | Tests |
|---|---|---|
| Real bugs, fixed in the rows above and in `gpui-fast` (`has_props`, `note_focus_path_changed`) | Unchanged | `text_view` (5: long press, triple click, link preview, link tab stops), `virtual_list` (2), gutter typography (1) |
| `window.draw` does not deliver the next frame a component asked for, or the timer of a throttled drag | Uses `test_frame::next_frame`, or advances the clock | `popup` (2), `popover` (1), scroll bounce in `input` (2), `text/state` (1), `scrollbar` (1) |
| It records what is drawn, but the view was already drawn, usually by the event or notify before | Records from that event on, or calls `window.refresh()` or notifies the view first (never where the test is about what a change rebuilds) | Active line (1), `text/inline` (3), `table_fit_tests` (1), `selectable_text` (1) |
| It changes state without the notify the app sends | Notifies as the app does | Folded line (1), overview ruler (1), `ListState` in `scroll_bounce` (4) |
| An input reports its geometry once after its first paint, applied with the next frame | Draws that frame before it counts | Cached parent (1) |
| `gpui-fast` draws differently: numbers are also shaped digit by digit, and content in a rounded clip has a scene of its own | Ignores a dot without a number; reads the quads with `test_frame::painted_quads` | List markers (1), table row backgrounds (1) |

## `gpui-fast` 0.1.24 (`longbridge/gpui-fast`, Apache-2.0)

GPUI with the retained (`gpui-fast`) renderer. Files that differ from the published crate:

| File | Change |
|---|---|
| `Cargo.toml` (`gpui_macros`, `gpui_scheduler`) | `gpui-fast-macros` and `gpui-fast-scheduler` are required as `=0.1.24` instead of `^0.1.24`. The family is released in lockstep, and these two do not depend on `gpui-fast`, so a plain `cargo update` moved them to a newer release than the vendored core (#261). |
| `src/window/prompts.rs` (`FallbackPromptRenderer`) | The title and detail of the drawn prompt (Linux confirm dialogs) wrap inside the card instead of running past its right edge (`min_w_0` on both text boxes; #286, #312). *Not proposed upstream.* |
| `src/fast/splice.rs` (`splice_paint`) | A spliced view records what its gaps read while they are painted and adds it to its aggregate dependencies, as painting the view around them does. Without it, a gap that reads a state in paint (the per-`FocusId` reads of the focus patch below, for the caret) counted more reads than the aggregate, upstream's `states_outside_gaps` (#289) refused every later splice, and `CresoWorkspace` was built on every keystroke and scroll (typing scenarios 53 instead of 3). Tests: all typing/scroll scenarios in `./scripts/perf-check.sh`. *Local only.* |
| `src/window.rs`, `src/fast/dependencies.rs`, `src/fast/retained.rs` (`focus`, `blur`, `is_focused`, `contains_focused`, `focused`, `set_focus_handle`) | Moving or clearing focus no longer calls `window.refresh()`. Instead `is_focused` and `contains_focused` record a per-`FocusId` `StateVersion` (and `Window::focused` records `ambient::Focus`), and `Window::focus`/`Window::blur` bump only the old/new focus IDs and the focus-path difference, scheduling a normal retained redraw so unrelated cached views stay reused (#454). The focus reads go into the state read log as `StateRead`s (`AmbientReads::note_state`). *Not proposed upstream.* |
| `src/window.rs` (`draw`, `contains_focused`), `src/fast/retained.rs` (`note_focus_path_changed`, `focus_path_version`), `src/fast/dependencies.rs` (`read_focus_path`) | `contains_focused` is answered from the last frame's dispatch tree. When the new tree puts the focused element inside other handles (its container was just shown), the views that asked them are now built again with the next frame instead of keeping the old answer (#715). Readers of `is_focused` are left alone, and no extra frame is requested. *Not proposed upstream.* |
| `src/view.rs` (`View::has_props`), `src/fast/retained.rs` (`request_view_layout_inner`) | A `View` can say that it shows something its parent handed it. It is then built again whenever its parent is; without it, the parent's change was ignored while the backing entity stayed the same (#715). Off by default. *Not proposed upstream.* |
| `src/elements/div.rs` (`ScrollHandle::note_scroll_request`) | Marks a handle changed for a component that keeps its own scroll requests (`VirtualListScrollHandle` in `gpui-base`, #715). *Not proposed upstream.* |
| `src/elements/list.rs` (`ListState::items_near_viewport`) | The items in or near the viewport of the last layout, for a host that releases what it keeps for the others (#731). Not recorded as a dependency of the view. Test: `timeline::kept_rows_tests`. *Not proposed upstream.* |
| `src/fast/misc/idle_frame_power.rs` (`count_query`) | `std::cell::Cell` is named at its only use, which is behind `test-support`; upstream 0.1.24 imported it at the top, so every build without that feature (release builds) warned about an unused import. *Not proposed upstream.* |
| `src/fast/misc/overdue_tasks.rs` (new), `src/fast/misc/mod.rs`, `src/platform_scheduler.rs` (`schedule_local`), `src/executor.rs` (`ForegroundExecutor::run_overdue_tasks`), `src/window.rs` (`on_request_frame`) | macOS only: main-thread tasks that waited for GCD's main queue for longer than a whole frame run before the next frame, for at most 4 ms. While a window animated at a high refresh rate, the run loop served only the display link for up to 3.8 s, so microphone audio (the dictation bars froze and jumped), agent output, and every other result from a background thread arrived late. Tasks run as before while the main queue is served in time; each wake-up costs one small allocation more. Tests: `vendor_patch_tests::overdue_tasks`. *Not proposed upstream.* |
| `src/window/a11y/delta.rs` (new), `src/window/a11y.rs`, `src/window/a11y/debug.rs`, `src/fast/a11y.rs`, `src/window.rs` (`draw_roots`, adapter activation), `src/platform.rs` (`PlatformWindow::a11y_tree_update_with`), `src/platform/test/window.rs`, `src/app/test_context.rs` (`take_accessibility_updates`), `src/fast/tests/a11y.rs` | With a screen reader (or any other AT-SPI, UIA or AX client) attached, every frame copied the whole accessibility tree, with one node per line of the open file, and sent all of it to the platform. Nodes are now shared between frames (`Rc`), and only new and changed nodes are sent. An adapter that was activated again gets a whole tree: `Activations` counts activations, and the count is read while the adapter is locked, because on Linux it is activated on another thread. `A11ySubtreeBuilder::push_shared_child` and `parent_id` let an element keep its nodes. Tests: `vendor_patch_tests::a11y_updates` replays the updates in AccessKit's own tree. *Not proposed upstream.* |
| `src/window.rs` (`set_dirty` callers) | Two callers pass the time the `profiler` feature asks for, so the crate builds with that feature, which `gpui-base`'s own tests turn on. |
| `src/window.rs` (`Window::sync_mouse_position`) | Public method that re-reads the pointer position from the platform window. The macOS native menu (`vendor/gpui-component`) calls it when its AppKit tracking loop returns, because that loop takes the mouse moves and the window kept hit testing at the right-click position. Test: `vendor_patch_tests::native_menu_pointer`. *Not proposed upstream.* |
| `src/fast/layout_key.rs` (`Window::list_row_width`, `Window::request_unretained_layout`, `Window::layout_as_keyed_root`) | What `TextView::skip_offscreen_blocks` (patch in `vendor/gpui-base`) needs: the width of the `list` row being laid out, a layout node that keeps the view around it from being laid out again from its last frame's nodes, and layout keys for elements laid out during prepaint. Tests: `vendor_patch_tests::offscreen_blocks`. *Not proposed upstream.* |
| `src/fast/layers/idle_drop.rs` (new), `src/fast/layers/mod.rs`, `src/fast/layers/policy.rs` (`decide`), `src/platform.rs` (`PlatformWindow::release_scroll_layers`) | A window drops its scroll layers and their tiles 3 s after the last scroll. Upstream drops them after 120 frames without use, and an idle window draws none, so a scrolled chat stayed in memory. The first scroll with a layer starts one timer that ends with the drop. If the last frame was drawn from layers, the window is drawn once more; after a wheel, `hover_freeze` has already drawn that frame. `Window::drop_scroll_layers` does the same at once (archiving a chat). `held_scroll_layers` and `drawn_frames` are for tests (#717). Tests: `vendor_patch_tests::scroll_layers`, scenario `chat_memory`. *Not proposed upstream.* |

**Dropped in 0.1.24 (now upstream):** the splice offset-read and gap state patches in
`src/fast/splice.rs` / `src/fast/layers/invalidate.rs` (upstream #274 declines a splice only when a
copied offset changed, #289 keeps state reads across splices), and the popup fallback in
`src/fast/beyond_window/` with its test-only `Window` methods (longbridge/gpui-fast#292, tested
upstream in `src/fast/tests/beyond_window.rs`). **Dropped in 0.1.23:** press-redraw patch in
`src/elements/div.rs` (#246, now upstream in `src/fast/press.rs`).

**Testing:** the crate's own suite needs files from its upstream repository and does not build
here. Press handling is covered by `crates/creso-ui/src/vendor_patch_tests.rs` and the
`paging_the_chat_tabs` / `clicking_beside_the_chat_tab_arrow` render-count scenarios, the scroll
state across splices by `crates/creso-ui/src/vendor_patch_tests/scroll_state.rs`, the
`splice_paint` patch by all typing/scroll scenarios, and the focus invalidation patch by
`crates/creso-ui/src/vendor_patch_tests/focus_retained.rs` and the `editing_extension_grid` /
`editing_an_xlsx_sheet` / `focus` scenarios:

```bash
cargo test --locked -p creso-ui --lib vendor_patch_tests
./scripts/perf-check.sh
```

**Upgrading:** `gpui-kit`, `gpui-base`, and `gpui-component` depend on `gpui-fast`; the vendored
copy must have exactly the version the new release asks for (`./scripts/check.sh` fails with
"vendor/gpui-fast is not used" otherwise). Copy the new release over `vendor/gpui-fast` (without
`Cargo.lock`, `.cargo-ok`, `.cargo_vcs_info.json`, `Cargo.toml.orig`), commit it unmodified, then
re-apply the hunks marked `CresoEdit patch`. Pin the `gpui-fast-*` requirements in `Cargo.toml` to
the new exact version again (`./scripts/check.sh` fails with "the gpui-fast crates in Cargo.lock
have mixed versions" when a sibling drifts).

## `gpui-component` 1.1.0 (`longbridge/gpui-kit`, Apache-2.0)

Files that differ from the published crate:

| File | Change |
|---|---|
| `src/switch.rs` (`Switch::unchecked_color`) | Optional track color for an unchecked switch, so a switch on a row whose background equals the thumb (`switch.thumb.background` is `background`) still shows its track and thumb when off. Used by the "Use API key" switch on the Claude account rows (#519). *Not proposed upstream.* |
| `src/menu/popup_menu.rs` (`render_item`, `DISABLED_ITEM_OPACITY`) | A disabled item (with its icon and key binding) is drawn at half opacity. Before, only its text took `muted_foreground`, which equals `foreground` in many themes (Creso One Dark), so disabled items in the drawn menus (the Linux context menus) looked enabled (#299, #300). *Not proposed upstream.* |
| `src/menu/popup_menu.rs` (`PopupMenu::scroll_to_checked`) | Public builder (default on) for upstream's `pub(crate)` `set_opens_on_checked_item` (1.1.0), which decides whether a scrollable menu opens on its first checked item. The Git panel's More Actions menu turns it off: its checked rows are setting toggles, so it opened scrolled past Sync / Pull (#527). Pickers keep opening on their value. Test: `vendor_patch_tests::menu_scroll`. *Not proposed upstream.* |
| `src/highlighter/highlighter.rs` (`SyntaxHighlighter::update_edits`) | Avoids calling `self.parser.parse("", None).unwrap()` when `self.tree` is `None` (passes `old_tree.as_ref()` directly while keeping upstream's `self.parser.reset()` and incremental injection invalidation). After a timed-out initial synchronous parse, `self.tree` is `None`; forcing a dummy parse before the real edit could panic or confuse WASM external scanners. Tests: `vendor_patch_tests::highlighter_timeout`, `language_addons::tests::wasm_grammar_recovers_after_timed_out_parse`. *Not proposed upstream.* |
| `src/highlighter/registry.rs` (`HighlightThemeStyle::syntax`) | `syntax` has a serde default, so a theme whose `highlight` has no `syntax` object loads with no token colors instead of being skipped (#598). Test: `theme::tests::highlight_without_syntax_loads`. *Not proposed upstream.* |
| `src/speech/state.rs` (`SpeechState::stop_tail`, `finish_capture`, `Session::in_tail`) | Optional tail (default none): after `stop` the microphone keeps recording for the tail before the recognizer finishes, and audio in that time still reaches it. The status is `Stopping` during the tail; `cancel` ends it at once. Local Whisper dictation uses 300 ms, so a word still fading out when the user stops is not cut off. Test: `vendor_patch_tests::speech_tail`. *Not proposed upstream.* |
| `src/speech/level.rs` (`LEVEL_HISTORY`) | Keeps 1024 recent levels instead of 256. At the 7 px pitch of small bars, 256 levels end after about 1 800 px, so in a wide fullscreen chat the dictation waveform stopped growing before it reached the left edge. Only bars inside the bounds are drawn, so narrow waveforms draw no more than before. Test: `vendor_patch_tests::speech_levels`. *Not proposed upstream.* |
| `src/speech/level.rs` (`MIN_PEAK`, `PEAK_DECAY`, `normalize`, `LevelMeter::peak`) | Levels are stored relative to the loudest recent level (decaying to half in about 11 s), scaled up by at most `1 / MIN_PEAK` (about -32 dBFS reaches full height). Upstream maps -50..0 dBFS straight to the bar height, so normal speech into a headset (-35 dBFS) only filled a third of the waveform and barely moved. Noise below the floor stays flat. Tests: `vendor_patch_tests::speech_levels`. *Not proposed upstream.* |
| `src/native_menu/macos.rs` (`show`) | Calls `Window::sync_mouse_position` (patch in `vendor/gpui-fast`) when the menu closes, before dispatching the chosen action. Otherwise the row that moved under the old right-click position (e.g. after Explorer → Duplicate inserted rows above it) painted hovered, which looks like a selected row. Test: `vendor_patch_tests::native_menu_pointer`. *Not proposed upstream.* |
| `src/text/compat.rs` (`TextView::skip_offscreen_blocks`) | Passes the option through to the `gpui-base` `TextView` (patch in `vendor/gpui-base`). *Not proposed upstream.* |

**Dropped in 1.1.0 (now upstream):** the `src/tooltip.rs` patch that reads the pointer only when
the trigger's bounds changed, and the scroll-to-checked switch itself (now upstream's
`opens_on_checked_item`). **Dropped in 1.0.0:** tooltip-press notification patch in `src/root.rs`
(#4475) and the `self.parser.reset()` timeout-reset part of `src/highlighter/highlighter.rs`.

**Testing:** as for `gpui-fast` above (`cargo test --locked -p creso-ui --lib vendor_patch_tests`
and `./scripts/perf-check.sh`).

**Upgrading:** `gpui-component`, `gpui-kit` and the vendored `gpui-base` must have the same version
(see the checklist below). Copy the new release over `vendor/gpui-component` (without the files
listed at the top), commit it unmodified, then re-apply the hunks marked `CresoEdit patch`.

## `gpui-fast-linux` 0.1.24 (`longbridge/gpui-fast`, Apache-2.0)

The Linux platform layer of GPUI (Wayland and X11; library crate name `gpui_platform_linux` as of
0.1.23). Files that differ from the published crate:

| File | Change |
|---|---|
| `Cargo.toml` (`gpui`, `gpui_renderer_wgpu`) | `gpui-fast` and `gpui-fast-wgpu` are required as `=0.1.24` instead of `^0.1.24`, like the siblings in `vendor/gpui-fast` (#261). |
| `src/linux/file_list.rs` (new) | Parses the clipboard formats of copied files (`text/uri-list`, `x-special/gnome-copied-files`) into `ExternalPaths` and adds them to a clipboard item; builds the same formats from the `ExternalPaths` of a written item (`offered_mime_types`, `encode`: percent-encoded `file://` URIs, the GNOME format with the `copy` verb). Unit tests. |
| `src/linux/wayland/clipboard.rs` | `Clipboard::read` adds the copied files after the text or image (`DataOffer::read_file_list`). `Clipboard::send` answers a file list mime type with the encoded files instead of the text. |
| `src/linux/wayland/client.rs` | `write_to_clipboard` offers the file list mime types before the text ones when the item holds `ExternalPaths`. |
| `src/linux/x11/clipboard.rs` | The same for X11: `URI_LIST` / `GNOME_COPIED_FILES` atoms, `Inner::read_file_list`, and `get_any` wraps the upstream reader (now `get_text_or_image`). `Clipboard::set_text_and_files` stores the encoded files next to the text, so `TARGETS` lists them and requests for them are served. |
| `src/linux/x11/client.rs` | `write_to_clipboard` calls `set_text_and_files` instead of `set_text`. |
| `src/linux/keyboard_shortcuts_inhibit.rs` (new) | Public API, re-exported from the crate root: `set_enabled` (the application's switch, a thread-local flag) and `support` (`Available` / `Unsupported` / `NotWayland`). |
| `src/linux/wayland/shortcuts_inhibit_state.rs` (new) | Pure rules for when to request and release inhibitors (requested when a surface gains focus while enabled and supported; released when the feature is turned off or the surface is destroyed, not on focus loss, so GNOME's permission prompt is not cancelled), with unit tests. |
| `src/linux/wayland/shortcuts_inhibit.rs` (new) | Wayland glue for `zwp_keyboard_shortcuts_inhibit_manager_v1`: requests inhibitors for focused surfaces and destroys them; registers the live connection so `set_enabled` applies on the next idle turn of the event loop. |
| `src/linux/wayland/client.rs` | Binds the inhibit manager, keeps a `ShortcutsInhibitor` in the client state, registers the connection in `attach`, and tells it about keyboard `Enter`/`Leave`. |
| `src/linux/wayland/window.rs` | `WaylandWindow::drop` releases the window's inhibitor before destroying its `wl_surface`. |
| `src/linux/external_activation.rs` (new) | Public API, re-exported from the crate root: `set_pending` hands the next activation the `XDG_ACTIVATION_TOKEN` / `DESKTOP_STARTUP_ID` of another process (a thread-local, used once). Parses the time from a startup id. Unit tests. |
| `src/linux/wayland/window.rs` (`activate`), `src/linux/wayland/client.rs` (`consume_startup_activation_token`) | `activate` passes a pending external token to `xdg_activation_v1.activate` instead of requesting a new token; a new toplevel without a startup token of its own uses a pending one. |
| `src/linux/x11/window.rs` (`activate`) | `_NET_ACTIVE_WINDOW` carries the time from a pending startup id instead of `CurrentTime`. |
| `src/linux/wayland.rs`, `src/linux.rs`, `src/gpui_platform_linux.rs` | Module registration and the `external_activation` / `keyboard_shortcuts_inhibit` exports. |
| `src/linux/wayland/early_modifiers.rs` (new), `src/linux/wayland/client.rs` (`wl_keyboard` `Keymap`, `Modifiers`, `Key`; `apply_modifier_mask`), `src/linux/wayland.rs` | Keyboard events before the first keymap no longer unwrap the missing `keymap_state` and crash. A `Modifiers` event keeps its mask (`EarlyModifiers`) and the `Keymap` event applies it, so modifiers and Caps Lock are right at once and the focused window gets a `ModifiersChanged`; a `Key` event is dropped. Seen on headless sway after `wtype` created virtual keyboards (#610). Tests: `early_modifiers.rs`, `client::tests::early_modifiers_apply_to_the_keymap_that_arrives` (real xkb state). *Not proposed upstream.* |
| `src/linux/wayland/window.rs`, `src/linux/x11/window.rs` (`a11y_tree_update_with`) | The accessibility update is made inside `update_if_active`, while the adapter cannot be activated by its own thread; see `window/a11y/delta.rs` in `vendor/gpui-fast`. *Not proposed upstream.* |
| `src/linux/wayland/window.rs`, `src/linux/x11/window.rs` (`release_scroll_layers`) | Passes the drop of the scroll layers on to the window's renderer (#717). The renderers of popups, which CresoEdit does not scroll in, keep upstream's count of 120 frames. *Not proposed upstream.* |
| `src/fast/composition/x11.rs` (`OverlayRawWindow`) | The overlay window has a display handle, which `create_surface` in `gpui-fast-wgpu` needs (#718). *Not proposed upstream.* |

**Why (clipboard):** upstream reads only text and images from the clipboard. A file manager offers
copied files as a file list; under Wayland, Qt file managers (Dolphin) offer nothing else, so
`cx.read_from_clipboard()` returned `None` and files could not be pasted into the Explorer or the
agent composer. Upstream also writes only text, so files copied in the Explorer could not be pasted
in a file manager. Text and image reading and writing are unchanged for items without
`ExternalPaths`; the primary selection is not touched.

**Why (keyboard shortcuts inhibit):** with the macOS shortcut style, Super stands for Cmd, and
desktops such as KDE Plasma bind many Super combinations globally, so `Super+I`, `Super+P`, … never
reach the app. The protocol request has to be made on GPUI's own Wayland connection and surfaces.
Nothing is bound to a surface while the application's switch is off. X11 is untouched.

**Why (external activation):** a file opened from the file manager starts a second `cresoedit`
that hands its launch to the running instance over the instance socket. The launcher's token is
in the second process's environment, but only the running instance has windows, and upstream
reads the token only from its own environment at start. Without it, GNOME Shell keeps the window
behind ("CresoEdit is ready"). Nothing changes while no token is pending (#266).

**Testing:** run the crate's tests through the workspace lockfile:

```bash
cargo test --locked -p gpui-fast-linux --lib -- file_list shortcuts_inhibit external_activation early_modifiers
```

`shortcuts_inhibit_state.rs` and `early_modifiers.rs` have no dependencies, so their tests also run on any OS with
`rustc --edition 2024 --test vendor/gpui-fast-linux/src/linux/wayland/<file>.rs`.

By hand: copy files in Dolphin and in a GTK file manager and paste them into the Explorer, and
copy files in the Explorer and paste them in both file managers, under Wayland and X11
(`docs/linux-port.md`). With the macOS shortcut style and **Capture desktop shortcuts** on, under
Wayland: `Super+I`, `Super+P`, `Super+L` reach CresoEdit, and clicking another window gives them
back to the desktop.

**Upstream:** the clipboard part belongs in Zed's GPUI (gpui-fast only takes retained-mode
changes) and is open there: [zed-industries/zed#66625](https://github.com/zed-industries/zed/pull/66625)
(reading copied files) and [zed-industries/zed#53825](https://github.com/zed-industries/zed/pull/53825)
(writing them). The keyboard shortcuts inhibit and the external activation are not proposed upstream.

**Upgrading:** `gpui-kit` pulls `gpui-fast-linux` through `gpui-fast`; the vendored copy must have
exactly the version the new release asks for (`./scripts/check.sh` fails with "vendor/gpui-fast-linux
is not used" otherwise). Copy the new release over `vendor/gpui-fast-linux` (without `Cargo.lock`,
`.cargo-ok`, `.cargo_vcs_info.json`, `Cargo.toml.orig`), commit it unmodified, then re-apply the
files above. Pin its `gpui-fast-*` requirements to the new exact version again.

## `gpui-fast-wgpu` 0.1.24 (`longbridge/gpui-fast`, Apache-2.0)

The wgpu renderer of GPUI (library crate name `gpui_renderer_wgpu`). Vendored for 0.1.23 with the
checked surface configuration and the present-mode fallback (#589), which are upstream since
0.1.24; vendored again for faster startup on Linux (#627). Files that differ from the published
crate:

| File | Change |
|---|---|
| `Cargo.toml` (`gpui`) | `gpui-fast` is required as `=0.1.24` instead of `^0.1.24`, like the siblings (#261). |
| `src/fast/parallel.rs` (new), `src/wgpu_renderer.rs` (`create_shader_modules`, `create_pipelines_with_modules`) | The two shader modules and the nine render pipelines are created on scoped threads of their own (`fast::parallel::map`) instead of one after another. The driver compiles a pipeline while `create_render_pipeline` runs; with a cold shader cache (first start, driver update, and every launch of the editor bench, which uses a fresh `XDG_CACHE_HOME`) that took ~180 ms before the first frame on Intel/Mesa and now takes ~50 ms, the time of the slowest pipeline (#627). *Not proposed upstream.* |
| `src/fast/pipeline_cache.rs` (new), `src/wgpu_context.rs` (`fast_pipelines`), `src/wgpu_renderer.rs` (`shared_pipelines`, `WgpuResources::pipelines` is an `Arc`), `src/fast/layers/rounded_clip_texture_tests.rs` | Shader modules and pipelines are built once per device and key (surface format, alpha mode, dual-source blending, texture instance data) and shared by every renderer of the context: the window, its popups, and the window again after its alpha mode changes (Wayland windows start transparent and turn opaque once the compositor draws the decorations, which translated the shaders again before the first frame). wgpu deduplicates bind group layouts with the same entries, so one renderer's pipelines accept another's bind groups. A recovered device gets a new context and so an empty cache (#627). *Not proposed upstream.* |
| `src/fast/vulkan_drivers.rs`, `src/fast/vulkan_instance.rs` (new), `src/wgpu_context.rs` (`new_with_surface`, `try_vulkan_instance`), `src/wgpu_renderer.rs` (`create_surface`), `src/fast/composition.rs`, `Cargo.toml` (`ash`, `libloading`, `serde_json`) | On Linux the first instance loads only the Vulkan drivers made for the compositor's card (#718); see **One graphics driver** below. *Not proposed upstream.* |
| `src/wgpu_renderer.rs` (`WgpuRenderer::release_scroll_layers`) | Clears the tile cache and the bind groups that keep its textures alive, and polls the device, because wgpu otherwise frees textures only with the next frame (#717). See the note below for the other renderers. *Not proposed upstream.* |

**Testing:** the crate's own suite needs files from its upstream repository and does not build
here. `fast::parallel` and `fast::pipeline_cache` have unit tests that need no GPU
(`rustc --edition 2024 --test vendor/gpui-fast-wgpu/src/fast/parallel.rs`). To see the effect,
start a release build on Linux with `RUST_LOG=gpui_renderer_wgpu=debug` and a fresh
`XDG_CACHE_HOME`: "Building GPU objects" appears once per alpha mode, not once per window or menu,
and the window appears ~130 ms sooner than with the published crate.

**One graphics driver (#718):** the Vulkan loader maps every installed driver for each instance,
which costs tens of MB when the machine has a card, or packages for cards, that never draw. The
renderer opens the drivers of the compositor's card itself and hands them to the loader for its
own instance (`VK_LUNARG_direct_driver_loading`). No environment variable is involved, so child
processes (terminals, agents, Whisper, the voice of Live) still find every driver. The instance is
kept only when the usual selection settles on the compositor's card there. In every other case the
code goes on as before, with all drivers: the card is unknown, the loader is older than 1.3.241 or
the driver older than interface version 7, a variable that chooses drivers or cards is set
(`chooses_drivers_or_cards`), the validation layer is installed (debug builds), or the card cannot
draw the surface. A lost device goes through the same steps. An instance made this way has no
display handle in wgpu, so `create_surface` always passes the window's, and
`src/fast/composition/x11.rs` in `gpui-fast-linux` provides one for its overlay windows.
`ash` must be the version `wgpu-hal` uses. `./scripts/check-vendor-tests.sh` runs the tests of the
choice. By hand: `RUST_LOG=gpui_renderer_wgpu=info` logs "Loaded only the compositor card's Vulkan
drivers", and `/proc/<pid>/maps` lists no library of another card.

**macOS and Windows (#717):** `gpui-fast-apple` and `gpui-fast-d3d11` have no patch for this. There
the core drops the layers' content as on Linux, but the renderer keeps the tile textures (at most 64 MiB per window) until the window has drawn 120 more frames
(`LAYER_KEEP_FRAMES` in their `src/fast/layers/tile_cache.rs`). Both have `TileCache::clear`; what
is missing is a public method on `MetalRenderer` / `DirectXRenderer` that calls it, and
`release_scroll_layers` in the `PlatformWindow` of `gpui-fast-macos` / `gpui-fast-windows` that
calls that method.

**Upgrading:** the vendored copy must have exactly the version `gpui-fast-linux` asks for
(`./scripts/check.sh` fails with "vendor/gpui-fast-wgpu is not used" otherwise). Copy the new
release over `vendor/gpui-fast-wgpu` (without `Cargo.lock`, `.cargo-ok`, `.cargo_vcs_info.json`,
`Cargo.toml.orig`), commit it unmodified, then re-apply the rows above and pin its `gpui-fast`
requirement to the new exact version again.

## Upgrading `gpui-kit` / `gpui-base` (checklist)

1. **Check which patches are still needed.** Go through every row of the `gpui-base` table
   above: a row can go when the target release contains it or CresoEdit no longer uses it. The
   crate itself stays in `vendor/` even when no row is left. Patches that are local only must
   be re-applied, among them: `default_rope` (O(1) editor from a `Rope`), `syntax_styles`, the
   public `MAX_SYNC_FULL_REPLACE_BYTES`, the public `pointer_modifiers` re-export, the indent
   guide color and `indent_guide_size`, the `same_width` / `ASCII_ADVANCE_CHARS` Linux follow-up,
   sticky scroll, surround selection, `VisibleStyleProvider`, `SearchQueryMatcher`,
   `completion_insert_handler`, `InlineHintProvider`, `apply_edits` / `undo_edit` / `redo_edit`,
   gutter right-click selection preservation, and the host-managed hover tooltips and immediate
   links. Removing an API patch breaks the build at its callers; removing a behavior patch
   (`char_widths.rs`, `monospace.rs`, `splice.rs`) only shows up as slower drawing or
   render-count regressions, so check those against the release's source and `./scripts/perf-check.sh`.
2. **Re-vendor:** copy the new release over `vendor/gpui-base` (without `Cargo.lock`,
   `.cargo-ok`, `.cargo_vcs_info.json`, `Cargo.toml.orig`) and commit that copy unmodified first,
   so the patch stays a reviewable diff. Then re-apply the files listed above
   (`git diff <pristine-commit> <patched-commit> -- vendor/gpui-base` of the previous upgrade is
   the patch; `git apply --reject` and resolving the `.rej` hunks by hand usually suffices).
3. **Bump the versions together.** `gpui-kit`, `gpui-component` and the vendored `gpui-base`
   must have the same version. Otherwise Cargo ignores the patch with only a
   `patch ... was not used` warning. `./scripts/check.sh` fails in that case ("vendor/gpui-base is
   not used"). Re-vendor every other crate of the same family in the same upgrade, the patched ones
   as their sections say, and update the table under **Origin of every crate**. A crate the new
   release adds is copied and gets a `[patch.crates-io]` entry the same way.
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
   - the vendored `gpui-base` suite (`./scripts/check-vendor-tests.sh`), including
     `long_monospace_lines_shape_only_their_visible_window`, `inline_hints::tests`, and
     `modifier_hover_follows_links_while_the_window_is_inactive`
   - the vendored `gpui-fast-linux` tests (`file_list`, `shortcuts_inhibit`, `external_activation`,
     `early_modifiers`)
   - by hand: horizontal navigation and selection on a very long line, inline hints with tabs,
     saving a CRLF file and diffing the result on disk, Linux clipboard/activation/shortcut
     inhibition, and macOS modifier-hover/modifier-click from an inactive window.

## `gpui-fast-windows` 0.1.24 (`longbridge/gpui-fast`, Apache-2.0)

| File | Change |
|---|---|
| `Cargo.toml` | Pin the GPUI Fast core, scheduler and D3D11 renderer to the same exact release. |
| `src/fast/native_tests.rs` | Use the pinned GPUI re-export of `serde_json` for the upstream test log. Cargo cannot run tests of an excluded package with dev-dependencies from the workspace. |
| `src/window.rs`, `src/fast/minimize_restore.rs` | Re-arm the frame request after the initial show and after restoring a minimized window. The worker can consume the wake while the HWND is hidden, leaving a pending request that coalesces all future input. |
| `src/fast/frame_schedule.rs` | Regression test for re-arming an unconsumed request. |

## `zbus` 5.19.0 (`z-galaxy/zbus`, MIT)

Only for AccessKit on Linux and `creso-core`; `ashpd`, `oo7`, and `notify-rust` use zbus 6 from
crates.io.

| File | Change |
|---|---|
| `src/message/field_code.rs`, `src/message/fields.rs`, `src/message/mod.rs` | Backport of the fix for [RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724) ([#2251](https://github.com/z-galaxy/zbus/pull/2251), in 6.9.0; there is no fixed 5.x release): ignore header fields with unknown codes instead of closing the connection. Test: `unknown_header_fields_and_flags_are_ignored`. |
| `src/message/header.rs` | Ignore unknown header flags too, as zbus 6 does. |

Delete the crate once `accesskit_unix` and `atspi` use a fixed zbus, and move `creso-core` to that
version in the same change.
