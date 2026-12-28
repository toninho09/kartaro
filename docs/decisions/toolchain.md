# Toolchain and build decisions

## T-01 — Performance targets

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: First frame < 100 ms. 120 fps with 5,000 cards. An agent change shows in the GUI in < 250 ms. Idle RAM < 60 MB.
- **Reason**: Performance is a product requirement. The numbers come from kanzo-like use.
- **Note**: Measured on 2026-12-19 with `scripts/perf.py` (release, 5,000 cards): first frame 170–200 ms (target not met); agent change visible in 43–51 ms (met); idle 96 MB RSS (target not met); 60 fps on a 60 Hz display (120 Hz not tested). See `docs/pending.md`.

## T-02 — Toolchain `beta` (Rust 1.101)

- **Date**: 2026-12-19 · **Status**: Changed (the plan said Rust 1.100 stable)
- **Decision**: `rust-toolchain.toml` uses `beta`.
- **Reason**: GPUI 0.3.0 uses `str::trim_prefix` and `mem::DropGuard`, which are stable from Rust 1.101. A vendored patch of `gpui-macros` fixed only one of the two. So it was removed.
- **Follow-up**: Done on 2026-12-25. See T-25.

## T-03 — `runtime_shaders`

- **Date**: 2026-12-19 · **Status**: Changed (the plan compiled shaders at build time)
- **Decision**: Enable the `runtime_shaders` feature of `gpui_platform`.
- **Reason**: The machine has no Xcode `metal` tool (`xcrun: error: unable to find utility "metal"`).
- **Cost**: Shaders compile at start. This adds time to the first frame.

## T-04 — Small debug info in the dev profile

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `profile.dev`: `debug = "line-tables-only"`. Dependencies: `debug = false`, `opt-level = 2`.
- **Reason**: The disk filled during the first full build. Dependencies with `opt-level = 2` keep the debug GUI usable.

## T-05 — `make` targets for agents

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: A `Makefile` wraps the cargo commands. Each target prints one line on success and only the errors on failure. `make check` runs format, clippy and tests. `test-core` and `test-mcp` do not build GPUI.
- **Reason**: Fewer tokens for agents and the same commands for everyone. This is the local CI of the plan.

## T-06 — `font-kit` feature

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: Enable the `font-kit` feature of `gpui_platform`.
- **Reason**: Without it, `gpui_platform_macos` uses `gpui::NoopTextSystem`. The window showed no text at all.

## T-07 — Screenshots with `render_to_image`

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: An optional cargo feature `screenshot` adds `kartaro --screenshot <path>`, `--open <id>` and `cmd-shift-s`. It uses GPUI `Window::render_to_image`. `make shot` and `make docs-shots` use it.
- **Reason**: The user asked for screenshots for docs and development. `render_to_image` needs no macOS screen recording permission, so agents can use it too. The API is only in `gpui/test-support`, so the feature is off by default.

## T-08 — Global shortcut with the Carbon framework

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The global shortcut uses `RegisterEventHotKey` and `InstallEventHandler` from the Carbon framework through a small `extern "C"` block in `crates/gui/src/menubar.rs`. No hotkey crate. The key codes are the US ANSI virtual key codes.
- **Reason**: `objc2` does not cover the C API of Carbon, and no `objc2-carbon` crate is in the local cargo cache. A direct framework link needs no new dependency. The pattern `cmd`/`ctrl`/`alt`/`shift` + key is the common one.

## T-09 — CI: GitHub Actions runs `make check`

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: `.github/workflows/check.yml` runs `make check` (format, clippy, tests) on each push and each pull request. The job runs on `macos-latest`, because the GUI uses AppKit and the tests of the CLI start the binary. The toolchain is the channel of `rust-toolchain.toml` (`beta`) with `rustfmt` and `clippy` (`dtolnay/rust-toolchain`). `Swatinem/rust-cache` caches the build. The CI only checks: it does not push, make a release or publish.
- **Reason**: The review found no CI. A check on each push finds a format error, a clippy warning or a test that fails before a merge. One workflow with `make check` keeps the same checks locally and in the CI (T-05).
- **Consequence**: A change of the channel in `rust-toolchain.toml` needs a change of the `toolchain` input in the workflow. The action `dtolnay/rust-toolchain` reads only its inputs: the workflow uses `@master` with `toolchain: beta` and `components: rustfmt, clippy`. The job takes minutes because it builds the GUI. Change the channel of the action to `stable` when Rust 1.101 is stable (T-02).

