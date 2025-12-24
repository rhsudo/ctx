# ctx-agent

AI agent for autonomous code modifications using MCP tools.

## Features

- **@ai Comment Processing**: Detect and process `@ai` comments in source files
- **File Watching**: Watch directories for changes and automatically process @ai comments
- **Tool Execution**: Execute file operations (read, write, glob, grep) via the agent
- **Validation**: Optionally validate changes with cargo check/fmt for Rust files
- **Todo Management**: Track and manage agent tasks via `.ctx/agent-todos.json`
- **Processing Workflow**: Track agent activity via `.ctx/processing.md` with automatic archival

## Installation

```bash
cargo install --path packages/ctx-agent
```

## Usage

### Run Agent on a File

```bash
# Run with instruction
ctx-agent run src/main.rs --instruction "refactor to use async/await"

# Run with validation
ctx-agent run src/lib.rs --instruction "add error handling" --validate
```

### Process @ai Comments

```bash
# Process a single file
ctx-agent process src/main.rs

# Watch a directory for @ai comments
ctx-agent watch src/

# Scan for files with @ai comments
ctx-agent scan src/ --show-content
```

### Todo Management

```bash
# List all todos
ctx-agent todos list

# List by status
ctx-agent todos list --status pending

# Create a todo
ctx-agent todos create "Implement authentication"

# Complete a todo
ctx-agent todos complete <id>

# Delete a todo
ctx-agent todos delete <id>
```

### Processing Workflow

The agent tracks its activity in a processing file at `.ctx/processing.md`. This provides visibility into:
- Current processing phase (Initialization, Planning, Execution, Summary)
- Task list with completion status
- Progress log with timestamped events
- Reasoning history (decisions, findings, tool calls)

```bash
# Show current processing state
ctx-agent processing show

# Archive processing file to .ai/
ctx-agent processing archive

# Clear processing file without archiving
ctx-agent processing clear
```

## Processing Workflow

When the agent runs, it tracks its activity in a markdown file that can be monitored in real-time.

### Example `.ctx/processing.md`

```markdown
# Processing

## Request

File: src/main.rs

Current content:
```rust
fn main() {
    println!("Hello");
}
```

Instruction: Add error handling and logging

## Status

✓ Initialization
✓ Planning
▶ Execution
○ Summary

## Tasks

Progress: 2/4 (50%)

- [x] Read the source file
- [x] Analyze existing code structure
- [~] Add error handling with Result types
- [ ] Add tracing for logging

## Progress Log

- `10:32:15` Entered Planning phase
- `10:32:15` Added 4 tasks to plan
- `10:32:16` Entered Execution phase
- `10:32:16` Iteration 1/10
- `10:32:17` Task started: Read the source file
- `10:32:17` Task completed: Read the source file

## Reasoning

- **[10:32:15]** Decision: Use anyhow for error handling
  - Standard practice in this codebase
- **[10:32:16]** Tool Call: `read_file`: path=src/main.rs
  - Read 156 bytes
- **[10:32:18]** Finding: Function lacks error propagation
  - main() returns () instead of Result

---
_Started: 2025-12-23 10:32:15 UTC_
```

### Archived Files

When processing completes successfully, the file is automatically archived to `.ai/`:

```
.ai/
└── 2025-12-23-processing-add-error-handling-and-logging.md
```

Archived files include a header with metadata:
```markdown
<!-- Archived: 2025-12-23 10:35:42 UTC -->
<!-- Original: /path/to/project/.ctx/processing.md -->

# Processing
...
```

## Configuration

Configure processing behavior in `ctx.toml`:

```toml
[agent.processing]
enabled = true                        # Enable processing tracking
file_path = ".ctx/processing.md"      # Path to processing file
archive_dir = ".ai"                   # Directory for archived files
auto_archive = true                   # Archive on successful completion
```

### Default Configuration

| Option | Default | Description |
|--------|---------|-------------|
| `enabled` | `true` | Enable/disable processing workflow tracking |
| `file_path` | `.ctx/processing.md` | Path to the active processing file |
| `archive_dir` | `.ai` | Directory where completed processing files are archived |
| `auto_archive` | `true` | Automatically archive on successful completion |

## @ai Comment Syntax

The agent recognizes `@ai` comments in various formats:

```rust
// @ai Add documentation for this function
fn process_data() {
    // ...
}

/* @ai Refactor this to be more efficient */
fn slow_function() {
    // ...
}
```

```python
# @ai Convert to async function
def sync_operation():
    pass
```

```sql
-- @ai Add an index for performance
SELECT * FROM users WHERE email = ?;
```

## Architecture

```
ctx-agent
├── agent.rs        # Main agent with processing integration
├── backend.rs      # OpenAI backend implementation
├── comments.rs     # @ai comment parsing
├── config.rs       # Configuration with processing options
├── executor.rs     # Tool execution
├── processing.rs   # Processing workflow tracking
├── todos.rs        # Todo storage
├── tools.rs        # Tool definitions
├── validator.rs    # Code validation
└── watcher.rs      # File watching
```

## License

MIT
