# Development

Other topics:

| File | Topics |
|---|---|
| [development/release.md](development/release.md) | CI, Tests on Windows, Make a release, Linux packages, macOS app bundle, Windows installer |
| [development/screenshots.md](development/screenshots.md) | Screenshots, Performance runs |

## Toolchain

- `rust-toolchain.toml` uses the `stable` channel (T-25).
  GPUI 0.3.0 uses `str::trim_prefix` and `mem::DropGuard`. These are stable only from Rust 1.101.
  If your `stable` is older, run `rustup update stable`.
- The GUI uses the `runtime_shaders` feature of `gpui_platform`. The Metal shaders compile when the app starts, so the build does not need Xcode.
  With Xcode installed (the `metal` tool), you can remove the feature. Then the start is faster.
- macOS or Linux (G-95). The CI and the release build run on the two systems (T-14).

## Build profiles (`Cargo.toml`)

| Profile | Settings |
|---|---|
| `dev` | `debug = "line-tables-only"`. Dependencies: `opt-level = 2`, `debug = false`. This keeps the GUI usable in debug and the `target` folder small. |
| `release` | `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `strip = true`. |

A full debug build needs about 5 GB of disk. A release build needs more.

## Checks

`make docs-for` lists the docs that your changed modules name, and shows if each doc changed.
With commits on a branch, use `make docs-for BASE=main`.

Run `make check` before a commit. It runs `scripts/platform-check.sh`, `scripts/migration-check.sh`, `scripts/docs-check.sh` (links, a `//! Doc:` line in each module, size of the reference docs and of their lines) and these three commands with short output:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The checks before the tests run at the same time (`make static`).

`make check-lite` is for the time when you work. It runs the same checks, but not the test files in `SLOW_TESTS` of the `Makefile` (T-d20261230-2). These files start many processes: git, agents, the sandbox. A new test file is in `make check-lite`. When the file starts many processes, add its name to `SLOW_TESTS`.

Clippy uses its default rules and the rules of `[workspace.lints.clippy]` in `Cargo.toml` (T-17):

| Rule | It finds |
|---|---|
| `unwrap_used` | `unwrap()` outside the tests. Return the error, use `let … else`, or use `expect` with the reason why it cannot fail. |
| `dbg_macro`, `todo` | Code that is not finished. |
| `redundant_clone` | A `clone()` that is not necessary. This rule can be wrong: then add `#[allow(clippy::redundant_clone, reason = "…")]` to the line. |

A new crate needs `[lints] workspace = true`. A new test file with helper functions needs `#![allow(clippy::unwrap_used)]`.

`make deny` checks the dependencies with `cargo-deny` (`cargo install cargo-deny --locked`) and `deny.toml`: known security problems, crates with no maintainer, licenses and sources. It is not a part of `make check`, because it needs the network and a new report can make it fail with no change in the code. Run it when you change a dependency. When a new license appears, ask the human before you add it to `deny.toml`.

`make` with no target lists all targets (`test-core`, `test-mcp`, `test-cli`, `build`, `run`, `seed`, `perf`, ...).
`make test-cli` runs only the tests of the CLI (`-p kartaro`). It builds the binary, thus the GUI.
The test targets run some test binaries at the same time (`scripts/test.sh`, T-30). `make test JOBS=1` runs them one after the other.

Each test target has two filters. Use them together for the shortest loop:

| Command | It runs |
|---|---|
| `make test-core FILE=merge` | `crates/core/tests/merge.rs`. Cargo builds only this test file. |
| `make test-core FILE="merge revert"` | Two test files. |
| `make test-core FILE=unit` | The tests in `crates/core/src/`. |
| `make test-core TEST=squash` | The core tests with `squash` in their name. |
| `make test-core FILE=merge TEST=squash` | The same, in one test file. |

The target fails when no test agrees with the filters.

### Fast development loop

