# creso-kit

A native desktop UI kit in Rust for Linux, macOS, and Windows: windows and elements drawn on the GPU,
retained rendering, controls, a code editor, themes, and icons. It grew out of GPUI, GPUI Fast, and GPUI
Kit; [ORIGIN.md](ORIGIN.md) names the origin of every part and says how to take over a fix from there.

A program depends on `creso-kit` alone and imports everything from it
([creso-kit/README.md](creso-kit/README.md)). The smallest complete one, with a text field and a list, is
[creso-kit/examples/notes.rs](creso-kit/examples/notes.rs):

```sh
cargo run -p creso-kit --example notes
```

## Crates

| Crate | What it is |
|---|---|
| `creso-kit` | The one dependency of a program: the engine, and `base`, `component`, `assets`, and `platform` as modules. |
| `creso-kit-component` | The styled controls: buttons, menus, dialogs, inputs, the code editor, lists, the diff view, themes, speech input. |
| `creso-kit-base` | Behavior and state under them, without a look: the editor's engine, text views, popups, dialogs, lists, scrolling. |
| `creso-kit-assets` | The icons. |
| `creso-kit-engine` | Windows, entities, elements, layout, text, and events. What makes rendering retained is in `src/fast/`. |
| `creso-kit-platform` | Picks the platform layer. |
| `creso-kit-linux`, `-macos`, `-windows` | The platform layers. Linux covers Wayland and X11. |
| `creso-kit-wgpu`, `-apple`, `-d3d11` | The renderers and text systems of the three systems, in the same order. |
| `creso-kit-scheduler`, `-util`, `-sum-tree`, `-shared-string`, `-refineable`, `-derive-refineable` | Small libraries of the engine. |
| `creso-kit-macros`, `-engine-macros` | The macros, for programs and for the kit itself. |

`test-fonts/` holds fonts for the tests; no program contains them.

## Rules

- **The kit knows no program.** It depends on no crate outside this folder except published ones, and
  names no program, none of its files, and none of its terms. What a program wants differently is an
  option or a provider of the kit.
- **Only what is in use.** An option, control, or icon without a user goes.
- **Names inside stay.** Files keep their upstream names, and the crates import each other as `gpui`,
  `gpui_base`, `gpui_component`, and so on ([why](ORIGIN.md#names)).
- **Lints of its own.** The engine talks to three operating systems, so `unsafe` is allowed, and the
  upstream style is kept. The `[lints]` table is the same in every crate; clippy's settings are in
  `clippy.toml`.
- **Large files only shrink.** Many files are longer than the limit for new ones. They are listed in
  `scripts/file-size-allowlist.txt`.
- **Changed files carry a notice** ([when and how](ORIGIN.md#marking-changed-files)).
- Versions stay at `0.1.0` with `publish = false`: the kit is not on crates.io.

`scripts/check-kit.py` guards the dependencies, names, manifests, and licence texts.

## Tests

The crates are members of the workspace, so their tests run with all others, except two targets
of `creso-kit` that need a graphics driver and a desktop. Alone:

```sh
cargo nextest run -p 'creso-kit*'
```

On Windows the tests of `creso-kit-windows` open real windows, so `.config/nextest.toml` runs them one
at a time.

[creso-kit/TESTING.md](creso-kit/TESTING.md) explains tests that click and type in a window without a
screen, and how to run those two.

The engine draws a view again from the last frame unless something it read changed. A test written for
plain GPUI, which builds every view on every draw, can fail here for one of these reasons:

| Reason | What the test does |
|---|---|
| `window.draw` does not deliver the next frame a component asked for, or the timer of a throttled drag | Uses `test_frame::next_frame` (`creso-kit-base`), or advances the clock |
| It records what is drawn, but the view was drawn before, usually by the event or notify before | Records from that event on, calls `window.refresh()`, or notifies the view first; never where the test is about what a change rebuilds |
| It changes state without the notify a program sends | Notifies |
| An input reports its geometry once after its first paint, applied with the next frame | Draws that frame before it counts |
| Numbers are also shaped digit by digit, and content in a rounded clip has a scene of its own | Ignores a dot without a number; reads the quads with `test_frame::painted_quads` |
