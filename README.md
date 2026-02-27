# ctx

A fast, efficient codebase indexing tool with MCP server for LLM integration.

## Features

- **Semantic Search**: Index your codebase and search using natural language queries
- **Smart Chunking**: Swiftide-powered semantic chunking for better code understanding
- **RAG Reasoning**: Ask questions about your codebase and get AI-generated answers with code citations
- **HyDE & Sub-questions**: Advanced query transformations for better retrieval
- **Code Intelligence**: Symbol search, call graph analysis, type hierarchy navigation, and impact analysis
- **Git Integration**: Diff-aware search, blame search, and change impact analysis
- **Session Memory**: Maintain context across multiple queries for complex debugging workflows
- **Web Search**: Search the web using SearXNG and synthesize answers with LLM
- **Research Mode**: Conduct comprehensive agentic research on any topic with multi-iteration investigation
- **PDF Indexing**: Extract and index text from PDF documents with optional page image capture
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
# Build and start services (Qdrant, SearXNG, Crawl4AI)
just setup
```

### 2. Configure Embeddings

**Option A: OpenAI (default)**
```bash
export OPENAI_API_KEY="your-api-key"
```

**Option B: FastEmbed (Local, No API Required)**
```toml
# ctx.toml
[embedding]
provider = "fastembed"
fastembed_model = "BAAI/bge-small-en-v1.5"
vector_size = 384
```

**Option C: Local Ollama**
```bash
# Start Ollama and pull an embedding model
ollama pull nomic-embed-text
```

```toml
# ctx.toml
[embedding]
provider = "openai"
api_base = "http://localhost:11434/v1"
api_key = "ollama"
model = "nomic-embed-text"
vector_size = 768
```

### 3. Index & Search

```bash
# Index a project
just index /path/to/your/project

# Search
just search "function that handles user authentication"

# Start MCP server
just serve
```

## Installation

```bash
# From source (core only)
cargo install --path packages/ctx

# Or build everything
just release
```

### Plugins

ctx uses a modular plugin architecture. The core `ctx` binary provides indexing, search, and MCP server functionality. Additional features are available as separate plugins:

| Plugin | Description | Commands |
|--------|-------------|----------|
| `ctx-symbols` | Code intelligence: symbol search, call graphs, type hierarchy | `find`, `definition`, `references`, `callers`, `callees`, `implementations`, `hierarchy`, `impact`, `generics`, `stats`, `build-index` |
| `ctx-git` | Git integration: diff analysis, blame search, change impact | `diff-analyze`, `blame-search`, `change-impact`, `blame` |
| `ctx-ai` | AI-powered analysis: ask, debug, evaluate | `ask`, `debug`, `analyze`, `eval`, `session` |
| `ctx-web` | Web research: search, multi-iteration research | `search`, `research` |
| `ctx-docs` | Documentation indexing and search | `index`, `search`, `list`, `summarize` |
| `ctx-agent` | Autonomous code modifications with validation | `run`, `validate` |

Discover installed plugins with `ctx list-plugins`.

Install plugins as needed:

```bash
cargo install --path packages/ctx-symbols
cargo install --path packages/ctx-git
cargo install --path packages/ctx-ai
cargo install --path packages/ctx-web
cargo install --path packages/ctx-docs
cargo install --path packages/ctx-agent
```

### MCP Servers

Each plugin has a corresponding MCP server for LLM integration:

| Server | Tools |
|--------|-------|
| `ctx serve` | `search_code`, `list_files`, `get_file`, `list_indexes` |
| `ctx-symbols-mcp` | `find_symbol`, `find_definition`, `find_references`, `call_graph`, `find_implementations`, `type_hierarchy`, `impact_analysis`, `find_generic_instantiations` |
| `ctx-git-mcp` | `diff_analyze`, `blame_search`, `change_impact` |
| `ctx-ai-mcp` | `ask_codebase`, `debug_issue`, `analyze_logs`, `get_session_summary`, `record_attempt` |
| `ctx-web-mcp` | `web_search`, `web_research` |
| `ctx-docs-mcp` | `index_docs`, `search_docs`, `list_docs`, `summarize_docs` |
| `ctx-agent-mcp` | `run_agent`, `validate_changes` |

Install MCP servers:

```bash
cargo install --path packages/ctx-symbols-mcp
# etc.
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
just qdrant-start  # Start Qdrant first
cargo run --example basic_usage -- /path/to/index
cargo run --example multi_collection_search
```

## Usage

### Index Command

```bash
ctx index <PATH> [OPTIONS]

Arguments:
  <PATH>  Path to the directory to index

Options:
  -n, --name <NAME>       Name for this index (defaults to directory name)
  -f, --force             Force re-index even if already indexed
  -p, --pipeline <TYPE>   Pipeline to use: swiftide (streaming) or primitive (line-based)
                          Default: swiftide
      --capture-images    Capture PDF page images during indexing (requires pdf-images feature)
      --with-symbols      Enable symbol extraction (function/class definitions, call graphs)
      --exclude-tests    Exclude test files from indexing
  -q, --quiet             Suppress progress output
  -c, --config <FILE>     Path to configuration file
  -v, --verbose           Enable verbose output
