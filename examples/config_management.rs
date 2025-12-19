//! Configuration management example
//!
//! This example demonstrates how to:
//! 1. Create and customize configuration
//! 2. Load configuration from TOML files
//! 3. Get and set configuration values programmatically
//! 4. Check configuration validity
//!
//! # Running this example
//!
//! ```bash
//! cargo run --example config_management
//! ```

use ctx::config::Config;

fn main() -> anyhow::Result<()> {
    println!("=== Configuration Management Example ===\n");

    // Example 1: Default configuration
    println!("1. Default configuration:");
    let config = Config::default();
    println!("  Embedding model: {}", config.embedding.model);
    println!("  Vector size: {}", config.embedding.vector_size);
    println!("  Chunk size: {}", config.indexing.chunk_size);
    println!("  Chunk overlap: {}", config.indexing.chunk_overlap);
    println!("  Qdrant URL: {}", config.qdrant.url);
    println!();

    // Example 2: Custom configuration
    println!("2. Custom configuration for local Ollama:");
    let mut custom_config = Config::default();
    custom_config.embedding.model = "nomic-embed-text".to_string();
    custom_config.embedding.api_base = Some("http://localhost:11434/v1".to_string());
    custom_config.embedding.api_key = Some("ollama".to_string());
    custom_config.embedding.vector_size = 768;
    custom_config.indexing.chunk_size = 500;
    custom_config.indexing.chunk_overlap = 100;
    custom_config.indexing.file_patterns = vec!["*.rs".to_string(), "*.py".to_string()];
    custom_config.indexing.ignore_patterns = vec!["target/".to_string(), ".git/".to_string()];

    println!("  Embedding model: {}", custom_config.embedding.model);
    println!("  API base: {:?}", custom_config.embedding.api_base);
    println!("  Vector size: {}", custom_config.embedding.vector_size);
    println!(
        "  File patterns: {:?}",
        custom_config.indexing.file_patterns
    );
    println!();

    // Example 3: Using get/set methods
    println!("3. Programmatic get/set:");
    let mut config = Config::default();

    // Get values
    println!(
        "  Getting 'embedding.model': {:?}",
        config.get("embedding.model")
    );
    println!("  Getting 'qdrant.url': {:?}", config.get("qdrant.url"));
    println!("  Getting 'unknown.key': {:?}", config.get("unknown.key"));

    // Set values
    config.set("embedding.model", "text-embedding-ada-002")?;
    config.set("indexing.chunk_size", "2000")?;

    println!(
        "  After setting 'embedding.model': {:?}",
        config.get("embedding.model")
    );
    println!(
        "  After setting 'indexing.chunk_size': {:?}",
        config.get("indexing.chunk_size")
    );
    println!();

    // Example 4: Configuration validation
    println!("4. Configuration validation:");

    // Default config without API key is not configured for OpenAI
    let unconfigured = Config::default();
    println!(
        "  Is embeddings configured (default): {}",
        unconfigured.is_embeddings_configured()
    );

    // Config with API base (local endpoint) is configured
    let mut local_config = Config::default();
    local_config.embedding.api_base = Some("http://localhost:11434/v1".to_string());
    println!(
        "  Is embeddings configured (local): {}",
        local_config.is_embeddings_configured()
    );

    // Config with API key is configured
    let mut openai_config = Config::default();
    openai_config.embedding.api_key = Some("sk-test-key".to_string());
    println!(
        "  Is embeddings configured (with key): {}",
        openai_config.is_embeddings_configured()
    );
    println!();

    // Example 5: Serialize to TOML
    println!("5. TOML serialization:");
    let toml_output = toml::to_string_pretty(&custom_config)?;
    println!("{}", toml_output);

    // Example 6: Parse from TOML
    println!("6. Parsing from TOML:");
    let toml_input = r#"
[indexing]
chunk_size = 800
chunk_overlap = 150
file_patterns = ["*.rs", "*.go"]

[embedding]
model = "text-embedding-3-large"
vector_size = 3072

[qdrant]
url = "http://qdrant.example.com:6334"
collection_prefix = "myapp"
"#;

    let parsed: Config = toml::from_str(toml_input)?;
    println!("  Parsed chunk_size: {}", parsed.indexing.chunk_size);
    println!("  Parsed model: {}", parsed.embedding.model);
    println!("  Parsed qdrant URL: {}", parsed.qdrant.url);

    println!("\n=== Example complete ===");
    Ok(())
}
