#!/bin/sh
# Fails when a migration that is in `main` changes its text or its position (T-d20261230).
# A database stores only the number of its migrations, so a new migration must go at the end.
cd "$(dirname "$0")/.." || exit 1
file=crates/core/src/db.rs

# The `MIGRATIONS` list, without the comment lines.
list() {
  awk '/^const MIGRATIONS/ { on = 1; next } on && /^\];/ { exit } on && !/^[ \t]*\/\// { print }'
}

bases=
for ref in main origin/main; do
  base=$(git merge-base HEAD "$ref" 2>/dev/null) || continue
  # On `main` itself, compare with the commit before.
  [ "$base" = "$(git rev-parse HEAD)" ] && [ -z "$(git status --porcelain -- "$file")" ] && base=$(git rev-parse -q --verify 'HEAD^')
  bases="$bases $base"
done
if [ -z "$bases" ]; then
  echo "migration-check: skipped (no \`main\` branch)"
  exit 0
fi

new=$(list < "$file")
for base in $bases; do
  old=$(git show "$base:$file" | list)
  n=$(printf '%s\n' "$old" | wc -l)
  if [ "$(printf '%s\n' "$new" | head -n "$n")" != "$old" ]; then
    echo "migration-check: a migration of \`main\` ($base) changed its text or its position in $file"
    echo "migration-check: put the migrations of \`main\` back, and add the new ones after them"
    exit 1
  fi
done
echo "migration-check: ok"