```

**Pipeline Options:**
- `swiftide` (default): Uses Swiftide for streaming, memory-efficient indexing
- `primitive`: Uses the line-based chunking implementation

**Symbol Extraction:**

Symbol extraction (function definitions, call graphs, type hierarchies) is disabled by default. Enable it with:

```bash
# Via command line flag
ctx index /path/to/code --with-symbols

# Or via config
[symbols]
enabled = true
extract_calls = true
extract_types = true
```

**PDF Support:**

PDF files (`.pdf`) are automatically indexed when present in the directory. Text is extracted page-by-page with page numbers stored as metadata.

To also capture page images for visual reference:

```bash
# Build with PDF image support
cargo build --release --features pdf-images

# Index with image capture
ctx index /path/to/docs --capture-images
```

Images are saved to `~/.ctx/pdf_images/{index}/{file_hash}/{page}.png` by default.
Configure the image directory and DPI in `ctx.toml`:

```toml
[pdf]
enabled = true
capture_images = false  # Set true to enable by default
image_dpi = 150         # Resolution for rendered images
image_dir = "~/.ctx/pdf_images"
```

### Search Command

```bash
ctx search <QUERY> [OPTIONS]

Arguments:
  <QUERY>  Search query

Options:
  -l, --limit <N>           Maximum results (default: 10)
  -i, --index <NAME>        Index name to search
      --fastembed           Use FastEmbed for local embedding generation
      --hybrid              Use hybrid search (dense + sparse vectors)
      --no-rerank          Disable result reranking
      --content-type <TYPE> Filter by content type (code, test, docs, config, generated, data)
                            Can be specified multiple times
      --exclude-type <TYPE> Exclude content types from results
                            Can be specified multiple times
      --language <LANG>     Filter by programming language (rust, python, etc.)
                            Can be specified multiple times
      --pattern <GLOB>      Include files matching glob patterns
      --exclude <GLOB>      Exclude files matching glob patterns
      --synthesize          Include LLM-generated synthesis with summary and key findings
      --terse               Show compact output
      --group-by-file       Group results by file with aggregated metadata
      --json                Output as JSON
  -c, --config <FILE>       Path to configuration file
  -v, --verbose             Enable verbose output
```

**Examples:**

```bash
# Basic search
ctx search "authentication handler"

# Search only code files, exclude tests
ctx search "database connection" --content-type code --exclude-type test

# Search Rust files only
ctx search "error handling" --language rust

# Search with LLM synthesis
ctx search "how does caching work" --synthesize

# Search with file grouping
ctx search "config parsing" --group-by-file

# Combined filters with JSON output
ctx search "API endpoint" --content-type code --language rust --synthesize --json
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
ctx serve [OPTIONS]

Options:
      --stdio          Use stdio transport (default)
      --sse            Use SSE transport
      --host <HOST>    Host for SSE server (default: 0.0.0.0)
      --port <PORT>    Port for SSE server (default: 8080)
  -i, --index <NAME>   Index name to serve
  -r, --root <PATH>    Root path for file access
  -c, --config <FILE>  Path to configuration file
  -v, --verbose        Enable verbose output
```

### Watch Command

Watch a directory for file changes and incrementally re-index modified files.

```bash
ctx watch <PATH> [OPTIONS]

Arguments:
  <PATH>  Path to the directory to watch

Options:
  -n, --name <NAME>       Name for this index (defaults to directory name)
  -f, --force             Force re-index on start
  -P, --pipeline <TYPE>   Pipeline to use: swiftide or primitive (default: swiftide)
      --debounce <MS>     Debounce interval in milliseconds (default: 1000)
      --no-initial-sync   Skip initial full sync on startup
      --exclude-tests     Exclude test files from indexing
      --with-symbols      Enable symbol extraction
  -c, --config <FILE>     Path to configuration file
  -v, --verbose           Enable verbose output
```

**Examples:**

```bash
# Watch and incrementally index a project
ctx watch /path/to/project

# Watch without initial sync (assumes already indexed)
ctx watch /path/to/project --no-initial-sync

# Watch with symbol extraction
ctx watch /path/to/project --with-symbols
```

### Ask Command

Ask natural language questions about your codebase and get AI-generated answers with code citations.

```bash
ctx ask <QUESTION> [OPTIONS]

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
ctx ask "How does authentication work?"

# Use HyDE for better retrieval on conceptual questions
ctx ask "What design patterns are used for data access?" --hyde

# Break down complex questions into sub-questions
ctx ask "Explain the full request lifecycle from HTTP to database" --expand

# Get JSON output with all metadata
ctx ask "Where are user passwords validated?" --json

# Raw search mode (skip LLM answer generation)
ctx ask "error handling" --no-reasoning
```

**Output includes:**
- AI-generated answer based on retrieved code
- Sub-questions explored (if `--expand` enabled)
- HyDE information (if `--hyde` enabled)
- Source code references with file paths and line numbers

### Eval Command

Evaluate RAG quality using RAGAS-style metrics (context relevance, faithfulness, answer relevance).

```bash
ctx eval [OPTIONS]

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
ctx eval --record --question "How does auth work?" --ground-truth "JWT tokens with bcrypt"

# Run evaluation on a set
ctx eval --eval-set eval_set.json