1. Write the code. Run `cargo check -q -p kartaro-core` to see only the build errors.
2. Run the one test of your change: `make test-core FILE=merge TEST=squash`.
3. Run the file of your area: `make test-core FILE=merge`.
4. Run `make check-lite`. When you change the merge, the workflow, an agent or the sandbox, also run the test file of that area.
5. Run `make check` one time, before you finish.

Times after a change in `crates/core/src/service.rs`, build included (Mac with 8 cores, 2026-12-28, approximate):

| Command | Time |
|---|---|
| `make test-core FILE=merge TEST=squash` | 5 s |
| `make lint` | 6 s |
| `make test-mcp FILE=mcp` | 8 s |
| `make test-cli FILE=cli` | 17 s |
| `make check-lite` | 32 s, or 14 s with no change (2026-12-30) |
| `make check` | 70 to 100 s (97 s on 2026-12-30, with other programs in use) |

- Give `FILE` when you know the file. With `TEST` alone, cargo builds all the test files of the crate.
- Test a rule in `core` when you can. A CLI test also builds the GUI.
- `make test-gui` takes about 9 s after a change in the GUI. Its first run took 3 minutes, because it built GPUI.
- To add a test, use an existing file in `tests/`. Each new file is one more binary to build and link.
Manual runs (`make run`, `make seed`) use `KHOME=/tmp/kartaro-dev-<folder name>`, not your real board. Each checkout has its own board.

## Tests

| File | Covers |
|---|---|
| `crates/core/tests/service.rs` | Rules 1–7, concurrent claim (8 threads, one winner), owner rules, dependencies, events, `task_by_id`. |
| `crates/core/tests/merge.rs` | Rule 20: merge, squash, conflict, base branch, deletion of the branch. |
| `crates/core/tests/revert.rs` | The revert of a merge and of a squash, conflict, open target, rename of the branch, a plan with many merges. |
| `crates/core/tests/workflow.rs` | Rule 19: starts, limits, reviews, cancel, worktrees. |
| `crates/core/tests/backup.rs` | Daily copies, restore with an open connection, damaged database. |
| `crates/core/tests/journal.rs`, `crates/mcp/tests/journal.rs` | The service log of a process: writes, errors, panics, tool calls, no text of a card. |
| `crates/core/src/filter.rs` (unit) | Search parser. |
| `crates/core/src/repo.rs` (unit) | Remote normalization. |
| `crates/mcp/tests/mcp.rs` | Full agent loop with a real `rmcp` client. |
| `crates/cli/tests/cli.rs` | Each CLI command on a temporary data folder: `project add/link/list/rename/archive/delete`, `add`, `list`, `move`, `done`, `comment`, `log`, `export`, the default project of a linked repo, and the errors. |

Do not use a fixed `sleep` to wait for a result: wait for the condition, with a limit. `crates/core/tests/common/mod.rs` has `next_second`, for a rule that compares times in seconds. `crates/cli/tests/common/mod.rs` has the shell functions of a fake agent that talks to `kartaro mcp` (T-29).

## Manual runs without touching your data

```sh
export KARTARO_HOME=/tmp/kartaro-test
kartaro project add api
kartaro add "Fix login" --priority P1
kartaro                 # GUI
```

## Add a migration

1. Append a SQL string to `MIGRATIONS` in `crates/core/src/db.rs`.
2. Do not edit the old strings, and do not move them. `make migration-check` fails when a migration of `main` changes (T-d20261230).
3. Add a test that opens a database and uses the new schema.

## Add an MCP tool

1. Add the method to `Service` in `crates/core/src/service.rs` or the `service_*.rs` of its area, with the rules and an event.
2. Add a test in `crates/core/tests/service.rs`.
3. Add the arguments in `crates/mcp/src/args.rs` and the tool in `crates/mcp/src/lib.rs` with `#[tool(description = "...")]`. Give it an `output_schema`. Return a `Reply` with a short text (`format.rs`) and the same data (`output.rs`).
4. Add the tool to [mcp/tools.md](mcp/tools.md).
