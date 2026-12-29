#!/bin/sh
# Lists the docs that the changed modules name in their `//! Doc:` line, and shows if each doc changed too.
# The argument is the commit or the branch to compare with (default: HEAD). It only informs: it never fails for a doc
# that did not change, because a refactor needs no doc (A-d20261229-4).
cd "$(dirname "$0")/.." || exit 1
base=$(git merge-base "${1:-HEAD}" HEAD) || exit 1
changed=$(git diff --name-only "$base" && git ls-files --others --exclude-standard) || exit 1

echo "$changed" | grep '\.rs$' | while IFS= read -r file; do
  [ -f "$file" ] || continue
  doc=$(sed -n 's|^//! Doc: ||p' "$file" | head -n 1)
  case "$doc" in ('' | none) ;; (*) echo "$doc $file" ;; esac
done | sort -u | CHANGED="$changed" awk '
  BEGIN { n = split(ENVIRON["CHANGED"], list, "\n"); for (i = 1; i <= n; i++) seen[list[i]] = 1 }
  $1 != doc { if (doc) print line; doc = $1; line = (doc in seen ? "changed      " : "not changed  ") doc " <-" }
  { line = line " " $2 }
  END { if (doc) print line; else print "docs-for: no changed module names a doc" }
'
