//! Integration tests for the docgen module
//!
//! Tests for documentation generation including mdbook management,
//! codebase analysis, git review workflow, and MCP tool integration.
//!
//! Tests that require external services (LLM, Qdrant) are marked with `#[ignore]`.

use git2::{Repository, Signature};
use serde_json::json;
use std::fs;
use tempfile::TempDir;

// ============================================================================
// Section 8.1: Unit tests for mdbook structure management
// ============================================================================

#[test]
fn test_mdbook_chapter_new() {
    let chapter = indexer::docgen::Chapter::new("Test Chapter", "test.md");
    assert_eq!(chapter.title, "Test Chapter");
    assert_eq!(chapter.path.to_string_lossy(), "test.md");
    assert!(chapter.content.is_empty());
    assert!(chapter.children.is_empty());
}

#[test]
fn test_mdbook_chapter_with_content() {
    let chapter = indexer::docgen::Chapter::new("Test", "test.md")
        .with_content("# Test\n\nContent here.");
    assert_eq!(chapter.content, "# Test\n\nContent here.");
}

#[test]
fn test_mdbook_chapter_with_children() {
    let children = vec![
        indexer::docgen::Chapter::new("Child 1", "child1.md"),
        indexer::docgen::Chapter::new("Child 2", "child2.md"),
    ];
    let parent = indexer::docgen::Chapter::new("Parent", "parent.md").with_children(children);
    assert_eq!(parent.children.len(), 2);
    assert_eq!(parent.children[0].title, "Child 1");
}

#[test]
fn test_mdbook_project_create_scaffold() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");
    rt.block_on(async {
        let temp_dir = TempDir::new().expect("Failed to create temp dir");
        let docs_path = temp_dir.path().join("docs");

        let mut project = indexer::docgen::MdbookProject::new(&docs_path)
            .await
            .expect("Failed to create project");

        project
            .create_scaffold("Test Project", &["Test Author".to_string()])
            .await
            .expect("Failed to create scaffold");

        // Verify book.toml exists
        let book_toml = docs_path.join("book.toml");
        assert!(book_toml.exists(), "book.toml should exist");

        let content = fs::read_to_string(&book_toml).expect("Failed to read book.toml");
        assert!(content.contains("Test Project"));
        assert!(content.contains("Test Author"));

        // Verify SUMMARY.md exists
        let summary = docs_path.join("src/SUMMARY.md");
        assert!(summary.exists(), "SUMMARY.md should exist");

        // Verify README.md exists
        let readme = docs_path.join("src/README.md");
        assert!(readme.exists(), "README.md should exist");
    });
}

#[test]
fn test_mdbook_project_add_chapter() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");
    rt.block_on(async {
        let temp_dir = TempDir::new().expect("Failed to create temp dir");
        let docs_path = temp_dir.path().join("docs");

        let mut project = indexer::docgen::MdbookProject::new(&docs_path)
            .await
            .expect("Failed to create project");

        project
            .create_scaffold("Test", &[])
            .await
            .expect("Failed to create scaffold");

        project
            .add_chapter("Getting Started", "getting-started.md", "# Getting Started\n\nContent.")
            .await
            .expect("Failed to add chapter");

        // Verify chapter file exists
        let chapter_path = docs_path.join("src/getting-started.md");
        assert!(chapter_path.exists());

        // Verify SUMMARY.md updated
        let summary_content =
            fs::read_to_string(docs_path.join("src/SUMMARY.md")).expect("Failed to read SUMMARY");
        assert!(summary_content.contains("Getting Started"));
        assert!(summary_content.contains("getting-started.md"));
    });
}

#[test]
fn test_mdbook_project_update_chapter() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");
    rt.block_on(async {
        let temp_dir = TempDir::new().expect("Failed to create temp dir");
        let docs_path = temp_dir.path().join("docs");

        let mut project = indexer::docgen::MdbookProject::new(&docs_path)
            .await
            .expect("Failed to create project");

        project.create_scaffold("Test", &[]).await.unwrap();
        project
            .add_chapter("Test", "test.md", "Initial content")
            .await
            .unwrap();

        project
            .update_chapter("test.md", "Updated content")
            .await
            .expect("Failed to update chapter");

        let content = project.read_chapter("test.md").await.unwrap();
        assert_eq!(content, "Updated content");
    });
}

