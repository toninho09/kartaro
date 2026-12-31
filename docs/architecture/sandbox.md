# Sandbox

Index: [architecture.md](../architecture.md).

## Sandbox

With the choice of the project on (business rules §28), each start of an agent gets its `Policy` from `Service::sandbox_policy`, and puts it in `RunRequest::sandbox` (A-39).
`run::write_script` saves it as `<script>.policy` in `<home>/runs`, and the script runs only the command of the agent in the sandbox: `kartaro sandbox-exec <script>.policy -- /bin/sh -c '<command>'`.
The `cd`, `kartaro log` and `session-end` stay outside.

The sandbox is a barrier against a hostile agent, with the limits in "Ways out of the sandbox" below.
`crates/cli/tests/sandbox_escape.rs` starts such an agent through the dispatcher, in a worktree and in a shared folder, and each way out that is closed has its own assertion (A-43).
The network stays open, the agent reads the home folder except the secrets, and it writes in the common git folder.

`kartaro sandbox-exec <policy.json> -- <command>` (hidden command) reads the policy and becomes the sandbox of the system with the command: `bwrap` on Linux (A-35), `sandbox-exec` on macOS (A-37).
It does not open the database, the config or the log.
First it starts `kartaro mcp-serve` for the MCP of the agent (M-41).
The streams, the terminal, the process group and the exit code stay.

`sandbox::policy` makes the `Policy` from the folder of the run, the agent CLI and the extra lists:

| List | Content |
|---|---|
| `writable` | The folder of the run, the common git folder, the state folders of the CLI, the caches of the toolchains, the extra folders. An extra folder in the data folder is not in the list. |
| `read_only` | In the common git folder, its submodules and the worktrees of all of them: `hooks`, `config`, `config.worktree`, `commondir`. The `.git` file of the folder of the run. The files that a CLI or a toolchain runs later (see below). |
| `hidden` | The secrets (`sandbox::SECRETS`), the sockets of the services of the system, the extra paths and the files of the blocked programs (A-44). |
| `shown` | For `agy`, `copilot` and `junie` only: the socket of the session D-Bus, in a hidden folder (A-42). |
| `unset` | The variables that the command does not get (A-42). |
| `private` | The data folder of Kartaro. The agent sees in it only the paths of `writable` and `read_only`. |

- A path that does not exist is not in the lists.
  A symbolic link is replaced by its target.
  A hidden path in a hidden folder is not in the list: the folder hides it.
- The function makes the protected files of git that do not exist: an empty `hooks` folder, an empty `config.worktree`, and `commondir` with `.`.
- A protected file of git that is a symbolic link is an error.
- On Linux (`platform/sandbox_linux.rs`), all the disk is read only, `/dev`, `/proc` and `/tmp` are new, and the process has its own PID namespace.
  The network stays open.
  `bwrap` ignores HUP, INT and TERM, and `env --default-signal` sets them back for the command (A-40).
  Thus a stop lets the agent save its state, and the KILL of the process group after the grace time ends the sandbox.
  `bwrap` runs without `--die-with-parent`, because the stop ends the script, its parent, at once.
- Linux also mounts each folder between a writable folder and a protected path.
  A mount point cannot move, so the agent cannot replace the protected files with a new folder.
  A writable folder outside the data folder adds no mount in it.
- On macOS, `platform/seatbelt.rs` makes the profile and `platform/sandbox_macos.rs` runs it with `/usr/bin/sandbox-exec -p`.
  All is permitted, then writes are denied, except in the writable lists, `/private/tmp`, `TMPDIR` and the terminal devices.
  A hidden path has a rule for the read and one for the run (`process-exec*`).
  There is no own `/tmp` and no PID namespace.
  The writable folders and the folders above a protected path cannot be moved or removed.
  The log of the run is in the hidden data folder, but the agent reads its metadata: Node reads the metadata of its streams at the start and stops when it cannot (A-46).
  The network and the Keychain stay open.
  A setuid program, for example `ps` or `sudo`, does not start in this sandbox.
  This also applies to the check command.
  Kartaro does not use `ps` on macOS (A-d20261229).
- On macOS, Codex does not run in this sandbox, because macOS refuses a sandbox in another one.
  It uses its own sandbox, and Kartaro gives it the rules (see "The sandbox of Codex").
- The MCP server of an agent in the sandbox is outside (M-41).
  `mcp-serve` listens on `/tmp/kartaro-mcp-<random>/mcp.sock` and ends when the sandbox ends.
  Linux binds the socket to `/dev/kartaro-mcp.sock`. macOS keeps the path and denies the sockets of the other sandboxes.
  `KARTARO_MCP_SOCKET` has the path.
  A CLI can remove this variable from its MCP servers: then Linux uses its fixed path, and macOS looks in `/private/tmp` for the one folder that the profile shows (`platform::sandbox_socket`, A-47).
  The profile hides the file `outside` in this folder.
  A process that can see the file is not in the sandbox and does not use the socket.
  `kartaro mcp` with this socket only relays its messages (`crates/mcp/src/socket.rs`).
