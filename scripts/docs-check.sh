#!/bin/sh
# Fails on a broken relative link or anchor in the docs, on a `//! Doc:` line with no file, on a module with
# no `//! Doc:` line, and on a reference doc that is larger than the limit (A-d20261229-2, A-d20261229-3). It does not check the files of docs/decisions, because a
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
    [ "${line##*//! Doc: }" = none ] || [ -f "${line##*//! Doc: }" ] || echo "${line%%:*}: no file: ${line##*//! Doc: }"
  done

  # The code for one operating system and the tests need no doc. `none` is for a small helper with no doc.
  find crates/*/src -name '*.rs' ! -name tests.rs ! -path '*/tests/*' ! -path '*/platform/*' \
    -exec grep -L '^//! Doc: ' {} + | sed 's|$|: no `//! Doc:` line (a doc path, or `none`)|'

  find docs/business-rules* docs/gui.md docs/gui docs/architecture* docs/mcp* docs/data-model* -name '*.md' -size +"$limit"c |
    sed "s/\$/: larger than $limit bytes, split it/"
)
if [ -n "$out" ]; then
  echo "$out"
  echo "docs-check: fix the docs"
  exit 1
fi
echo "docs-check: ok"