# Export results for external analysis
ctx eval --eval-set eval_set.json --export ragas_results.json

# Get JSON output
ctx eval --eval-set eval_set.json --json
```

**Evaluation metrics:**
- **Context Relevance**: Are retrieved chunks relevant to the question?
- **Faithfulness**: Is the answer grounded in the context?
- **Answer Relevance**: Does the answer address the question?

### Debug Command

Analyze error messages, stack traces, or symptom descriptions to identify root causes in your codebase.

```bash
ctx debug <DESCRIPTION> [OPTIONS]
ctx debug --file <ERROR_FILE> [OPTIONS]
<command> 2>&1 | ctx debug --stdin [OPTIONS]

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
ctx debug "users getting 401 after login"

# Debug from stack trace file
ctx debug --file error.log

# Pipe compiler errors directly
cargo build 2>&1 | ctx debug --stdin

# Combine description with error text
ctx debug "app crashes on startup" --file stacktrace.txt

# Get JSON output for automation
ctx debug "timeout errors in payment flow" --json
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
ctx analyze <PATH> [OPTIONS]
ctx analyze --stdin [OPTIONS]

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
ctx analyze /var/log/app.log

# Analyze a directory of logs from multiple services
ctx analyze /var/log/services/ --all-indexes

# Analyze specific services
ctx analyze /var/log/ --indexes api-gateway,auth-service,user-service

# Pipe logs from kubectl
kubectl logs -l app=myapp --all-containers | ctx analyze --stdin

# Quick one-off analysis without indexing
ctx analyze crash.log --ephemeral

# Get JSON output for automation
ctx analyze /var/log/app.log --json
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
ctx web-search <QUERY> [OPTIONS]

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
ctx web-search "rust async patterns"

# Combine web search with local codebase context
ctx web-search "best practices for error handling" --index my-project

# Save results to file
ctx web-search "kubernetes deployment strategies" --output research.md

# Get JSON output for automation
ctx web-search "GraphQL vs REST" --json
```

**Output includes:**
- Synthesized answer based on web content
- Web sources with URLs, titles, and relevant excerpts
- Code references (if `--index` specified)
- Search queries used

### Research Command

Conduct comprehensive agentic research on a topic with multiple search iterations, coverage evaluation, and structured report generation.

```bash
ctx research <TOPIC> [OPTIONS]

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
ctx research "implementing distributed consensus algorithms"

# Combine with local codebase analysis
ctx research "microservices authentication patterns" --index my-api

# Deep research with more iterations
ctx research "WebAssembly security model" --max-queries 10 --max-iterations 5

# Save comprehensive report
ctx research "event sourcing vs CRUD" --output report.md

# Keep indexed content for later queries
ctx research "machine learning pipelines" --persist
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
ctx docs <SUBCOMMAND>

Subcommands:
  index      Index documentation from a local path or URL
  search     Search indexed documentation
  list       List indexed documentation collections
  summarize  Generate a summary of indexed documentation
```

#### Index Documentation

```bash
ctx docs index <SOURCE> [OPTIONS]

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
ctx docs index ./my-project/docs --name my-project

# Index from a documentation URL (uses llms.txt, sitemap.xml, or direct crawl)
ctx docs index https://docs.rs/tokio --name tokio

# Index with page limit for large documentation sites
ctx docs index https://docs.python.org --max-pages 100 --name python

# Generate summary after indexing
ctx docs index ./docs --output summary.md
```

**Discovery order for URLs:**
1. `{base_url}/llms-full.txt` - Comprehensive LLM-optimized content
2. `{base_url}/llms.txt` - Summary LLM-optimized content
3. `{base_url}/sitemap.xml` - Standard sitemap
4. Direct crawl of provided URL

#### Search Documentation

```bash
ctx docs search <QUERY> [OPTIONS]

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
ctx docs search "async error handling"

# Search a specific collection
ctx docs search "tokio runtime" --collection tokio

# Get more results
ctx docs search "authentication patterns" --limit 20
```

#### List Collections

```bash
ctx docs list [OPTIONS]

Options:
      --json           Output as JSON
```

**Examples:**

```bash
# List all indexed documentation collections
ctx docs list
```

#### Generate Summary

```bash
ctx docs summarize <COLLECTION> [OPTIONS]

Arguments:
  <COLLECTION>         Documentation collection to summarize

Options:
  -o, --output <FILE>  Save summary to file
      --json           Output as JSON
```

**Examples:**

```bash
# Generate summary of indexed docs
ctx docs summarize tokio

# Save summary to markdown file
ctx docs summarize tokio --output tokio-summary.md
```

**Output includes:**
- Overview of the documentation
- Table of contents
- Section-by-section summaries with key points

### Docgen Command

Generate AI-powered mdbook-compatible documentation for your codebase. Analyzes code structure and produces comprehensive documentation with configurable sections.

```bash
ctx docgen [OPTIONS]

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
ctx docgen

# Generate specific sections only
ctx docgen --sections overview,getting-started,api-reference

# Preview what would be generated
ctx docgen --dry-run

# Force regenerate all sections
ctx docgen --force

# Skip git review, apply changes directly
ctx docgen --autoaccept

