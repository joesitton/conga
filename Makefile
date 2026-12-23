SHELL := /bin/bash
.DEFAULT_GOAL := help

SEMGREP_VERSION := 1.189.0
# Unpinned, uv takes the newest Python installed, for which semgrep's C
# dependencies may have no wheels.
SEMGREP_PYTHON := 3.14

UV_RUN := uv run --locked
SEMGREP := uv tool run --python $(SEMGREP_PYTHON) --from semgrep==$(SEMGREP_VERSION) semgrep
SEMGREP_RULES := .semgrep/python.yml .semgrep/security.yml
SEMGREP_TEST_STAMP := .semgrep-test.stamp
# The hooks pass changed files in PATHS.
SOURCE_PATHS = $(or $(strip $(PATHS)),src tests scripts)

.PHONY: help
help: ## Show available targets
	@awk -F ':.*## ' '/^[a-z-]+:.*## / { printf "%-20s %s\n", $$1, $$2 }' $(MAKEFILE_LIST)

.PHONY: bootstrap setup
bootstrap: ## Install the locked development environment
	@uv sync --locked

# lefthook.yml pins the version; its `lefthook:` line is the command to run.
setup: ## Install the git hooks
	@lefthook="$$(sed -n 's/^lefthook: //p' lefthook.yml)"; $$lefthook validate && $$lefthook install

.PHONY: lint lint-ruff format-check lint-complexity lint-semgrep-test lint-semgrep-scan lint-layout
lint: lint-ruff format-check lint-complexity lint-semgrep-test lint-semgrep-scan lint-layout ## Run every lint check

# --force-exclude: the hooks pass files by name, and excluded files stay skipped.
lint-ruff: ## Run Ruff; optionally set PATHS='<files or directories>'
	@$(UV_RUN) ruff check --force-exclude $(SOURCE_PATHS)

format-check: ## Verify formatting; optionally set PATHS
	@$(UV_RUN) ruff format --force-exclude --check $(SOURCE_PATHS)

lint-complexity: ## Check cognitive complexity (limit in pyproject.toml)
	@$(UV_RUN) complexipy --snapshot-ignore --no-ignore

lint-semgrep-test: $(SEMGREP_TEST_STAMP) ## Test the Semgrep rules against their fixtures

$(SEMGREP_TEST_STAMP): Makefile $(SEMGREP_RULES) $(SEMGREP_RULES:.yml=.py)
	@$(foreach rules,$(SEMGREP_RULES),$(SEMGREP) --test --config $(rules) $(rules:.yml=.py) &&) touch $@

# --project-root: Semgrep otherwise takes its root from git, so rule `paths:`
# patterns would match differently in a copy without .git.
# __pycache__: --no-git-ignore would otherwise hand .pyc files to the generic rules.
lint-semgrep-scan: ## Run the Semgrep rules; optionally set PATHS
	@$(SEMGREP) $(addprefix --config ,$(SEMGREP_RULES)) --error --metrics off --disable-nosem --quiet \
		--project-root . --no-git-ignore --exclude __pycache__ $(SOURCE_PATHS)

lint-layout: ## Check declaration order; optionally set PATHS
	@$(UV_RUN) conga $(SOURCE_PATHS)

.PHONY: format format-layout
format: ## Apply Ruff fixes and formatting; optionally set PATHS
	@$(UV_RUN) ruff check --force-exclude --fix --exit-zero $(SOURCE_PATHS)
	@$(UV_RUN) ruff format --force-exclude $(SOURCE_PATHS)

format-layout: ## Reorder declarations in place; optionally set PATHS
	@$(UV_RUN) conga --fix $(SOURCE_PATHS)

.PHONY: typecheck test
typecheck: ## Run ty; optionally set PATHS
	@$(UV_RUN) ty check --force-exclude $(PATHS)

test: ## Run the tests; optionally set FILES='<test files>' or TEST=<expression>
	@$(UV_RUN) pytest -q $(FILES) $(if $(TEST),-k "$(TEST)")
