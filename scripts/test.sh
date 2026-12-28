#!/usr/bin/env bash
# Builds the tests, then runs some test binaries at the same time (T-30). `cargo test` runs them one after
# the other. The arguments go to cargo: `scripts/test.sh -p kartaro-core`.
# FILE runs only some test files: `FILE=merge`, `FILE="merge revert"`. `FILE=unit` is the tests in `src/`.
# TEST runs only the tests that have this text in their name.
# JOBS sets the number of binaries at the same time. The default is half of the processors, and 2 or more.
set -euo pipefail
cd "$(dirname "$0")/.."

out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT

for file in ${FILE:-}; do
  case $file in
    unit)
      # The CLI has no library, and cargo refuses `--lib` for it.
      [ "$*" = "-p kartaro" ] || set -- "$@" --lib
      set -- "$@" --bins
      ;;
    *) set -- "$@" --test "$file" ;;
  esac
done

cargo test --quiet --no-run --message-format json-render-diagnostics "$@" > "$out/build.json"
# One line for each test binary: the folder of its crate, a tab, the binary. Windows has `\\` in the paths.
sed -nE 's/.*"manifest_path":"([^"]*)[/\\]Cargo\.toml".*"test":true\},"features".*"executable":"([^"]+)".*/\1	\2/p' \
  "$out/build.json" | sed 's/\\\\*/\//g' > "$out/list"
[ -s "$out/list" ] || { echo "test: cargo gave no test binary"; exit 1; }

# A test binary starts in the folder of its crate, as with `cargo test`.
run_one() {
  local dir=${1%%$'\t'*} bin=${1#*$'\t'}
  local log="$out/${bin##*/}.log"
  (cd "$dir" && CARGO_MANIFEST_DIR="$dir" "$bin" --quiet ${TEST:-}) > "$log" 2>&1 || { echo "$bin" > "$log.failed"; }
}
export -f run_one
export out

cores=$(getconf _NPROCESSORS_ONLN 2> /dev/null || echo "${NUMBER_OF_PROCESSORS:-4}")
half=$((cores / 2))
tr '\n' '\0' < "$out/list" | xargs -0 -n 1 -P "${JOBS:-$((half > 2 ? half : 2))}" bash -c 'run_one "$1"' _

failed=0
for mark in "$out"/*.failed; do
  [ -e "$mark" ] || continue
  failed=1
  echo "== $(cat "$mark")"
  cat "${mark%.failed}"
done
[ "$failed" = 0 ] || { echo "test: failed"; exit 1; }
cat "$out"/*.log | awk '/^test result: ok/ { n += $4 }
  END { if (!n) { print "test: no test agrees with FILE and TEST"; exit 1 } print "test: ok (" n " tests)" }'
