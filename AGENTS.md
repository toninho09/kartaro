# AGENTS.md

Kartaro is a native kanban board (Rust, GPUI, macOS and Linux; Windows is experimental) that humans and AI agents share.
Humans use the GUI. Agents use MCP (`kartaro mcp`, stdio). Both open one SQLite file.

## Commands

Use `make`, not raw `cargo`. The targets print one line on success and only the errors on failure.

| Task | Command |
|---|---|
| All checks (run before you finish and before a commit) | `make check` |
| The checks without the slow test files (run while you work) | `make check-lite` |
| Format | `make fmt` |
| Fast tests while you work on one crate | `make test-core`, `make test-mcp`, `make test-cli`, `make test-gui` |
| One test file, or one test | `make test-core FILE=merge`, `make test-core FILE=merge TEST=squash` (`FILE=unit`: the tests in `src/`) |
| Line coverage (core, MCP, CLI ≥ 90% for each file) | `make coverage` |
| List the docs of your changed modules | `make docs-for` (`BASE=main`: with the commits of the branch) |
| Check the dependencies (run after you change one) | `make deny` |
| Build the binary | `make build` |
| Open the GUI with test data | `make seed run` |
| See the GUI (PNG you can read) | `make shot` (`OPEN=api#1` opens a task dialog) |
| Update the doc screenshots | `make docs-shots` (`ONLY="board task-dark"` makes only those; name the images that your change affects) |
| Test on Windows from Linux (VM) | `docs/windows-vm.md` |
| Make a release (only when the user asks) | `docs/development/release.md`, "Make a release" |
| List all decisions (ADRs) | `make decisions` |
| List all targets | `make` |

`make test-core` and `make test-mcp` do not build GPUI. `make test-cli` builds the binary, thus the GUI. Use the fast targets first. Run `make check` at the end.

While you work, run only the test of your change, with `FILE` and `TEST` (about 5 s, build included). Then run the file, then `make check-lite` (about 30 s). It does not run the tests with many processes (git, agents, sandbox): run their file when you change that code. `make check` takes 70 to 100 s: run it one time, at the end. Tips and times: `docs/development.md`, "Fast development loop".

## Context budget

All the text that you read stays in your context. Find the place first, then read only that part.

- For code, use the cheapest CodeGraph command that answers. Do not read again the source that it shows.
  1. You know a part of a name: `codegraph query <name>` gives the paths, the lines and the signatures (about 1 KB).
  2. You know the symbol: `codegraph node <symbol>` gives its source, its callers and its callees (1 to 6 KB). Add `-f <file>` when many symbols have the same name.
  3. You know the file: `codegraph node -f <file> --symbols-only` gives its list of symbols (5 to 10 KB).
  4. You need the flow between many symbols: `codegraph_explore` with their exact names. Each call gives about 20 KB, and a small `maxFiles` does not make it smaller.
- CodeGraph finds words, not meanings. Do not give it a question. When you do not know a name, find the topic in the docs first: the index of each area names the code files.
- Do not read a full file of more than 300 lines. Find the line with `grep -n`, then read that range. This applies to `cat` and `sed` too.
- Do not print many large files in one command.
- In `docs/`, read only the file that the `//! Doc:` line names. With no code yet, run `grep -rn '<term>' docs`, then read only that section. Or read the index `docs/README.md`.
- In `docs/decisions/`, only architecture decision records (ADRs) remain. `make decisions` lists them. Read the ADRs of an area before you change its architecture.
- For a diff, start with `git diff --stat`, then read one file at a time. A review still reads the full diff.
- These limits are for text that you do not need. Read more when the change needs it.

## Map

The entry points. To find other code, use CodeGraph ("Context budget"). Each module names its doc in a `//! Doc:` line (`grep '//! Doc:' <file>`): read only that file.

| Path | Content |
|---|---|
| `crates/core/src/service.rs` | All reads, writes and business rules. Start here: it has the create, the claim and the delete of the tasks. `service_query.rs` has the reads, `service_update.rs` the changes, `service_rows.rs` the SQL rows. `service_{project,reviewers,question,attachment,code,comment,event,team,team_memory}.rs` have the other parts of the board. |
| `crates/core/src/model.rs` | Types: `Status`, `Task`, `TaskUpdate`, `Actor`. `model/`: questions, code rounds, activity, dates. |
| `crates/core/src/db.rs` | Schema and migrations. |
| `crates/mcp/src/lib.rs` | MCP tools. `args.rs` has their arguments, `format.rs` makes the text replies, `output.rs` the structured content, `schema.rs` the small tool schemas. |
| `crates/gui/src/app.rs` | GUI state and the main render. `app/start.rs` makes the state, `navigation.rs` moves between the views, `keys.rs` has the shortcuts, `widgets.rs` the small shared elements. |
| `crates/cli/src/main.rs` | CLI commands. `args.rs` has their arguments, `watch.rs` has `kartaro watch`. |
| `packaging/`, `scripts/package-*.sh` | The files of a release for each OS: the archives, the AppImage, the Windows installer, `Kartaro.app` and the Homebrew cask (`docs/development/release.md`). |
| `crates/core/src/platform/`, `crates/gui/src/platform/` | All the code for one operating system. |
| `<file>/tests.rs`, `crates/*/tests/` | Unit tests of a file with many tests (else they are at its end), integration tests. |
| `docs/` | Documentation. `docs/README.md` is the index. `docs/decisions/` has only the ADRs. `docs/pending.md` lists open work. |