# Specify output and index
ctx docgen --output ./my-docs --index my-project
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

### Symbol Search Commands

Search for code symbols (functions, classes, structs, traits, etc.) in the indexed codebase.

#### Symbols Command

```bash
ctx symbols <NAME> [OPTIONS]

Arguments:
  <NAME>               Symbol name to search for

Options:
  -i, --index <NAME>   Index name to search (defaults to current directory)
  -k, --kind <KIND>    Filter by symbol kind (function, method, class, struct, trait, interface, type, constant, variable, module)
  -f, --file <PATH>    Filter to symbols in a specific file
      --definitions-only  Only show definitions
      --references-only   Only show references
  -l, --limit <N>      Maximum results (default: 20)
      --json           Output as JSON
```

**Examples:**

```bash
# Find all symbols named "authenticate"
ctx symbols authenticate

# Find only functions
ctx symbols process --kind function

# Find symbols in a specific file
ctx symbols Config --file src/config.rs

# Output as JSON
ctx symbols SearchEngine --json
```

#### Definition Command

Find the definition of a symbol.

```bash
ctx definition <NAME> [OPTIONS]

Arguments:
  <NAME>               Symbol name to find definition of

Options:
  -i, --index <NAME>   Index name to search
      --json           Output as JSON
```

#### References Command

Find all references to a symbol.

```bash
ctx references <NAME> [OPTIONS]

Arguments:
  <NAME>               Symbol name to find references of

Options:
  -i, --index <NAME>   Index name to search
  -l, --limit <N>      Maximum results (default: 50)
      --json           Output as JSON
```

#### Implementations Command

Find implementations of a trait or interface.

```bash
ctx implementations <NAME> [OPTIONS]

Arguments:
  <NAME>               Trait or interface name

Options:
  -i, --index <NAME>   Index name to search
  -l, --limit <N>      Maximum results (default: 50)
      --json           Output as JSON
```

### Call Graph Commands

Analyze function call relationships in the codebase.

#### Callers Command

Find functions that call a symbol.

```bash
ctx callers <NAME> [OPTIONS]

Arguments:
  <NAME>               Symbol name to find callers of

Options:
  -i, --index <NAME>   Index name to search
  -d, --depth <N>      Call chain depth (default: 1)
      --json           Output as JSON
```

**Examples:**

```bash
# Find direct callers of authenticate()
ctx callers authenticate

# Find callers up to 3 levels deep
ctx callers process_request --depth 3
```

#### Callees Command

Find functions that a symbol calls.

```bash
ctx callees <NAME> [OPTIONS]

Arguments:
  <NAME>               Symbol name to find callees of

Options:
  -i, --index <NAME>   Index name to search
  -d, --depth <N>      Call chain depth (default: 1)
      --json           Output as JSON
```

#### Impact Analysis Command

Analyze the impact of changing a symbol.

```bash
ctx impact-analysis <NAME> [OPTIONS]

Arguments:
  <NAME>               Symbol name to analyze

Options:
  -i, --index <NAME>   Index name to search
  -d, --depth <N>      Analysis depth (default: 3)
      --json           Output as JSON
```

**Output includes:**
- Direct callers of the symbol
- Transitive callers (callers of callers)
- Affected files
- Impact score (0.0-1.0, higher = more impact)

### Type Hierarchy Commands

Navigate type relationships in the codebase.

#### Types Command

Find type implementations matching a pattern.

```bash
ctx types <PATTERN> [OPTIONS]

Arguments:
  <PATTERN>            Pattern to match (e.g., "impl From", "impl Iterator")

Options:
  -i, --index <NAME>   Index name to search
  -l, --limit <N>      Maximum results (default: 50)
      --json           Output as JSON
```

**Examples:**

```bash
# Find all From implementations
ctx types "impl From"

# Find Iterator implementations
ctx types "impl Iterator"
```

#### Hierarchy Command

Navigate type hierarchy (supertypes, subtypes).

```bash
ctx hierarchy <NAME> [OPTIONS]

Arguments:
  <NAME>               Type name to analyze

Options:
  -i, --index <NAME>   Index name to search
      --subtypes       Show subtypes (implementations, subclasses)
      --supertypes     Show supertypes (traits, base classes)
  -d, --depth <N>      Maximum depth (default: 3)
      --json           Output as JSON
```

#### Generics Command

Find generic type instantiations.

```bash
ctx generics <NAME> [OPTIONS]

Arguments:
  <NAME>               Generic type (e.g., "Vec", "HashMap", "Option")

Options:
  -i, --index <NAME>   Index name to search
  -l, --limit <N>      Maximum results (default: 50)
      --json           Output as JSON
```

**Examples:**

```bash
# Find all Vec instantiations
ctx generics Vec

# Find HashMap usages
ctx generics HashMap
```

### Git Integration Commands

Analyze git history and changes.

#### Diff Analyze Command

Analyze git diff and find affected code.

```bash
ctx diff-analyze <RANGE> [OPTIONS]

Arguments:
  <RANGE>              Git range (e.g., HEAD~5..HEAD, main..feature)

Options:
  -i, --index <NAME>   Index name to search
      --files-only     Only show changed files
      --json           Output as JSON
```

**Examples:**

