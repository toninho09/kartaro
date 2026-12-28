# Development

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

Run `make check` before a commit. It runs these three commands with short output:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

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
4. Run the target of the crate: `make test-core`.
5. Run `make check` one time, before you finish.

Times after a change in `crates/core/src/service.rs`, build included (Mac with 8 cores, 2026-12-28, approximate):

| Command | Time |
|---|---|
| `make test-core FILE=merge TEST=squash` | 5 s |
| `make lint` | 6 s |
| `make test-mcp FILE=mcp` | 8 s |
| `make test-cli FILE=cli` | 17 s |
| `make check` | 70 s |

- Give `FILE` when you know the file. With `TEST` alone, cargo builds all the test files of the crate.
- Test a rule in `core` when you can. A CLI test also builds the GUI.
- `make test-gui` takes about 9 s after a change in the GUI. Its first run took 3 minutes, because it built GPUI.
- To add a test, use an existing file in `tests/`. Each new file is one more binary to build and link.
Manual runs (`make run`, `make seed`) use `KHOME=/tmp/kartaro-dev`, not your real board.

## CI (GitHub Actions)

`.github/workflows/check.yml` runs `make check` on each push and each pull request (T-09). A second job runs `make deny` on Ubuntu (T-17). The first job runs on `macos-15` and `ubuntu-24.04`, because the GUI has code for each system (T-14). On Linux it first installs the libraries of GPUI with `apt-get`; the list is in the workflow. It installs `beta` with the `rustfmt` and `clippy` components through the inputs of the action, because the action does not read `rust-toolchain.toml`. It caches the build (`Swatinem/rust-cache`). A local `make check` that passes passes in the CI too. This workflow does not push, does not make a release and does not publish.

`.github/workflows/pages.yml` publishes `landingpage/` to GitHub Pages (`https://toninho09.github.io/kartaro/`) when the folder changes on `main` (T-21). A manual run on `main` publishes it again.

`rustfmt.toml`: `max_width = 120`, `use_small_heuristics = "Max"`.

## Tests on Windows

The job `windows` of the CI runs `make check` and gives a debug `kartaro.exe` as an artifact (A-28). To test the GUI from Linux, use the VM in [windows-vm.md](windows-vm.md).

## Make a release

A push of a `v*` tag publishes the release. Do these steps for each version:

1. On the branch of the version, change `version` in `Cargo.toml`. `make build` then updates `Cargo.lock`. Run `make check` and commit the two files.
2. Push the branch and open a pull request to `main` with the title `Kartaro <version>`. Wait for the workflow `check`.
3. Test the build of the release on the branch. This run publishes nothing. It keeps its files as artifacts for 14 days:

   ```sh
   gh workflow run release.yml --ref <branch>
   gh run list --workflow release.yml -L 1
   ```

   This step is necessary when the branch changes `release.yml`, `packaging/`, `scripts/package-linux.sh`, `scripts/package-macos.sh`, the toolchain or the dependencies. For other changes it is optional, because the run of the tag does the same build and publishes only when all the builds pass.
4. Merge the pull request. If `landingpage/` changed, the merge also publishes the page, so do the next step immediately.
5. Put the tag on the commit of the merge. The tag must agree with the version in `Cargo.toml`, else the build fails:

   ```sh
   git switch main && git pull
   git tag -a v<version> -m "Kartaro <version>"
   git push origin v<version>
   ```

