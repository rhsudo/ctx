.PHONY: all build release install clean test check fmt lint
.PHONY: docker-start docker-stop docker-logs docker-status docker-restart docker-down
.PHONY: qdrant-start qdrant-stop qdrant-logs qdrant-status
.PHONY: searxng-start searxng-stop searxng-logs
.PHONY: crawl4ai-start crawl4ai-stop crawl4ai-logs
.PHONY: probe-check probe-fetch probe-info build-with-probe
.PHONY: index search serve help

# Default target
all: build

# =============================================================================
# BUILD TARGETS
# =============================================================================

## Build debug binary
build:
	cargo build

## Build release binary
release:
	cargo build --release --features pdf-images

## Build with embedded probe binary (requires probe in PATH or PROBE_BINARY_PATH)
build-with-probe:
	@if [ -n "$(PROBE_BINARY_PATH)" ]; then \
		echo "Using probe binary from PROBE_BINARY_PATH: $(PROBE_BINARY_PATH)"; \
		PROBE_BINARY_PATH="$(PROBE_BINARY_PATH)" cargo build --release --features pdf-images; \
	elif command -v probe > /dev/null 2>&1; then \
		echo "Using probe binary from PATH: $$(which probe)"; \
		cargo build --release --features pdf-images; \
	else \
		echo "Error: probe binary not found. Install with 'make probe-fetch' or set PROBE_BINARY_PATH"; \
		exit 1; \
	fi

## Install to ~/.cargo/bin
install: release
	cargo install --path .

## Clean build artifacts
clean:
	cargo clean

# =============================================================================
# PROBE INTEGRATION TARGETS
# =============================================================================

## Check if probe binary is available and show version
probe-check:
	@if command -v probe > /dev/null 2>&1; then \
		echo "✓ probe is installed: $$(which probe)"; \
		probe --version; \
	elif [ -n "$(PROBE_BINARY_PATH)" ] && [ -f "$(PROBE_BINARY_PATH)" ]; then \
		echo "✓ probe binary at PROBE_BINARY_PATH: $(PROBE_BINARY_PATH)"; \
		$(PROBE_BINARY_PATH) --version; \
	else \
		echo "✗ probe not found"; \
		echo ""; \
		echo "To install probe:"; \
		echo "  make probe-fetch"; \
		echo "  # Or manually: curl -fsSL https://raw.githubusercontent.com/buger/probe/main/install.sh | bash"; \
		exit 1; \
	fi

## Install probe using the official install script
probe-fetch:
	@if command -v probe > /dev/null 2>&1; then \
		echo "✓ probe is already installed: $$(which probe)"; \
		probe --version; \
	else \
		echo "Installing probe via official install script..."; \
		curl -fsSL https://raw.githubusercontent.com/buger/probe/main/install.sh | bash; \
	fi

## Show probe integration info and binary size
probe-info:
	@echo "=== Probe Integration Status ==="
	@if command -v probe > /dev/null 2>&1; then \
		PROBE_PATH=$$(which probe); \
		echo "Binary path: $$PROBE_PATH"; \
		probe --version; \
		REAL_PATH=$$(readlink -f "$$PROBE_PATH" 2>/dev/null || echo "$$PROBE_PATH"); \
		PROBE_SIZE=$$(du -h "$$REAL_PATH" | cut -f1); \
		echo "Binary size: $$PROBE_SIZE"; \
		echo ""; \
		echo "Embedding will add ~$$PROBE_SIZE to the indexer binary."; \
		echo ""; \
		echo "To build with embedded probe:"; \
		echo "  make build-with-probe"; \
	else \
		echo "probe not installed - hybrid search will fall back to semantic-only"; \
		echo ""; \
		echo "To install: make probe-fetch"; \
	fi

# =============================================================================
# DEVELOPMENT TARGETS
# =============================================================================

## Run tests (unit + integration, excluding ignored)
test:
	cargo test

## Run all tests including integration tests (requires Qdrant + embeddings)
test-all:
	cargo test -- --include-ignored

## Run only integration tests (requires Qdrant + embeddings)
test-integration:
	cargo test -- --ignored

## Check code without building
check:
	cargo check

## Format code
fmt:
	cargo fmt

## Run clippy lints
lint:
	cargo clippy -- -D warnings

## Format and lint
tidy: fmt lint

# =============================================================================
# DOCKER COMPOSE TARGETS
# =============================================================================