```bash
# Analyze last 5 commits
ctx diff-analyze HEAD~5..HEAD

# Compare branches
ctx diff-analyze main..feature

# Quick file list only
ctx diff-analyze HEAD~3..HEAD --files-only
```

#### Blame Search Command

Search git blame for commits matching a query.

```bash
ctx blame-search <QUERY> [OPTIONS]

Arguments:
  <QUERY>              Search query (matches commit message, author, or SHA)

Options:
  -f, --files <LIST>   Files to search (comma-separated)
  -i, --index <NAME>   Index name to correlate with code
  -l, --limit <N>      Maximum results (default: 20)
      --json           Output as JSON
```

**Examples:**

```bash
# Find commits mentioning "authentication"
ctx blame-search "authentication"

# Search by author
ctx blame-search "john@example.com"

# Search specific files
ctx blame-search "bug fix" --files src/auth.rs,src/session.rs
```

#### Change Impact Command

Analyze impact of changes to a file.

```bash
ctx change-impact <FILE> [OPTIONS]

Arguments:
  <FILE>               File path (relative to repository root)

Options:
  -i, --index <NAME>   Index name to search
      --transitive     Include transitive callers
      --json           Output as JSON
```

**Output includes:**
- Symbols defined in the file
- Callers of those symbols
- Files that would be affected

### Session Management Commands

Maintain context across multiple queries for complex debugging workflows.

#### Session Create Command

Create a new debugging session.

```bash
ctx session create <PROBLEM> [OPTIONS]

Arguments:
  <PROBLEM>            Problem or question being investigated

Options:
      --id <ID>        Custom session ID (auto-generated if not provided)
      --hypothesis <H> Initial hypothesis about the root cause
```

**Examples:**

```bash
# Create a session for debugging
ctx session create "Users getting 401 errors after login"

# Create with custom ID and hypothesis
ctx session create "Memory leak in worker pool" --id worker-debug --hypothesis "Connection objects not being released"
```

#### Session List Command

List all active sessions.

```bash
ctx session list [OPTIONS]

Options:
      --json           Output as JSON
```

#### Session Show Command

Show details of a session.

```bash
ctx session show <ID> [OPTIONS]

Arguments:
  <ID>                 Session ID

Options:
      --json           Output as JSON
```

**Output includes:**
- Problem statement and hypothesis
- Search history
- Discovered symbols and files
- Key insights
- Tried approaches and failures

#### Session Clear Command

Clear a session's context.

```bash
ctx session clear <ID>

Arguments:
  <ID>                 Session ID to clear
```

#### Session Insight Command

Add an insight to a session.

```bash
ctx session insight <ID> <INSIGHT>

Arguments:
  <ID>                 Session ID
  <INSIGHT>            Insight to add
```

**Example:**

```bash
ctx session insight auth-debug "The JWT token is being validated but the user lookup fails silently"
```

#### Using Sessions with Ask and Debug

Pass a session ID to maintain context:

```bash
# First, create a session
ctx session create "Authentication failures" --id auth-debug

# Ask questions with session context
ctx ask "How does the login flow work?" --session auth-debug
ctx ask "Where is the JWT token validated?" --session auth-debug

# Debug with session context
ctx debug "401 Unauthorized after successful login" --session auth-debug

# Review what you've learned
ctx session show auth-debug
```

## Configuration

Create a `ctx.toml` file or run `just config`:

```toml
[indexing]
chunk_size = 4000
chunk_overlap = 512
file_patterns = ["*.rs", "*.py", "*.ts", "*.js", "*.go"]
ignore_patterns = ["target/", "node_modules/", ".git/"]

[embedding]
# Embedding provider: "openai" or "fastembed"
provider = "openai"

# OpenAI configuration (default)
model = "text-embedding-3-small"
vector_size = 4096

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
collection_prefix = "ctx"

[mcp]
transport = "stdio"
sse_port = 8080

# Chat/LLM configuration (required for ask, debug, analyze, eval)
[chat]
model = "gpt-4o-mini"
# api_base = "http://localhost:11434/v1"  # For Ollama
# api_key = "ollama"
max_iterations = 5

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
metadata_summary = false  # LLM-generated chunk summaries (requires [chat] config)

# PDF indexing configuration
[pdf]
enabled = true                            # Enable PDF text extraction
capture_images = false                    # Capture page images (requires pdf-images feature)
image_dpi = 150                           # DPI for rendered page images
image_dir = "~/.ctx/pdf_images"       # Directory to store captured images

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
collection_prefix = "ctx_docs"        # Collection prefix for documentation indexes
# include_paths = ["/docs/", "/api/", "/guide/"]  # URL path patterns to include
# exclude_paths = ["/blog/", "/changelog/"]        # URL path patterns to exclude

# Code intelligence features - symbol indexing and analysis
[symbols]
enabled = true                            # Enable symbol extraction during indexing
extract_calls = true                      # Extract function call relationships (call graph)
extract_types = true                      # Extract type hierarchy relationships
collection_suffix = "symbols"             # Suffix for symbol collection names

# Session memory for maintaining context across queries
[sessions]
enabled = true                            # Enable session memory feature
ttl_minutes = 60                          # Session expiration time (minutes of inactivity)
max_history = 100                         # Maximum search history entries per session
# persistence_dir = "~/.ctx/sessions" # Directory for CLI session persistence (optional)
```

