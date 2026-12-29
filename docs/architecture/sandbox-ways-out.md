# Ways out of the sandbox

Index: [architecture.md](../architecture.md).

## Sandbox: ways out

### Ways out of the sandbox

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