## T-10 — The screenshots of the docs have a width of 1400 px

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: `scripts/docs-shots.sh` resamples each screenshot of `docs/images` to a width of 1400 px with `sips` after the capture. The 10 files keep their names (`board`, `task`, `code`, `settings`, `waiting`; `-light` and `-dark`).
- **Reason**: A capture has 2800 px and up to 4.8 MB. The 10 files had 26.4 MB in total, and GitHub loaded them slowly. At 1400 px, the total is 1.9 MB and the text of a diff stays readable.

## T-11 — `alacritty_terminal` for the embedded terminals

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The GUI uses `alacritty_terminal` 0.26 (Apache-2.0) for the PTY, the VT parser and the grid of the terminals (G-87). Kartaro draws the grid with GPUI (`crates/gui/src/terminal.rs`). Only the GUI crate has the dependency.
- **Reason**: A VT parser and a PTY are much work and have many edge cases. Zed and other GPUI apps use the same crate. The core, the MCP server and the CLI do not need it.

## T-12 — Line coverage of 90% for core, MCP and CLI

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: `make coverage` runs `cargo llvm-cov` on the workspace and fails when a source file of `crates/core`, `crates/mcp` or `crates/cli` has less than 90% of its lines covered. The GUI crate is not in the measure. The GUI tests cover its pure logic (Markdown copy, theme colors, sounds, terminal keys, menu bar text). `make check` does not run `make coverage`, because the instrumented build is slow.
- **Reason**: Decision of the human (2026-12-21). The GUI code is mostly GPUI views. A test of the views needs a window and is large and fragile. The core, the MCP server and the CLI have the business rules.

## T-13 — Release workflow for macOS arm64

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: `.github/workflows/release.yml` builds `cargo build --release --locked -p kartaro` for `aarch64-apple-darwin` on `macos-15` with the `beta` toolchain. It packages `kartaro-<version>-aarch64-apple-darwin.tar.gz` (the binary, `README.md`, the two licenses and `BUILD-INFO.txt`) and a `.sha256` file. A push of a `v*` tag publishes a GitHub Release with these files and generated notes. A manual run only builds the archive. The tag must agree with the version in `Cargo.toml`, else the job fails. The binary has no Apple signature and no notarization.
- **Build time**: `check.yml` and `release.yml` use `sccache` (GitHub Actions cache) and `rust-cache`. `check.yml` runs once for each push: a pull request runs it only for a branch of a fork. A new push stops the old run of the same branch.
- **Reason**: Decision of the human (2026-12-21): the same model as the release workflow of the project `sqln`. The GUI uses AppKit, thus there is no Linux build. A signature needs a paid Developer ID certificate.

## T-14 — Linux in the check and release workflows

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: `check.yml` and `release.yml` use a matrix: `macos-15` and `ubuntu-24.04`. The release has a second archive, `kartaro-<version>-x86_64-unknown-linux-gnu.tar.gz`, with the same content and a `.sha256` file. The release job publishes only when the two builds pass. This changes the "macOS only" part of T-09 and T-13.
- **Reason**: The human asked for it (2026-12-21). Kartaro runs on Linux (G-95).
- **Found by the check on Ubuntu**: `kill -KILL -<pgid>` of procps 4.0.4 reads the group incorrectly and can kill all the processes of the user. The time limit of the check command now uses `kill -s KILL -- -<pgid>` of `sh`.
- **Consequence**: The Linux binary needs glibc 2.39 or newer. There is no Linux arm64 build and no `.deb`, AppImage or `.desktop` file.

## T-15 — Linux packages

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: `scripts/package-linux.sh` makes the Linux files of a release: the archive (now with `kartaro.desktop` and `kartaro.png`), `kartaro-<version>-x86_64.AppImage`, and a `PKGBUILD` for the AUR package `kartaro-bin`. The AppImage is the pinned `type2-runtime` 20251108 (with a checked SHA-256) and a squashfs of the binary, the desktop file and the icon. It has no system libraries, so it has the same requirements as the archive. The sources are in `packaging/`.
- **Executable path**: In an AppImage, `current_exe` is in a mount that goes away. `connect::kartaro_exe` gives the AppImage file, so "Connect" and "Run agent" write a path that stays.
- **Reason**: The human asked for it (2026-12-21).
- **Consequence**: The human publishes the `PKGBUILD` in the AUR, with an AUR account. There is no `.deb`, no `.rpm` and no arm64 build. This changes the consequence of T-14.