#[test]
fn test_mdbook_project_chapter_paths() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");
    rt.block_on(async {
        let temp_dir = TempDir::new().expect("Failed to create temp dir");
        let docs_path = temp_dir.path().join("docs");

        let mut project = indexer::docgen::MdbookProject::new(&docs_path)
            .await
            .expect("Failed to create project");

        project.create_scaffold("Test", &[]).await.unwrap();
        project
            .add_chapter("Overview", "overview.md", "content")
            .await
            .unwrap();
        project
            .add_chapter("API", "api.md", "content")
            .await
            .unwrap();

        let paths = project.chapter_paths();
        assert!(paths.contains_key("README.md"));
        assert!(paths.contains_key("overview.md"));
        assert!(paths.contains_key("api.md"));
        assert_eq!(paths.get("overview.md"), Some(&"Overview".to_string()));
    });
}

#[test]
fn test_mdbook_project_exists() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");
    rt.block_on(async {
        let temp_dir = TempDir::new().expect("Failed to create temp dir");
        let docs_path = temp_dir.path().join("docs");

        let project = indexer::docgen::MdbookProject::new(&docs_path)
            .await
            .expect("Failed to create project");

        assert!(!project.exists(), "Project should not exist initially");

        let mut project = indexer::docgen::MdbookProject::new(&docs_path)
            .await
            .unwrap();
        project.create_scaffold("Test", &[]).await.unwrap();

        assert!(project.exists(), "Project should exist after scaffold");
    });
}

// ============================================================================
// Section 8.2: Unit tests for codebase analyzer
// ============================================================================

#[test]
fn test_item_kind_variants() {
    use indexer::docgen::ItemKind;

    let function = ItemKind::Function;
    let struct_kind = ItemKind::Struct;
    let enum_kind = ItemKind::Enum;
    let trait_kind = ItemKind::Trait;

    assert_eq!(function, ItemKind::Function);
    assert_eq!(struct_kind, ItemKind::Struct);
    assert_eq!(enum_kind, ItemKind::Enum);
    assert_eq!(trait_kind, ItemKind::Trait);
}

#[test]
fn test_module_info_structure() {
    use indexer::docgen::{ItemKind, ModuleInfo, PublicItem};

    let module = ModuleInfo {
        name: "config".to_string(),
        path: "src/config.rs".to_string(),
        doc_comment: Some("Configuration module".to_string()),
        public_items: vec![PublicItem {
            name: "Config".to_string(),
            kind: ItemKind::Struct,
            signature: Some("pub struct Config".to_string()),
            doc_comment: Some("Main configuration".to_string()),
            file_path: "src/config.rs".to_string(),
            line_number: 10,
        }],
        submodules: vec!["parser".to_string()],
    };

    assert_eq!(module.name, "config");
    assert_eq!(module.public_items.len(), 1);
    assert_eq!(module.submodules.len(), 1);
}

#[test]
fn test_codebase_structure() {
    use indexer::docgen::CodebaseStructure;

    let structure = CodebaseStructure {
        name: "my-project".to_string(),
        description: Some("A test project".to_string()),
        modules: vec![],
        entry_points: vec!["src/main.rs".to_string()],
        dependencies: vec![],
        total_files: 10,
        total_public_items: 25,
    };

    assert_eq!(structure.name, "my-project");
    assert_eq!(structure.entry_points.len(), 1);
    assert_eq!(structure.total_files, 10);
    assert_eq!(structure.total_public_items, 25);
}

// ============================================================================
// Section 8.3: Unit tests for git review workflow
// ============================================================================

fn setup_test_git_repo() -> (TempDir, Repository) {
    let dir = TempDir::new().unwrap();
    let repo = Repository::init(dir.path()).unwrap();

    {
        let mut index = repo.index().unwrap();
        let tree_id = index.write_tree().unwrap();
        let tree = repo.find_tree(tree_id).unwrap();
        let sig = Signature::now("test", "test@test.com").unwrap();

        repo.commit(Some("HEAD"), &sig, &sig, "Initial commit", &tree, &[])
            .unwrap();
    }

    (dir, repo)
}

#[test]
fn test_git_status_clean() {
    let (dir, _repo) = setup_test_git_repo();

    match indexer::docgen::GitReview::check_status(dir.path()) {
        indexer::docgen::GitStatus::Clean => {}
        other => panic!("Expected Clean, got {:?}", other),
    }
}

