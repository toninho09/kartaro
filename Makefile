# Short commands with short output. Agents: use these targets, not raw cargo commands.
# On success a target prints one line. On failure it prints only the errors.

SHELL := /bin/bash
.DEFAULT_GOAL := help

# Data folder for manual runs. It keeps your real board (~/.kartaro) safe.
KHOME ?= /tmp/kartaro-dev
# Number of tasks for `make seed`.
N ?= 5000

CARGO_SHORT := --quiet --message-format short
# Removes empty test binaries and blank lines from `cargo test` output.
# awk always exits 0, so `pipefail` keeps the exit code of `cargo test`. Each recipe sets it: the make of
# macOS (3.81) ignores `.SHELLFLAGS`.
TEST_FILTER := awk 'NF && !/^running 0 tests/ && !/^test result: ok\. 0 passed/'

.PHONY: help check fmt fmt-check platform-check lint deny test test-core test-app test-mcp test-web web-check test-cli build release run timing seed perf shot docs-shots landing-images coverage clean

help: ## Show the targets
	@grep -E '^[a-z-]+:.*## ' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  %-14s %s\n", $$1, $$2}'

check: fmt-check platform-check lint test ## Run all checks (format, platform code, clippy, tests). Run before you finish.
	@echo "check: ok"

fmt: ## Format the code
	@cargo fmt --all && echo "fmt: ok"

fmt-check: ## Fail if the code is not formatted (prints the file names)
	@cargo fmt --all --check -- -l >/dev/null 2>&1 && echo "fmt-check: ok" || { cargo fmt --all --check -- -l; echo "fmt-check: run 'make fmt'"; exit 1; }

platform-check: ## Fail if code for one system is outside the `platform` folders
	@scripts/platform-check.sh

lint: ## Clippy, warnings are errors
	@cargo clippy $(CARGO_SHORT) --workspace --all-targets -- -D warnings && echo "lint: ok"

deny: ## Security, licenses and sources of the dependencies (needs cargo-deny and the network)
	@cargo deny --all-features --log-level error check && echo "deny: ok"

test: ## All tests
	@set -o pipefail; cargo test --quiet --workspace --no-fail-fast 2>&1 | $(TEST_FILTER)

test-core: ## Core tests only (no GPUI build, fast)
	@set -o pipefail; cargo test --quiet -p kartaro-core 2>&1 | $(TEST_FILTER)

test-app: ## Tests of the code that the interfaces share (no GPUI build)
	@set -o pipefail; cargo test --quiet -p kartaro-app 2>&1 | $(TEST_FILTER)

test-web: ## Tests of the web interface (no GPUI build)
	@set -o pipefail; cargo test --quiet -p kartaro-web 2>&1 | $(TEST_FILTER)

web-check: ## Check the web interface in a real Chrome (needs Node 22; OUT_WEB=folder saves screenshots)
	@cargo build --quiet -p kartaro && env -u KARTARO_HOME node scripts/web-check.mjs target/debug/kartaro $(OUT_WEB)

test-mcp: ## MCP tests only (no GPUI build)
	@set -o pipefail; cargo test --quiet -p kartaro-mcp 2>&1 | $(TEST_FILTER)

test-cli: ## CLI tests only (builds the binary, thus the GUI)
	@set -o pipefail; cargo test --quiet -p kartaro 2>&1 | $(TEST_FILTER)

coverage: ## Line coverage of all the crates but the GUI (needs cargo-llvm-cov). Fails when a file is under 90%
	@# Without llvm-tools, cargo-llvm-cov waits for an answer that `2>/dev/null` hides.
	@rustup component list --installed | grep -q '^llvm-tools' || { echo "coverage: run 'rustup component add llvm-tools-preview'"; exit 1; }
	@set -o pipefail; cargo llvm-cov --quiet --workspace --summary-only --ignore-filename-regex 'crates/gui/' 2>/dev/null \
	  | awk '$$1 ~ /\.rs$$/ || $$1 == "TOTAL" { gsub("%", "", $$10); if ($$10 + 0 < 90) { print $$1 ": " $$10 "%"; bad = 1 } total = $$10 } \
	    END { if (total == "") { print "coverage: the tests did not run; see make test"; exit 1 } if (bad) { print "coverage: under 90%"; exit 1 } print "coverage: ok (" total "% of lines)" }'

build: ## Debug build of the binary
	@cargo build $(CARGO_SHORT) -p kartaro && echo "build: ok (target/debug/kartaro)"

release: ## Release build (LTO, slow, needs about 10 GB of disk)
	@cargo build $(CARGO_SHORT) --release -p kartaro && echo "release: ok (target/release/kartaro)"

run: build ## Open the GUI with the data in KHOME
	@KARTARO_HOME=$(KHOME) target/debug/kartaro

timing: build ## Open the GUI and print the time to the first frame
	@KARTARO_HOME=$(KHOME) target/debug/kartaro --timing

seed: build ## Add N test tasks to project `seed` in KHOME
	@KARTARO_HOME=$(KHOME) target/debug/kartaro dev seed $(N)

perf: release ## Seed N tasks in a new folder, then print the release start time
	@rm -rf /tmp/kartaro-perf
	@KARTARO_HOME=/tmp/kartaro-perf target/release/kartaro dev seed $(N)
	@KARTARO_HOME=/tmp/kartaro-perf target/release/kartaro --timing

# Output and options for `make shot`.
OUT ?= screenshots/kartaro.png
OPEN ?=
ACTIVITY ?=
SHOT := cargo build $(CARGO_SHORT) -p kartaro --features screenshot
# On Linux, only an X11 window gives its pixels (T-18). macOS does not have this variable.
X11 := env -u WAYLAND_DISPLAY

shot: ## Save a PNG of the GUI with the data in KHOME to OUT (OPEN=api#1 opens a task dialog, FILTER=tag:api sets the filter, ACTIVITY=1 opens the activity panel)
	@$(SHOT) && KARTARO_HOME=$(KHOME) $(X11) target/debug/kartaro --screenshot $(OUT) $(if $(OPEN),--open $(OPEN)) $(if $(FILTER),--filter "$(FILTER)") $(if $(ACTIVITY),--activity)

# Option for `make docs-shots`: names of the images, separated by spaces.
ONLY ?=

docs-shots: ## Make the screenshots in docs/images and landingpage from sample data (ONLY="board task-dark" makes only those images)
	@$(SHOT) && KARTARO_HOME=$$(mktemp -d) $(X11) scripts/docs-shots.sh target/debug/kartaro docs/images $(ONLY)
	@scripts/landing-images.sh

landing-images: ## Copy the screenshots of docs/images that the landing page uses
	@scripts/landing-images.sh

clean: ## Remove the build folder
	@cargo clean --quiet && echo "clean: ok"