### Web Search Troubleshooting

If web searches return no results or show "crawl failed" errors:

**1. Check Crawl4AI container is running:**
```bash
docker compose ps crawl4ai
# Should show "Up" status

# Check health endpoint
curl http://localhost:11235/health
# Should return 200 OK
```

**2. View Crawl4AI container logs:**
```bash
docker compose logs crawl4ai --tail=50
```

Common issues:
- **"No chromium binary found"**: Container may need to restart to complete browser installation
- **Timeout errors**: Increase `crawl_timeout_secs` in config or check network connectivity
- **Rate limiting**: Some sites block headless browsers; the ctx will fall back to search snippets

**3. Check SearXNG is working:**
```bash
# Test search endpoint
curl "http://localhost:8080/search?q=test&format=json"
```

**4. Enable verbose logging:**
```bash
RUST_LOG=debug ctx web-search "test query"
```

**5. Common error messages:**

| Error | Cause | Solution |
|-------|-------|----------|
| "network error: connection refused" | Crawl4AI container not running | Start with `docker compose up -d crawl4ai` |
| "HTTP 502/503/504" | Container overloaded or restarting | Wait and retry, or increase timeout |
| "timeout" | Page took too long to load | Increase `crawl_timeout_secs` or check target site |
| "parse error" | Invalid JSON response | Check Crawl4AI version compatibility |
| "crawl failed (after N retries)" | Persistent failures | Check container logs, verify URL is accessible |

**6. Retry behavior:**

The web client automatically retries transient failures (network errors, timeouts, 502/503/504) with exponential backoff. Default: 3 retries with 500ms base delay.

### Embedding Providers

The ctx supports multiple embedding providers:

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

**embed-rerank example (high-performance local embeddings with reranking):**
```toml
[embedding]
provider = "openai"
model = "mlx-community/Qwen3-Embedding-8B-4bit-DWQ"
api_base = "http://192.168.1.218:39000/v1"
api_key = "BLANK"
vector_size = 4096
batch_size = 100  # embed-rerank limit (default: 100)

# Enable reranking for improved search quality
[embedding.rerank]
enabled = true
provider = "auto"  # "openai-compatible", "native", or "auto"
api_base = "http://192.168.1.218:39000"  # Can share with embeddings
model = "default"
top_k = 20              # Results to return after reranking
score_threshold = 0.0   # Minimum score to include
timeout_secs = 30

# Per-workflow reranking control
[query.rerank]
codebase_search = true
docs_search = true
web_research = true
```

### Configuration Loading

Configuration is loaded from (in order of priority):
1. Path specified via `-c/--config`
2. `~/.ctx.toml` (global config - recommended)
3. `ctx.toml` in current directory
4. `.ctx.toml` in current directory
5. `~/.config/ctx/config.toml` (legacy XDG path)

The `ctx init` command saves to `~/.ctx.toml` by default, making the configuration available to all projects.

```bash
# Initialize global config (interactive prompts)
ctx init

# Initialize with specific output path
ctx init --output ./ctx.toml

# Quiet mode with CLI flags
ctx init --quiet --embedding-api-base http://localhost:11434/v1 --embedding-model nomic-embed-text
```

## Docker

### Qdrant

```bash
# Start Qdrant
just qdrant-start

# Check status
just qdrant-status

# View logs
just qdrant-logs

# Stop
just qdrant-stop
```

Or manually:
```bash
docker compose up -d qdrant
```

## MCP Tools

The MCP server exposes the following tools:

### search_code

Search the indexed codebase using semantic similarity. Returns relevant code chunks with file paths and line numbers. Supports session tracking for multi-turn debugging workflows.

**Parameters:**
- `query` (required): The search query - describe what you're looking for
- `limit` (optional): Maximum number of results to return (default: 10)
- `session_id` (optional): Session ID for tracking context across multiple tool calls
- `focus_session_files` (optional): When true, prioritize results from files previously found relevant in the session
- `content_types` (optional): Filter by content types: `code`, `test`, `docs`, `config`, `generated`, `data`. If not specified, uses LLM-assisted query analysis to determine optimal types.
- `exclude_content_types` (optional): Content types to exclude (e.g., `["generated", "data"]`)
- `languages` (optional): Filter by programming languages (e.g., `["rust", "python"]`)
- `file_patterns` (optional): Include files matching these glob patterns (e.g., `["src/**/*.rs"]`)
- `exclude_patterns` (optional): Exclude files matching these glob patterns (e.g., `["**/test/**"]`)
- `include_file_groups` (optional): Include `file_groups` in response which clusters results by file
- `include_synthesis` (optional): Include LLM-generated synthesis with summary, key findings, and suggested searches (default: false)

**Returns:** Structured response including:
- `results`: Array of results with file path, line numbers, content, score, content_type, symbol_scope, and scope_kind
- `query_analysis` (when no explicit content_types provided): Detected intent, content types used, expanded terms, and reasoning
- `file_groups` (when `include_file_groups` is true): Results clustered by file with aggregated metadata
- `synthesis` (when `include_synthesis` is true): LLM-generated summary, key findings, relationships, most relevant indices, and suggested searches