#[test]
fn test_git_status_dirty() {
    let (dir, _repo) = setup_test_git_repo();

    fs::write(dir.path().join("new_file.txt"), "content").unwrap();

    match indexer::docgen::GitReview::check_status(dir.path()) {
        indexer::docgen::GitStatus::Dirty(files) => {
            assert!(files.contains(&"new_file.txt".to_string()));
        }
        other => panic!("Expected Dirty, got {:?}", other),
    }
}

#[test]
fn test_git_status_not_repo() {
    let dir = TempDir::new().unwrap();

    match indexer::docgen::GitReview::check_status(dir.path()) {
        indexer::docgen::GitStatus::NotARepo => {}
        other => panic!("Expected NotARepo, got {:?}", other),
    }
}

#[test]
fn test_change_summary_empty() {
    let summary = indexer::docgen::ChangeSummary::default();
    assert!(summary.is_empty());
    assert_eq!(summary.total_files(), 0);
}

#[test]
fn test_change_summary_with_files() {
    let summary = indexer::docgen::ChangeSummary {
        files_added: vec!["docs/overview.md".to_string()],
        files_modified: vec!["docs/api.md".to_string()],
        files_deleted: vec![],
        total_insertions: 150,
        total_deletions: 20,
    };

    assert!(!summary.is_empty());
    assert_eq!(summary.total_files(), 2);
}

#[test]
fn test_git_review_create_preview_branch() {
    let (dir, _repo) = setup_test_git_repo();

    let review = indexer::docgen::GitReview::new(dir.path(), "docs")
        .expect("Failed to create GitReview");

    review
        .create_preview_branch()
        .expect("Failed to create preview branch");

    // Verify we're on the preview branch
    let repo = Repository::open(dir.path()).unwrap();
    let head = repo.head().unwrap();
    let branch_name = head.shorthand().unwrap_or("");
    assert!(
        branch_name.starts_with("docgen-preview-"),
        "Should be on preview branch"
    );
}

#[test]
fn test_git_review_commit_changes() {
    let (dir, _repo) = setup_test_git_repo();

    // Create docs directory
    let docs_path = dir.path().join("docs");
    fs::create_dir_all(&docs_path).unwrap();
    fs::write(docs_path.join("test.md"), "# Test\n\nContent").unwrap();

    let review = indexer::docgen::GitReview::new(dir.path(), "docs")
        .expect("Failed to create GitReview");

    review.create_preview_branch().unwrap();

    let commit_oid = review
        .commit_changes("docgen: test commit")
        .expect("Failed to commit");

    // Verify commit was created
    let repo = Repository::open(dir.path()).unwrap();
    let commit = repo.find_commit(commit_oid).unwrap();
    assert!(commit.message().unwrap().contains("docgen: test commit"));
}

#[test]
fn test_git_review_reject_flow() {
    let (dir, _repo) = setup_test_git_repo();

    // Create docs
    let docs_path = dir.path().join("docs");
    fs::create_dir_all(&docs_path).unwrap();
    fs::write(docs_path.join("test.md"), "# Test").unwrap();

    let review = indexer::docgen::GitReview::new(dir.path(), "docs")
        .expect("Failed to create GitReview");

    let original_branch = review.original_branch_name().to_string();

    review.create_preview_branch().unwrap();
    review.commit_changes("preview commit").unwrap();

    // Reject changes
    review.reject().expect("Failed to reject");

    // Verify back on original branch
    let repo = Repository::open(dir.path()).unwrap();
    let head = repo.head().unwrap();
    assert_eq!(head.shorthand().unwrap(), original_branch);

    // Verify preview branch was deleted
    assert!(repo
        .find_branch(review.preview_branch_name(), git2::BranchType::Local)
        .is_err());
}

#[test]
fn test_git_review_approve_flow() {
    let (dir, _repo) = setup_test_git_repo();

    // Create docs
    let docs_path = dir.path().join("docs");
    fs::create_dir_all(&docs_path).unwrap();
    fs::write(docs_path.join("overview.md"), "# Overview\n\nProject overview.").unwrap();

    let review = indexer::docgen::GitReview::new(dir.path(), "docs")
        .expect("Failed to create GitReview");

    let original_branch = review.original_branch_name().to_string();

    review.create_preview_branch().unwrap();
    review.commit_changes("docgen: preview").unwrap();

    // Approve changes
    review.approve().expect("Failed to approve");

    // Verify back on original branch
    let repo = Repository::open(dir.path()).unwrap();
    let head = repo.head().unwrap();
    assert_eq!(head.shorthand().unwrap(), original_branch);

    // Verify changes are staged
    let statuses = repo.statuses(None).unwrap();
    let staged_count = statuses
        .iter()
        .filter(|e| e.status().is_index_new() || e.status().is_index_modified())
        .count();
    assert!(staged_count > 0, "Should have staged changes");
}

