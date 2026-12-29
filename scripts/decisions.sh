#!/usr/bin/env bash
# List the new decisions in docs/decisions/<ID>.md with ID, date, status and title.
# A new decision file has an ID with the group prefix and the card number
# (for example P-c141), or the date when there is no card (for example P-d20261229).
set -euo pipefail

dir=docs/decisions
found=0

fail() {
  echo "decisions: $file: $1" >&2
  exit 1
}

for file in "$dir"/[PMAGT]-c*.md "$dir"/[PMAGT]-d*.md; do
  [ -e "$file" ] || continue
  name=$(basename "$file" .md)
  [[ "$name" =~ ^[PMAGT]-(c[0-9]+(-[0-9]+)?|d[0-9]{8})$ ]] || continue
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

  for field in Decision Reason Consequence; do
    grep -qm1 -E "^- \*\*$field\*\*: .+" "$file" || fail "missing $field"
  done

  printf '%s\t%s\t%s\t%s\n' "$name" "$date" "$status" "$title"
done

if [ "$found" -eq 0 ]; then
  echo "decisions: no new decision files in $dir"
fi
