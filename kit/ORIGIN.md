# Where the kit comes from

Every crate here began as a copy of a published crate. All of them are under the Apache License 2.0,
and so are our changes. The licence text with the copyright notices is in each crate's `LICENSE` or
`LICENSE-APACHE`; it stays there, whatever else changes.

- **GPUI**, the engine, is by Zed Industries.
- **GPUI Fast**, the retained renderer and the platform layers, is Longbridge's fork of GPUI.
- **GPUI Kit**, the controls and the editor, is by Longbridge.

The code is ours to change now. There is no list of changed files: Git shows them, and every file that
came from upstream and differs from it says so in its first lines (see **Marking changed files**).

## The crates

`<name>-<version>.crate` is at `https://static.crates.io/crates/<name>/`. Its SHA-256 is in the table.
The origin is a tag or commit of `https://github.com/<owner>/<repository>`.

| Here | Published as | Version | Origin | SHA-256 of the archive |
|---|---|---|---|---|
| `creso-kit` | `gpui-kit` | 1.1.0 | `longbridge/gpui-kit`, `69b14e8f`, `crates/kit` | `431e4389c1a6e6b03f0b0f594c23e414071e800cf7a4b0c5c9ae44de20ac2ce7` |
| `creso-kit-apple` | `gpui-fast-apple` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`), `crates/gpui_platform_apple` | `2b5d220867f350a7c9c2360efb2029d02e5e0db20dacd6a8581e2e839a74c63b` |
| `creso-kit-assets` | `gpui-kit-assets` | 1.1.0 | `longbridge/gpui-kit`, `69b14e8f`, `crates/assets` | `55fdd445b22974572102383c9d6ece249fb9344f78f90094412903b1aa06f984` |
| `creso-kit-base` | `gpui-base` | 1.1.0 | `longbridge/gpui-kit`, release 1.1.0, `crates/base` | `3de2f30a2c48143ede7656e7aab45684e39734f2f9eb087f4df2c71ac520c594` |
| `creso-kit-component` | `gpui-component` | 1.1.0 | `longbridge/gpui-kit`, release 1.1.0, `crates/component` | `fc086c257e6fe82d2b71bcd895ed95fe45439878b3bc4978ed1f5498188c7920` |
| `creso-kit-d3d11` | `gpui-fast-d3d11` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`), `crates/gpui_renderer_d3d11` | `aa510f3e9f7fab0440928a7e65b9e41547fc415a99ab2b195e1eb5161a9f5393` |
| `creso-kit-derive-refineable` | `gpui_derive_refineable` | 0.3.0 | `zed-industries/gpui`, `531fd5df`, `crates/refineable/derive_refineable` | `f0b133cb9d3240776386a31856e5d91c719bad71decc729a76a5ff71082aa902` |
| `creso-kit-engine` | `gpui-fast` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`), `crates/gpui` | `f7124dfc2d1ac20f672de5723b8bbe9d13e25e7c099854c80f9e8f9a86324c69` |
| `creso-kit-engine-macros` | `gpui-fast-macros` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`), `crates/gpui_macros` | `7f2827bfd92abc7d10017522ed5cc37a687fc6cad7b35692cd0d222754c0cf3c` |
| `creso-kit-linux` | `gpui-fast-linux` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`), `crates/gpui_platform_linux` | `6cc51a31e5e6ced7a24010af692016d99c3748c5aaa00873e6f9179dd94e24ec` |
| `creso-kit-macos` | `gpui-fast-macos` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`), `crates/gpui_platform_macos` | `3e15462c66a6e085ed8456618f5f4d0d5747d436eb6ee7731dd1397af796b28d` |
| `creso-kit-macros` | `gpui-pre-macros` | 0.3.16 | `zed-industries/zed`, `344bcda0`, `crates/gpui_macros` (snapshot published as `gpui-pre`) | `75d0e322cf805ccb7863004917281eb636dbf56d5645a3367cf384dd4f494f7c` |
| `creso-kit-platform` | `gpui-fast-platform` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`), `crates/gpui_platform` | `6a53b139b48bb16be453ca55c592533226a985eaa88fcfed084dc37da3be7e63` |
| `creso-kit-refineable` | `gpui_refineable` | 0.3.0 | `zed-industries/gpui`, `531fd5df`, `crates/refineable` | `924741e3deba138f55e8801224f068d6a9c9c5241f05b641d29e1a5589f9c40f` |
| `creso-kit-scheduler` | `gpui-fast-scheduler` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`), `crates/gpui_scheduler` | `a973a9a7b4d5636358692691f50fb5026ef2660a2882cd929687bd50d30fad08` |
| `creso-kit-shared-string` | `gpui_shared_string` | 0.3.0 | `zed-industries/gpui`, `531fd5df`, `crates/gpui_shared_string` | `4c978d41b4790e369ce7b8162a99d4a37eca58e289058caeef73f3d5fe1a2d4c` |
| `creso-kit-sum-tree` | `gpui_sum_tree` | 0.3.0 | `zed-industries/gpui`, `531fd5df`, `crates/sum_tree` | `5cdf681a11f7069d6824434fc2a8e58fb24b3f65e69a1ffdc74142536e70d986` |
| `creso-kit-util` | `gpui_util` | 0.3.0 | `zed-industries/gpui`, `531fd5df`, `crates/gpui_util` | `a095d367b36e56d5923ca5fbae008dc35a9b59d18469e00b5847a1a1ca5d90aa` |
| `creso-kit-wgpu` | `gpui-fast-wgpu` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`), `crates/gpui_renderer_wgpu` | `7df1e27a9689cb0d26b5107473baacd1210dae6ef12913b98f5f253a683731e9` |
| `creso-kit-windows` | `gpui-fast-windows` | 0.1.24 | `longbridge/gpui-fast`, tag `v0.1.24` (`b1e7ad51`), `crates/gpui_platform_windows` | `43c0ec15494d9264a6e012b932775a330b58fa58b16bcd85e4c615f3b3037e6e` |

- `gpui-kit` and `gpui-kit-assets` were published without a licence text; theirs is the one of their
  repository at the same commit.
- The icons in `creso-kit-assets` are from Lucide 1.43.0, under the licences in its `LICENSE-LUCIDE`
  (ISC, partly MIT).
- The 0.3.0 crates belong to plain GPUI, which GPUI Fast replaces. Only the small ones GPUI Fast builds
  on are here.
- `zed-font-kit` and the `zed-xim` crates are Zed's forks of general libraries, not part of GPUI. They
  still come from crates.io, as `rust-i18n` does.
- Files the published crates leave out, but their tests need, are from the repository at the same tag:
  `test-fonts/` (each folder has its licence, the SIL Open Font License), `creso-kit-engine/test_fonts/`,
  `creso-kit-engine/examples/image/`, and in `creso-kit-component/src/` `text/fixtures/test.md` and
  `theme/aurora.json`.

Comments that name a path in `docs/superpowers/`, or an issue such as `gpui-kit#4072` or `zed#67223`,
mean the repository of the origin.