**Example Response with Synthesis:**
```json
{
  "results": [
    {
      "file_path": "src/auth/handler.rs",
      "start_line": 42,
      "end_line": 65,
      "language": "rust",
      "content": "pub fn authenticate(&self, token: &str) -> Result<User> {...}",
      "score": 0.92,
      "content_type": "code",
      "symbol_scope": "AuthHandler",
      "scope_kind": "impl"
    }
  ],
  "query_analysis": {
    "detected_intent": "implementation",
    "content_types_used": ["code"],
    "expanded_terms": ["authentication", "login", "session"],
    "reasoning": "Query asks about authentication implementation"
  },
  "synthesis": {
    "summary": "Authentication is handled in src/auth/handler.rs via the AuthHandler struct.",
    "key_findings": [
      "Main entry point: authenticate() at handler.rs:42",
      "Token validation uses JWT with HS256 algorithm"
    ],
    "relationships": "AuthHandler calls TokenValidator and UserRepository",
    "most_relevant": [0],
    "suggested_searches": ["token validation", "user session management"]
  }
}
```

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

### find_symbol

Search for code symbols (functions, methods, classes, structs, traits, etc.) by name.

**Parameters:**
- `name` (required): Symbol name to search for (supports partial matching)
- `kind` (optional): Filter by symbol kind (function, method, class, struct, trait, interface, type, constant, variable, module, enum, field)
- `file` (optional): Filter to symbols in a specific file path
- `limit` (optional): Maximum results (default: 20)
- `session_id` (optional): Session ID for tracking discovered symbols

**Returns:** Array of symbols with name, qualified name, kind, file path, line numbers, signature, and visibility.

### call_graph

Analyze call relationships for a function or method.

**Parameters:**
- `symbol` (required): Function or method name to analyze
- `direction` (required): "callers" (what calls this), "callees" (what this calls), or "both"
- `depth` (optional): Maximum depth to traverse (default: 1)
- `session_id` (optional): Session ID for tracking

**Returns:** Call graph tree with symbols, their file locations, and call chain depth.

### find_references

Find all references to a symbol.

**Parameters:**
- `symbol` (required): Symbol name to find references of
- `limit` (optional): Maximum results (default: 50)
- `session_id` (optional): Session ID for tracking

**Returns:** Array of reference locations with file paths and line numbers.

### find_definition

Find the definition of a symbol.

**Parameters:**
- `symbol` (required): Symbol name to find definition of
- `session_id` (optional): Session ID for tracking

**Returns:** Definition location with file path, line numbers, signature, and visibility.

### find_implementations

Find implementations of a trait or interface.

**Parameters:**
- `trait_name` (required): Trait or interface name
- `limit` (optional): Maximum results (default: 50)
- `session_id` (optional): Session ID for tracking

**Returns:** Array of implementing types with file locations.

### impact_analysis

Analyze the impact of changes to a symbol.

**Parameters:**
- `symbol` (required): Symbol name to analyze
- `depth` (optional): Maximum call chain depth (default: 3)
- `session_id` (optional): Session ID for tracking

**Returns:**
- `symbol`: The analyzed symbol
- `direct_callers`: Symbols that directly call this symbol
- `transitive_callers`: Symbols that transitively call this symbol
- `affected_files`: Files that would be affected by changes
- `impact_score`: Impact score (0.0-1.0, higher = more impact)

### diff_analyze

Analyze git diff to find changed files and their impact.

**Parameters:**
- `range` (required): Git range (e.g., "HEAD~5..HEAD", "main..feature")
- `include_impact` (optional): Include code impact analysis (default: true)

**Returns:**
- `diff`: Changed files with additions/deletions
- `impact`: Impact analysis results (if enabled)

### blame_search

Search git blame history for commits.

**Parameters:**
- `query` (required): Search query (matches commit message, author, or SHA)
- `files` (optional): Array of files to search
- `limit` (optional): Maximum results (default: 20)

**Returns:** Array of matching commits with file, author, message, and line ranges.

### change_impact

Analyze impact of changes to a file.

**Parameters:**
- `file` (required): File path relative to repository root

**Returns:** Symbols defined in file, their callers, and affected files.

### type_hierarchy

Navigate type hierarchy.

**Parameters:**
- `type_name` (required): Type name to analyze
- `direction` (optional): "supertypes", "subtypes", or "both" (default: both)
- `depth` (optional): Maximum depth (default: 3)

**Returns:** Hierarchical tree of types with file locations.

### find_type_implementations

Find type implementations matching a pattern.

**Parameters:**
- `pattern` (required): Pattern to match (e.g., "impl From", "impl Iterator")
- `limit` (optional): Maximum results (default: 50)

**Returns:** Array of matching implementations with file locations.

### find_generic_instantiations

Find instantiations of generic types.

**Parameters:**
- `generic_type` (required): Generic type name (e.g., "Vec", "HashMap", "Option")
- `limit` (optional): Maximum results (default: 50)

**Returns:** Array of instantiations with type arguments and file locations.

### get_session_summary

Get summary of a debugging session.

**Parameters:**
- `session_id` (required): Session ID to summarize