## Rules

1. Put business rules only in `Service` (`crates/core/src/service.rs`, `service_*.rs`). The GUI, MCP and CLI only call `Service`.
2. Each write is one `IMMEDIATE` transaction and records an event (`record(...)`).
3. Do not edit old entries in `MIGRATIONS`. Add a new entry at the end.
4. Each MCP reply has a short text (`crates/mcp/src/format.rs`) and the same data as structured content (`crates/mcp/src/output.rs`). When you change one, change the other.
5. Do not decide a business rule yourself. If a task needs a rule that `docs/` does not give, ask the human.
6. Do only what the task asks (YAGNI). Prefer the simplest code (KISS). Remove duplicates (DRY).
7. Write code comments and docs in ASD-STE100 Simplified Technical English: short sentences, active voice, one meaning for each word.
8. Follow the decision flow:
   - Explain a local decision in a code comment with the reason. Do not write a comment that only names a decision file.
   - An architecture decision record (ADR, `docs/decisions/`) is only for a decision that affects several modules or is hard to revert. Ask the human before you create one. A new ADR uses the next free number of its prefix (`docs/decisions/README.md`).
   - Before you change the architecture or a dependency, read the ADRs in `docs/decisions/`. Do not go against an accepted ADR without asking.
   - To change a decision, write a new ADR and mark the old one as `replaced by`. Do not edit the decision of an old ADR.
   - When you add open work, update `docs/pending.md`. Remove the entry when you finish the work.
9. When you change behaviour, update its owner doc in the same change (`docs/README.md`, "Which doc to change"). Do not copy the text to other docs. To edit the docs, wait until the code is ready, then: run `make docs-for`, find the sentence with `grep -n`, read only that section, and change only that sentence. When you add or move a doc, update its index and the `//! Doc:` lines. Keep a reference doc below 12 KB and a line below 500 bytes (`make docs-check`).
10. Do not use git worktrees.
11. NEVER add a `Co-Authored-By` line (or any other co-author or "Generated with" line) to commit messages or pull requests.
12. Put code for one operating system only in a `platform` folder (A-27). `make platform-check` finds the errors.
13. When you find an improvement that the task does not ask for, do not implement it. Suggest it as a next step in your final message.
14. Windows is not a priority. Test on Windows (`docs/windows-vm.md`) only when the `windows` job on GitHub fails or the user asks for it.

## Test databases

NEVER use the real board to test or to try a change. The default data folder is `~/.kartaro`.

- Before each manual run of the binary that you build (GUI, CLI or `kartaro mcp`), set a new data folder: `KARTARO_HOME=$(mktemp -d) target/debug/kartaro ...`.
- An agent that Kartaro starts can have `KARTARO_HOME` of the real board, also in a worktree. Always set your own value.
- In automatic tests, use a temporary folder for each test. Do not use the `KARTARO_HOME` of the environment.
- The MCP tools `mcp__kartaro__*` of your session use the real board. Use them only for your work on the card, not to test a change.
- `make seed`, `make run` and `make shot` use `/tmp/kartaro-dev-<folder name>`. Each checkout has its own board.

## Traps

- The toolchain is `stable`. GPUI 0.3.0 needs Rust 1.101 or later. If the build does not find `str::trim_prefix`, run `rustup update stable`.
- An agent that Kartaro starts has its variables. Run the tests without them: `env -u KARTARO_HOME -u KARTARO_TALK -u KARTARO_MEMBER make check`.
- A GPUI build uses about 5 GB of disk. Check free space before `make release`.
- `gpui_platform` needs the `font-kit` feature. Without it GPUI uses `NoopTextSystem` and the window shows no text.
- In GPUI, a scroll list in a flex column needs `.min_h_0()`. Without it, the list renders all rows (start time went from 0.3 s to 4 s).
- After a GUI change, run `make shot` and look at the PNG. A build that passes can still show a wrong layout.
- `cx.theme()` borrows `cx`. Call the `render_*` helpers before you take the theme.
- The MCP server has a hand-written `get_info`, because the instructions of a conversation are different. A `#[tool_handler]` `instructions` value must be a string literal.