## Names

A crate is called `creso-kit-…`, and so is its folder. The files and folders inside have their upstream
names, and the crates import each other under the upstream names (`gpui`, `gpui_base`,
`gpui_component`, `gpui_platform`, …): the manifests give the dependency that name with `package = `.
So the text of a file stays comparable with upstream, and an upstream patch applies.
Outside the kit, and in its integration tests and examples, the crates have their real names.

## What is gone

The kit holds only what is in use. Before you write a control that is missing here, look at the release
named above: copy it from there, with its tests.

| Where | What is gone |
|---|---|
| All crates | Everything for browsers, iOS, Android, and OpenHarmony, and `web_time` in favour of `std::time`. |
| `creso-kit`, `-base`, `-component`, `-assets` | The choice between the engines GPUI and GPUI Fast: only the latter is left (features `gpui-pre`, `gpui-fast`, `web-threads`). |
| `creso-kit` | Upstream's examples, the remote driver for tests, the inspector, and the features for them, for `decimal`, and for the tree-sitter grammars. |
| `creso-kit-component` | Charts, docks, tabs, tables, trees, forms, selects, date pickers, settings pages, sheets, notifications, alert dialogs, and other controls and options; the bundled grammars; the search panel of the editor and its spell check; theme colors and texts nothing shows; the derive macros. |
| `creso-kit-base` | The unstyled controls and the motion, text view, editor, and list options nothing uses; the benches; the inlay hints of the language server (`inline_hints.rs` is ours). |
| `creso-kit-assets` | Every icon nothing shows. `tests/` compares what is bundled with what the crates name. |
| `creso-kit-engine` and the platform crates | App lifecycle, safe areas, and gesture recognizers of phones; the action registry by name, the HTTP client (an image from a URL shows its fallback), credentials, the jump list, native child views and window composition, popup, floating, dialog, and layer shell windows, the video surface element of macOS. |