6. When the run ends, look at the files in [Releases](https://github.com/toninho09/kartaro/releases): macOS (the archive, `Kartaro.app` in the `.zip` file and `kartaro.rb`), Linux, the AppImage, the `.zip` and the installer of Windows, the `.sha256` files and the `PKGBUILD`.
7. Update Homebrew (T-28): in `toninho09/homebrew-tap`, open a pull request that copies `kartaro.rb` of the release to `Casks/kartaro.rb`. The file has the new `version` and `sha256`. The first time, also delete `Formula/kartaro.rb`.

## Linux packages

`scripts/package-linux.sh <binary> <out>` makes the archive, the AppImage and the `PKGBUILD` (T-15). `release.yml` runs it after the release build. It needs `mksquashfs` (package `squashfs-tools`) and downloads the AppImage runtime. To publish in the AUR: copy the `PKGBUILD` of the GitHub Release to the AUR repository `kartaro-bin`, run `makepkg --printsrcinfo > .SRCINFO`, then commit and push the two files.

## macOS app bundle and Homebrew cask

`scripts/package-macos.sh <binary> <out> [build-info]` makes the macOS files of a release (T-28): the archive, `Kartaro.app` in a `.zip` file, and the cask `kartaro.rb` from the template `packaging/homebrew/kartaro.rb`. `release.yml` runs it after the release build. The bundle has `packaging/macos/Info.plist` (bundle identifier `com.toninho09.kartaro`) and an icon that `sips` and `iconutil` make from `packaging/linux/kartaro.png`. The binary keeps the ad hoc signature of the linker. The app has no Apple signature, so the cask has a `postflight_steps` block that removes the quarantine flag. Homebrew `main` refuses `postflight` (style rule `Cask/InstallSteps`).

To test the cask before a release, make a copy with `url "file:///tmp/kartaro-dist/<zip>"` in place of the `https` URL, put the copy in the `Casks/` folder of a tap, then run `brew style <tap>/kartaro`, `brew audit --cask --strict <tap>/kartaro` and `brew install --cask <tap>/kartaro`. `brew audit` alone does not run the style rules of a tap. Homebrew 7 refuses a cask given by a path.

## Windows installer

`packaging/windows/kartaro.iss` is the script of the installer (T-22). `release.yml` compiles it with the Inno Setup 6 of the runner, then installs, runs and removes Kartaro. `kartaro.ico` comes from `packaging/linux/kartaro.png`. To test a change on Linux, install Inno Setup in a new Wine prefix and run `ISCC.exe` with the options at the top of the script.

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
| `crates/web/tests/web/` | The web interface with real requests: the login, the origin of a write, the headers, the escaped text, the events. |
| `scripts/web-check.mjs` | The web interface in a real Chrome (`make web-check`): the live changes, the filter, the drag, the keys, the forms, the dialog, the settings, the phone. It needs Node 22 and is not in `make check`. `KEEP=1` keeps its data folder. `ONLY="settings phone"` runs only these parts, so three runs at the same time do all the parts faster: `board writes dialogs`, `code merges` and `agents project settings phone`. |
| `crates/cli/tests/cli.rs` | Each CLI command on a temporary data folder: `project add/link/list/rename/archive/delete`, `add`, `list`, `move`, `done`, `comment`, `log`, `export`, the default project of a linked repo, and the errors. |

Do not use a fixed `sleep` to wait for a result: wait for the condition, with a limit. `crates/core/tests/common/mod.rs` has `next_second`, for a rule that compares times in seconds. `crates/cli/tests/common/mod.rs` has the shell functions of a fake agent that talks to `kartaro mcp` (T-29).

## Manual runs without touching your data

```sh
export KARTARO_HOME=/tmp/kartaro-test
kartaro project add api
kartaro add "Fix login" --priority P1
kartaro                 # GUI
```

## Screenshots

On Linux, the screenshots need an X server: X11, or XWayland in a Wayland session (T-18). `make docs-shots` also needs ImageMagick there.

Use screenshots to check the GUI and to update the docs. Agents can read the PNG files.

```sh
make shot                          # PNG of the GUI with the data in KHOME → screenshots/kartaro.png
make shot OPEN=api#1 OUT=/tmp/a.png  # open a task dialog first
make shot ACTIVITY=1 OUT=/tmp/a.png # open the activity panel first
make docs-shots                    # sample data → docs/images/<name>-{light,dark}.png, 27 names
make docs-shots ONLY=team-board    # only team-board-light.png and team-board-dark.png
make docs-shots ONLY="board task-dark"  # board in the two themes, task only in the dark theme
```

The names are `board`, `task`, `code`, `settings`, `waiting`, `review` (the list To review), `group` (swimlanes by priority), `filter` (the
filter chips), `select` (the selection bar), `quick-add`, `help` (the shortcuts), `guide` (Getting started), `my-tasks`, `palette`, `activity`
and `code-image` (an image of a code round large).

The names of the team are `team-board` (a project with plans and a workflow at work), `agents` (the view Agents),
`workflow` (the page Workflow), `plan-goal` (the dialog of the goal), `plan` (the page of a draft), `plans` (the tab
Plans), `plan-progress` (the progress of a plan), `plan-timeline` (the chart of that plan), `plans-timeline` (the chart of all the plans), `costs` (the tab Costs), `schedules`, `schedules-month` (the
calendar), `team-task` (a card at work in the workflow) and `team-code` (the code panel with the notes of a reviewer).

The images of `docs/images` have a width of 1400 px. `scripts/docs-shots.sh` resamples them with `sips` after the capture:
the capture has 2800 px and up to 4.8 MB, too heavy for a page of GitHub. The capture of the quick-add window is
smaller (840 px), so the script does not resample it.

At its end, `make docs-shots` runs `scripts/landing-images.sh`: each `assets/img/<name>.webp` in `landingpage/index.html` is a WebP copy of
`docs/images/<name>.png` (T-24). `make landing-images` does only this step. It needs ImageMagick, also on macOS. To add a screenshot to the
page, write its name in `index.html`. The image for the shared links (`preview.png`) is not a screenshot of the app: make it by hand.

- The `screenshot` cargo feature (`crates/gui`, `crates/cli`) enables `gpui/test-support`, because `Window::render_to_image` is only in that feature. On Linux it also adds `x11rb`. Do not use it for releases.
- The first build with the feature compiles GPUI again (about 2 minutes). Cargo keeps both builds, so later builds are fast.
- `scripts/docs-shots.sh` holds the sample data of the project `api`. `scripts/docs-team-seed.py` makes the data of the team in the project `checkout`: the plans, the runs of the workflow, the schedules, the conversations with their cost and a small git repository with two branches for the code rounds. Change them when the docs need other states.
- `screenshots/` is in `.gitignore`. `docs/images/` is not.

## Performance runs

```sh
make perf N=5000        # release build, 5,000 cards, time to the first frame
scripts/perf.py target/release/kartaro /tmp/kartaro-perf-new --runs 5 --writes 10
```

`scripts/perf.py` works only on macOS. It starts the GUI some times and prints: the time from the process start to the first frame on the screen, the frame intervals and the CPU of a scroll of 3 s, the memory and the CPU of the idle GUI, and the time from a write of another process to the reload of the GUI. The home folder must not exist: the script does not delete it. The first run after a build is slow. Read the other runs.

Targets (T-01): first frame < 100 ms, 120 fps with 5,000 cards, agent change visible < 250 ms, idle RAM < 60 MB.
See [pending.md](pending.md) for the current numbers.

## Add a migration

1. Append a SQL string to `MIGRATIONS` in `crates/core/src/db.rs`.
2. Do not edit the old strings.
3. Add a test that opens a database and uses the new schema.

## Add an MCP tool

1. Add the method to `Service` in `crates/core/src/service.rs` or the `service_*.rs` of its area, with the rules and an event.
2. Add a test in `crates/core/tests/service.rs`.
3. Add the arguments in `crates/mcp/src/args.rs` and the tool in `crates/mcp/src/lib.rs` with `#[tool(description = "...")]`. Give it an `output_schema`. Return a `Reply` with a short text (`format.rs`) and the same data (`output.rs`).
4. Add the tool to [mcp.md](mcp.md).
