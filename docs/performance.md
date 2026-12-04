# Performance

CresoEdit's interface runs on [GPUI](https://www.gpui.rs/) and renders on the GPU. File I/O, project indexing, text search, Git, Tree-sitter setup, and subprocesses run on a background executor, so the editor keeps responding while they work.

## Release budgets

`./scripts/bench.sh` builds a release binary, launches it several times, and records startup time and process-tree memory. With `--check-budgets` it fails when a budget is exceeded:

| Metric | Budget |
| --- | ---: |
| Median startup, exec → first window | ≤ 800 ms |
| Idle process-tree memory (RSS) after 30 s | ≤ 220 MiB |
| Idle CPU | ≤ 2 % |
| Release binary size | ≤ 75 MiB |

```bash
./scripts/bench.sh --check-budgets
```

Reports are written to `target/bench/`. Run `./scripts/bench.sh --help` for all options.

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
| Index the CresoEdit workspace, about 2,000 files with gitignore | ≈81 ms |
| Search the workspace for `fn scan_project_tree` | ≈104 ms |
| Read and count lines in a 50 MiB text file | ≈73 ms |

These are debug-build measurements from November 29, 2026; release builds are typically faster. Timings vary with the project, machine, and filesystem cache. Reproduce them with:

```bash
cargo test --locked -p creso-projects --test perf_smoke -- --ignored --test-threads=1
```

## Editor comparison

Measured on December 4, 2026 on an Apple M3 Pro (18 GB RAM, macOS 26.6.2) with [`scripts/bench-editors.py`](../scripts/bench-editors.py). CresoEdit will be added with the next release.

### After two minutes

Memory and CPU of the whole process tree two minutes after the first window, when background indexing has had time to settle.

| Editor | Memory footprint | Idle CPU | Processes |
| --- | ---: | ---: | ---: |
| Zed 1.31.0 | 98 MiB | 0.8 % | 2 |
| Sublime Text 4 (Build 4215) | 156 MiB | 0.0 % | 2 |
| Antigravity 2.38.0 | 793 MiB | 29.8 % | 11 |
| Visual Studio Code 1.149.0 | 922 MiB | 4.2 % | 11 |
| Devin Desktop 3.16.16 (formerly Windsurf) | 1,152 MiB | 3.4 % | 14 |
| Cursor 3.33.17 | 1,442 MiB | 9.9 % | 17 |

### Startup and first 30 seconds

| Editor | Startup to first window | Memory footprint after 30 s | Idle CPU after 30 s | App size |
| --- | ---: | ---: | ---: | ---: |
| Visual Studio Code 1.149.0 | 343 ms | 1,213 MiB | 14.5 % | 988 MiB |
| Sublime Text 4 (Build 4215) | 400 ms | 156 MiB | 0.0 % | 140 MiB |
| Zed 1.31.0 | 406 ms | 98 MiB | 1.0 % | 181 MiB |
| Devin Desktop 3.14 (formerly Windsurf) | 440 ms | 1,265 MiB | 49.7 % | 1,275 MiB |
| Cursor 3.33.17 | 479 ms | 1,712 MiB | 25.9 % | 1,442 MiB |
| Antigravity 2.38.0 | 1,350 ms | 916 MiB | 34.7 % | 516 MiB |

### Method

- **Same setup for every editor.** Each editor opens the same fresh, shallow clone of this repository with `README.md`, using a new isolated profile and no user extensions. Built-in extensions (Git, Markdown) stay on. No one is signed in, so AI features stay idle apart from background work the editor starts on its own, such as code indexing.
- **Startup** is the time from launching the executable until its first on-screen window appears in the macOS window list: the median of five runs after one discarded warm-up run. A window can appear before its contents finish loading.
- **Memory footprint** is the macOS physical footprint (`footprint`, the value Activity Monitor shows as *Memory*), summed over the editor's process tree. Summed RSS is also recorded in the JSON report, but it counts shared memory more than once.
- **Idle CPU** is averaged over 10 seconds; 100 % equals one core.
- **30-second values** are the median of three launches; **two-minute values** come from one launch.
- Devin Desktop and Antigravity updated themselves between runs; the table lists the version each value was measured with. Detached crash-report helpers are not counted (a few MiB each).

### Reproduce

Close the editors you want to measure, then run:

```bash
python3 -I scripts/bench-editors.py                      # all installed editors, 30 s settle
python3 -I scripts/bench-editors.py --settle 120 --runs 1 --mem-runs 1
python3 -I scripts/bench-editors.py --only "Zed,Cursor"
```

The script skips any editor that is already running, so open sessions stay untouched. Reports (Markdown and JSON) are written to `target/bench/`. Windows open and close on screen during the run; keep the Mac otherwise idle.