What stays although little code names it: accessibility, input methods, right-to-left text, reduced
motion, and touch for Windows and Linux screens, with the calls for an on-screen keyboard. The shaders
named `webgl` serve OpenGL ES drivers without storage buffers. Popups drawn outside their window
(`fast/popup_host`) use parts of the former window composition, so some of their files are in
`fast/composition/`.

## Taking over an upstream fix

1. Find the commit in the repository of the origin, and read it. Skip what only concerns code that is
   gone here.
2. Apply its patch to the folder of the crate. The files have the same paths inside the crate, so only
   the front part differs. For a commit of GPUI Fast to its engine:

   ```sh
   git -C <clone of gpui-fast> format-patch -1 --stdout <commit> -- crates/gpui > /tmp/fix.patch
   git apply -p3 --directory=kit/creso-kit-engine --reject /tmp/fix.patch
   ```

   `-p3` drops `a/crates/gpui/`. Work through the `.rej` files by hand and delete them. Patches of plain
   GPUI use the same paths (`crates/gpui`), as GPUI Fast keeps its additions in `src/fast/`.
3. Take the tests of the fix as well, and mark the files it is the first to change.
4. Run the tests of the kit ([README.md](README.md#tests)), and what measures drawing: a lost change
   there shows up only as slower drawing.
5. Name the upstream commit in the commit message.

To take over a whole release, compare the archive of the version in the table with the new one, and
apply that difference crate by crate in the same way. Then update the table. Take the crates of one
family (`gpui-fast*`, or `gpui-kit`, `gpui-base`, and `gpui-component`) in the same version. New code can contain what is
gone here: search it for `wasm`, `ios`, `android`, `ohos`, and `gpui-pre`. The compiler names private
code without a caller; a `cfg` hides callers, so check Linux, macOS, Windows, the tests, and a release
build before you delete something.

Some behavior here differs from upstream on purpose, and programs rely on it:

- `creso-kit-base` shares its rope type with programs, so that a document is in memory once
  (`EditorState::default_rope`). They must use exactly the version of `ropey` in its manifest.
- Every `InputEvent::Change` of an editor comes after an `InputEditsEvent` that lists the inserted
  ranges.
- `ash` in `creso-kit-wgpu` is the version `wgpu-hal` uses.

## Marking changed files

The Apache License asks for a notice in every file that was changed. A file that came from upstream and
differs from it has this line at its top, after the notices that are already there:

```rust
// Modified for creso-kit; see kit/ORIGIN.md.
```

Add it when you change a file that does not have it yet. Our own new files need none, and other
notices are never removed. These changed files have no such line, because it would be shown or their format has no
comments: every `README.md`, `creso-kit/TESTING.md`, `creso-kit-assets/default-icons.txt`, and
`default-colors.json` and `default-theme.json` in `creso-kit-component/src/theme/`.
