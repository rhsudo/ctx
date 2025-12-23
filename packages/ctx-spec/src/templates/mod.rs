//! Template strings for generated files.

/// AGENTS.md content.
pub fn agents_md() -> String {
    r#"# OpenSpec AI Agent Guidelines

This document provides instructions for AI agents working with this project's OpenSpec specification system.

## Directory Structure

```
openspec/
├── specs/           # Specification documents
│   └── <name>/
│       └── spec.md
├── changes/         # Proposed changes
│   ├── <change-id>/
│   │   ├── proposal.md
│   │   ├── design.md (optional)
│   │   ├── tasks.md
│   │   └── specs/   # Delta specs
│   └── archive/     # Completed changes
└── project.md       # Project overview
```

## Working with Changes

### Creating a New Change (Proposal)
1. Create a new directory in `openspec/changes/<change-id>/`
2. Create `proposal.md` with Why and What Changes sections
3. Create `tasks.md` with implementation checklist
4. Create delta specs in `specs/<spec-name>/spec.md`

### Implementing a Change (Apply)
1. Read the proposal, design, and tasks
2. Implement changes following the task list
3. Mark tasks as completed `- [x]`
4. Keep edits minimal and focused

### Archiving a Change
1. Verify all tasks are complete
2. Run validation
3. Use `ctx spec archive <change-id>`

## Validation Commands

```bash
ctx spec list           # List active changes
ctx spec show <id>      # Show change details
ctx spec validate <id>  # Validate a change
ctx spec validate --all # Validate all items
```

## Delta Format

Changes to specs are expressed as deltas:

```markdown
## ADDED Requirements

### The system SHALL provide X

#### Scenario:
- **WHEN** condition
- **THEN** expected behavior

## MODIFIED Requirements

### The system SHALL provide Y (updated)

## REMOVED Requirements

- Old requirement to remove

## RENAMED Requirements

FROM: Old name
TO: New name
```
"#
    .to_string()
}

/// project.md content.
pub fn project_md() -> String {
    r#"# Project Overview

## Purpose

[Describe the project's purpose and goals]

## Specs

This project uses OpenSpec for specification-driven development.

### Available Specs

- See `openspec/specs/` for all specification documents

### Active Changes

- See `openspec/changes/` for proposed changes

## Getting Started

1. Review existing specs in `openspec/specs/`
2. Check active changes in `openspec/changes/`
3. Use `ctx spec list` to see all items
4. Use `ctx spec validate --all` to check validity
"#
    .to_string()
}

/// Claude Code proposal command.
pub fn claude_proposal_command() -> String {
    r#"Scaffold a new OpenSpec change and validate strictly. (project)

Create a new change proposal in `openspec/changes/<change-id>/` with:
1. `proposal.md` - Why and What Changes sections
2. `tasks.md` - Implementation checklist
3. `specs/<spec-name>/spec.md` - Delta operations

Use `openspec list --specs` to see available specs.
Validate with `openspec validate <change-id> --strict`.

$ARGUMENTS
"#
    .to_string()
}

/// Claude Code apply command.
pub fn claude_apply_command() -> String {
    r#"Implement an approved OpenSpec change and keep tasks in sync. (project)

<!-- OPENSPEC:START -->
**Guardrails**
- Favor straightforward, minimal implementations first and add complexity only when it is requested or clearly required.
- Keep changes tightly scoped to the requested outcome.
- Refer to `openspec/AGENTS.md` (located inside the `openspec/` directory—run `ls openspec` or `openspec update` if you don't see it) if you need additional OpenSpec conventions or clarifications.

**Steps**
Track these steps as TODOs and complete them one by one.
1. Read `changes/<id>/proposal.md`, `design.md` (if present), and `tasks.md` to confirm scope and acceptance criteria.
2. Work through tasks sequentially, keeping edits minimal and focused on the requested change.
3. Confirm completion before updating statuses—make sure every item in `tasks.md` is finished.
4. Update the checklist after all work is done so each task is marked `- [x]` and reflects reality.
5. Reference `openspec list` or `openspec show <item>` when additional context is required.

**Reference**
- Use `openspec show <id> --json --deltas-only` if you need additional context from the proposal while implementing.
<!-- OPENSPEC:END -->


$ARGUMENTS
"#
    .to_string()
}

/// Claude Code archive command.
pub fn claude_archive_command() -> String {
    r#"Archive a deployed OpenSpec change and update specs. (project)

1. Verify all tasks in `tasks.md` are marked complete
2. Validate the change: `openspec validate <change-id>`
3. Archive: `openspec archive <change-id>`

This will merge deltas into source specs and move the change to archive.

$ARGUMENTS
"#
    .to_string()
}

/// Copilot instructions section.
pub fn copilot_instructions() -> String {
    r#"<!-- OPENSPEC:START -->
## OpenSpec Workflow

This project uses OpenSpec for specification-driven development.

### Commands
- `/openspec:proposal <id>` - Create new change proposal
- `/openspec:apply <id>` - Implement a change
- `/openspec:archive <id>` - Archive completed change

### Structure
- `openspec/specs/` - Specification documents
- `openspec/changes/` - Active changes
- `openspec/AGENTS.md` - Agent guidelines

### Validation
Run `ctx spec validate --all` to check all items.
<!-- OPENSPEC:END -->"#
        .to_string()
}

/// Codex proposal prompt.
pub fn codex_proposal_prompt() -> String {
    r#"---
name: openspec:proposal
description: Create a new OpenSpec change proposal
arguments:
  - name: change-id
    description: The ID for the new change
    required: true
---

Create a new change proposal in `openspec/changes/{{ change-id }}/` with:

1. **proposal.md** - Include Why and What Changes sections
2. **tasks.md** - Create implementation checklist
3. **specs/** - Add delta specs for affected specifications

Use `ctx spec list --specs` to see available specs.
Validate with `ctx spec validate {{ change-id }} --strict`.
"#
    .to_string()
}

/// Codex apply prompt.
pub fn codex_apply_prompt() -> String {
    r#"---
name: openspec:apply
description: Implement an OpenSpec change
arguments:
  - name: change-id
    description: The ID of the change to implement
    required: true
---

Implement the change at `openspec/changes/{{ change-id }}/`:

1. Read proposal.md, design.md (if present), and tasks.md
2. Work through tasks sequentially
3. Mark completed tasks as `- [x]`
4. Keep changes minimal and focused

Reference: `ctx spec show {{ change-id }} --json --deltas-only`
"#
    .to_string()
}

/// Codex archive prompt.
pub fn codex_archive_prompt() -> String {
    r#"---
name: openspec:archive
description: Archive a completed OpenSpec change
arguments:
  - name: change-id
    description: The ID of the change to archive
    required: true
---

Archive the change at `openspec/changes/{{ change-id }}/`:

1. Verify all tasks are complete
2. Run `ctx spec validate {{ change-id }}`
3. Run `ctx spec archive {{ change-id }}`

This merges deltas into specs and moves to archive.
"#
    .to_string()
}