## T-16 — Homebrew formula

- **Date**: 2026-12-21 · **Status**: Changed by T-28
- **Decision**: The tap `toninho09/homebrew-tap` has the formula `kartaro`. It installs the macOS arm64 binary of the GitHub Release.
- **Reason**: The human asked for it (2026-12-21). Homebrew sets no quarantine flag on a formula, so the user does not need `xattr` and the project does not need a paid Apple certificate.
- **Consequence**: Each release needs a new `url` and `sha256` in the tap. The formula has no Linux part, because v0.2.0 has no Linux binary.

## T-17 — More Clippy rules and `cargo-deny`

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: `Cargo.toml` turns on `unwrap_used`, `dbg_macro`, `todo` and `redundant_clone` for all the crates. `make deny` checks the security, the licenses and the sources of the dependencies, in its own CI job. `make check` does not run it.
- **Reason**: The human asked for it (2026-12-22). The release build uses `panic = "abort"`, so an `unwrap()` that fails closes the app. No check looked at the dependencies. `make check` must work with no network.
- **Consequence**: The CI can fail with no change in the code, when a dependency gets a security report. `deny.toml` accepts duplicate versions, because GPUI needs them, and MPL-2.0, which applies only to the files of that dependency.

## T-18 — Screenshots on Linux

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: On Linux, the `screenshot` feature reads the pixels of the window from the X server with `x11rb`. The Makefile removes `WAYLAND_DISPLAY`, so the board uses X11 or XWayland.
- **Reason**: The human asked to repair `make shot` on Linux. GPUI 0.3 has no `render_to_image` there, and a Wayland compositor does not give the pixels of a window to a program. GPUI already uses `x11rb`, so the release has no new dependency.

## T-19 — Small docs and a context budget for the agents

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: `docs/gui.md` and `docs/business-rules.md` are indexes. Their text is in `docs/gui/` and `docs/business-rules/`, one file for each area. The finished work is in `docs/pending-done.md`. `AGENTS.md` has a "Context budget" section.
- **Reason**: The human asked for agents that use only the necessary tokens. In 40 conversations, about 87% of the tool output came from commands and tools that read files, and 310 of 354 `Read` calls had no line limit.
- **Consequence**: A new section goes in the file of its area, and the index gets its name. The numbers of the business rules do not change.

## T-20 — `make docs-shots ONLY=` makes only the named screenshots

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: `make docs-shots` takes an optional `ONLY` variable with image names, for example `ONLY="board task-dark"`. A name is `<name>` (the two themes) or `<name>-light` / `<name>-dark` (one theme). With no `ONLY` the run makes all the images, as before. The script checks the names, then captures and resamples only the selected images.
- **Reason**: A full run opens the app 54 times (27 names in 2 themes). An agent that changes one view waited for all of them, and the windows opened on the screen of the human. The run also changed images that the change did not affect, and the agent had to sort them out before the commit.
- **Consequence**: An unknown name prints the valid names and fails before a window opens. The script still makes all the sample data, also for one image, because the captures share one board.

## T-21 — The landing page is static files in `landingpage/`

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: `landingpage/` has the landing page: HTML, CSS and JavaScript with no build and no dependency. The page has English and Portuguese. The English text is in `index.html` and the Portuguese text is in `i18n.js`. The fonts (SIL Open Font License) and the images are in `landingpage/assets/`. `.github/workflows/pages.yml` publishes the folder to GitHub Pages (`https://toninho09.github.io/kartaro/`) when it changes on `main`.
- **Reason**: The human asked for a landing page (2026-12-24). A page with no build opens from the disk and works on each static host.
- **Consequence**: The screenshots are WebP copies of `docs/images/*.png`; `make docs-shots` updates them (T-24). A change of a text needs the two languages. The page can tell only about features that are in the release of `main`. A new address needs a change of the `canonical` and `og:` tags in `index.html`.

