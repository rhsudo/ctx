# Indexer

A fast, efficient codebase indexing tool with MCP server for LLM integration.

## Features

- **Semantic Search**: Index your codebase and search using natural language queries
- **Smart Chunking**: Swiftide-powered semantic chunking for better code understanding
- **RAG Reasoning**: Ask questions about your codebase and get AI-generated answers with code citations
- **HyDE & Sub-questions**: Advanced query transformations for better retrieval
- **Web Search**: Search the web using SearXNG and synthesize answers with LLM
- **Research Mode**: Conduct comprehensive agentic research on any topic with multi-iteration investigation
- **MCP Server**: Expose search capabilities to LLMs via the Model Context Protocol
- **Multiple Transports**: Support for stdio and SSE transports
- **Local & Cloud Embeddings**: Works with OpenAI, FastEmbed (local), or any OpenAI-compatible endpoint
- **Configurable**: TOML configuration for customizing indexing behavior
- **Pipeline Selection**: Choose between streaming (Swiftide) or primitive (line-based) indexing
- **RAG Evaluation**: RAGAS-style metrics for benchmarking RAG quality

## Prerequisites

- Rust 1.70+
- [Qdrant](https://qdrant.tech/) vector database (Docker Compose included)
- OpenAI API key OR a local OpenAI-compatible endpoint (e.g., Ollama)

## Quick Start

### 1. Setup

```bash
# Build and start Qdrant
make setup
```

### 2. Configure Embeddings

**Option A: OpenAI (default)**
```bash
export OPENAI_API_KEY="your-api-key"
```

**Option B: FastEmbed (Local, No API Required)**
```toml
# indexer.toml
[embedding]
provider = "fastembed"
fastembed_model = "BAAI/bge-small-en-v1.5"
vector_size = 384
```

**Option C: Local Ollama**
```bash
# Start Ollama and pull an embedding model
ollama pull nomic-embed-text

# Create config for local embeddings
make config-ollama
```

### 3. Index & Search

```bash
# Index a project
make index PATH_TO_INDEX=/path/to/your/project

# Search
make search QUERY="function that handles user authentication"

# Start MCP server
make serve
```

## Installation

```bash
# From source
cargo install --path .

# Or just build
make release
```

## Examples

The `examples/` folder contains runnable examples demonstrating various features:

| Example | Description | External Services |
|---------|-------------|-------------------|
| `log_parsing` | Parse JSON/text logs, extract timestamps, levels, trace IDs | None |
| `config_management` | Create, customize, serialize configuration | None |
| `file_discovery` | Discover files with custom patterns | None |
| `basic_usage` | Full indexing and search workflow | Qdrant + Embeddings |
| `multi_collection_search` | Search across multiple indexes | Qdrant + Embeddings |
| `web_search` | Web search with SearXNG integration | SearXNG + Crawl4AI |
| `docs_indexing` | Index and search external documentation | Qdrant + Crawl4AI |
| `docgen_usage` | AI-powered documentation generation | Qdrant + LLM |

**Run examples without external services:**

```bash
cargo run --example log_parsing
cargo run --example config_management
cargo run --example file_discovery
cargo run --example file_discovery -- /path/to/scan
```

**Run examples with Qdrant:**

```bash
make qdrant-start  # Start Qdrant first
cargo run --example basic_usage -- /path/to/index
cargo run --example multi_collection_search
```

## Usage

### Index Command

```bash
indexer index <PATH> [OPTIONS]

Arguments:
  <PATH>  Path to the directory to index

Options:
  -n, --name <NAME>       Name for this index (defaults to directory name)
  -f, --force             Force re-index even if already indexed
  -p, --pipeline <TYPE>   Pipeline to use: swiftide (streaming) or primitive (line-based)
                          Default: swiftide
  -c, --config <FILE>     Path to configuration file
  -v, --verbose           Enable verbose output
```

**Pipeline Options:**
- `swiftide` (default): Uses Swiftide for streaming, memory-efficient indexing
- `primitive`: Uses the line-based chunking implementation

### Search Command

```bash
indexer search <QUERY> [OPTIONS]

Arguments:
  <QUERY>  Search query

Options:
  -l, --limit <N>      Maximum results (default: 10)
  -i, --index <NAME>   Index name to search
      --fastembed      Use FastEmbed for local embedding generation
  -c, --config <FILE>  Path to configuration file
  -v, --verbose        Enable verbose output
```

**Automatic Query Transformation:**

The search engine automatically selects the best query strategy based on query context:
- **Questions** (e.g., "how does authentication work?"): Uses HyDE transformation for better recall
- **Error text** (stack traces, error codes): Uses query expansion to find related error handling code
- **Search terms** (e.g., "AuthService login"): Direct semantic search for fast results

The `--fastembed` flag enables local embedding generation using FastEmbed, useful when you want to:
- Query without an API key
- Work offline
- Reduce API costs

> **Note:** Using `--fastembed` with an index created using a different embedding provider (e.g., OpenAI) will result in degraded search quality due to embedding space mismatch.

### Serve Command

```bash
indexer serve [OPTIONS]

Options:
      --stdio          Use stdio transport (default)
      --sse            Use SSE transport
      --port <PORT>    Port for SSE server (default: 8080)
  -i, --index <NAME>   Index name to serve
  -c, --config <FILE>  Path to configuration file
  -v, --verbose        Enable verbose output
```

### Ask Command

Ask natural language questions about your codebase and get AI-generated answers with code citations.

```bash
indexer ask <QUESTION> [OPTIONS]

Arguments:
  <QUESTION>           The question to ask about the codebase

Options:
  -i, --index <NAME>   Index name to search (defaults to current directory)
  -l, --limit <N>      Maximum context chunks (default: 10)
      --hyde           Enable HyDE for improved retrieval
      --expand         Enable sub-question generation for complex queries
      --no-reasoning   Skip LLM reasoning, return raw search results
      --fastembed      Use FastEmbed for local embedding generation
      --json           Output as JSON
  -c, --config <FILE>  Path to configuration file
  -v, --verbose        Enable verbose output
```

**Examples:**

```bash
# Ask a simple question
indexer ask "How does authentication work?"

# Use HyDE for better retrieval on conceptual questions
indexer ask "What design patterns are used for data access?" --hyde

# Break down complex questions into sub-questions
indexer ask "Explain the full request lifecycle from HTTP to database" --expand

# Get JSON output with all metadata
indexer ask "Where are user passwords validated?" --json

# Raw search mode (skip LLM answer generation)
indexer ask "error handling" --no-reasoning
```

**Output includes:**
- AI-generated answer based on retrieved code
- Sub-questions explored (if `--expand` enabled)
- HyDE information (if `--hyde` enabled)
- Source code references with file paths and line numbers

### Eval Command

Evaluate RAG quality using RAGAS-style metrics (context relevance, faithfulness, answer relevance).

```bash
indexer eval [OPTIONS]

Options:
  -e, --eval-set <FILE>  Path to evaluation set JSON file
  -i, --index <NAME>     Index name to evaluate against
      --record           Record a new ground truth sample
      --question <Q>     Question to record (with --record)
      --ground-truth <A> Ground truth answer (with --record)
      --fastembed        Use FastEmbed for local embedding generation
      --json             Output results as JSON
      --export <FILE>    Export results in RAGAS-compatible format
  -c, --config <FILE>    Path to configuration file
  -v, --verbose          Enable verbose output
```

**Examples:**

```bash
# Record a ground truth sample
indexer eval --record --question "How does auth work?" --ground-truth "JWT tokens with bcrypt"

# Run evaluation on a set
indexer eval --eval-set eval_set.json

# Export results for external analysis
indexer eval --eval-set eval_set.json --export ragas_results.json

# Get JSON output
indexer eval --eval-set eval_set.json --json
```

**Evaluation metrics:**
- **Context Relevance**: Are retrieved chunks relevant to the question?
- **Faithfulness**: Is the answer grounded in the context?
- **Answer Relevance**: Does the answer address the question?

### Debug Command

Analyze error messages, stack traces, or symptom descriptions to identify root causes in your codebase.

```bash
indexer debug <DESCRIPTION> [OPTIONS]
indexer debug --file <ERROR_FILE> [OPTIONS]
<command> 2>&1 | indexer debug --stdin [OPTIONS]

Arguments:
  <DESCRIPTION>        Description of the issue or symptom

Options:
  -f, --file <FILE>    Read error/stack trace from a file
      --stdin          Read error/stack trace from stdin
  -i, --index <NAME>   Index name to analyze
      --fastembed      Use FastEmbed for local embedding generation
      --json           Output as JSON
  -c, --config <FILE>  Path to configuration file
  -v, --verbose        Enable verbose output
```

**Examples:**

```bash
# Debug from natural language description
indexer debug "users getting 401 after login"

# Debug from stack trace file
indexer debug --file error.log

# Pipe compiler errors directly
cargo build 2>&1 | indexer debug --stdin

# Combine description with error text
indexer debug "app crashes on startup" --file stacktrace.txt

# Get JSON output for automation
indexer debug "timeout errors in payment flow" --json
```

**Output includes:**
- Summary of the likely issue
- Ranked list of potential root causes with confidence levels
- Relevant code references from the codebase
- Suggested investigation steps
- Related files for further analysis

### Analyze Command

Analyze logs from files or directories to identify root causes across multiple services.

```bash
indexer analyze <PATH> [OPTIONS]
indexer analyze --stdin [OPTIONS]

Arguments:
  <PATH>               Path to log file or directory of log files

Options:
      --stdin           Read log content from stdin
  -i, --indexes <LIST>  Comma-separated list of index names to search
      --all-indexes     Auto-discover and search all available indexes
      --ephemeral       Perform analysis without indexing logs (faster)
  -l, --limit <N>       Max results per collection (default: 10)
      --fastembed       Use FastEmbed for local embedding generation
      --json            Output as JSON
  -c, --config <FILE>   Path to configuration file
  -v, --verbose         Enable verbose output
```

**Examples:**

```bash
# Analyze a single log file
indexer analyze /var/log/app.log

# Analyze a directory of logs from multiple services
indexer analyze /var/log/services/ --all-indexes

# Analyze specific services
indexer analyze /var/log/ --indexes api-gateway,auth-service,user-service

# Pipe logs from kubectl
kubectl logs -l app=myapp --all-containers | indexer analyze --stdin

# Quick one-off analysis without indexing
indexer analyze crash.log --ephemeral

# Get JSON output for automation
indexer analyze /var/log/app.log --json
```

**Output includes:**
- Summary of the likely root cause
- Timeline of significant events
- Ranked list of potential causes with confidence levels
- Cross-service correlations (trace IDs, timestamps)
- Relevant code from indexed codebases
- Key log entries
- Investigation steps

**Supported log formats:**
- JSON structured logs (auto-detected)
- Syslog format
- Common application formats (timestamp + level + message)
- Plain text (fallback)

### Web Search Command

Search the web using SearXNG and synthesize an answer from crawled content.

```bash
indexer web-search <QUERY> [OPTIONS]

Arguments:
  <QUERY>              The search query

Options:
  -i, --index <NAME>   Include local code index in the search
  -o, --output <FILE>  Output results to a file
      --json           Output as JSON
  -c, --config <FILE>  Path to configuration file
  -v, --verbose        Enable verbose output
```

**Examples:**

```bash
# Basic web search
indexer web-search "rust async patterns"

# Combine web search with local codebase context
indexer web-search "best practices for error handling" --index my-project

# Save results to file
indexer web-search "kubernetes deployment strategies" --output research.md

# Get JSON output for automation
indexer web-search "GraphQL vs REST" --json
```

**Output includes:**
- Synthesized answer based on web content
- Web sources with URLs, titles, and relevant excerpts
- Code references (if `--index` specified)
- Search queries used

### Research Command

Conduct comprehensive agentic research on a topic with multiple search iterations, coverage evaluation, and structured report generation.

```bash
indexer research <TOPIC> [OPTIONS]

Arguments:
  <TOPIC>              The research topic

Options:
  -i, --index <NAME>   Include local code index in the research
  -o, --output <FILE>  Output research report to a file
      --persist        Keep the web collection after research completes
      --max-queries N  Maximum number of search queries (default: 5)
      --max-iterations N  Maximum research iterations (default: 3)
      --json           Output as JSON
  -c, --config <FILE>  Path to configuration file
  -v, --verbose        Enable verbose output
```

**Examples:**

```bash
# Research a technical topic
indexer research "implementing distributed consensus algorithms"

# Combine with local codebase analysis
indexer research "microservices authentication patterns" --index my-api

# Deep research with more iterations
indexer research "WebAssembly security model" --max-queries 10 --max-iterations 5

# Save comprehensive report
indexer research "event sourcing vs CRUD" --output report.md

# Keep indexed content for later queries
indexer research "machine learning pipelines" --persist
```

**Research workflow:**
1. Generate initial search queries from topic
2. Execute searches via SearXNG
3. Crawl and convert pages to markdown via Crawl4AI
4. Index content in ephemeral Qdrant collection
5. Evaluate coverage and generate follow-up queries
6. Repeat until coverage threshold or max iterations
7. Synthesize comprehensive research report

**Output includes:**
- Executive summary
- Detailed findings organized by section
- All web sources consulted with citations
- Code references from local index (if specified)
- Coverage score indicating research completeness

### Docs Command

Index and search external documentation to build a knowledge base for quick reference during development.

```bash
indexer docs <SUBCOMMAND>

Subcommands:
  index      Index documentation from a local path or URL
  search     Search indexed documentation
  list       List indexed documentation collections
  summarize  Generate a summary of indexed documentation
```

#### Index Documentation

```bash
indexer docs index <SOURCE> [OPTIONS]

Arguments:
  <SOURCE>             Local directory path or documentation URL

Options:
  -n, --name <NAME>    Name for this documentation collection
  -f, --force          Force re-index even if already indexed
      --max-pages <N>  Maximum pages to crawl (URL mode only)
  -o, --output <FILE>  Generate summary and save to file after indexing
      --json           Output as JSON
  -c, --config <FILE>  Path to configuration file
  -v, --verbose        Enable verbose output
```

**Examples:**

```bash
# Index local documentation
indexer docs index ./my-project/docs --name my-project

# Index from a documentation URL (uses llms.txt, sitemap.xml, or direct crawl)
indexer docs index https://docs.rs/tokio --name tokio

# Index with page limit for large documentation sites
indexer docs index https://docs.python.org --max-pages 100 --name python

# Generate summary after indexing
indexer docs index ./docs --output summary.md
```

**Discovery order for URLs:**
1. `{base_url}/llms-full.txt` - Comprehensive LLM-optimized content
2. `{base_url}/llms.txt` - Summary LLM-optimized content
3. `{base_url}/sitemap.xml` - Standard sitemap
4. Direct crawl of provided URL

#### Search Documentation

```bash
indexer docs search <QUERY> [OPTIONS]

Arguments:
  <QUERY>              Search query

Options:
  -l, --limit <N>      Maximum results to return (default: 10)
  -c, --collection <N> Documentation collection to search (searches all if not specified)
      --json           Output as JSON
```

**Examples:**

```bash
# Search all indexed documentation
indexer docs search "async error handling"

# Search a specific collection
indexer docs search "tokio runtime" --collection tokio

# Get more results
indexer docs search "authentication patterns" --limit 20
```

#### List Collections

```bash
indexer docs list [OPTIONS]

Options:
      --json           Output as JSON
```

**Examples:**

```bash
# List all indexed documentation collections
indexer docs list
```

#### Generate Summary

```bash
indexer docs summarize <COLLECTION> [OPTIONS]

Arguments:
  <COLLECTION>         Documentation collection to summarize

Options:
  -o, --output <FILE>  Save summary to file
      --json           Output as JSON
```

**Examples:**

```bash
# Generate summary of indexed docs
indexer docs summarize tokio

# Save summary to markdown file
indexer docs summarize tokio --output tokio-summary.md
```

**Output includes:**
- Overview of the documentation
- Table of contents
- Section-by-section summaries with key points

### Docgen Command

Generate AI-powered mdbook-compatible documentation for your codebase. Analyzes code structure and produces comprehensive documentation with configurable sections.

```bash
indexer docgen [OPTIONS]

Options:
  -o, --output <PATH>  Output directory for documentation (default: ./docs)
  -i, --index <NAME>   Index name to generate docs for (defaults to current directory)
  -s, --sections <S>   Comma-separated list of sections to generate
  -f, --force          Force regenerate all sections even if they exist
      --dry-run        Show plan without writing files
      --autoaccept     Skip git review workflow
  -c, --config <FILE>  Path to configuration file
  -v, --verbose        Enable verbose output
```

**Examples:**

```bash
# Generate full documentation
indexer docgen

# Generate specific sections only
indexer docgen --sections overview,getting-started,api-reference

# Preview what would be generated
indexer docgen --dry-run

# Force regenerate all sections
indexer docgen --force

# Skip git review, apply changes directly
indexer docgen --autoaccept

# Specify output and index
indexer docgen --output ./my-docs --index my-project
```

**Section Types:**
- `overview` - Project description, features, and use cases
- `getting-started` - Installation, configuration, and quick start
- `architecture` - Module structure, data flow, and design patterns
- `api-reference` - Public API documentation by module
- `examples` - Usage examples extracted from code and tests
- `contributing` - Development setup and contribution guidelines

**Git Review Workflow (default):**

By default, docgen uses a safe review workflow:
1. Creates a temporary preview branch (`docgen-preview-<timestamp>`)
2. Generates documentation and commits changes
3. Shows a summary of added/modified/deleted files
4. Prompts: "Approve changes? [y/n]"
5. On **approve**: Changes are staged on your original branch (not committed)
6. On **reject**: Preview branch is deleted, no changes made

Use `--autoaccept` to skip this workflow and make changes directly.

**Output:**
- Creates mdbook-compatible structure in output directory
- Generates `book.toml` and `src/SUMMARY.md`
- Each section becomes a chapter in the documentation

## Configuration

Create an `indexer.toml` file or run `make config`:

```toml
[indexing]
chunk_size = 1000
chunk_overlap = 200
file_patterns = ["*.rs", "*.py", "*.ts", "*.js", "*.go"]
ignore_patterns = ["target/", "node_modules/", ".git/"]

[embedding]
# Embedding provider: "openai" or "fastembed"
provider = "openai"

# OpenAI configuration (default)
model = "text-embedding-3-small"
vector_size = 1536

# For local OpenAI-compatible endpoint (e.g., Ollama, LM Studio, vLLM):
# api_base = "http://localhost:11434/v1"
# api_key = "ollama"  # Some endpoints require any non-empty key
# model = "nomic-embed-text"
# vector_size = 768

# FastEmbed configuration (local embeddings, no API required)
# provider = "fastembed"
# fastembed_model = "BAAI/bge-small-en-v1.5"
# vector_size = 384

[qdrant]
url = "http://localhost:6334"
collection_prefix = "indexer"

[mcp]
transport = "stdio"
sse_port = 8080

# Chat/LLM configuration (required for ask, debug, analyze, eval)
[chat]
model = "gpt-4o-mini"
# api_base = "http://localhost:11434/v1"  # For Ollama
# api_key = "ollama"
max_iterations = 3

# Advanced query transformations (Phase 3)
[query.advanced]
subquestions = false  # Enable sub-question generation
hyde = false          # Enable HyDE transformation
summarize_context = false  # Enable context summarization

# RAG reasoning pipeline (Phase 4)
[reasoning]
enabled = false           # Enable by default for ask_codebase
prompt_model = "gpt-4o"   # Model for answer generation (defaults to chat model)
max_context_chunks = 10   # Maximum chunks to include in context
max_context_tokens = 8000 # Token budget for context

# Advanced indexing features
[indexing.advanced]
code_chunking = true      # AST-based code chunking
extract_refs_defs = true  # Extract function/class references
generate_outline = true   # Generate code outlines
sparse_embeddings = false # Enable hybrid search
metadata_qa = false       # LLM-generated Q&A pairs (requires LLM at index time)
metadata_keywords = false # LLM-generated keywords (requires LLM at index time)

# Web search configuration (requires SearXNG and Crawl4AI)
[web]
searxng_url = "http://localhost:8080"     # SearXNG instance URL
crawl4ai_url = "http://localhost:11235"   # Crawl4AI instance URL

[web.search]
max_results = 10                          # Max results per search query
categories = ["general", "it"]            # SearXNG search categories
relevance_threshold = 0.3                 # Minimum relevance score
max_concurrent_crawls = 5                 # Concurrent crawl limit
crawl_timeout_secs = 30                   # Per-page crawl timeout

[web.research]
max_queries = 5                           # Max queries per research session
max_iterations = 3                        # Max research iterations
coverage_threshold = 0.8                  # Target coverage score

# Documentation knowledge base configuration
[docs]
chunk_size = 3000                         # Larger chunks for documentation (vs 1000 for code)
chunk_overlap = 500                       # Overlap between chunks
max_pages = 500                           # Maximum pages to crawl for URL mode
file_patterns = ["*.md", "*.mdx", "*.txt", "*.rst", "*.html"]  # File patterns for local discovery
collection_prefix = "indexer_docs"        # Collection prefix for documentation indexes
# include_paths = ["/docs/", "/api/", "/guide/"]  # URL path patterns to include
# exclude_paths = ["/blog/", "/changelog/"]        # URL path patterns to exclude
```

### Embedding Providers

The indexer supports multiple embedding providers:

| Provider | API Required | Example Model | Vector Size |
|----------|--------------|---------------|-------------|
| OpenAI | Yes (API key) | text-embedding-3-small | 1536 |
| FastEmbed | No (local) | BAAI/bge-small-en-v1.5 | 384 |
| Ollama | No (local server) | nomic-embed-text | 768 |
| LM Studio | No (local server) | (varies) | (varies) |
| vLLM | No (local server) | (varies) | (varies) |

**FastEmbed example (fully offline):**
```toml
[embedding]
provider = "fastembed"
fastembed_model = "BAAI/bge-small-en-v1.5"
vector_size = 384
```

**Ollama example:**
```toml
[embedding]
provider = "openai"
api_base = "http://localhost:11434/v1"
api_key = "ollama"
model = "nomic-embed-text"
vector_size = 768
```

### Configuration Loading

Configuration is loaded from (in order):
1. Path specified via `--config`
2. `indexer.toml` in current directory
3. `.indexer.toml` in current directory
4. `~/.config/indexer/config.toml`

## Docker

### Qdrant

```bash
# Start Qdrant
make qdrant-start

# Check status
make qdrant-status

# View logs
make qdrant-logs

# Stop
make qdrant-stop
```

Or manually:
```bash
docker compose up -d qdrant
```

### Ollama (Optional)

For local embeddings without OpenAI:

```bash
# Start Ollama
docker compose up -d ollama

# Pull embedding model
docker exec -it indexer-ollama ollama pull nomic-embed-text
```

## MCP Tools

The MCP server exposes the following tools:

### search_code

Search the indexed codebase using semantic similarity.

**Parameters:**
- `query` (required): Natural language search query
- `limit` (optional): Maximum number of results (default: 10)

**Returns:** Array of results with file path, line numbers, content, and relevance score.

### get_file

Get the full content of a file by its path.

**Parameters:**
- `path` (required): File path to read

**Returns:** Full file content.

### list_files

List all indexed files, optionally filtered by pattern.

**Parameters:**
- `pattern` (optional): Glob pattern to filter files (e.g., `*.rs`, `**/test/**`)

**Returns:** Array of file paths.

### ask_codebase

Ask a natural language question about the codebase and receive an AI-generated answer with code citations.

**Parameters:**
- `question` (required): The question to ask about the codebase
- `hyde` (optional): Enable HyDE for improved retrieval (default: false)
- `expand` (optional): Enable sub-question generation (default: false)
- `use_reasoning_pipeline` (optional): Use direct reasoning pipeline (default: false)

**Returns:** Structured response including:
- `answer`: AI-generated answer to the question
- `sub_questions`: Sub-questions explored (if expand enabled)
- `used_hyde`: Whether HyDE was used
- `references`: Code references with file paths, line numbers, and content

### debug_issue

Analyze an error message, stack trace, or symptom description to identify root causes in the codebase.

**Parameters:**
- `description` (required): Description of the issue or symptom (e.g., "users getting 401 after login")
- `error_text` (optional): Raw error message, stack trace, or compiler output to analyze

**Returns:** Structured analysis including:
- `summary`: One-line description of the likely issue
- `likely_causes`: Ranked list of potential root causes with confidence levels
- `relevant_code`: Code references from the codebase
- `investigation_steps`: Suggested next steps for debugging
- `related_files`: Files that may be involved
- `parsed_error`: Structured information extracted from the error text

**Supported error formats:**
- Rust panics and compiler errors (rustc)
- Python tracebacks
- JavaScript/Node.js errors
- Java exceptions
- TypeScript compiler errors (tsc)
- C/C++ compiler errors (gcc, clang)
- Go panics and errors
- Log lines (ERROR, WARN, etc.)
- Natural language descriptions

### list_indexes

List all available indexed collections (code and log indexes).

**Parameters:**
- `type` (optional): Filter by "code" or "logs"

**Returns:** Array of available indexes with name and type.

### analyze_logs

Analyze log content to identify root causes across services.

**Parameters:**
- `log_content` (required): The log content to analyze (multiple lines)
- `indexes` (optional): Array of codebase index names to search
- `all_indexes` (optional): If true, auto-discover and search all indexes

**Returns:** Structured analysis including:
- `summary`: One-line description of the root cause
- `timeline`: Chronological events with timestamps
- `likely_causes`: Ranked potential causes with confidence
- `relevant_code`: Code references from indexed codebases
- `relevant_logs`: Key log entries
- `cross_service_correlations`: Trace ID and timestamp correlations
- `investigation_steps`: Suggested next steps

### search_logs

Parse and search through log content.

**Parameters:**
- `log_content` (required): The log content to search
- `level` (optional): Minimum log level filter (TRACE, DEBUG, INFO, WARN, ERROR, FATAL)
- `query` (optional): Text to search for in messages
- `limit` (optional): Maximum entries to return (default: 50)

**Returns:** Parsed log entries with timestamps, levels, messages, and metadata.

### web_search

Search the web and synthesize an answer from crawled content.

**Parameters:**
- `query` (required): The search query
- `include_code_index` (optional): Include local code index in synthesis (default: false)

**Returns:** Structured response including:
- `answer`: Synthesized answer from web content
- `web_sources`: Array of sources with URL, title, and excerpt
- `code_references`: Code references if code index was included
- `queries_used`: Search queries executed

### web_research

Conduct comprehensive research on a topic with agentic multi-iteration investigation.

**Parameters:**
- `topic` (required): The research topic
- `include_code_index` (optional): Include local code index (default: false)
- `max_queries` (optional): Maximum search queries (default: 5)
- `max_iterations` (optional): Maximum research iterations (default: 3)

**Returns:** Research report including:
- `topic`: The research topic
- `summary`: Executive summary
- `sections`: Array of detailed sections with heading, content, and sources
- `sources`: All web sources consulted
- `code_references`: Code references if included
- `coverage_score`: Research completeness score (0.0-1.0)
- `session_id`: Session identifier

### index_docs

Crawl and index documentation from a URL or local directory.

**Parameters:**
- `source` (required): URL or local path to documentation (e.g., `https://docs.example.com` or `/path/to/docs`)
- `name` (optional): Collection name (auto-generated from domain if not provided)
- `force` (optional): Force re-indexing even if collection exists (default: false)
- `max_pages` (optional): Maximum pages to crawl (default: 100)

**Returns:**
- `success`: Whether indexing completed successfully
- `collection`: The collection name used
- `pages_processed`: Number of pages crawled and indexed
- `chunks_created`: Number of searchable chunks created

### search_docs

Search indexed documentation collections.

**Parameters:**
- `query` (required): The search query
- `collection` (optional): Specific collection to search (searches all if not provided)
- `limit` (optional): Maximum results to return (default: 10)

**Returns:** Array of results with:
- `source`: Original URL or file path
- `title`: Page or section title
- `content`: Matching content excerpt
- `header_hierarchy`: Section hierarchy (e.g., `["Getting Started", "Installation"]`)
- `score`: Relevance score

### list_docs

List all indexed documentation collections.

**Parameters:** None

**Returns:** Array of collections with:
- `name`: Internal collection name
- `display_name`: Human-readable name

### generate_docs

Generate mdbook-compatible documentation for the indexed codebase using AI.

**Parameters:**
- `output` (optional): Output directory for generated documentation (default: "./docs")
- `index` (optional): Index name to generate documentation for (defaults to current index)
- `sections` (optional): Array of section names to generate (generates all if not specified)
- `force` (optional): Force regeneration even if sections exist (default: false)
- `dry_run` (optional): Show plan without writing files (default: false)

**Returns:**
- `success`: Whether generation completed successfully
- `output_path`: Path where documentation was generated
- `sections_generated`: Array of newly generated sections with names, paths, and word counts
- `sections_enhanced`: Array of enhanced existing sections with names and words added
- `total_word_count`: Total words generated/added
- `dry_run`: Whether this was a dry run

**Note:** This tool requires the `[chat]` configuration section to be set up. The git review workflow is not available via MCP - changes are applied directly.

## MCP Integration

### Claude Desktop

Add to your Claude Desktop configuration (`claude_desktop_config.json`):

```json
{
  "mcpServers": {
    "indexer": {
      "command": "indexer",
      "args": ["serve", "--stdio", "--index", "my-project"]
    }
  }
}
```

### Cursor

Configure in Cursor MCP settings to use the indexer binary with stdio transport.

## Makefile Targets

```bash
make help          # Show all available targets

# Build
make build         # Debug build
make release       # Release build
make install       # Install to ~/.cargo/bin

# Development
make test          # Run tests
make fmt           # Format code
make lint          # Run clippy

# Docker
make qdrant-start  # Start Qdrant
make qdrant-stop   # Stop Qdrant
make ollama-start  # Start Ollama (optional)

# Workflow
make setup         # Full setup (build + qdrant)
make config        # Create example config
make config-ollama # Create Ollama config
make index PATH_TO_INDEX=./project
make search QUERY="your query"
make serve         # Start MCP server
```

## Architecture

```
┌─────────────────────────────────────────────────────────┐
│                      CLI (clap)                         │
│  ┌─────────┐  ┌─────────┐  ┌─────────────────────────┐ │
│  │  index  │  │ search  │  │         serve           │ │
│  └────┬────┘  └────┬────┘  └───────────┬─────────────┘ │
└───────┼────────────┼───────────────────┼───────────────┘
        │            │                   │
        ▼            ▼                   ▼
┌───────────────────────────┐   ┌───────────────────────┐
│   Indexing Pipeline       │   │     MCP Server        │
│                           │   │     (rmcp)            │
│  ┌─────────────────────┐  │   │                       │
│  │  File Discovery     │  │   │  ┌─────────────────┐  │
│  │  Code Chunking      │  │   │  │  stdio transport│  │
│  │  Embeddings (API)   │  │   │  │  SSE transport  │  │
│  └──────────┬──────────┘  │   │  └─────────────────┘  │
└─────────────┼─────────────┘   └───────────────────────┘
              │                             │
              ▼                             ▼
        ┌───────────────────────────────────────┐
        │              Qdrant                   │
        │         (Vector Store)               │
        └───────────────────────────────────────┘
```

## License

MIT
