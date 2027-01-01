# Performance

CresoEdit's interface runs on its own UI kit, [`creso-kit`](../kit/README.md), and renders on the GPU. File I/O, project indexing, text search, Git, Tree-sitter setup, and subprocesses run on a background executor, so the editor keeps responding while they work.

## Render-count check

`./scripts/perf-check.sh` runs as part of `./scripts/check.sh` (and the CI test
job). It boots a real workspace in headless GPUI test windows, with the Files
sidebar and agent dock visible, and replays these scenarios (normally 50 steps).

Scenarios marked ¹ have counts in `perf-baseline.json` (macOS) only for now, and
scenarios marked ² only in `perf-baseline-linux.json`.

| Scenario | What it does |
| --- | --- |
| `typing_single_pane` | Types into one editor |
| `typing_split_panes` | Types into the left pane of a two-pane split |
| `typing_with_git_sidebar` | Types with the Git sidebar open |
| `typing_with_outline_sidebar` | Types with the Outline sidebar open |
| `moving_the_cursor` | Moves the cursor right |
| `moving_the_cursor_with_outline` | Moves the cursor into the next function each step, so the Outline highlight moves |
| `scrolling_the_editor` | Scrolls a 2,000-line file |
| `typing_with_bracket_colors`, `scrolling_with_bracket_colors` | Types and scrolls with bracket pair colors on |
| `typing_with_minimap`, `scrolling_with_minimap` | Types (including the picture update once typing pauses) and scrolls with the minimap on |
| `scrolling_with_sticky_scroll` | Scrolls the same file with sticky scroll on and nested scopes |
| `typing_with_sticky_scroll` | Types below pinned sticky scroll lines |
| `moving_lines_in_a_large_file` ¹ | Moves lines down in a multi-megabyte file |
| `typing_with_extension_button` | Types with a contributed toolbar button and its label visible; compared with `typing_single_pane` |
| `typing_unused_extension` | Installs a grid extension, checks that no editor session starts and compares with plain typing |
| `typing_status_extension` | Types while the SDK counter refreshes its visible status once per character |
| `scrolling_extension_panel` | Scrolls a panel contributed by an extension |
| `scrolling_extension_grid` | Scrolls ten pages of 64 rows in a CSV tab |
| `editing_extension_grid` | Moves down and commits two characters in each of ten cells |
| `scrolling_a_byte_editor` ¹ | Scrolls ten pages of 64 rows of a binary file (`byte_editor`) |
| `editing_a_byte_editor` ¹ | Overwrites ten bytes of that file, two hex digits each |
| `opening_a_file_grid` ¹ | Opens a file with 5,000 rows in a grid that owns it (`env_editor`) until its first rows arrive |
| `scrolling_a_file_grid` ¹ | Scrolls ten pages of 64 rows in that grid |
| `editing_a_file_grid` ¹ | Moves down and commits two characters in each of ten cells of that grid, then undoes five of them |
| `scrolling_a_grid_beside_a_status_view` ¹ | Two extensions at once: scrolls a CSV grid page by page while the SDK counter refreshes its visible status after each page |
| `scrolling_a_grid_in_two_windows` ¹ | The same extension in two windows: scrolls the same CSV file page by page in each window in turn, one session per window |
| `navigating_through_an_extension` ¹ | Go to Definition, Find References, and a Rename (name, preview, apply) answered by the SDK's TODO Lint process, five rounds |
| `scrolling_a_canvas` | Scrolls 20 fake pages of a canvas tab; tiles arrive without blocking the scroll |
| `scrolling_a_pdf` ² | Scrolls 40 fake letter pages of a PDF in a canvas tab |
| `dragging_on_an_image_canvas` | Drags a crop frame or shape on an image canvas; only overlays change, no tile is requested |
| `typing_with_language_tool` | Types with a diagnostics source attached; compared with `typing_single_pane` |
| `typing_with_color_tool` | Types with the Color Picker's swatches drawn; compared with `typing_single_pane` |
| `typing_with_decorations` | Types with a few thousand gutter icons, highlights, and hints; compared with `typing_single_pane` |
| `scrolling_with_decorations` | Scrolls through the same decorations; compared with `scrolling_the_editor` |
| `typing_a_file_mention` ¹ | Types an `@` file mention in the agent composer |
| `typing_a_chat_search` ¹ | Types a chat search in the fullscreen sidebar |
| `scrolling_the_chat_tabs`, `paging_the_chat_tabs`, `clicking_beside_the_chat_tab_arrow`, `scrolling_the_sidebar_chats` ¹ | Scroll and page the chat tab strip and the sidebar chat list |
| `scrolling_long_replies` ² | Scrolls up through long agent replies and back down over those the chat no longer holds |
| `resizing_the_agent_dock` ¹ | Drags the Agent Dock's resize handle |
| `switch_view` ¹ | Switches ten times between Agent and Editor |
| `switch_project` ¹ | Switches to another project and back |
| `scroll_overview` ¹ | Scrolls the overview of 100 projects |

Other scenarios check state or layout and have no baseline: Go Back and Go
Forward through jumps (`go_back_and_forward_through_jumps`,
`a_far_click_in_the_same_file_is_a_jump`), session and project restore, focus
after the sidebar hides, config notices, Settings opening the config file,
Workspace Profiles, the Environment Manager, onboarding, shortcuts, the todo
explorer, terminal find, Creso Pilot manual tests, outside changes without a
project, that a closed tab frees its editor
(`a_closed_tab_does_not_keep_its_editor`), the outline setting, and the fit of chat tabs, the diff header, and the
top row of the agent dock.