- The data folder is hidden, also when `KARTARO_HOME` moves it: the database, `config.toml`, `runs/`, the backups, `gui.sock`, the attachments and the other worktrees.
  Linux mounts an empty read-only folder with the worktree of the run in it, and the mark `.kartaro-sandbox`. macOS denies the folder.
  The git data of the other worktrees is read only.
  Kartaro also locks each worktree that it makes (`git worktree add --lock`), so `git worktree prune` in the sandbox does not remove the data of a worktree that comes later.
  Kartaro unlocks a worktree before it removes it.
- A `kartaro` command in the sandbox that needs the hidden data folder fails and names the MCP tools.
  It makes no database.
  `kartaro mcp` works through the socket.
  When the `kartaro` binary is in the data folder or in `/tmp`, it stays readable.
- For each attachment of the project that a reply names, `mcp-serve` makes a copy in the `files/` folder next to its socket, and the reply has the path of the copy (`crates/mcp/src/share.rs`).
  This applies to the list of attachments and to the paths in the texts, for example in a description or an answer.
  Linux shows the folder at `/dev/kartaro-files`, read only. macOS denies the folders of the other sandboxes.
  The folder is removed with the server.
- A check command and the setup command get a policy from `ProjectSandbox::policy` with no agent CLI and no MCP socket (A-41).
  `check::run_commands` runs each check command, and `check::run_with` runs one command, with `platform::sandbox_command`.
- `sandbox_ready` makes a real sandbox to check that the system permits it.
  Windows has no sandbox.

### The sandbox of Codex

On macOS only (A-45).
`platform::OWN_SANDBOX` names the CLIs, and `Policy::own` is `true` for them.
`platform/codex_sandbox.rs` changes the policy to the settings of Codex:

- The permission profile `kartaro` has the same writable, read-only and hidden paths.
  It does not have the state folders of the CLI: Codex itself is not in the sandbox, only the commands that it runs.
- `approval_policy` is `never`: Codex does not ask to run a command outside its sandbox.
- `features.network_proxy` is on.
  The commands use the network through the proxy of Codex, which closes the Unix sockets, for example the one of Docker.
  Codex marks this option as experimental.
- The MCP server `kartaro` is in the settings, with the variable of its socket.
  The one in `~/.codex/config.toml` is not necessary.

The settings go to Codex in two ways:

- Terminal, Kartaro and headless: `kartaro sandbox-exec` adds them as `-c` arguments at the end of the command.
  `run::write_script` first removes the options that select another sandbox or approval, for example `--dangerously-bypass-approvals-and-sandbox`, because they win over the profile.
  The command must be simple: with a shell operator, a variable or `--`, the agent does not start.
- ACP: `codex-acp` starts the script `<home>/runs/<stem>.codex` (`CODEX_PATH`), which starts the `codex` of `PATH` with the arguments.
  `CODEX_CONFIG` has the MCP servers.
  When the session does not use the profile, the first turn does not start.

Differences from the sandbox of Kartaro:

- The agent sees the names in the data folder, but not the content.
  A folder that comes in it after the start, for example the worktree of another card, is readable but not writable.
- A command cannot make a Unix socket.
- The MCP servers and the hooks in the settings of Codex run with no sandbox.
  The agent cannot change these settings.
- The options of the command that add folders, for example `--add-dir`, stay.

## Ways out of the sandbox

Closed (A-42):

- Linux: `/run/user/<uid>` and `XDG_RUNTIME_DIR` (session D-Bus, systemd of the user, Wayland, rootless Podman), `/run/dbus` (system D-Bus), `/run/docker.sock`, `/run/podman`, the Docker folders in the home folder.
  `/tmp` is new, so `/tmp/.X11-unix` is not there.
  `systemd-run --user` and `docker` fail.
- macOS: the Docker and Podman sockets, the SSH agent of launchd, Apple Events and LaunchServices (`lsopen`).
- Linux and macOS: the local sockets of the Docker contexts (`~/.docker/contexts`, or `DOCKER_CONFIG`) and of `DOCKER_HOST`, for example the ones of Colima or OrbStack (A-46).
- Variables: `DBUS_SESSION_BUS_ADDRESS`, `SSH_AUTH_SOCK`, `DISPLAY`, `WAYLAND_DISPLAY`, `GH_TOKEN`, `GITLAB_TOKEN`.
  Copilot keeps `GH_TOKEN`, which can be its API key.
  The other API keys stay.
