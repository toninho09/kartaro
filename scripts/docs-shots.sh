#!/usr/bin/env bash
# Makes the screenshots of docs/images from sample data, in the light and the dark theme.
# Usage: KARTARO_HOME=<empty folder> scripts/docs-shots.sh <kartaro binary with the screenshot feature> <output folder>
set -euo pipefail
bin=$1
out=$2
[ -n "${KARTARO_HOME:-}" ] || { echo "set KARTARO_HOME to an empty folder" >&2; exit 1; }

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
    "$bin" --theme "$theme" --screenshot "$out/settings-$theme.png" --project api --open settings
    "$bin" --theme "$theme" --screenshot "$out/waiting-$theme.png" --open waiting
done