## T-22 — Windows installer

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: The release has `kartaro-<version>-x86_64-setup.exe` and its `.sha256` file. Inno Setup 6 makes it from `packaging/windows/kartaro.iss`, with the files of the `.zip`, which stays. It installs in `%LOCALAPPDATA%\Programs\Kartaro` for one user. It adds a Start menu shortcut, the folder to the `PATH` of the user (an option, on at the start) and a desktop shortcut (an option, off at the start). `release.yml` installs, runs and removes it before the upload.
- **Reason**: The human asked for an installer (2026-12-24). The runner `windows-2025` has Inno Setup. An installation for one user needs no administrator. The path does not change with the version, so the MCP configuration of the agents stays correct after an update.
- **Consequence**: The installer has no signature, so Windows SmartScreen can show a warning. The uninstaller does not delete `.kartaro` and does not remove Kartaro from the configuration of the agent CLIs. An open Kartaro, or an agent with `kartaro mcp`, locks the file `kartaro.exe`. The installer then asks to close it. The uninstaller asks the user to quit it and removes nothing before that; with no window it stops with the exit code 1.

## T-23 — The landing page uses the demo of the visitor, and has a command palette

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: The page shows the real board with a bar between the dark and the light theme. The answers and the approvals of the visitor in the demo come back as notes of the memory and as lines of a receipt. A section shows one card as the human sees it and as the agent reads it (MCP). `Ctrl K` opens a command palette, which is also the menu on a small screen. A click on a screenshot opens it large. The address accepts `?lang=pt` and `?lang=en`, and the address wins over the saved language.
- **Reason**: The human asked for a review of the page, with freedom to add to it (2026-12-24). The page did not show the board, and a screenshot was too small to read on a phone.
- **Consequence**: The two images of the board (`team-board-dark`, `team-board-light`) must have the same size. The MCP text comes from "Examples" in `docs/mcp.md`: when the reply format changes, change the page too. The install command for Linux reads the last release from the GitHub API, so the name of the file must continue to end with `linux-gnu.tar.gz`. `preview.png` is a capture of the first screen: make it again when the hero changes.

## T-24 — `make docs-shots` updates the images of the landing page

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: `scripts/landing-images.sh` reads the names of the images in `landingpage/index.html` and makes `landingpage/assets/img/<name>.webp` from `docs/images/<name>.png`. `make docs-shots` runs it at its end, and `make landing-images` runs only this step. The files of the page have the names of `docs/images`, with the theme.
- **Reason**: The human asked for it (2026-12-24). The copies by hand became old when the GUI changed. With the same names there is no second list of images.
- **Consequence**: `make docs-shots` needs ImageMagick on macOS too, because `sips` does not write WebP. A name in `index.html` with no PNG in `docs/images` is an error. `preview.png` is a capture of the page, not of the app, so it stays manual.

## T-25 — Toolchain `stable`

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: `rust-toolchain.toml`, `check.yml` and `release.yml` use `stable`. This replaces T-02 and the `beta` parts of T-09 and T-13.
- **Reason**: Rust 1.101 is stable from 2026-12-24. On that day `beta` became 1.102, and a Clippy lint of 1.102 stopped the CI (`crates/cli/src/args.rs`, stack space of code that a `clap` macro makes).
- **Consequence**: The build needs Rust 1.101 or later. An older `stable` needs `rustup update stable`.

## T-26 — The landing page opens in English and shows the features of 0.7.0

- **Date**: 2026-12-27 · **Status**: Accepted
- **Decision**: The landing page opens in English. It does not read the language of the browser. `?lang=pt` and the saved choice of the visitor still select Portuguese. The page has new parts: a team with a reserve agent, the order of the reviewers, the sandbox on and off, an example alert and the timeline of a plan. The palette has a command for the team and one for the sandbox.
- **Reason**: The human asked for the two changes (2026-12-27). The page did not show the features of 0.7.0.
- **Consequence**: The text about the sandbox gives its limits and links to `docs/guide.md#sandbox`: when the sandbox changes, change the page too. The order of the reviewers follows P-122 and P-124.

## T-27 — `make deny` ignores the report of `zbus` 5

- **Date**: 2026-12-27 · **Status**: Accepted
- **Decision**: `deny.toml` ignores `RUSTSEC-2026-0724`, and only this report. `zbus` 6 is at 6.9.0, which has the fix.
- **Reason**: GPUI 0.3.0 and `ksni` also need `zbus` 5, which has no fix. The report is a denial of service from a local program, on Linux only: the app can lose its connection to D-Bus. The human accepted the exception (2026-12-27).
- **Consequence**: `make deny` does not show this report for any version of `zbus`. Remove the exception when no crate uses `zbus` 5 (`docs/pending.md`).

## T-28 — macOS app bundle and Homebrew cask

