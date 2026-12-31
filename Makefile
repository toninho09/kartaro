# Short commands with short output. Agents: use these targets, not raw cargo commands.
# On success a target prints one line. On failure it prints only the errors.

SHELL := /bin/bash
.DEFAULT_GOAL := help

# Data folder for manual runs. It keeps your real board (~/.kartaro) safe.
# One test board for each checkout.
KHOME ?= /tmp/kartaro-dev-$(notdir $(CURDIR))
# Number of tasks for `make seed`.
N ?= 5000

CARGO_SHORT := --quiet --message-format short
.PHONY: help check check-lite static fmt fmt-check platform-check migration-check lint deny test test-core test-mcp test-cli test-gui build release run timing seed perf shot docs-shots landing-images coverage clean decisions docs-check docs-for

help: ## Show the targets
	@grep -E '^[a-z-]+:.*## ' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  %-14s %s\n", $$1, $$2}'

# Test files that start many processes (git, agents, sandbox). `make check-lite` does not build or run them.
# A new test file is in `make check-lite` until you add its name here.
SLOW_TESTS := acp alerts autonomy cli coordinator merge request revert sandbox sandbox_check sandbox_escape sandbox_mcp \
  sandbox_member sandbox_start workflow
LITE_TESTS = unit $(filter-out $(SLOW_TESTS),$(sort $(basename $(notdir $(wildcard crates/*/tests/*.rs)))))

# One `make` target wraps each cargo command; it prints one line on success (T-05).
check: static test ## Run all checks (format, platform code, migrations, docs, clippy, all tests). Run before a commit.
	@echo "check: ok"

# The slow test files use most of the time of `make check`, because each one starts thousands of processes.
# Only `make check` finds an error that needs them.
check-lite: static ## The checks of `make check` without the slow test files (SLOW_TESTS). Run while you work.
	@FILE="$(LITE_TESTS)" scripts/test.sh --workspace
	@echo "check-lite: ok (run 'make check' before a commit)"

static: ## Format, platform code, migrations, docs and clippy, at the same time
	@$(MAKE) --no-print-directory -j5 fmt-check platform-check migration-check docs-check lint

fmt: ## Format the code
	@cargo fmt --all && echo "fmt: ok"

fmt-check: ## Fail if the code is not formatted (prints the file names)
	@cargo fmt --all --check -- -l >/dev/null 2>&1 && echo "fmt-check: ok" || { cargo fmt --all --check -- -l; echo "fmt-check: run 'make fmt'"; exit 1; }

platform-check: ## Fail if code for one system is outside the `platform` folders
	@scripts/platform-check.sh

migration-check: ## Fail if a migration of `main` changes its text or its position
	@scripts/migration-check.sh

docs-check: ## Fail on a broken doc link, a missing or wrong `//! Doc:` line, or a large reference doc or line
	@scripts/docs-check.sh

# Option for `make docs-for`: compare with this commit or branch.
BASE ?= HEAD

docs-for: ## List the docs of the changed modules (BASE=main also includes the commits of the branch)
	@scripts/docs-for.sh $(BASE)

lint: ## Clippy, warnings are errors
	@cargo clippy $(CARGO_SHORT) --workspace --all-targets -- -D warnings && echo "lint: ok"

deny: ## Security, licenses and sources of the dependencies (needs cargo-deny and the network)
	@cargo deny --all-features --log-level error check && echo "deny: ok"

# Options for the test targets: FILE=merge runs one test file (`unit`: the tests in src/), TEST=text runs the
# tests with this text in their name. Make gives them to the script in the environment.
test: ## All tests (FILE=merge runs one test file, TEST=text the tests with this name; also for test-*)
	@scripts/test.sh --workspace

test-core: ## Core tests only (no GPUI build, fast)
	@scripts/test.sh -p kartaro-core

test-mcp: ## MCP tests only (no GPUI build)
	@scripts/test.sh -p kartaro-mcp

test-cli: ## CLI tests only (builds the binary, thus the GUI)
	@scripts/test.sh -p kartaro

test-gui: ## GUI tests only
	@scripts/test.sh -p kartaro-gui

# The coverage fails when a file of core, MCP or CLI is under 90% covered (T-12).
coverage: ## Line coverage of core, MCP and CLI (needs cargo-llvm-cov). Fails when a file is under 90%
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
# On Linux, only an X11 window gives its pixels. macOS does not have this variable.
X11 := env -u WAYLAND_DISPLAY

shot: ## Save a PNG of the GUI with the data in KHOME to OUT (OPEN=api#1 opens a task dialog, FILTER=tag:api sets the filter, ACTIVITY=1 opens the activity panel)
	@$(SHOT) && KARTARO_HOME=$(KHOME) $(X11) target/debug/kartaro --screenshot $(OUT) $(if $(OPEN),--open $(OPEN)) $(if $(FILTER),--filter "$(FILTER)") $(if $(ACTIVITY),--activity)

# Option for `make docs-shots`: names of the images, separated by spaces.
ONLY ?=

docs-shots: ## Make the screenshots in docs/images and landingpage from sample data (ONLY="board task-dark" makes only those images)
	@$(SHOT) && KARTARO_HOME=$$(mktemp -d) $(X11) scripts/docs-shots.sh target/debug/kartaro docs/images $(ONLY)
	@scripts/landing-images.sh

decisions: ## List the decisions with their status and the later decisions that change them
	@scripts/decisions.sh

landing-images: ## Copy the screenshots of docs/images that the landing page uses
	@scripts/landing-images.sh

clean: ## Remove the build folder
	@cargo clean --quiet && echo "clean: ok"