The script builds examples of the SDK
(`crates/creso-extension-api/examples/`) and registers them in temporary development folders. The harness drains
GPUI until the requested page, committed revision, new counter value, overlay or
caret line arrives. Each wait has an eight-second timeout. At the end of an
extension scenario the harness stops the sessions of every window and waits until
no extension process is left, then removes the folders.

For each scenario it counts the `creso_render` spans per view and compares them
exactly with `crates/creso-ui/perf-baseline.json` (on Linux:
`perf-baseline-linux.json`, on Windows: `perf-baseline-windows.json`; both
differ in what sits under the pointer of the scroll scenarios). The test platform draws
after every batch of effects instead of once per display frame, so the counts
are higher than in the running app, but they are deterministic: a view that
starts rendering on a path where it did not before shows up as a new or larger
number. Record improvements with `./scripts/perf-check.sh --update`.

The scenarios write CresoEdit config files, so the script runs them with a
temporary `HOME` (on Linux also temporary XDG folders); they refuse to run when
one of the app's folders lies outside it. Inside one process the scenarios run one
at a time, but the script starts several processes, each with its own temporary
`HOME` and a share of the scenarios (`CRESO_PERF_JOBS`, default half the CPU cores,
at most 12). `--update` uses one process, because each scenario rewrites the
baseline file. The scenarios start no agent CLI of the machine:
`CRESO_DISABLE_CLI_SEARCH=1` hides the installed ones from the app, so every provider
counts as not installed, and the check fails when one of the recording stubs the
script puts in front of the `PATH` is called. The harness lives in
`crates/creso-ui/src/perf_harness/`.

## Extension protocol budgets

`./scripts/perf-check.sh --speed` runs `crates/creso-extensions/tests/protocol_perf.rs`. It measures time, which only means something on a quiet machine, so `check.sh` leaves it out: CI runs it every night and before a release, alone on its machine. It talks to the real processes of the SDK examples `csv_table` and `byte_editor` through `ExtensionEditors` (the code path of the app, without the UI) and measures:

| Measurement | What it does |
| --- | --- |
| `keystroke_median`, `keystroke_p95` | Cell edits in a CSV `text_buffer` editor: commit the edit, receive the transaction, apply it to the host text and sync the change back. After 30 warmup edits, 5 rounds of 300; the lowest median and the lowest 95th percentile of the whole round trip across the rounds (a scheduler hiccup on a busy machine slows a few consecutive edits and so only one round, while a slower code path shows in every round) |
| `text_transaction_4mib` | A paste over a block that returns a transaction of more than 4 MiB |
| `columns_256_page` | One page of 64 rows with 256 columns |
| `hex_open`, `hex_jump_to_end`, `hex_scroll_100_pages` | Open a sparse 8 GiB file in the byte editor (best of three opens on a running session: starting the process is left out, since its time depends on the operating system and the load), go to its last byte, then read 100 pages of 64 rows |

Absolute times differ between machines, so `crates/creso-ui/perf-budgets.json` stores ratios. Latencies are divided by the median round trip to an extension that does no work (the protocol floor), throughput times by the time of a fixed in-process JSON workload (4 MiB serialized and parsed). Both references are measured in the same run. A budget is the ratio of the run that recorded it times three, which leaves room for CI noise; a measurement above its budget, a measurement without a budget, and a budget that was not measured fail the check. A run that fails is measured again, up to three times, because load from other programs can start between a reference and its measurement; a real regression fails every run. The report lists the times and ratios of every run (`--nocapture`).

When a change makes something faster or slower on purpose, run `./scripts/perf-check.sh --speed --update` on a quiet machine and review the diff of `perf-budgets.json`. Do not raise a budget to hide a regression: find the extra copy, parse, or round trip. Anything that looks too slow in the report goes into its own `performance` issue.

The check runs against debug builds of the extensions, like the render-count scenarios.

## Workspace rendering

The [workspace structure check](../scripts/check-workspace-structure.py) limits
both the number of fields in `CresoWorkspace` and the number of UI source files
with inherent implementations. Run `python3 -I scripts/check-workspace-structure.py`
to see each current count and its limit.

Debug builds collect render counts when `RUST_LOG=creso_render=trace` is set
(`CRESO_LOG` takes precedence). Each active one-second window produces a
log record grouped by view or render function. The `timeline_row` count
measures calls to the virtual list's row builder. The app's optional
`profiler` Cargo feature also enables GPUI frame profiling.

For the typing baseline, open this repository, show the Files sidebar, split
the editor into two panes, and type 200 characters in one pane. Record the
display refresh rate, sum each counter over the sample, and divide by 200.
Repeat with the Git sidebar visible using the same working tree. For scrolling,
use the same conversation and window size in dock and fullscreen mode. Record
the median and 95th-percentile frame times separately for each run.

### December 4, 2026 measurements

On an Apple M3 Pro, a local debug build with the profiler enabled opened this
checkout (1,038 tracked files) with two editor panes and the agent dock visible.
GPUI dispatched 200 individual keystrokes to a fresh untitled tab in each
sample. The final document contained 200 characters and the draw histogram
recorded 200 frames in all four samples.

