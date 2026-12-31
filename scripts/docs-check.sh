#!/bin/sh
# Fails on a broken relative link or anchor in the docs, on a `//! Doc:` line with no file, on a module with
# no `//! Doc:` line, and on a reference doc or a line of it that is larger than the limit
# (A-d20261229-2, A-d20261229-3, A-d20261229-4). In docs/decisions it checks only the format
# of the ADRs (scripts/decisions.sh); the old files that wait for the migration do not fail.
cd "$(dirname "$0")/.." || exit 1
export LC_ALL=C
limit=12288
line_limit=500
reference=$(find docs -name '*.md' ! -path 'docs/decisions/*' ! -name guide.md ! -name pending.md ! -name windows-vm.md)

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

  # docs/business-rules.md carries all the rules of the old files (decision of the human, kartaro#179), so it has a larger limit.
  # docs/architecture/sandbox.md carries the merged sandbox-ways-out.md (decision of the human, kartaro#172), so it has a larger limit.
  find $reference ! -name business-rules.md ! -name sandbox.md -size +"$limit"c | sed "s/\$/: larger than $limit bytes, split it/"
  find docs/business-rules.md -size +20480c | sed 's/$/: larger than 20480 bytes, split it/'
  find docs/architecture/sandbox.md -size +20480c | sed 's/$/: larger than 20480 bytes, split it/'

  # A code block and a quote keep their original lines.
  awk -v limit="$line_limit" '
    FNR == 1 { code = 0 }
    /^```/ { code = !code }
    !code && !/^>/ && length($0) > limit { print FILENAME ":" FNR ": line larger than " limit " bytes, split it" }
  ' $reference

  # The format of the ADRs. Old files that wait for the migration appear as pending, not as errors.
  scripts/decisions.sh 2>&1 >/dev/null
)
if [ -n "$out" ]; then
  echo "$out"
  echo "docs-check: fix the docs"
  exit 1
fi
echo "docs-check: ok"
