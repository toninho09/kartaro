#!/usr/bin/env bash
# Makes the screenshots of docs/images from sample data, in the light and the dark theme.
# Usage: KARTARO_HOME=<empty folder> scripts/docs-shots.sh <kartaro binary with the screenshot feature> <output folder>
set -euo pipefail
# An absolute path, because the code step runs in the sample repo.
bin=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
out=$2
root=$(cd "$(dirname "$0")/.." && pwd)
[ -n "${KARTARO_HOME:-}" ] || { echo "set KARTARO_HOME to an empty folder" >&2; exit 1; }
[ ! -e "$KARTARO_HOME/kartaro.db" ] || { echo "KARTARO_HOME has a board: set it to an empty folder" >&2; exit 1; }

"$bin" project add api --name "API" --no-link >/dev/null
"$bin" project add web --name "Web app" --no-link >/dev/null
"$bin" add "Write onboarding docs" -p api --status backlog --tags docs >/dev/null
"$bin" add "Fix login timeout" -p api --tags auth,bug --priority P1 -d $'## Problem\n\nUsers see a **timeout** after 15 min.\n\n- Check the `session` TTL\n- Add a *refresh* token\n\nSee [the docs](https://example.com/docs).' >/dev/null
"$bin" comment api#2 'Reproduced with `curl` on **staging**.' >/dev/null
"$bin" add "Add rate limit to public endpoints" -p api --tags infra --priority P0 >/dev/null
"$bin" add "Rotate API keys" -p api --tags security --waits-on api#3 >/dev/null
"$bin" add "Release 1.0" -p api --status review --priority P1 >/dev/null
"$bin" add "Set up CI" -p api --status done >/dev/null
"$bin" add "Update error messages" -p api --tags ux --priority P2 >/dev/null
"$bin" add "Dark mode" -p web --tags ui >/dev/null
# Human-only cards, so that the view "My tasks" is not empty.
"$bin" add "Check the copy of the settings page" -p api --tags ux --human >/dev/null
"$bin" add "Plan the launch post" -p web --tags marketing --human >/dev/null

# A small git repo with the code of api#5 ("Release 1.0") on a branch, for the code panel.
repo="$KARTARO_HOME/repo"
mkdir -p "$repo/src"
g() { git -C "$repo" -c user.name=claude-code -c user.email=agent@example.com "$@" >/dev/null; }
g init -q -b main
cat >"$repo/Cargo.toml" <<'TOML'
[package]
name = "api"
version = "0.9.0"
edition = "2024"
TOML
cat >"$repo/src/server.rs" <<'RS'
use std::time::Duration;

/// The settings of the HTTP server.
pub struct Config {
    pub port: u16,
    pub timeout: Duration,
}

impl Config {
    pub fn new() -> Self {
        Self { port: 8080, timeout: Duration::from_secs(30) }
    }
}

pub fn banner(config: &Config) -> String {
    format!("api listening on port {}", config.port)
}
RS
g add -A
g commit -q -m "Start the API server"
g checkout -q -b release-1.0
sed -i.bak 's/version = "0.9.0"/version = "1.0.0"/' "$repo/Cargo.toml" && rm "$repo/Cargo.toml.bak"
cat >"$repo/CHANGELOG.md" <<'MD'
# Changelog

## 1.0.0

- Read the port from `API_PORT`.
- Show the version in the start banner.
MD
g add -A
g commit -q -m "Bump the version to 1.0.0"
cat >"$repo/src/server.rs" <<'RS'
use std::env;
use std::time::Duration;

/// The settings of the HTTP server.
pub struct Config {
    pub port: u16,
    pub timeout: Duration,
}

impl Config {
    /// Reads the port from `API_PORT`. The default is 8080.
    pub fn from_env() -> Self {
        let port = env::var("API_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8080);
        Self { port, timeout: Duration::from_secs(30) }
    }
}

pub fn banner(config: &Config) -> String {
    let version = env!("CARGO_PKG_VERSION");
    format!("api {version} listening on port {}", config.port)
}
RS
g commit -q -a -m "Read the port from API_PORT"
# The round of api#5 gets an image file, for the capture of the code panel with an image.
mkdir -p "$repo/assets"
cp "$root/crates/gui/assets/icon.png" "$repo/assets/icon.png"
g add -A
g commit -q -m "Add the app icon"
(cd "$repo" && "$bin" code api#5 --branch release-1.0 --base main >/dev/null)

# An agent takes api#3 (P0) and api#2 (P1), then asks a question on api#2.
call() { printf '{"jsonrpc":"2.0","id":%s,"method":"tools/call","params":{"name":"%s","arguments":%s}}\n' "$1" "$2" "$3"; }
{
    printf '%s\n' '{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"claude-code","version":"1.0"}}}'
    printf '%s\n' '{"jsonrpc":"2.0","method":"notifications/initialized"}'
    call 1 next_task '{"project":"api"}'
    call 2 next_task '{"project":"api"}'
    # ask_human blocks: a short timeout lets the script go on.
    call 3 ask_human '{"id":"api#2","timeout_s":1,"questions":[{"header":"Timeout","question":"The session timeout is 15 min. What do we do?","options":[{"label":"60 min","description":"Change the timeout to 60 minutes"},{"label":"Refresh token","description":"Keep 15 min and refresh the token in the background"}]},{"header":"Clients","question":"Which clients get the change?","multi_select":true,"options":[{"label":"Web"},{"label":"iOS"},{"label":"Android"}]}]}'
    sleep 2
} | "$bin" mcp >/dev/null

for theme in light dark; do
    "$bin" --theme "$theme" --screenshot "$out/board-$theme.png" --project api
    "$bin" --theme "$theme" --screenshot "$out/task-$theme.png" --project api --open api#2
    "$bin" --theme "$theme" --screenshot "$out/code-$theme.png" --project api --open api#5
    "$bin" --theme "$theme" --screenshot "$out/settings-$theme.png" --project api --open settings
    "$bin" --theme "$theme" --screenshot "$out/waiting-$theme.png" --open waiting
    "$bin" --theme "$theme" --screenshot "$out/group-$theme.png" --project api --group priority
    "$bin" --theme "$theme" --screenshot "$out/filter-$theme.png" --project api --filter "tag:ux is:open"
    "$bin" --theme "$theme" --screenshot "$out/select-$theme.png" --project api --select api#1,api#2
    "$bin" --theme "$theme" --screenshot "$out/quick-add-$theme.png" --open quick-add
    "$bin" --theme "$theme" --screenshot "$out/help-$theme.png" --project api --open help
    "$bin" --theme "$theme" --screenshot "$out/my-tasks-$theme.png" --open my-tasks
    "$bin" --theme "$theme" --screenshot "$out/palette-$theme.png" --project api --open palette
    "$bin" --theme "$theme" --screenshot "$out/activity-$theme.png" --project api --activity
    "$bin" --theme "$theme" --screenshot "$out/code-image-$theme.png" --project api --open api#5@assets/icon.png
done

# The docs show the images at 1400 px. A capture of 2800 px is too heavy for a page of GitHub.
# A small window (the quick add) stays at its size: an enlarged capture is not sharp.
for image in "$out"/*-light.png "$out"/*-dark.png; do
    if command -v sips >/dev/null; then
        width=$(sips -g pixelWidth "$image" | awk '/pixelWidth/{print $2}')
        if [ "$width" -gt 1400 ]; then sips --resampleWidth 1400 "$image" >/dev/null; fi
    else
        # ImageMagick, on Linux. `>` changes only a larger image.
        magick "$image" -resize '1400x>' "$image"
    fi
done