| Sidebar | Agent panel configuration | GPUI draw p50 | GPUI draw p95 | Agent panel renders per key, approximately |
| --- | --- | ---: | ---: | ---: |
| Files | Workspace read | 12.35 ms | 13.87 ms | 1.00 |
| Files | Panel snapshot | 4.98 ms | 9.55 ms | 0.12 |
| Git | Workspace read | 14.53 ms | 19.19 ms | 1.00 |
| Git | Panel snapshot | 1.99 ms | 3.28 ms | 0.11 |

Both panes rendered on each keypress. The workspace, active sidebar and status
bar each rendered about once per keypress. Each timing is from one run, and the
Git working tree changed between builds. The Git samples used the working tree
available during development rather than a large prepared change list.

The second pane kept redrawing for three reasons, which the render-count check
also showed (`typing_split_panes`: 304 pane renders for 50 keys, twice the single
pane). Instant autosave notified the workspace twice per keystroke (dirty, then
saved) although the unsaved dot stays hidden. Each pane rendered through
`workspace.update(..)`, which counts as a write while the window draws and
rebuilds every other view that read the workspace. The window-session sync after
each save wrote the `AppState` global, which the tab bar reads, even when the
snapshot was unchanged. Panes now render from a read (`RenderCx`) as cached
views. The workspace notifies only when the dot, status notice, or close prompt
changes, and the session sync compares before writing. The other pane now
renders a handful of times over 50 keys instead of three times per key.

For the scroll samples, a temporary driver populated the same in-memory
conversation with 160 Markdown messages, started at row 80, and dispatched
180 wheel events of 40 pixels, reversing direction halfway. It requested one
GPUI draw per event and verified that the first visible row changed. These
are draw durations. Display refresh rate and input-to-display latency were
unmeasured.

| Scroll sample | Workspace read, draw p50 / p95 | Panel snapshot, draw p50 / p95 |
| --- | ---: | ---: |
| Dock, editor focused | 6.20 / 9.35 ms | 9.53 / 13.51 ms |
| Dock, composer focused | 6.10 / 8.05 ms | 2.73 / 12.46 ms |
| Fullscreen, composer focused | 11.92 / 13.23 ms | 11.43 / 13.16 ms |

With the editor focused, the dock rebuilt about four timeline rows per frame
in both builds. The two editor panes and Files sidebar still rendered during
dock scrolling. The typing improvement did not carry over to dock scroll p95.

## Release budgets

`./scripts/bench.sh` builds a release binary, launches it several times, and records startup time and process-tree memory. With `--check-budgets` it fails when a budget is exceeded:

| Metric | Budget |
| --- | ---: |
| Median startup, exec → first window | ≤ 800 ms |
| Idle process-tree memory (RSS) after 30 s | ≤ 220 MiB |
| Idle CPU | ≤ 2 % |
| Release binary size (macOS) | ≤ 75 MiB |

```bash
./scripts/bench.sh --check-budgets
```

Reports are written to `target/bench/`. Run `./scripts/bench.sh --help` for all options.

### Extension bench

`./scripts/bench.sh --extensions` shows what the seven first-party extensions (Color Picker, GitHub Stars, Hex Editor, Image Editor, Joplin, PDF Viewer, Tables) cost. It runs on macOS and Linux (on Linux the first window is found with `xdotool` or `wmctrl`, so X11 or XWayland). It downloads the published packages (or takes ready ZIPs with `--ext-packages DIR`, for example from `./scripts/package.sh all` in the extensions repository) and starts the release binary in throwaway profiles: `HOME` and the XDG folders point into a temporary directory, so your own profile is never touched.

Each configuration, without and with the extensions installed, is measured as:

- **Cold start**: the first start of a fresh profile with empty caches (median of `--ext-cold-runs`, default 3).
- **Warm start**: repeated starts of that profile (median of `--runs`).
- **After the settle period** with nothing open: RSS and idle CPU of the whole process tree, and the number of child processes.

The report in `target/bench/extensions-*.txt` lists both configurations and the difference. With `--check-budgets` the run fails when a budget is exceeded:

| Metric | Budget |
| --- | ---: |
| Cold start with extensions, over none (`--max-ext-cold-delta-ms`) | ≤ 150 ms |
| Warm start with extensions, over none (`--max-ext-startup-delta-ms`) | ≤ 100 ms |
| Idle RSS with extensions, over none (`--max-ext-rss-delta-mib`) | ≤ 5 MiB |
| Idle CPU with extensions (`--max-ext-idle-cpu`) | ≤ 1 % |
| Child processes with extensions and nothing open (`--max-ext-children`) | 0 |

```bash
./scripts/bench.sh --extensions --check-budgets
```

Installed but unused extensions must not start processes; `typing_unused_extension` guards that in the render-count check. The first measurement on an Apple Silicon Mac without window access showed +0.6 MiB RSS, 0 % idle CPU, and 0 child processes with all seven installed. The start-time budgets are conservative until a run on a machine with a display lets you tighten them.

## Comparing two builds (Linux)

`scripts/bench-app.py` measures two CresoEdit programs against each other and prints a Markdown table. Use it to judge a performance change: build the state before it and the state after it as release builds, copy each program away, and pass both:

```bash
python3 -I scripts/bench-app.py /tmp/before/cresoedit /tmp/after/cresoedit
python3 -I scripts/bench-app.py BEFORE AFTER --scenario type-rust --scenario chats --runs 3 --json result.json
```

It needs `sway`, `wtype`, `grim`, `dbus-daemon`, `dbus-send`, and `git`. All scenarios with the default five runs per build take about 40 minutes, a third of it for `long-chats`. Builds take turns, and nothing runs in parallel. Leave the machine alone meanwhile; the report shows the load average.

