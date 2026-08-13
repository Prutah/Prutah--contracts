.DEFAULT_GOAL := help
CARGO ?= cargo
WASM := target/wasm32-unknown-unknown/release/prutah_account.wasm

.PHONY: help
help: ## Show this help
	@grep -hE '^[a-zA-Z_-]+:.*?## ' $(MAKEFILE_LIST) \
		| awk 'BEGIN {FS = ":.*?## "}; {printf "  \033[36m%-16s\033[0m %s\n", $$1, $$2}'

.PHONY: build
build: ## Build the contract Wasm
	$(CARGO) build --release --target wasm32-unknown-unknown -p prutah-account
	@ls -l $(WASM)

.PHONY: test
test: ## Run the unit + invariant suite
	$(CARGO) test --workspace --all-features

.PHONY: fmt
fmt: ## Format the workspace
	$(CARGO) fmt --all

.PHONY: lint
lint: ## Run clippy the way CI runs it
	$(CARGO) clippy --workspace --all-targets --all-features -- -D warnings

.PHONY: check
check: ## Everything CI checks, locally, failing fastest first
	./scripts/check.sh

.PHONY: deploy-testnet
deploy-testnet: build ## Deploy to testnet and record the deployment
	./scripts/deploy-testnet.sh

.PHONY: clean
clean: ## Remove build artifacts
	$(CARGO) clean
