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

A side-by-side comparison with other editors will be published together with the next CresoEdit release. It will measure every editor in its normal, signed-in setup with the same project open, using the macOS memory footprint (the *Memory* value in Activity Monitor) of the whole process tree.

Run the comparison from macOS Terminal, with the terminal in this repository. Open one window per editor, match their window sizes and display, and close agent chats and integrated terminals. For the empty-window baseline, use no open project or files. For the project comparison, open the CresoEdit repository and the same files in each editor. Let both editors settle for two minutes before starting each run.

```bash
python3 -I scripts/bench-editors.py --attach "CresoEdit,Zed" --scenario "Empty window, no project"
python3 -I scripts/bench-editors.py --attach "CresoEdit,Zed" --scenario "CresoEdit repository, README.md and crates/creso-core/src/lib.rs open"
```

Attach mode takes three samples from the running processes and writes Markdown and JSON reports to `target/bench/attach-*`. It sums the physical footprint of the main process, its descendants, and detached helpers in the app bundle. Keep the empty-window run separate from the project run. The report uses the scenario label you supply, so confirm the editor state before each run.
