SHELL := /bin/bash
.DEFAULT_GOAL := help

.PHONY: help
help: ## Show available targets
	@awk -F ':.*## ' '/^[a-z-]+:.*## / { printf "%-20s %s\n", $$1, $$2 }' $(MAKEFILE_LIST)

# lefthook.yml pins the version; its `lefthook:` line is the command to run.
.PHONY: setup
setup: ## Install the git hooks
	@lefthook="$$(sed -n 's/^lefthook: //p' lefthook.yml)"; $$lefthook validate && $$lefthook install

.PHONY: lint format-check lint-clippy lint-layout
lint: format-check lint-clippy lint-layout ## Run every lint check

format-check: ## Verify formatting
	@cargo fmt --check

lint-clippy: ## Run Clippy; warnings are errors
	@cargo clippy --locked --all-targets -- -D warnings

lint-layout: ## Check declaration order with this checkout's conga
	@cargo run --locked --quiet -- src tests examples

.PHONY: format
format: ## Apply formatting
	@cargo fmt

.PHONY: test
test: ## Run the tests; optionally set TEST=<part of a test name>
	@cargo test --locked $(TEST)
