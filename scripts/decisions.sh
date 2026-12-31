#!/usr/bin/env bash
# List the architecture decision records (ADRs) in docs/decisions with ID, date, status and title.
# The format is in docs/decisions/README.md. The old per-card decision files stay in the folder
# until the migration ends: the script lists them as pending and does not fail while
# docs/decisions-migration.csv exists. Give a folder as the first argument to check another set.
set -euo pipefail

dir=${1:-docs/decisions}
[ -d "$dir" ] || { echo "decisions: no folder $dir" >&2; exit 1; }
csv=0
pending=""
if [ -e docs/decisions-migration.csv ]; then
  csv=1
  # The files that wait for the migration: the first column of the CSV.
  pending=$(cut -d, -f1 docs/decisions-migration.csv | tr -d '"' | sed 's|.*/||; s|\.md$||')
  export pending
fi

cd "$dir"
files=$(ls | grep -E '^[PMAGT]-(c[0-9]+|d[0-9]{8}|[0-9]+)(-[0-9]+)?\.md$' | sort -t- -k1,1 -k2,2V -k3,3n || true)
[ -n "$files" ] || exit 0

# shellcheck disable=SC2086
awk -v csv="$csv" -v dir="$dir" '
  function fail(id, text) { print "decisions: " dir "/" id ".md: " text > "/dev/stderr"; bad = 1 }
  BEGIN {
    n_pending = split(ENVIRON["pending"], p, "\n")
    for (j = 1; j <= n_pending; j++) if (p[j] != "") is_old[p[j]] = 1
  }
  FNR == 1 {
    id = FILENAME; sub(/\.md$/, "", id); ids[++n] = id; seen[id] = 1
    # New format: `# <ID>: Title`.
    new[id] = ($0 ~ ("^# [PMAGT]-[^ :]+: "))
    old[id] = (!new[id] && is_old[id])
    if (new[id] && index($0, "# " id ": ") == 1) {
      title[id] = substr($0, length("# " id ": ") + 1)
      sub(/[ \t]+$/, "", title[id])
    }
  }
  new[id] && /^Status: / && !(id in status) { status[id] = $0; sub(/^Status: */, "", status[id]) }
  new[id] && /^Date: / && !(id in date) { date[id] = $0; sub(/^Date: */, "", date[id]) }
  new[id] && /^## Context/ { context[id] = 1 }
  new[id] && /^## Decision/ { decision[id] = 1 }
  END {
    idref = "[PMAGT]-(c[0-9]+|d[0-9]{8}|[0-9]+)(-[0-9]+)?"
    for (i = 1; i <= n; i++) {
      id = ids[i]
      if (new[id] && title[id] == "") { fail(id, "missing title, or its ID is not " id); continue }
      if (!new[id] && !old[id]) { fail(id, "missing title, or its ID is not " id); continue }
      if (old[id]) {
        # Old per-card decision file, still there during the migration.
        if (csv) print id "\t-\told format, pending migration\t"
        else fail(id, "old format: the migration ended, migrate or remove this file")
        continue
      }
      if (!(id in status)) { fail(id, "missing Status"); continue }      if (status[id] !~ ("^(proposed|accepted|replaced by " idref ")$")) {
        fail(id, "the status must be \"proposed\", \"accepted\" or \"replaced by <ID>\""); continue
      }
      if (!(id in date) || date[id] !~ /^[0-9]{4}-[0-9]{2}-[0-9]{2}$/) fail(id, "missing Date, or it is not YYYY-MM-DD")
      if (!(id in context)) fail(id, "missing Context section")
      if (!(id in decision)) fail(id, "missing Decision section")
      if (status[id] ~ /^replaced by /) {
        rep = status[id]; sub(/^replaced by /, "", rep)
        if (!(rep in seen)) fail(id, "the status names " rep ", which has no file")
      }
    }
    if (bad) exit 1
    for (i = 1; i <= n; i++) {
      id = ids[i]
      if (!new[id]) continue
      print id "\t" date[id] "\t" status[id] "\t" title[id]
    }
  }
' $files
