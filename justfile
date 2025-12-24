# ctx - Codebase Context Tool with MCP Server
# Run `just` or `just --list` to see available recipes

# Default recipe: build debug binary
default: build

# =============================================================================
# BUILD TARGETS
# =============================================================================

# Build debug binary
build:
    cargo build

# Build release binary (requires probe in PATH or PROBE_BINARY_PATH)
release:
    cargo build --release

# Install to ~/.cargo/bin
install: release
    cargo install --path .

# Clean build artifacts
clean:
    cargo clean

# Full CI pipeline
ci: check lint test-all release

# =============================================================================
# PROBE INTEGRATION TARGETS
# =============================================================================

# Check if probe binary is available and show version
probe-check:
    #!/usr/bin/env bash
    if command -v probe > /dev/null 2>&1; then
        echo "✓ probe is installed: $(which probe)"
        probe --version
    elif [ -n "${PROBE_BINARY_PATH:-}" ] && [ -f "${PROBE_BINARY_PATH}" ]; then
        echo "✓ probe binary at PROBE_BINARY_PATH: ${PROBE_BINARY_PATH}"
        "${PROBE_BINARY_PATH}" --version
    else
        echo "✗ probe not found"
        echo ""
        echo "To install probe:"
        echo "  just probe-fetch"
        echo "  # Or manually: curl -fsSL https://raw.githubusercontent.com/buger/probe/main/install.sh | bash"
        exit 1
    fi

# Install probe using the official install script
probe-fetch:
    #!/usr/bin/env bash
    if command -v probe > /dev/null 2>&1; then
        echo "✓ probe is already installed: $(which probe)"
        probe --version
    else
        echo "Installing probe via official install script..."
        curl -fsSL https://raw.githubusercontent.com/buger/probe/main/install.sh | bash
    fi

# Show probe integration info and binary size
probe-info:
    #!/usr/bin/env bash
    echo "=== Probe Integration Status ==="
    if command -v probe > /dev/null 2>&1; then
        PROBE_PATH=$(which probe)
        echo "Binary path: $PROBE_PATH"
        probe --version
        REAL_PATH=$(readlink -f "$PROBE_PATH" 2>/dev/null || echo "$PROBE_PATH")
        PROBE_SIZE=$(du -h "$REAL_PATH" | cut -f1)
        echo "Binary size: $PROBE_SIZE"
        echo ""
        echo "Embedding will add ~$PROBE_SIZE to the ctx binary."
        echo ""
        echo "To build with embedded probe:"
        echo "  make build-with-probe"
    else
        echo "probe not installed - hybrid search will fall back to semantic-only"
        echo ""
        echo "To install: just probe-fetch"
    fi

# =============================================================================
# DEVELOPMENT TARGETS
# =============================================================================

# Run tests (unit + integration, excluding ignored)
test:
    cargo test

# Run all tests including integration tests (requires Qdrant + embeddings)
test-all:
    cargo test -- --include-ignored

# Run only integration tests (requires Qdrant + embeddings)
test-integration:
    cargo test -- --ignored

# Check code without building
check:
    cargo check

# Format code
fmt:
    cargo fmt

# Run clippy lints
lint:
    cargo clippy -- -D warnings

# Format and lint
tidy: fmt lint

# =============================================================================
# DOCKER COMPOSE TARGETS
# =============================================================================

# Start all services (Qdrant + SearXNG + Crawl4AI)
docker-start:
    docker compose up -d
    @echo "Waiting for services to be ready..."
    @sleep 3
    @curl -sf http://localhost:6333/ > /dev/null && echo "✓ Qdrant is ready at http://localhost:6333" || echo "⚠ Qdrant may still be starting..."
    @curl -sf http://localhost:8080/ > /dev/null && echo "✓ SearXNG is ready at http://localhost:8080" || echo "⚠ SearXNG may still be starting..."
    @curl -sf http://localhost:11235/health > /dev/null && echo "✓ Crawl4AI is ready at http://localhost:11235" || echo "⚠ Crawl4AI may still be starting..."

# Stop all services (keeps containers)
docker-stop:
    docker compose stop

# Restart all services
docker-restart:
    docker compose restart

# Stop and remove all containers
docker-down:
    docker compose down

# View logs for all services
docker-logs:
    docker compose logs -f

# Check status of all services
docker-status:
    #!/usr/bin/env bash
    echo "=== Docker Compose Services ==="
    docker compose ps
    echo ""
    curl -sf http://localhost:6333/ > /dev/null && echo "✓ Qdrant is running at http://localhost:6333" || echo "✗ Qdrant is not running"
    curl -sf http://localhost:6333/collections 2>/dev/null | jq -r '.result.collections[].name' 2>/dev/null | while read col; do echo "  Collection: $col"; done || true
    curl -sf http://localhost:8080/ > /dev/null && echo "✓ SearXNG is running at http://localhost:8080" || echo "✗ SearXNG is not running"
    curl -sf http://localhost:11235/health > /dev/null && echo "✓ Crawl4AI is running at http://localhost:11235" || echo "✗ Crawl4AI is not running"

