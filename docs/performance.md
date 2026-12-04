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

## Comparing editors

For a fair side-by-side comparison, use the same Mac, project, open files, and agent state. Record the median time to the first window and process-tree memory (RSS) after 30 seconds — the same method [`scripts/bench.sh`](../scripts/bench.sh) uses for CresoEdit.