| Scenario | What it measures |
| --- | --- |
| `no-project`, `repository`, `big-file` | Start to the first window; then memory and graphics buffers after 5 s, with no project, with a clone of this repository's `HEAD` (`README.md` open), and with a 10 MB Rust file |
| `type-rust`, `type-text`, `type-repository` | CPU time per typed key: 120 keys at 25 per second at the top of a small Rust file, a text file, and `crates/creso-core/src/config.rs` |
| `chats` | Memory and graphics buffers with three chats of 300 messages in the agent dock, after scrolling through one of them, and after archiving it (each after 8 s of rest) |
| `long-chats` | The same chats with long answers (60 lines of code and a table each): memory after scrolling over 90 and over 180 messages and after archiving all chats, and the CPU time per frame while scrolling up through answers not seen before and back down |
| `switch-chats` | A clone of this repository with the chats of `long-chats`: memory, then every chat opened four times: the time from the end of the click to the first and to the last frame it causes, the CPU time, and the memory afterwards |
| `stream-type` | CPU time per second while an answer streams into the open chat, and per typed key meanwhile (without the answer's share) |
| `stream-chats` | CPU time per second while three chats stream at once, one of them open |

- **Isolation.** Every launch gets a throwaway profile and opens in a private headless Sway (1920×1080) with its own D-Bus session, so it works while the desktop is locked and does not touch a CresoEdit you have open. The app has no network, no extensions, and no language packs, and it does not see agent CLIs from your `PATH` (it still finds those in the system folders it searches itself, such as `/usr/bin`). A program that is already running is refused, because both would share memory: measure a copy. When the script ends, also after an error or Ctrl+C, it stops all its processes and deletes its folder. Only `kill -9` prevents that.
- **Values.** Memory is the PSS of the app's processes and the anonymous part of it: the editor and, in newer builds, its chat manager. The startup scenarios also show the editor alone. Graphics buffers are the resident sizes in the DRM `fdinfo`; a driver that does not report them there makes the measurement fail. CPU time is the sum over all threads of both from `schedstat`, minus what the idle app uses. Helper processes that start and end while typing, such as `git`, are not included.
- **Accessibility.** Typing costs more while a screen reader is active, so the script always sets that state itself: off by default, `--accessibility on` for the other case, where every launch also checks that the app registered with the accessibility service. The report names the state.
- **Failures.** After typing, the file has to contain exactly the typed text and then its old content; CPU time counts until it does. A failed measurement is shown as `failed` with the number of runs, its reason is listed below the table, and the script ends with exit code 1.
- **Reading the table.** Each value is the median with the smallest and largest value. A change is bold when the values of the two builds do not overlap. With five runs that happens by chance about once in 100 rows, so repeat a surprising result. Pass the same program twice to see the noise of your machine.
- **The answers** come from `scripts/bench-app-agent.py`, an agent without a model that writes the same words every 20 ms. Its own CPU time is not counted. For them each build is launched once before, so that a newer one takes the chats over, and then finds a waiting message in the store it reads.
- **Frames after a click** are read from the messages between the app and Sway (`WAYLAND_DEBUG`).
- The archive buttons are clicked at fixed places (`CHAT_ARCHIVE_BUTTONS`), the chats in the same rows. If a change moves them, `chats`, `long-chats`, and `switch-chats` fail and say so.

### Views apart from the chat logic (#765)

The views of the chats read a copy that the chat logic keeps up to date with changes ([AGENTS.md](../AGENTS.md)). Measured before and after that split on a Core Ultra 9 285K (7 alternating runs, medians with the smallest and largest value). Every range overlaps, so nothing got measurably slower:

| | Before | After |
| --- | ---: | ---: |
| CPU time per typed key while a chat streams, ms | 3.59 (3.13–3.87) | 3.39 (3.15–3.79) |
| CPU time per second of answer, one chat, ms | 68.3 (64.5–69.5) | 68.2 (66.3–69.3) |
| CPU time per second of answers, three chats, ms | 75.1 (73.8–79.6) | 75.2 (74.3–77.6) |
| CPU time per frame, scrolling up a long chat, ms | 2.38 (2.32–2.46) | 2.40 (2.28–2.46) |
| CPU time per frame, scrolling back down, ms | 2.30 (2.27–2.42) | 2.40 (2.21–2.45) |
| End of a click on a chat to its first frame, ms | 3.3 (3.2–3.4) | 3.3 (3.3–3.3) |
| Memory with this repository and three long chats (PSS), MiB | 93.6 (92.5–95.3) | 91.8 (91.0–93.4) |

An earlier series had scrolling back down at 2.39 before and 2.30 after: differences of this size are noise. Until the function order was recorded again, memory was 1 to 2 MiB higher in program code.

### Chats in the chat manager (#769)

Agents and chats run in a second process since then. Measured before and after on a Core Ultra 9 285K (7 alternating runs, medians with the smallest and largest value). Memory is that of the editor and the manager together, unless the row says otherwise:

| | Before | After |
| --- | ---: | ---: |
| Start to the first window, this repository, ms | 66 (64–70) | 70 (64–73) |
| CPU time per second without any input, this repository, ms | 2.83 (2.64–2.95) | 2.79 (2.71–3.00) |
| CPU time per typed key while a chat streams, ms | 4.07 (3.80–4.71) | 4.11 (3.79–5.05) |
| CPU time per frame, scrolling up a long chat, ms | 1.94 (1.74–2.04) | 1.98 (1.87–2.07) |
| End of a click on a chat to its first frame, ms | 2.7 (2.6–2.8) | 2.7 (2.7–2.8) |
| CPU time per second of answer, one chat, ms | 49.7 (46.4–52.7) | **59.0 (56.0–67.7)** |
| CPU time per second of answers, three chats, ms | 58.2 (55.4–63.1) | 61.6 (58.7–72.7) |
| Memory without a project (PSS), MiB | 52.0 (48.1–52.6) | **64.3 (59.7–65.5)** |
| Memory with this repository (PSS), MiB | 73.8 (71.5–75.3) | **84.4 (82.2–85.9)** |
| The editor alone with this repository (PSS), MiB | 73.8 (71.5–75.3) | 72.5 (70.4–74.0) |
| Memory with this repository and three long chats (PSS), MiB | 90.1 (88.2–92.1) | **107.5 (102.4–109.3)** |
| Memory after three long chats were archived (PSS), MiB | 91.8 (86.6–94.7) | **109.5 (105.0–112.0)** |

What the user waits for did not get slower. The second process costs about 11 to 12 MiB, and 15 to 18 MiB with long chats, because the editor keeps the chats it showed last as well. Every piece of an answer now crosses a connection, which costs about a fifth more CPU time while a chat streams. An earlier series of the same day had 68.5 before and 80.2 after for one chat, and 75.3 and 88.8 for three, so expect that for several chats too.

### Agents without the editor (#770)

The phone server runs in the chat manager since then, and the manager goes on without an editor while something works or waits. Measured before and after on a Core Ultra 9 285K (5 alternating runs, medians with the smallest and largest value; memory is that of the editor and the manager together):

| | Before | After |
| --- | ---: | ---: |
| Start to the first window, this repository, ms | 69 (66–76) | 70 (66–74) |
| End of a click on the close button to the end of the editor, ms | 32 (16–32) | 32 (16–33) |
| CPU time per second without any input, this repository, ms | 3.22 (3.04–3.41) | 3.08 (2.96–3.18) |
| CPU time per typed key while a chat streams, ms | 4.58 (3.95–4.62) | 4.37 (4.29–5.12) |
| CPU time per second of answer, one chat, ms | 70.4 (66.1–74.3) | 70.9 (64.5–78.7) |
| CPU time per second of answers, three chats, ms | 72.4 (68.2–80.8) | 71.6 (62.1–77.4) |
| Memory without a project (PSS), MiB | 86.3 (85.0–88.6) | 90.5 (85.3–91.9) |
| Memory with this repository (PSS), MiB | 110.1 (108.8–111.1) | 111.4 (107.3–113.3) |
| Memory with three chats of 300 messages (PSS), MiB | 106.9 (104.9–109.5) | 108.8 (103.2–110.0) |

No difference is outside the range of the runs. The window closes one or two frames after the click in both builds.

The manager alone, 15 s after the editor closed, with **Stay reachable while CresoEdit is closed** on. It used at most one tick (10 ms) of CPU time in 15 s, and none in 13 of 15 runs:

| Chats of 300 long messages | Memory (PSS), MiB | Anonymous memory, MiB |
| --- | ---: | ---: |
| None | 25.6 (25.2–26.1) | 4.5 (4.5–4.5) |
| One | 28.6 (28.3–29.0) | 6.9 (6.8–7.0) |
| Three | 32.9 (31.2–33.3) | 10.8 (8.7–10.9) |

Opening the editor while its manager runs takes 58 ms (54–65) to the first window.

### `cresocli` in the chat manager (#771)

`cresocli` now includes the chat manager. The terminal and editor share one manager even when both programs are open. The table shows medians of eight runs on a Core Ultra 9 285K with the static Linux packages and a small scripted agent.

| | Before | After |
| --- | ---: | ---: |
| Start to the first image, in which a message can be typed, ms | 3 | 3 |
| Start to a connected agent, ms | 9 | 16 |
| Memory of `cresocli` (PSS), MiB | 6.5 | 7.5 |
| Memory of its chat manager (PSS), MiB | – | 12.0 |
| Size of the program, MB | 10.4 | 29.1 |
| Size of the package, MB | 4.5 | 12.6 |

The manager includes the agent protocols, chat storage and phone server with TLS. The packages above use the default function order.

With `scripts/link-ordered.py`, the static Linux binary measured 31.0 MB. After six seconds, `cresocli` used 7.0 MiB PSS and its manager 10.8 MiB, or **17.8 MiB together**. The first frame took 3 ms and the agent connected in 16 ms (eight runs, medians). The editor's order file matched 3,731 of its 12,982 entries in this build.

## Graphics memory, start, and frames on Linux

Measured on an Intel graphics chip with Mesa, this repository open in a window of 1920×1080 (`scripts/bench-app.py`, 7 alternating runs, medians): graphics buffers 131 → 85 MiB, start 110 → 67 ms. One key press in the editor drew 3.8 frames and now draws 1.05.

| Graphics buffers | Before | Now |
| --- | ---: | ---: |
| Four window images | 32 MiB | 32 MiB |
| Memory blocks of the renderer (depth image, atlases, scene buffers), most of it empty before | about 60 MiB | about 15 MiB |
| The driver's own buffers | about 38 MiB | about 38 MiB |

- **Memory blocks** are small and grow with what is in them. The atlases for glyphs start at 512×512, and the buffer for scene data starts with what the first frame needs. The atlas for images starts at 1024×1024, because another size changes the smoothing of scaled images by one step of color.
- **Four window images** stay. Mesa needs them to present without waiting (`Mailbox`). With `Fifo` three are enough, but asking for the next image can then block the UI thread.
- **Pipelines** (`kit/creso-kit-wgpu/src/fast/pipelines.rs`): the shaders are parsed when the kit is built. Those of the first frame compile on threads of their own while the interface is built. The rest is compiled into the driver's cache after the first frame and let go.
- **A frame is drawn whole or not at all** (`fast/damage.rs`). It is compared with the one on the screen: an equal one is not drawn, otherwise the compositor gets the regions that differ. Drawing only those regions would need another image of the window's size and a copy, for a frame that takes the graphics chip about 1 ms.
- **A hidden window** gives its images back after five seconds, about 40 MiB. The first frame after it is shown makes them again, in 16 ms.
- **Tried and dropped:** finding the fonts on a thread of its own. Over 24 pairs of starts, the difference was within the noise.

## Memory on Linux: function order and freed memory

**Function order (x86-64).** Of about 93,000 functions in the program, one session runs fewer than 12,000. The kernel loads program code in blocks, so functions in use that are spread over the whole file bring most of the unused code into memory with them. Release builds therefore place them next to each other: `scripts/link-ordered.py` runs as the linker of `package-linux.sh`, `bench.sh`, and `try-build.sh` and passes lld the order in `scripts/function-order/used.txt`. Debug builds and a plain `cargo build --release` do not use it, nor do ARM builds, which do not link with lld.

- To build such a program yourself: `cargo rustc --release -p creso-app --bin cresoedit -- -C linker="$PWD/scripts/link-ordered.py"`. Cargo does not notice a new list by itself; it links again when the code changed.
- The list holds hashes of readable function names, without the hashes of their crates, which change with every dependency. New functions stay where the linker puts them, and entries without a function are skipped, so an old list only saves less memory.
- Record a new list before a release and after large changes of the UI or the kit: `python3 -I scripts/record-function-order.py`. It builds a program with symbols, uses it in the headless session of `bench-app.py`, and notes every function that the editor or the chat manager calls, at its first call. After the build it takes about two minutes. It needs x86-64 Linux and the tools of `bench-app.py`; commit the changed `used.txt`.
- Compare memory with programs that were built the same way. One with and one without the order differ by more than most changes.

**Freed memory.** glibc keeps freed memory for every thread that allocated it. Whoever ends work that needed a lot of memory calls `crate::memory::release_soon` in `creso-ui`: two seconds after the last call, a background task gives the free pages back (`malloc_trim`). This happens after the start, after the symbol index was built, after closing a tab, and after archiving a chat. The chat manager does the same after chats were loaded, read, or put away, and after an editor left (`creso-chats/src/manager/freed.rs`). Do not call it from a timer or for small things. The number of glibc's arenas is not limited, because threads then wait for each other: with two arenas, a broad search in this repository took more than three times as long.

**Closed editors.** A strong `Entity<InputState>` in a closure or a global keeps the whole text and its line data after the tab is closed. Capture a weak handle in menu builders and callbacks that an element or window keeps.

## Program size: code that is compiled many times

Generic code is compiled for every type it is used with, and again in every crate that uses it. In 4.6.0 the drawing of a view existed 113 times and the handling of a background task 238 times.

- **Thin generic shell:** a generic function that many types use only converts its arguments and calls one function that takes `&mut dyn FnMut(…)` or a trait object. Examples: `ErasedView` in `kit/creso-kit-engine/src/fast/retained/view.rs`, the functions at the end of `element/drawable.rs`, and `update_entity_erased` in `app.rs`. Do not do this inside a loop that runs per glyph, per line, or per key without measuring it.
- **`#[inline(never)]` on a large generic function** lets a crate use the copy of a crate it depends on. Without it, each one gets its own.
- **An `async fn` is compiled in every crate that awaits it.** A large one that several crates use returns a boxed future instead.
- **One deserializer per type:** the app's TOML files are read with `toml_text::read` and theme files with `ThemeSet::from_json`. Another format or reader compiles every settings type again.
- **To find the largest groups,** build with symbols like `scripts/record-function-order.py` does, list the functions with `readelf -sW`, and add up the sizes by name without type arguments. Compare only programs that were built the same way.

## Memory on macOS

`scripts/bench-macos.py` measures two CresoEdit programs against each other and prints a Markdown table. Build both as release builds, copy each program away, and pass them:

```bash
python3 -I scripts/bench-macos.py /tmp/before/cresoedit /tmp/after/cresoedit
python3 -I scripts/bench-macos.py BEFORE AFTER --scenario repository-chat --runs 3 --json result.json
python3 -I scripts/bench-macos.py BEFORE AFTER --pictures /tmp/pictures
```

- **Values.** Memory is the physical footprint, the *Memory* value of Activity Monitor, 14 s after the first image, and again 8 s after the window was hidden. The parts come from `footprint`. Resident memory is listed too, because it is the only value with program code in it. Typing and scrolling are counted in CPU time and in instructions, which vary less. What the app does at rest is included: taking it off would favor a build that does more of it.
- **Isolation.** A small library loaded into the app (`scripts/macos-bench/driver.m`) keeps the window invisible and without the focus and stands in for the display, so the script also works while the screen is locked. Every launch gets a throwaway home folder, no network, and no agent CLIs. The library cannot be loaded into a signed CresoEdit; measure what Cargo built.
- **Parallel launches.** Memory is measured with four launches at a time (`--jobs`), start, typing, and scrolling with one.
- **Pictures.** `--pictures` measures nothing. It compares what both builds draw, pixel by pixel, with the text cursor shown and hidden, and ends with exit code 1 if anything differs.

Measured on an Apple M3 Pro with a window of 1440×900 points on a Retina display (7 alternating runs, medians in MiB, before and after the changes below):

| Scenario | Memory | Window hidden |
| --- | ---: | ---: |
| No project | 78 → 77 | 78 → 56 |
| This repository | 211 → 98 | 100 → 76 |
| This repository and a chat | 225 → 113 | 113 → 91 |
| 10 MB Rust file | 289 → 176 | 177 → 155 |
| A long chat | 210 → 96 | – |
| The same after scrolling over 90 messages | 221 → 107 | – |

Start (215 and 209 ms), typing (25.0 and 25.3 million instructions per key in a file of this repository), and scrolling a long chat (8.75 and 8.79 million per frame) stayed the same within the spread.

What this repository with an open chat needs, in MiB:

| Part | Before | Now | Now, window hidden |
| --- | ---: | ---: | ---: |
| Graphics driver | 107 | 3 | 3 |
| Heap | 52 | 53 | 53 |
| Window images | 40 | 40 | 20 |
| Metal textures and buffers | 12 | 8 | 7 |
| Everything else (data of libraries, stacks, page tables) | 13 | 8 | 8 |

- **The graphics driver** charges every program about 104 MiB with its first Metal command, however small, and takes them back about a second after the last one. A text cursor that blinked twice a second kept them forever. A window that rests is therefore not drawn for its cursor (`kit/creso-kit-apple/src/fast/rest.rs`): its last frame has none, and a small layer above it is shown and hidden. A frame that is the same as the one before is not drawn either. The first frame after a rest takes no longer than others.
- **So nothing may draw a resting window all the time.** An animation, or an entity that is notified every second and changes a pixel, brings the 104 MiB back for as long as it runs. An agent at work does that as well.
- **Window images:** macOS needs two, 20 MiB each for a window of 1440×900 points on a Retina display. A window that was hidden for five seconds keeps the one that Mission Control shows (`fast/hidden_window.rs`).
- **The buffers for scene data** start with 512 KiB instead of 2 MiB and double when a frame needs more.
- **Freed memory** goes back to the system without our help. `malloc_zone_pressure_relief` found nothing to release after indexing, after closing a 10 MB file, and after scrolling through a long chat, so `crate::memory::release_soon` does nothing on macOS.
- **Tried and dropped:** ordering the functions by use as on Linux. Apple's linker can do it (`-order_file`), but program code is not part of the footprint. It stayed the same (109.2 and 109.4 MiB), and resident memory changed by less than it differs between two launches. Starting the glyph atlas at 512×512: the glyphs of one window do not fit, and with the second texture it needs more than before.

## Memory under terminal load (1.4.0)

Each build ran three 15-second `seq` tests in the integrated terminal on an Apple M3 Pro with the CresoEdit workspace open.

| Build | Resident memory (per-run medians) | macOS memory footprint |
| --- | ---: | ---: |
| 1.3.0 | 383–385 MiB | 427–428 MiB |
| 1.4.0 | 249–250 MiB | ≈383 MiB |

See the [1.4.0 changelog](../CHANGELOG.md#140) for the changes behind these numbers, such as on-demand Tree-sitter grammars (28 installed language packs: ~334 MB → ~5 MB at startup) and a smaller app binary (97.0 MiB → 58.7 MiB).

## Project operations

| Operation | Local measurement |
| --- | ---: |
| Build the Quick Open file list of the CresoEdit workspace with gitignore | ≈18 ms |
| Search the workspace for `fn scan_project_files` | ≈8 ms |
| Search a generated tree of 2,000 files (about 64 MiB) | ≈9 ms |

These are debug-build measurements from December 11, 2026 on Linux; release builds are typically faster. Timings vary with the project, machine, and filesystem cache. Reproduce them with:

```bash
cargo test --locked -p creso-projects --test perf_smoke -- --ignored --test-threads=1
```

## Chat store for several programs

`crates/creso-agents/src/chat_files.rs`, measured on December 29, 2026 with 500 active chats of 300 messages (about 90 MB) in one project, on Linux with btrfs on an SSD, release profile, median of 7 runs:

| | Store up to 4.6 | New store |
|---|---|---|
| List the chats of the project | 262 ms (reads all messages) | 2.8 ms |
| Save one chat | 82 ms (writes all active chats, not flushed to disk) | 10 ms (this chat, flushed to disk) |
| Load one chat | | 0.09 ms |
| Take over all chats, once | | 0.7 s |
| Take over again without changes | | under 0.01 ms |

Files are flushed to disk 16 at a time during the takeover; one by one it took 4.6 s. Measure the new store again with `cargo test --release -p creso-agents --lib chat_files::tests::measure -- --ignored --nocapture`.

## Editor comparison

The comparison of CresoEdit 5.0 with Zed and VS Code on Linux, with its method, is on [edit.creso.dev/performance](https://edit.creso.dev/performance/#compared-with-other-editors). To compare running editors on a Mac yourself, use the script below. It reads the macOS memory footprint (the *Memory* value in Activity Monitor) of the whole process tree.

Run the comparison from macOS Terminal, with the terminal in this repository. Open one window per editor, match their window sizes and display, and close agent chats and integrated terminals. For the empty-window baseline, use no open project or files. For the project comparison, open the CresoEdit repository and the same files in each editor. Let both editors settle for two minutes before starting each run.

```bash
python3 -I scripts/bench-editors.py --attach "CresoEdit,Zed" --scenario "Empty window, no project"
python3 -I scripts/bench-editors.py --attach "CresoEdit,Zed" --scenario "CresoEdit repository, README.md and crates/creso-core/src/lib.rs open"
```

Attach mode takes three samples from the running processes and writes Markdown and JSON reports to `target/bench/attach-*`. It sums the physical footprint of the main process, its descendants, and detached helpers in the app bundle. Keep the empty-window run separate from the project run. The report uses the scenario label you supply, so confirm the editor state before each run.

Without `--attach`, the script launches each editor itself with a throwaway profile and the same shallow clone of this repository (`README.md` open). CresoEdit gets its own temporary home folder with the first-run setup marked as done, so its window shows the project like the other editors and a CresoEdit you have open keeps its settings and session. To measure a build outside `/Applications`, pass the bundle:

```bash
CRESO_BUNDLE_DIR="$PWD/target/agent-bundle/CresoEdit.app" ./scripts/bundle-macos.sh
python3 -I scripts/bench-editors.py --include-cresoedit \
  --app "CresoEdit=$PWD/target/agent-bundle/CresoEdit.app"
```

### On Linux

The same script runs on Linux under Hyprland. It finds VS Code, Cursor, Zed, and Sublime Text in their usual install folders; point it at any other copy with `--app "Name=/path/to/binary"` (repeatable; for Zed the `zed-editor` binary, for VS Code the `code` binary inside its folder):

```bash
python3 -I scripts/bench-editors.py --include-cresoedit --app "CresoEdit=$HOME/.local/bin/cresoedit"
python3 -I scripts/bench-editors.py --only "CresoEdit,Zed" --include-cresoedit \
  --app "Zed=$HOME/.local/zed.app/libexec/zed-editor"
```

- Every launch gets throwaway XDG folders, its own runtime directory, and a fresh profile, so an editor you have open (CresoEdit included) is neither used nor touched. CresoEdit's throwaway config marks the first-run setup as done. The windows open on the hidden workspace `special:bench` and never appear on screen.
- The script counts a process as part of a launch when its environment carries the launch's marker or its command line names the launch's profile folder, plus all their children. It only ever stops those processes.
- Memory is the summed **PSS** of the process tree (`/proc/<pid>/smaps_rollup`): shared pages are split between the processes that map them, the closest Linux match to the macOS footprint. RSS is in the report as well. Startup ends when Hyprland lists the first window of the launch.
- `--attach "CresoEdit,Zed"` samples running editors by their executable, as on macOS.
- Other compositors and X11 are not supported yet.

### On Windows

The same script runs on Windows 10 1809 and later (Windows 11 x64 tested), from PowerShell or Git Bash, with only the Python standard library. It finds CresoEdit (`%LOCALAPPDATA%\Programs\CresoEdit`), VS Code, Cursor, and Zed in their per-user and machine-wide folders and Sublime Text in `C:\Program Files\Sublime Text`; `--app "Name=C:\path\to\editor.exe"` (repeatable) points at any other copy:

```powershell
python -I scripts/bench-editors.py --only "Zed,Visual Studio Code"
python -I scripts/bench-editors.py --attach "CresoEdit,Zed" --scenario "Empty window, no project"
```

- **CresoEdit.** A release build reads its settings, session, and instance lock from the real `%APPDATA%` and has no isolated profile, so a launch would use your profile and hand its window to a CresoEdit you have open. The script therefore launches only a build that knows `CRESO_DEBUG_PROFILE` and skips the installed release build with a note. Measure the release build with `--attach`, or build an isolatable, optimized copy (debug assertions add some overhead, so label such numbers):

  ```powershell
  cargo build --release --locked -p creso-app --config profile.release.debug-assertions=true
  python -I scripts/bench-editors.py --only "CresoEdit,Zed" --include-cresoedit --app "CresoEdit=$PWD\target\release\cresoedit.exe"
  ```

- **Isolation.** Every launch gets a throwaway profile: VS Code and Cursor `--user-data-dir` and `--extensions-dir` (which also gives them their own instance), Zed `--user-data-dir`, CresoEdit `CRESO_DEBUG_PROFILE` with the first-run setup marked as done, the others their own `APPDATA` and `LOCALAPPDATA`. Zed hands even such a launch to a Zed you have open, so Zed, Sublime Text, and unknown editors are skipped while they run; quit them first.
- **Processes.** Each launch starts suspended in its own Job Object, so every process it starts belongs to it. A process that leaves the job still counts when its command line names the launch's profile folder, and so do the children of every member. Only these processes are ever stopped: first their windows are asked to close, then the job is ended.
- **Metrics.** Startup ends when the launch has a visible top-level window. Memory is the summed **private working set** of the launch's processes, the *Memory* column of Task Manager; the working set (comparable to RSS) is in the report as well. Idle CPU comes from `GetProcessTimes` (100 % = one core). Attach mode samples a running editor by its executable and that process's children.
- **Screen.** Windows start minimized and without focus where the editor allows it. VS Code, Zed, and CresoEdit ignore that and open a normal, focused window, so the run takes over the screen: do not type meanwhile, and prefer a separate machine, VM, or Windows user session.
- **Virtual machines.** The report header names a hypervisor it recognizes. Startup and idle CPU depend on the GPU, which a guest does not have, so numbers from a VM are not comparable with a real PC.