**Returns:**
- `session_id`: The session ID
- `problem_statement`: Problem being investigated
- `current_hypothesis`: Current hypothesis
- `search_count`: Number of searches performed
- `symbols_discovered`: Discovered symbols
- `files_explored`: Explored files
- `key_insights`: Key findings
- `recent_searches`: Recent search history
- `recent_failures`: Failed attempts
- `recent_approaches`: Tried approaches
- `formatted_context`: Context formatted for LLM prompts

### clear_session

Clear a session's context.

**Parameters:**
- `session_id` (required): Session ID to clear

**Returns:** Confirmation of session cleared.

### record_attempt

Record an approach that was tried.

**Parameters:**
- `session_id` (required): Session ID
- `description` (required): Description of the approach
- `success` (optional): Whether it succeeded
- `outcome` (optional): What happened
- `failure_reason` (optional): Why it failed (if applicable)
- `alternatives` (optional): Alternative approaches to try
- `related_files` (optional): Related file paths
- `related_symbols` (optional): Related symbol names

**Returns:** Confirmation of attempt recorded.

### add_session_insight

Add an insight to a session.

**Parameters:**
- `session_id` (required): Session ID
- `insight` (required): Insight or finding to record

**Returns:** Confirmation of insight added.

### set_session_problem

Set or update the problem statement for a session.

**Parameters:**
- `session_id` (required): Session ID
- `problem` (required): Problem description
- `hypothesis` (optional): Current hypothesis

**Returns:** Confirmation of problem set.

### list_sessions

List all active sessions.

**Parameters:** None

**Returns:** Array of sessions with ID, creation time, search count, and problem statement.

## MCP Integration

### Claude Desktop

Add to your Claude Desktop configuration (`claude_desktop_config.json`):

```json
{
  "mcpServers": {
    "ctx": {
      "command": "ctx",
      "args": ["serve", "--stdio", "--index", "my-project"]
    }
  }
}
```

### Cursor

Configure in Cursor MCP settings to use the ctx binary with stdio transport.

## Justfile Targets

```bash
just --list              # Show all available targets

# Build
just build               # Debug build
just release             # Release build
just install             # Install to ~/.cargo/bin
just clean               # Clean build artifacts

# Development
just test                # Run unit tests
just test-all            # All tests including integration
just test-integration    # Integration tests only
just check               # Type-check without building
just fmt                 # Format code
just lint                # Run clippy
just tidy                # Format + lint
just ci                  # Full CI pipeline

# Docker
just docker-start        # Start all services (Qdrant + SearXNG + Crawl4AI)
just docker-stop         # Stop all services
just docker-status       # Check status of all services
just qdrant-start        # Start Qdrant only
just qdrant-stop         # Stop Qdrant
just searxng-start       # Start SearXNG only
just crawl4ai-start      # Start Crawl4AI only

# Probe
just probe-check         # Check if probe is installed
just probe-fetch         # Install probe

# Workflow
just setup               # Full setup (release build + start services)
just config              # Create example config
just index /path/to/project
just search "your query"
just serve               # Start MCP server (stdio)
just serve-sse 8080      # Start MCP server (SSE mode)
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

### Symbol Index Architecture

The symbol index provides structural code understanding beyond text similarity:

```
┌─────────────────────────────────────────────────────────┐
│              Indexing Pipeline (with Symbols)            │
│                                                          │
│  Files → FileLoader → ChunkCode → SymbolExtractor       │
│                           │              │               │
│                           ▼              ▼               │
│              ┌────────────────┐  ┌────────────────┐     │
│              │ Chunk Collection│  │Symbol Collection│     │
│              │ (embeddings +   │  │(metadata +      │     │
│              │  code content)  │  │ signature embeds)│    │
│              └────────────────┘  └────────────────┘     │
└─────────────────────────────────────────────────────────┘
```

**Symbol Storage Schema:**
```json
{
  "id": "uuid",
  "payload": {
    "name": "authenticate",
    "qualified_name": "AuthService::authenticate",
    "kind": "method",
    "file_path": "src/auth/service.rs",
    "start_line": 42,
    "end_line": 65,
    "signature": "pub fn authenticate(&self, token: &str) -> Result<User>",
    "containing_type": "AuthService",
    "visibility": "public",
    "calls": ["validate_token", "load_user"],
    "called_by": ["handle_login", "refresh_session"],
    "implements": ["Authenticator"],
    "chunk_ids": ["chunk-uuid-1"]
  },
  "vector": [/* embedding of signature + docstring */]
}
```

**Key Design Decisions:**

1. **Symbols as Separate Collection**: Symbols are stored in a dedicated Qdrant collection (`{prefix}_symbols_{index}`) enabling direct symbol lookup without semantic search.

2. **Call Graph as Adjacency Lists**: Call relationships stored as `calls` and `called_by` arrays in symbol payloads for efficient filtering without graph joins.

3. **Type Hierarchy in Payload**: Type relationships (`implements`, `implemented_by`, `extends`, `extended_by`) stored alongside symbols for consistent query patterns.

4. **Session Memory**: In-memory session state with optional file persistence tracks search history, discovered symbols, and debugging context across tool calls.

## License

Apache-2.0
