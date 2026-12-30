#!/usr/bin/env bash
# List all decisions in docs/decisions/<ID>.md with ID, date, status and title.
# The status also shows the later decisions that change this one: they name it
# in their own status, so no card edits the file of another decision.
# The format is in docs/decisions/README.md.
set -euo pipefail

cd docs/decisions
files=$(ls | grep -E '^[PMAGT]-(c[0-9]+|d[0-9]{8}|[0-9]+)(-[0-9]+)?\.md$' | sort -t- -k1,1 -k2,2V -k3,3n)

# shellcheck disable=SC2086
# decisions (A-d20261229-5, P-c136)
awk '
  function fail(id, text) { print "decisions: docs/decisions/" id ".md: " text > "/dev/stderr"; bad = 1 }
  FNR == 1 {
    id = FILENAME; sub(/\.md$/, "", id); ids[++n] = id
    if (index($0, "# " id " — ") == 1) title[id] = substr($0, length("# " id " — ") + 1)
  }
  /^- \*\*Date\*\*: .+ · \*\*Status\*\*: ./ && !(id in status) {
    date[id] = $0; sub(/^- \*\*Date\*\*: /, "", date[id]); sub(/ · \*\*Status\*\*: .*/, "", date[id])
    status[id] = $0; sub(/.* · \*\*Status\*\*: /, "", status[id])
  }
  /^- \*\*Decision\*\*:/ { decision[id] = 1 }
  /^- \*\*Reason\*\*: ./ { reason[id] = 1 }
  /^- \*\*Consequence\*\*: ./ { consequence[id] = 1 }
  END {
    ref = "[PMAGT]-[cd]?[0-9]+(-[0-9]+)?"
    for (i = 1; i <= n; i++) {
      id = ids[i]; old = id ~ /^[A-Z]-[0-9]/
      if (title[id] == "") fail(id, "missing title, or its ID is not " id)
      if (!(id in status)) { fail(id, "missing Date or Status"); continue }
      if (!(id in decision)) fail(id, "missing Decision")
      if (!old && !(id in reason)) fail(id, "missing Reason")
      if (!old && !(id in consequence)) print "decisions: docs/decisions/" id ".md: missing Consequence" > "/dev/stderr"
      if (old && status[id] ~ /^Changed/) continue
      if (status[id] !~ ("^(Accepted|Open)( \\(changes " ref "(, " ref ")*(; .+)?\\))?$")) {
        fail(id, "the status must be \"Accepted\", \"Open\" or \"Accepted (changes ID, ID; note)\""); continue
      }
      list = status[id]
      if (!sub(/^[A-Za-z]+ \(changes /, "", list)) continue
      sub(/[;)].*/, "", list)
      count = split(list, refs, ", ")
      for (j = 1; j <= count; j++) {
        if (!(refs[j] in title)) fail(id, "the status names " refs[j] ", which has no file")
        # An old "Changed by" status can name the later decision already.
        else if (status[refs[j]] ~ /^Changed/ && (status[refs[j]] " ") ~ ("[ (]" id "[^0-9-]")) continue
        else by[refs[j]] = by[refs[j]] (by[refs[j]] == "" ? "" : ", ") id
      }
    }
    if (bad) exit 1
    for (i = 1; i <= n; i++) {
      id = ids[i]
      print id "\t" date[id] "\t" status[id] (by[id] == "" ? "" : "; changed by " by[id]) "\t" title[id]
    }
  }
' $files