// ============================================================================
// Section 8.4: Integration test for full docgen workflow (requires LLM)
// ============================================================================

/// Full docgen workflow integration test
/// Run with: `cargo test -- --ignored`
#[test]
#[ignore]
fn test_docgen_full_workflow() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");
    rt.block_on(async {
        let temp_dir = TempDir::new().expect("Failed to create temp dir");

        // Create a sample codebase
        let src_path = temp_dir.path().join("src");
        fs::create_dir_all(&src_path).unwrap();

        fs::write(
            src_path.join("lib.rs"),
            r#"//! A sample library for testing docgen
//!
//! This library provides example functionality.

pub mod config;
pub mod search;

/// Main entry point
pub fn run() {
    println!("Running...");
}
"#,
        )
        .unwrap();

        fs::write(
            src_path.join("config.rs"),
            r#"//! Configuration module

/// Configuration struct
pub struct Config {
    /// Database URL
    pub db_url: String,
}

impl Config {
    /// Create default config
    pub fn default() -> Self {
        Self { db_url: String::new() }
    }
}
"#,
        )
        .unwrap();

        // Index the codebase
        // Use loaded config to get real API keys for e2e test
        let config = indexer::config::Config::load(None).unwrap_or_default();
        let pipeline = indexer::indexer::IndexingPipeline::new(config.clone());
        pipeline
            .index(temp_dir.path(), "docgen_test", true)
            .await
            .expect("Failed to index");

        // Configure chat - keep loaded chat config if available
        let config_with_chat = if config.chat.is_some() {
            config.clone()
        } else {
            let mut cfg = config.clone();
            cfg.chat = Some(indexer::config::ChatConfig::default());
            cfg
        };

        // Create docgen engine
        let search_engine = std::sync::Arc::new(
            indexer::search::SearchEngine::new(config_with_chat.clone())
                .await
                .expect("Failed to create search engine"),
        );

        let mut engine = indexer::docgen::DocgenEngine::new(
            config_with_chat.chat.clone().unwrap(),
            search_engine,
            "docgen_test".to_string(),
            false,
            false,
            true, // dry_run for test
        )
        .expect("Failed to create engine");

        let docs_output = temp_dir.path().join("docs");
        let result = engine
            .generate(docs_output.to_str().unwrap(), None)
            .await
            .expect("Failed to generate docs");

        println!("Generated sections: {:?}", result.sections_generated);
        println!("Enhanced sections: {:?}", result.sections_enhanced);
    });
}

// ============================================================================
// Section 8.5: Test for iterative enhancement (existing docs)
// ============================================================================

#[test]
fn test_section_action_variants() {
    use indexer::docgen::SectionAction;

    assert_eq!(SectionAction::Generate, SectionAction::Generate);
    assert_eq!(SectionAction::Enhance, SectionAction::Enhance);
    assert_eq!(SectionAction::Skip, SectionAction::Skip);
    assert!(SectionAction::Generate != SectionAction::Enhance);
}

#[test]
fn test_section_type_parsing() {
    use indexer::docgen::SectionType;

    assert_eq!(SectionType::parse("overview"), SectionType::Overview);
    assert_eq!(
        SectionType::parse("getting-started"),
        SectionType::GettingStarted
    );
    assert_eq!(
        SectionType::parse("architecture"),
        SectionType::Architecture
    );
    assert_eq!(SectionType::parse("api"), SectionType::ApiReference);
    assert_eq!(SectionType::parse("examples"), SectionType::Examples);
    assert!(matches!(
        SectionType::parse("custom-section"),
        SectionType::Custom(_)
    ));
}

#[test]
fn test_section_type_filename() {
    use indexer::docgen::SectionType;

    assert_eq!(SectionType::Overview.filename(), "overview.md");
    assert_eq!(SectionType::GettingStarted.filename(), "getting-started.md");
    assert_eq!(SectionType::ApiReference.filename(), "api-reference.md");
}