# =============================================================================
# INDIVIDUAL SERVICE TARGETS
# =============================================================================

# Start Qdrant only
qdrant-start:
    docker compose up -d qdrant
    @echo "Waiting for Qdrant to be ready..."
    @sleep 3
    @curl -sf http://localhost:6333/ > /dev/null && echo "✓ Qdrant is ready at http://localhost:6333" || echo "⚠ Qdrant may still be starting..."

# Stop Qdrant only
qdrant-stop:
    docker compose stop qdrant

# View Qdrant logs
qdrant-logs:
    docker compose logs -f qdrant

# Check Qdrant status
qdrant-status:
    #!/usr/bin/env bash
    curl -sf http://localhost:6333/ > /dev/null && echo "✓ Qdrant is running" || echo "✗ Qdrant is not running"
    curl -sf http://localhost:6333/collections 2>/dev/null | jq -r '.result.collections[].name' 2>/dev/null | while read col; do echo "  Collection: $col"; done || true

# Start SearXNG only
searxng-start:
    docker compose up -d searxng
    @echo "Waiting for SearXNG to be ready..."
    @sleep 3
    @curl -sf http://localhost:8080/ > /dev/null && echo "✓ SearXNG is ready at http://localhost:8080" || echo "⚠ SearXNG may still be starting..."

# Stop SearXNG only
searxng-stop:
    docker compose stop searxng

# View SearXNG logs
searxng-logs:
    docker compose logs -f searxng

# Start Crawl4AI only
crawl4ai-start:
    docker compose up -d crawl4ai
    @echo "Waiting for Crawl4AI to be ready..."
    @sleep 5
    @curl -sf http://localhost:11235/health > /dev/null && echo "✓ Crawl4AI is ready at http://localhost:11235" || echo "⚠ Crawl4AI may still be starting..."

# Stop Crawl4AI only
crawl4ai-stop:
    docker compose stop crawl4ai

# View Crawl4AI logs
crawl4ai-logs:
    docker compose logs -f crawl4ai

# =============================================================================
# CTX WORKFLOW TARGETS
# =============================================================================

# Index a directory (requires OPENAI_API_KEY or local endpoint)
index path_to_index *args:
    ./target/release/ctx index {{ path_to_index }} {{ args }}

# Search indexed codebase
search query *args:
    ./target/release/ctx search "{{ query }}" {{ args }}

# Start MCP server (stdio mode)
serve *args:
    ./target/release/ctx serve --stdio {{ args }}

# Start MCP server (SSE mode)
serve-sse port="8080" *args:
    ./target/release/ctx serve --sse --port {{ port }} {{ args }}

# =============================================================================
# QUICK START WORKFLOW
# =============================================================================

# Full setup: build release + start all services
setup: release docker-start
    @echo ""
    @echo "✓ Setup complete!"
    @echo ""
    @echo "Next steps:"
    @echo "  1. Set your OpenAI API key:  export OPENAI_API_KEY='sk-...'"
    @echo "     OR configure a local endpoint in ctx.toml"
    @echo ""
    @echo "  2. Index a project:  just index /path/to/project"
    @echo "  3. Search:           just search 'your query'"
    @echo "  4. Start MCP:        just serve"

# Create example config file
config:
    #!/usr/bin/env bash
    if [ -f ctx.toml ]; then
        echo "ctx.toml already exists"
    else
        cat > ctx.toml << 'EOF'
    # ctx Configuration

    [indexing]
    chunk_size = 1000
    chunk_overlap = 200
    file_patterns = ["*.rs", "*.py", "*.ts", "*.js", "*.go", "*.java", "*.md"]
    ignore_patterns = ["target/", "node_modules/", ".git/", "dist/", "build/"]

    [embedding]
    # OpenAI (default)
    model = "text-embedding-3-small"
    vector_size = 1536

    # For local OpenAI-compatible endpoint (e.g., Ollama, LM Studio, vLLM):
    # api_base = "http://localhost:11434/v1"
    # api_key = "ollama"  # Some endpoints require any non-empty key
    # model = "nomic-embed-text"
    # vector_size = 768

    [qdrant]
    url = "http://localhost:6334"
    collection_prefix = "ctx"

    [mcp]
    transport = "stdio"
    sse_port = 8080
    EOF
        echo "✓ Created ctx.toml"
    fi
