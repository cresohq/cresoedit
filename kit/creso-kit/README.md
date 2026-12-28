# creso-kit

One dependency for building desktop applications with GPUI:

```toml
[dependencies]
creso-kit = { path = "kit/creso-kit" }
```

`creso-kit` depends on the matching set of GPUI crates, so an application
never lists GPUI itself. `use creso_kit::*;` is GPUI, and each layer is
reachable by name:

| Path                   | Crate                 | Feature          |
| ---------------------- | --------------------- | ---------------- |
| `creso_kit::*`         | `creso-kit-engine`    | always           |
| `creso_kit::platform`  | `creso-kit-platform`  | always           |
| `creso_kit::base`      | `creso-kit-base`      | always           |
| `creso_kit::component` | `creso-kit-component` | `component` (on) |
| `creso_kit::assets`    | `creso-kit-assets`    | `assets` (on)    |

`creso_kit::application()` opens the platform and `creso_kit::init()`
initializes the enabled layers:

```rust
use creso_kit::component::button::*;
use creso_kit::*;

struct Hello;

impl Render for Hello {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(Button::new("ok").primary().label("Let's Go!"))
    }
}

fn main() {
    creso_kit::application().run(|cx| {
        creso_kit::init(cx);
        creso_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Hello))
            .detach_and_log_err(cx);
    });
}
```

The `speech` feature of `creso-kit-component` is available on `creso-kit` under the same name. `test-support` turns on GPUI's test harness
for `#[creso_kit::test]`, `TestAppContext`, `VisualTestContext`, and native-platform
rendering support; enable it under `[dev-dependencies]`. It also exposes
`creso_kit::test::{TestWindowExt, TestAppContextExt, TestSupportExt, ElementSnapshot}` for
UI integration testing: render real components in headless windows, simulate input,
and verify state, focus, layout and application callbacks. `creso_kit::TestSupportExt` is also
available without the feature: `.test_support()` keeps production render chains
intact and returns the original element in normal builds. Snapshots read native
accessibility properties without hand-supplied state. See [UI integration testing](TESTING.md) for usage.
The independent `profiler` feature enables GPUI frame-event instrumentation and is off by default.

The API is that of GPUI Kit, so its guides at <https://gpui-kit.com> help here, too. [ORIGIN.md](../ORIGIN.md)
says what this kit left out.