## Start all services (Qdrant + SearXNG + Crawl4AI)
docker-start:
	docker compose up -d
	@echo "Waiting for services to be ready..."
	@sleep 3
	@curl -sf http://localhost:6333/ > /dev/null && echo "✓ Qdrant is ready at http://localhost:6333" || echo "⚠ Qdrant may still be starting..."
	@curl -sf http://localhost:8080/ > /dev/null && echo "✓ SearXNG is ready at http://localhost:8080" || echo "⚠ SearXNG may still be starting..."
	@curl -sf http://localhost:11235/health > /dev/null && echo "✓ Crawl4AI is ready at http://localhost:11235" || echo "⚠ Crawl4AI may still be starting..."

## Stop all services (keeps containers)
docker-stop:
	docker compose stop

## Restart all services
docker-restart:
	docker compose restart

## Stop and remove all containers
docker-down:
	docker compose down

## View logs for all services
docker-logs:
	docker compose logs -f

## Check status of all services
docker-status:
	@echo "=== Docker Compose Services ==="
	@docker compose ps
	@echo ""
	@curl -sf http://localhost:6333/ > /dev/null && echo "✓ Qdrant is running at http://localhost:6333" || echo "✗ Qdrant is not running"
	@curl -sf http://localhost:6333/collections 2>/dev/null | jq -r '.result.collections[].name' 2>/dev/null | while read col; do echo "  Collection: $$col"; done || true
	@curl -sf http://localhost:8080/ > /dev/null && echo "✓ SearXNG is running at http://localhost:8080" || echo "✗ SearXNG is not running"
	@curl -sf http://localhost:11235/health > /dev/null && echo "✓ Crawl4AI is running at http://localhost:11235" || echo "✗ Crawl4AI is not running"

# =============================================================================
# INDIVIDUAL SERVICE TARGETS
# =============================================================================

## Start Qdrant only
qdrant-start:
	docker compose up -d qdrant
	@echo "Waiting for Qdrant to be ready..."
	@sleep 3
	@curl -sf http://localhost:6333/ > /dev/null && echo "✓ Qdrant is ready at http://localhost:6333" || echo "⚠ Qdrant may still be starting..."

## Stop Qdrant only
qdrant-stop:
	docker compose stop qdrant

## View Qdrant logs
qdrant-logs:
	docker compose logs -f qdrant

## Check Qdrant status
qdrant-status:
	@curl -sf http://localhost:6333/ > /dev/null && echo "✓ Qdrant is running" || echo "✗ Qdrant is not running"
	@curl -sf http://localhost:6333/collections 2>/dev/null | jq -r '.result.collections[].name' 2>/dev/null | while read col; do echo "  Collection: $$col"; done || true

## Start SearXNG only
searxng-start:
	docker compose up -d searxng
	@echo "Waiting for SearXNG to be ready..."
	@sleep 3
	@curl -sf http://localhost:8080/ > /dev/null && echo "✓ SearXNG is ready at http://localhost:8080" || echo "⚠ SearXNG may still be starting..."

## Stop SearXNG only
searxng-stop:
	docker compose stop searxng

## View SearXNG logs
searxng-logs:
	docker compose logs -f searxng

## Start Crawl4AI only
crawl4ai-start:
	docker compose up -d crawl4ai
	@echo "Waiting for Crawl4AI to be ready..."
	@sleep 5
	@curl -sf http://localhost:11235/health > /dev/null && echo "✓ Crawl4AI is ready at http://localhost:11235" || echo "⚠ Crawl4AI may still be starting..."

## Stop Crawl4AI only
crawl4ai-stop:
	docker compose stop crawl4ai

## View Crawl4AI logs
crawl4ai-logs:
	docker compose logs -f crawl4ai

## Start Ollama (optional, for local embeddings)
ollama-start:
	docker compose up -d ollama
	@echo "Ollama started. Pull an embedding model with:"
	@echo "  docker exec -it indexer-ollama ollama pull nomic-embed-text"

# =============================================================================
# INDEXER WORKFLOW TARGETS
# =============================================================================

## Index current directory (requires OPENAI_API_KEY or local endpoint)
index:
	@if [ -z "$(PATH_TO_INDEX)" ]; then \
		echo "Usage: make index PATH_TO_INDEX=/path/to/project"; \
		exit 1; \
	fi
	./target/release/indexer index $(PATH_TO_INDEX) $(ARGS)

## Search indexed codebase
search:
	@if [ -z "$(QUERY)" ]; then \
		echo "Usage: make search QUERY='your search query'"; \
		exit 1; \
	fi
	./target/release/indexer search "$(QUERY)" $(ARGS)

## Start MCP server (stdio mode)
serve:
	./target/release/indexer serve --stdio $(ARGS)

## Start MCP server (SSE mode)
serve-sse:
	./target/release/indexer serve --sse --port $(or $(PORT),8080) $(ARGS)

# =============================================================================
# QUICK START WORKFLOW
# =============================================================================

