#!/bin/sh
# Fails on a broken relative link or anchor in the docs, on a `//! Doc:` line with no file, and on a reference
# doc that is larger than the limit (A-d20261229-2). It does not check the files of docs/decisions, because a
# decision keeps its original text.
cd "$(dirname "$0")/.." || exit 1
export LC_ALL=C
limit=12288

out=$(
  # A link is `](path#anchor)` outside code. An anchor is the slug of a heading, as GitHub makes it.
  for file in README.md AGENTS.md $(find docs -name '*.md' ! -path 'docs/decisions/*'); do
    awk '
      /^```/ { code = !code; next }
      code { next }
      {
        gsub(/`[^`]*`/, "")
        while (match($0, /\]\([^) ]+\)/)) {
          print substr($0, RSTART + 2, RLENGTH - 3)
          $0 = substr($0, RSTART + RLENGTH)
        }
      }' "$file" | while IFS= read -r link; do
      case "$link" in ([a-z]*:*) continue ;; esac
      path=${link%%#*}
      target=$file
      [ -z "$path" ] || target=$(dirname "$file")/$path
      if [ ! -e "$target" ]; then
        echo "$file: no file: $link"
      elif [ "$path" != "$link" ] && ! awk '
          /^```/ { code = !code; next }
          !code && /^#+ / {
            sub(/^#+ /, ""); s = tolower($0)
            gsub(/\]\([^)]*\)/, "", s); gsub(/[^a-z0-9_ -]/, "", s); gsub(/ /, "-", s)
            print s
          }' "$target" | grep -qxF -- "${link#*#}"; then
        echo "$file: no heading: $link"
      fi
    done
  done

  grep -r --include='*.rs' '^//! Doc: ' crates | while IFS= read -r line; do
    [ -f "${line##*//! Doc: }" ] || echo "${line%%:*}: no file: ${line##*//! Doc: }"
  done

  find docs/business-rules* docs/gui.md docs/gui docs/architecture* docs/mcp* docs/data-model* -name '*.md' -size +"$limit"c |
    sed "s/\$/: larger than $limit bytes, split it/"
)
if [ -n "$out" ]; then
  echo "$out"
  echo "docs-check: fix the docs"
  exit 1
fi
echo "docs-check: ok"
