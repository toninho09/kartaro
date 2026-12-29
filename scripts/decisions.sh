#!/usr/bin/env bash
# List all decisions in docs/decisions/<ID>.md with ID, date, status and title.
# The ID is numeric (P-01, an old decision) or has the card or the date
# (P-c141, P-d20261229, a new decision).
set -euo pipefail

dir=docs/decisions
found=0

fail() {
  echo "decisions: $file: $1" >&2
  exit 1
}

for file in "$dir"/[PMAGT]-c*.md "$dir"/[PMAGT]-d*.md "$dir"/[PMAGT]-[0-9]*.md; do
  [ -e "$file" ] || continue
  name=$(basename "$file" .md)
  [[ "$name" =~ ^[PMAGT]-(c[0-9]+|d[0-9]{8}|[0-9]+)(-[0-9]+)?$ ]] || continue
  # An old decision (numeric ID) keeps its original text. A missing field
  # gets a warning, not an error.
  [[ "$name" =~ ^[PMAGT]-[0-9]+(-[0-9]+)?$ ]] && old=1 || old=0
  found=1

  heading=$(head -n 1 "$file")
  case "$heading" in
    "# "*" — "*) ;;
    *) fail "missing title" ;;
  esac
  heading_id=${heading#\# }
  heading_id=${heading_id%% — *}
  title=${heading#* — }
  [ "$heading_id" = "$name" ] || fail "the title ID is not $name"
  [ -n "$title" ] || fail "missing title"

  line=$(grep -m1 -E '^- \*\*Date\*\*: ' "$file" || true)
  [ -n "$line" ] || fail "missing Date"
  value=${line#- \*\*Date\*\*: }
  case "$value" in
    *" · **Status**: "*) ;;
    *) fail "missing Status" ;;
  esac
  date=${value%% · \*\*Status\*\*: *}
  status=${value#* · \*\*Status\*\*: }
  [ -n "$date" ] || fail "missing Date"
  [ -n "$status" ] || fail "missing Status"

  grep -qm1 -E '^- \*\*Decision\*\*:' "$file" || fail "missing Decision"
  if ! grep -qm1 -E '^- \*\*Reason\*\*: .+' "$file"; then
    if [ "$old" -eq 1 ]; then
      echo "decisions: $file: missing Reason" >&2
    else
      fail "missing Reason"
    fi
  fi

  if ! grep -qm1 -E '^- \*\*Consequence\*\*: .+' "$file"; then
    echo "decisions: $file: missing Consequence" >&2
  fi

  printf '%s\t%s\t%s\t%s\n' "$name" "$date" "$status" "$title"
done

if [ "$found" -eq 0 ]; then
  echo "decisions: no decision files in $dir"
fi
