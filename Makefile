.PHONY: all build release install clean test check fmt lint
.PHONY: qdrant-start qdrant-stop qdrant-logs qdrant-status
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
	cargo build --release

## Install to ~/.cargo/bin
install: release
	cargo install --path .

## Clean build artifacts
clean:
	cargo clean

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
# DOCKER / QDRANT TARGETS
# =============================================================================

## Start Qdrant (required for indexing)
qdrant-start:
	docker compose up -d qdrant
	@echo "Waiting for Qdrant to be ready..."
	@sleep 3
	@curl -sf http://localhost:6333/ > /dev/null && echo "✓ Qdrant is ready at http://localhost:6333" || echo "⚠ Qdrant may still be starting..."

## Stop Qdrant
qdrant-stop:
	docker compose down

## View Qdrant logs
qdrant-logs:
	docker compose logs -f qdrant

## Check Qdrant status
qdrant-status:
	@curl -sf http://localhost:6333/ > /dev/null && echo "✓ Qdrant is running" || echo "✗ Qdrant is not running"
	@curl -sf http://localhost:6333/collections 2>/dev/null | jq -r '.result.collections[].name' 2>/dev/null | while read col; do echo "  Collection: $$col"; done || true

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

## Full setup: build release + start qdrant
setup: release qdrant-start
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
# HELP
# =============================================================================

## Show this help
help:
	@echo "Indexer - Codebase Indexing Tool with MCP Server"
	@echo ""
	@echo "Usage: make [target]"
	@echo ""
	@echo "Build Targets:"
	@echo "  build        Build debug binary"
	@echo "  release      Build release binary"
	@echo "  install      Install to ~/.cargo/bin"
	@echo "  clean        Clean build artifacts"
	@echo ""
	@echo "Development:"
	@echo "  test         Run tests (excludes integration)"
	@echo "  test-all     Run all tests (requires Qdrant)"
	@echo "  test-integration  Run integration tests only"
	@echo "  check        Check code without building"
	@echo "  fmt          Format code"
	@echo "  lint         Run clippy lints"
	@echo "  tidy         Format and lint"
	@echo ""
	@echo "Docker/Qdrant:"
	@echo "  qdrant-start Start Qdrant container"
	@echo "  qdrant-stop  Stop Qdrant container"
	@echo "  qdrant-logs  View Qdrant logs"
	@echo "  qdrant-status Check Qdrant status"
	@echo "  ollama-start Start Ollama container (optional)"
	@echo ""
	@echo "Workflow:"
	@echo "  setup        Full setup (build + start qdrant)"
	@echo "  config       Create example config file"
	@echo "  config-ollama Create config for Ollama local embeddings"
	@echo "  index        Index a project (PATH_TO_INDEX=...)"
	@echo "  search       Search indexed code (QUERY='...')"
	@echo "  serve        Start MCP server (stdio)"
	@echo "  serve-sse    Start MCP server (SSE)"
	@echo ""
	@echo "Examples:"
	@echo "  make setup"
	@echo "  make index PATH_TO_INDEX=./my-project"
	@echo "  make search QUERY='authentication handler'"
	@echo "  make serve"