## Full setup: build release + start all services
setup: release docker-start
	@echo ""
	@echo "✓ Setup complete!"
	@echo ""
	@echo "Next steps:"
	@echo "  1. Set your OpenAI API key:  export OPENAI_API_KEY='sk-...'"
	@echo "     OR configure a local endpoint in indexer.toml"
	@echo ""
	@echo "  2. Index a project:  make index PATH_TO_INDEX=/path/to/project"
	@echo "  3. Search:           make search QUERY='your query'"
	@echo "  4. Start MCP:        make serve"

## Create example config file
config:
	@if [ -f indexer.toml ]; then \
		echo "indexer.toml already exists"; \
	else \
		echo '# Indexer Configuration' > indexer.toml; \
		echo '' >> indexer.toml; \
		echo '[indexing]' >> indexer.toml; \
		echo 'chunk_size = 1000' >> indexer.toml; \
		echo 'chunk_overlap = 200' >> indexer.toml; \
		echo 'file_patterns = ["*.rs", "*.py", "*.ts", "*.js", "*.go", "*.java", "*.md"]' >> indexer.toml; \
		echo 'ignore_patterns = ["target/", "node_modules/", ".git/", "dist/", "build/"]' >> indexer.toml; \
		echo '' >> indexer.toml; \
		echo '[embedding]' >> indexer.toml; \
		echo '# OpenAI (default)' >> indexer.toml; \
		echo 'model = "text-embedding-3-small"' >> indexer.toml; \
		echo 'vector_size = 1536' >> indexer.toml; \
		echo '' >> indexer.toml; \
		echo '# For local OpenAI-compatible endpoint (e.g., Ollama, LM Studio, vLLM):' >> indexer.toml; \
		echo '# api_base = "http://localhost:11434/v1"' >> indexer.toml; \
		echo '# api_key = "ollama"  # Some endpoints require any non-empty key' >> indexer.toml; \
		echo '# model = "nomic-embed-text"' >> indexer.toml; \
		echo '# vector_size = 768' >> indexer.toml; \
		echo '' >> indexer.toml; \
		echo '[qdrant]' >> indexer.toml; \
		echo 'url = "http://localhost:6334"' >> indexer.toml; \
		echo 'collection_prefix = "indexer"' >> indexer.toml; \
		echo '' >> indexer.toml; \
		echo '[mcp]' >> indexer.toml; \
		echo 'transport = "stdio"' >> indexer.toml; \
		echo 'sse_port = 8080' >> indexer.toml; \
		echo "✓ Created indexer.toml"; \
	fi

## Create config for Ollama local embeddings
config-ollama:
	@echo '# Indexer Configuration - Ollama Local Embeddings' > indexer.toml
	@echo '' >> indexer.toml
	@echo '[indexing]' >> indexer.toml
	@echo 'chunk_size = 1000' >> indexer.toml
	@echo 'chunk_overlap = 200' >> indexer.toml
	@echo '' >> indexer.toml
	@echo '[embedding]' >> indexer.toml
	@echo 'api_base = "http://localhost:11434/v1"' >> indexer.toml
	@echo 'api_key = "ollama"' >> indexer.toml
	@echo 'model = "nomic-embed-text"' >> indexer.toml
	@echo 'vector_size = 768' >> indexer.toml
	@echo '' >> indexer.toml
	@echo '[qdrant]' >> indexer.toml
	@echo 'url = "http://localhost:6334"' >> indexer.toml
	@echo '' >> indexer.toml
	@echo "✓ Created indexer.toml for Ollama"
	@echo ""
	@echo "Make sure to pull the embedding model:"
	@echo "  ollama pull nomic-embed-text"

# =============================================================================
# HELP (auto-generated from ## comments)
# =============================================================================

## Show this help
help:
	@echo "Indexer - Codebase Indexing Tool with MCP Server"
	@echo ""
	@echo "Usage: make [target]"
	@echo ""
	@grep -E '^# =+$$' $(MAKEFILE_LIST) | head -1 > /dev/null && \
	awk '/^# =+$$/{if(section)print""; section=1; next} \
		/^# [A-Z]/{if(section){gsub(/^# /,""); print "\033[1m" $$0 "\033[0m"}} \
		/^## /{desc=$$0; sub(/^## /,"",desc); getline; if(/^[a-zA-Z_-]+:/){target=$$1; sub(/:$$/,"",target); printf "  \033[36m%-18s\033[0m %s\n", target, desc}}' $(MAKEFILE_LIST)
	@echo ""
	@echo "Examples:"
	@echo "  make setup                              # Build and start all services"
	@echo "  make index PATH_TO_INDEX=./my-project   # Index a project"
	@echo "  make search QUERY='auth handler'        # Search indexed code"
	@echo "  make docker-status                      # Check all service status"

