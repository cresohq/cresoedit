# Patched upstream crates

Crates in this directory replace their crates.io release through `[patch.crates-io]` in the root
`Cargo.toml`. They are excluded from the workspace, so workspace lints, the file-size ratchet, and
the anti-shortcut audit do not apply to them. Keep every change minimal, marked with a
`CresoEdit patch` comment, and listed here, so the crate can be re-synced with (or upstreamed to)
a newer release.

## `gpui-base` 0.11.0 (`longbridge/gpui-kit`, Apache-2.0)

Files that differ from the published crate:

| File | Change |
|---|---|
| `src/input/editor/display_map/cell_index.rs` (new) | Per-line column ↔ byte ↔ x index and per-font verified monospace cell widths. |
| `src/input/base/long_lines.rs` (new) | Per-editor cache of cell indexes for long visible lines (reused across frames and edits by content), plus the shaped-window calculation. |
| `src/input/editor/display_map/inline_line.rs` | `InputLine::windowed`: a row whose visible window is shaped while the rest stays measured on the cell grid (`InlineFragment::cells`). |
| `src/input/base/element.rs` | `layout_lines` shapes long monospace lines only around the visible x range; prepaint relayouts in the same frame when caret-follow scrolls past the window; the longest line is measured from its cell index instead of being shaped. |
| `src/input/editor/display_map/text_wrapper.rs` | Whitespace indicators of a windowed row only cover its shaped window. |
| `src/input/base/state.rs` | `long_lines` cache field, `EditorState::default_rope` (O(1) shared initial text), and an integration test. |
| `src/input/mod.rs`, `src/input/editor/display_map/mod.rs` | Module registration. |

**Why:** without soft wrap, every visible line was shaped in full every frame, and painting walked
every glyph. In a SQL dump with 6–69 KB lines that is ~400,000 glyphs per frame for ~200 visible
columns per row. The window now shapes ~512 columns per line regardless of line length. Lines
with tabs, wide, combining, or right-to-left characters, proportional fonts, soft wrap, and lines
under 2 KB keep the original full-shaping path.

**Testing:** run the crate's own suite against the shared target directory:

```bash
CARGO_TARGET_DIR="$PWD/target" cargo test --manifest-path vendor/gpui-base/Cargo.toml --features test-support --lib
```

**Re-syncing:** copy the new release over this directory (without `Cargo.lock`), then re-apply
the changes above. `diff -r ~/.cargo/registry/src/*/gpui-base-<version>/src vendor/gpui-base/src`
shows the current patch.
