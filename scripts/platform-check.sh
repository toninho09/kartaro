#!/bin/sh
# Fails when code that depends on the operating system is outside a `platform` folder (A-27).
# It does not read the comments, the tests at the end of a file and the `tests.rs` files. A comment `platform-check: allow` permits
# the next line.
cd "$(dirname "$0")/.." || exit 1
out=$(find crates/*/src -name '*.rs' ! -path '*/src/platform/*' ! -name tests.rs -exec awk '
  FNR == 1 { tests = 0; allow = 0 }
  /^#\[cfg\((all\()?test/ { tests = 1 }
  tests { next }
  /platform-check: allow/ { allow = 1; next }
  /^[ \t]*\/\// { next }
  allow { allow = 0; next }
  /target_os|target_family|cfg!?\((not\()?(unix|windows)|std::os::(unix|linux|macos|windows)|process_group|rustix::|Command::new\("(\/bin\/)?(sh|bash|zsh|ps|kill|open|osascript|notify-send|canberra-gtk-play)"\)|"\/bin\/(ba|z)?sh"/ {
    print FILENAME ":" FNR ": " $0
  }' {} +)
if [ -n "$out" ]; then
  echo "$out"
  echo "platform-check: move this code to crates/core/src/platform or crates/gui/src/platform"
  exit 1
fi
echo "platform-check: ok"