- **Date**: 2026-12-27 · **Status**: Accepted (changes T-16)
- **Decision**: The macOS release has `Kartaro.app` in `kartaro-<version>-aarch64-apple-darwin.zip`, the archive `kartaro-<version>-aarch64-apple-darwin.tar.gz` and the cask `kartaro.rb`. `scripts/package-macos.sh` makes the three files from the templates `packaging/macos/Info.plist` and `packaging/homebrew/kartaro.rb`. The bundle identifier is `com.toninho09.kartaro`. The tap `toninho09/homebrew-tap` replaces the formula with the cask: `app "Kartaro.app"` puts the app in `/Applications`, and `binary` links `kartaro` in `$(brew --prefix)/bin`. The app has no Apple signature: the binary keeps the ad hoc signature of the linker. The cask has a `postflight_steps` block that removes the quarantine flag after each install and upgrade: `run "/usr/bin/xattr", args: ["-dr", "com.apple.quarantine", "{{appdir}}/Kartaro.app"]`.
- **Reason**: The human asked for an app that is in the list of applications, Launchpad and Spotlight (2026-12-27). A formula installs a binary only. A bundle also gives the app an icon, its name in the Dock and a bundle identifier, which the click on a notification needs (G-26). A quarantine flag stops an app that has no Apple signature: in the test, `kartaro --version` ended with `Killed: 9`, and `open` showed the Gatekeeper block. Homebrew 7.0.22 has no `--no-quarantine` option. The human chose a block in the cask over a manual `xattr` step in the docs and over a paid Apple certificate (2026-12-27). The first pull request of the tap (#24) used `postflight` and failed the `brew test-bot`: Homebrew `main` has the style rule `Cask/InstallSteps`, and `postflight` is an error there. The cask changed to `postflight_steps` (#25, 2026-12-28).
- **Consequence**: Each release needs a pull request in the tap that copies `kartaro.rb` to `Casks/kartaro.rb`. The first pull request deletes `Formula/kartaro.rb`. A user of the formula runs `brew uninstall toninho09/tap/kartaro` before the install of the cask, then `kartaro connect` again, because the path of the binary changes to `/Applications/Kartaro.app/Contents/MacOS/kartaro`. `postflight_steps` is verified with Homebrew 7.0.22. Run `brew style` on the cask before a release: `brew audit --strict` does not run the style rules of a tap. The quarantine argument of T-16 does not apply to the cask. A user of the `.zip` file removes the flag by hand (`docs/guide.md`). Not verified: Launchpad, Spotlight, `brew upgrade --cask` and the notification with the bundle (`docs/pending.md`).

## T-29 — SQLite does not count its memory, and the tests wait for a condition

- **Date**: 2026-12-28 · **Status**: Accepted
- **Decision**: `.cargo/config.toml` sets `LIBSQLITE3_FLAGS = "-DSQLITE_DEFAULT_MEMSTATUS=0"`. The fake agents of the CLI tests wait for the reply of the MCP server (`crates/cli/tests/common/mod.rs`). The core tests that need a later second wait for the change of the clock (`next_second` in `crates/core/tests/common/mod.rs`).
- **Reason**: The human asked for faster tests (2026-12-28). SQLite took one global lock for each allocation, and the test threads waited for each other. On a Mac with 8 cores, `workflow.rs` went from 16.7 s to 4.6 s in the first measure.
- **Consequence**: The flag is also in the release binary. `sqlite3_status` and `sqlite3_memory_used` give no memory data; Kartaro does not use them. A wait that proves that nothing occurs stays a fixed time. T-30 runs the test binaries at the same time.

## T-30 — The test binaries run at the same time, and a lock file has an explicit unlock

- **Date**: 2026-12-28 · **Status**: Accepted
- **Decision**: `make test`, `test-core`, `test-mcp` and `test-cli` use `scripts/test.sh`. It builds the tests with cargo, then runs some test binaries at the same time: half of the processors, and 2 or more (`JOBS` changes it). `LockFile` (`crates/core/src/lock.rs`) releases its lock in its drop.
- **Reason**: The human asked for faster tests (2026-12-28). On a Mac with 8 cores, the full suite went from 95 s to 46 s. Before the change of the locks, 1 to 4 core tests failed under this load. The close of a file does not release its lock while a copy of the open file exists, and a program that another thread starts has such a copy for a moment. Thus a merge, an alert or a start of an agent could find a lock with no owner. The script needs no new tool, so `cargo-nextest` is not in use.
- **Consequence**: `make test` prints one line, or only the output of the binaries that failed. The script does not run doc tests: the project has none. `make coverage` still runs the binaries one after the other.