#[test]
fn test_section_type_title() {
    use indexer::docgen::SectionType;

    assert_eq!(SectionType::Overview.title(), "Overview");
    assert_eq!(SectionType::GettingStarted.title(), "Getting Started");
    assert_eq!(SectionType::Architecture.title(), "Architecture");
}

#[test]
fn test_section_type_all_standard() {
    let standard = indexer::docgen::SectionType::all_standard();

    assert_eq!(standard.len(), 5);
    assert!(matches!(standard[0], indexer::docgen::SectionType::Overview));
    assert!(matches!(
        standard[1],
        indexer::docgen::SectionType::GettingStarted
    ));
}

// ============================================================================
// Section 8.6: MCP tool integration test for generate_docs
// ============================================================================

#[test]
fn test_generate_docs_tool_parameters() {
    let valid_params = json!({
        "output": "./docs",
        "index": "my-project",
        "sections": ["overview", "getting-started"],
        "force": false,
        "dry_run": true
    });

    assert!(valid_params["output"].is_string());
    assert!(valid_params["sections"].is_array());
    assert!(valid_params["force"].is_boolean());
    assert!(valid_params["dry_run"].is_boolean());

    // All parameters are optional
    let minimal_params = json!({});
    assert!(minimal_params.is_object());
}

#[test]
fn test_docgen_result_structure() {
    use indexer::docgen::{DocgenResult, EnhancedSection, GeneratedSection};

    let result = DocgenResult {
        output_path: "./docs".to_string(),
        sections_generated: vec![GeneratedSection {
            name: "Overview".to_string(),
            path: "overview.md".to_string(),
            word_count: 500,
        }],
        sections_enhanced: vec![EnhancedSection {
            name: "API".to_string(),
            path: "api.md".to_string(),
            words_added: 150,
        }],
        total_word_count: 650,
    };

    assert_eq!(result.output_path, "./docs");
    assert_eq!(result.sections_generated.len(), 1);
    assert_eq!(result.sections_enhanced.len(), 1);
    assert_eq!(result.total_word_count, 650);
}

#[test]
fn test_docgen_result_serialization() {
    use indexer::docgen::{DocgenResult, GeneratedSection};

    let result = DocgenResult {
        output_path: "./docs".to_string(),
        sections_generated: vec![GeneratedSection {
            name: "Overview".to_string(),
            path: "overview.md".to_string(),
            word_count: 500,
        }],
        sections_enhanced: vec![],
        total_word_count: 500,
    };

    let json = serde_json::to_value(&result).expect("Failed to serialize");

    assert_eq!(json["output_path"], "./docs");
    assert_eq!(json["sections_generated"][0]["name"], "Overview");
    assert_eq!(json["total_word_count"], 500);
}

/// MCP generate_docs tool integration test
/// Run with: `cargo test -- --ignored`
#[test]
#[ignore]
fn test_mcp_generate_docs_integration() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");
    rt.block_on(async {
        let temp_dir = TempDir::new().expect("Failed to create temp dir");

        // Create sample project
        let src_path = temp_dir.path().join("src");
        fs::create_dir_all(&src_path).unwrap();
        fs::write(
            src_path.join("lib.rs"),
            "//! Test library\npub fn example() {}",
        )
        .unwrap();

        // Index - use loaded config to get real API keys for e2e test
        let mut config = indexer::config::Config::load(None).unwrap_or_default();
        if config.chat.is_none() {
            config.chat = Some(indexer::config::ChatConfig::default());
        }

        let pipeline = indexer::indexer::IndexingPipeline::new(config.clone());
        pipeline
            .index(temp_dir.path(), "mcp_docgen_test", true)
            .await
            .expect("Failed to index");

        // Create search engine and docgen engine
        let search_engine = std::sync::Arc::new(
            indexer::search::SearchEngine::new(config.clone())
                .await
                .expect("Failed to create search engine"),
        );

        let mut engine = indexer::docgen::DocgenEngine::new(
            config.chat.unwrap(),
            search_engine,
            "mcp_docgen_test".to_string(),
            false,
            false,
            true, // dry_run
        )
        .expect("Failed to create engine");

        let docs_path = temp_dir.path().join("docs");
        let result = engine
            .generate(
                docs_path.to_str().unwrap(),
                Some(vec!["overview".to_string()]),
            )
            .await
            .expect("Failed to generate");

        // Verify result structure (dry_run so no files written)
        assert!(!result.sections_generated.is_empty() || !result.sections_enhanced.is_empty());
    });
}