- Files that run later, read only:
  - `~/.claude/settings.json`, `settings.local.json` and `hooks`.
  - `~/.codex/config.toml` and `hooks.json`.
  - `settings.json`, `extensions` and `bin` of Pi.
  - `opencode.json`, `opencode.jsonc` and the plugins of OpenCode.
  - `~/.gemini/settings.json`.
  - `settings.json` and `bin` of `antigravity-cli`, and `mcp_config.json` and `plugins` in `~/.gemini/config`.
  - `settings.json`, `mcp-config.json`, `hooks` and `installed-plugins` of Copilot.
  - `mcp.json` and `mods` of Command Code.
  - `settings.json`, `mcp` and `versions` of Junie.
  - `config.toml`, `hooks`, `bin` and `downloads` of Grok.
  - `~/.cargo/bin`, `config.toml` and `config`.
  - `~/.npmrc`.
  The variables that move these folders are used.

Open:

- `agy`, `copilot` and `junie` get the session D-Bus, because they read their login from the keyring.
  They can run a command outside the sandbox, for example with systemd.
  On other computers, another CLI that keeps its login in the keyring cannot log in.
- `kartaro project sandbox` and the page Sandbox of the project settings give a warning about these CLIs from the default agent and the workflow only.
  A card with its own agent or a schedule can use one with no warning.
- `GITHUB_TOKEN` and `GITLAB_ACCESS_TOKEN` stay: `gh` and `glab` read them.
  Copilot can need `GITHUB_TOKEN`.
- `~/.copilot/config.json`, `~/.commandcode/config.json` and the other files of `~/.junie` stay writable, because the CLI writes them or their use is not known.
  The files of Cursor and Gemini CLI were not tested.
- Linux: the abstract sockets (for example the one of X11) stay visible, because the sandbox uses the network of the host.
  A service on `localhost` stays open too.
- Other sockets of the system that a group of the user can open, for example libvirt or LXD, and the varlink sockets in `/run/systemd`.
- A blocked program is a path, not a content: a copy in another folder runs, and so does another program that does the same.
- A protected file that does not exist can be made.
  A protected file that is a symbolic link: only its target is protected.
- `~/.claude.json` stays writable, because Claude Code writes it.
  It can name MCP servers, which run later.
  The commands, agents and skills of the CLIs, the plugins of Claude Code and Codex, the other programs in the caches (for example `~/.rustup` and `~/.npm`) stay writable.

Folders that the real CLIs wrote (test of 2026-12-25): Claude Code 2.1.358 `~/.claude`, `~/.claude.json`, `~/.cache`, `~/.local/state/claude`; Codex 0.179.0 `~/.codex`.
The own sandbox of Codex works inside `bwrap`, and it keeps `.git` read only, with or without `bwrap`.
On Linux, Kartaro does not change the sandbox of Codex: a Codex agent commits only when its command turns it off (`--sandbox danger-full-access`), with or without the sandbox of Kartaro.

A real card, from the claim to the review, with the sandbox on (Linux, 2026-12-25):

| CLI | Version | Mode | Result |
|---|---|---|---|
| Claude Code | 2.1.358 | ACP | Review. |
| Pi | 1.11.0 | ACP | Review, after `~/.pi/pi-acp` became writable. |
| OpenCode | 2.6.6 | ACP | Review. |
| Junie | 26.12.2 | ACP | Review. |
| Codex | 0.179.0 | ACP | No commit: the sandbox of Codex keeps `.git` read only. |
| Codex | 0.179.0 | headless | No start: `codex exec` cannot approve an MCP call. |
| Antigravity CLI | 1.6.4 | ACP | No result: it waited for a permission, and no human answered. |
| Antigravity CLI | 1.6.4 | headless | No start: the MCP permission is denied. |
| Command Code | 1.96.2 | ACP | Not tested: the account has no credits. |
| Copilot CLI | 1.0.129 | ACP | Not tested: the account is not authorized. |

The runs of Codex and Antigravity CLI did not use "Skip permissions".

The same on macOS 27.3 (2026-12-28), with "Skip permissions":

| CLI | Version | Mode | Result |
|---|---|---|---|
| Claude Code | 2.1.358 | ACP | Review. |
| Codex | 0.180.0 | headless | Review, in the sandbox of Codex. |
| Codex | 0.180.0, `codex-acp` 2.18.0 | ACP | Review, in the sandbox of Codex. |
| Pi | 1.12.0 | ACP | Review. |
| Pi | 1.12.0 | headless | Review. |

A script with hostile commands ran in both sandboxes.
It did not write outside the permitted folders, and it did not read `~/.ssh` or the database.
Docker, Finder, `open`, `launchctl submit`, `sudo` and the SSH agent did not work.
