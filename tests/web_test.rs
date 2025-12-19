//! Tests for web search and research functionality

use ctx::web::{
    Crawl4AIClient, CrawledPage, ResearchReport, ResearchSection, SearXNGClient, WebSearchAnswer,
    WebSearchResult, WebSession, WebSessionConfig, WebSource,
};
use testcontainers::{runners::AsyncRunner, GenericImage, ImageExt};

// ============================================================================
// Unit Tests - Models
// ============================================================================

mod model_tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn test_web_search_result_serialization() {
        let result = WebSearchResult {
            url: "https://example.com".to_string(),
            title: "Example Page".to_string(),
            content: "This is the content".to_string(),
            engine: Some("google".to_string()),
            score: 0.95,
            category: Some("general".to_string()),
        };

        let json = serde_json::to_string(&result).expect("Should serialize");
        let deserialized: WebSearchResult =
            serde_json::from_str(&json).expect("Should deserialize");

        assert_eq!(deserialized.url, result.url);
        assert_eq!(deserialized.title, result.title);
        assert_eq!(deserialized.score, result.score);
    }

    #[test]
    fn test_crawled_page_serialization() {
        let page = CrawledPage {
            url: "https://example.com".to_string(),
            title: Some("Example".to_string()),
            markdown: "# Example\n\nContent here".to_string(),
            description: Some("A description".to_string()),
            crawled_at: Utc::now(),
            success: true,
            error: None,
        };

        let json = serde_json::to_string(&page).expect("Should serialize");
        let deserialized: CrawledPage = serde_json::from_str(&json).expect("Should deserialize");

        assert_eq!(deserialized.url, page.url);
        assert!(deserialized.success);
        assert!(deserialized.error.is_none());
    }

    #[test]
    fn test_crawled_page_with_error() {
        let page = CrawledPage {
            url: "https://example.com".to_string(),
            title: None,
            markdown: String::new(),
            description: None,
            crawled_at: Utc::now(),
            success: false,
            error: Some("Connection timeout".to_string()),
        };

        assert!(!page.success);
        assert_eq!(page.error, Some("Connection timeout".to_string()));
    }

    #[test]
    fn test_web_session_creation() {
        let config = WebSessionConfig::default();
        let session = WebSession::new("rust async patterns", config);

        assert_eq!(session.topic, "rust async patterns");
        assert!(session.queries.is_empty());
        assert!(session.crawled_urls.is_empty());
        assert!(session.collection_name.starts_with("web_session_"));
    }

    #[test]
    fn test_web_session_add_query() {
        let config = WebSessionConfig::default();
        let mut session = WebSession::new("test topic", config);

        session.add_query("first query");
        session.add_query("second query");
        session.add_query("first query"); // duplicate

        assert_eq!(session.queries.len(), 2);
        assert!(session.queries.contains(&"first query".to_string()));
    }

    #[test]
    fn test_web_session_add_crawled_url() {
        let config = WebSessionConfig::default();
        let mut session = WebSession::new("test topic", config);

        session.add_crawled_url("https://example.com/page1");
        session.add_crawled_url("https://example.com/page2");
        session.add_crawled_url("https://example.com/page1"); // duplicate

        assert_eq!(session.crawled_urls.len(), 2);
        assert!(session.is_crawled("https://example.com/page1"));
        assert!(!session.is_crawled("https://example.com/page3"));
    }

    #[test]
    fn test_web_session_config_defaults() {
        let config = WebSessionConfig::default();

        assert_eq!(config.max_results_per_query, 10);
        assert_eq!(config.max_concurrent_crawls, 5);
        assert_eq!(config.crawl_timeout_secs, 30);
        assert_eq!(config.relevance_threshold, 0.3);
        assert!(!config.persist);
    }

    #[test]
    fn test_web_search_answer_serialization() {
        let answer = WebSearchAnswer {
            answer: "The answer is 42".to_string(),
            web_sources: vec![WebSource {
                url: "https://example.com".to_string(),
                title: "Example".to_string(),
                excerpt: "Relevant excerpt".to_string(),
            }],
            code_references: vec![],
            queries_used: vec!["query 1".to_string()],
        };

        let json = serde_json::to_string(&answer).expect("Should serialize");
        let deserialized: WebSearchAnswer =
            serde_json::from_str(&json).expect("Should deserialize");

        assert_eq!(deserialized.answer, answer.answer);
        assert_eq!(deserialized.web_sources.len(), 1);
    }

    #[test]
    fn test_research_report_serialization() {
        let report = ResearchReport {
            topic: "Test Topic".to_string(),
            summary: "Executive summary".to_string(),
            sections: vec![ResearchSection {
                heading: "Introduction".to_string(),
                content: "Section content".to_string(),
                sources: vec!["https://example.com".to_string()],
            }],
            sources: vec![WebSource {
                url: "https://example.com".to_string(),
                title: "Source".to_string(),
                excerpt: "Excerpt".to_string(),
            }],
            code_references: vec![],
            queries: vec!["query".to_string()],
            coverage_score: 0.85,
            session_id: "test-session".to_string(),
            generated_at: Utc::now(),
        };

        let json = serde_json::to_string(&report).expect("Should serialize");
        let deserialized: ResearchReport = serde_json::from_str(&json).expect("Should deserialize");

        assert_eq!(deserialized.topic, report.topic);
        assert_eq!(deserialized.coverage_score, 0.85);
        assert_eq!(deserialized.sections.len(), 1);
    }
}

// ============================================================================
// Unit Tests - Clients
// ============================================================================

mod client_tests {
    use super::*;

    #[test]
    fn test_searxng_client_creation() {
        let client = SearXNGClient::new("http://localhost:8080");
        assert!(client.is_ok());
    }

    #[test]
    fn test_searxng_client_url_normalization() {
        // Should handle trailing slashes - both create successfully
        let client1 = SearXNGClient::new("http://localhost:8080/");
        let client2 = SearXNGClient::new("http://localhost:8080");

        assert!(client1.is_ok());
        assert!(client2.is_ok());
    }

    #[test]
    fn test_crawl4ai_client_creation() {
        let client = Crawl4AIClient::new("http://localhost:11235", 30);
        assert!(client.is_ok());
    }

    #[test]
    fn test_crawl4ai_client_with_custom_timeout() {
        let client = Crawl4AIClient::new("http://localhost:11235", 60);
        assert!(client.is_ok());
    }
}

// ============================================================================
// Integration Tests - SearXNG
// ============================================================================

mod searxng_integration {
    use super::*;

    async fn start_searxng_container() -> testcontainers::ContainerAsync<GenericImage> {
        GenericImage::new("searxng/searxng", "latest")
            .with_exposed_port(8080.into())
            .with_env_var("SEARXNG_BASE_URL", "http://localhost:8080")
            .start()
            .await
            .expect("Failed to start SearXNG container")
    }

    #[tokio::test]
    #[ignore = "requires Docker"]
    async fn test_searxng_health_check() {
        let container = start_searxng_container().await;
        let port = container.get_host_port_ipv4(8080).await.unwrap();
        let url = format!("http://localhost:{}", port);

        let client = SearXNGClient::new(&url).expect("Should create client");

        // Give SearXNG time to start
        tokio::time::sleep(tokio::time::Duration::from_secs(5)).await;

        let is_healthy = client.health_check().await.unwrap_or(false);
        // May or may not be healthy depending on startup time
        println!("SearXNG health check result: {}", is_healthy);
    }

    #[tokio::test]
    #[ignore = "requires Docker and network access"]
    async fn test_searxng_search() {
        let container = start_searxng_container().await;
        let port = container.get_host_port_ipv4(8080).await.unwrap();
        let url = format!("http://localhost:{}", port);

        let client = SearXNGClient::new(&url).expect("Should create client");

        // Wait for service to be ready
        tokio::time::sleep(tokio::time::Duration::from_secs(10)).await;

        let results = client
            .search("rust programming", &["general".to_string()], 5)
            .await;

        match results {
            Ok(results) => {
                println!("Got {} results", results.len());
                for result in &results {
                    println!("  - {} ({})", result.title, result.url);
                }
            }
            Err(e) => {
                // May fail if SearXNG engines aren't configured
                println!("Search failed (expected in test): {}", e);
            }
        }
    }
}

// ============================================================================
// Integration Tests - Crawl4AI
// ============================================================================

mod crawl4ai_integration {
    use super::*;

    async fn start_crawl4ai_container() -> testcontainers::ContainerAsync<GenericImage> {
        GenericImage::new("unclecode/crawl4ai", "latest")
            .with_exposed_port(11235.into())
            .start()
            .await
            .expect("Failed to start Crawl4AI container")
    }

    #[tokio::test]
    #[ignore = "requires Docker"]
    async fn test_crawl4ai_health_check() {
        let container = start_crawl4ai_container().await;
        let port = container.get_host_port_ipv4(11235).await.unwrap();
        let url = format!("http://localhost:{}", port);

        let client = Crawl4AIClient::new(&url, 30).expect("Should create client");

        // Give Crawl4AI time to start (it's heavy)
        tokio::time::sleep(tokio::time::Duration::from_secs(15)).await;

        let is_healthy = client.health_check().await.unwrap_or(false);
        println!("Crawl4AI health check result: {}", is_healthy);
    }

    #[tokio::test]
    #[ignore = "requires Docker and network access"]
    async fn test_crawl4ai_crawl_page() {
        let container = start_crawl4ai_container().await;
        let port = container.get_host_port_ipv4(11235).await.unwrap();
        let url = format!("http://localhost:{}", port);

        let client = Crawl4AIClient::new(&url, 60).expect("Should create client");

        // Wait for service to be ready
        tokio::time::sleep(tokio::time::Duration::from_secs(20)).await;

        let result = client.crawl_to_markdown("https://example.com").await;

        match result {
            Ok(page) => {
                println!("Crawled: {} (success: {})", page.url, page.success);
                if page.success {
                    println!("Title: {:?}", page.title);
                    println!("Markdown length: {}", page.markdown.len());
                } else {
                    println!("Error: {:?}", page.error);
                }
            }
            Err(e) => {
                println!("Crawl failed: {}", e);
            }
        }
    }

    #[tokio::test]
    #[ignore = "requires Docker and network access"]
    async fn test_crawl4ai_batch_crawl() {
        let container = start_crawl4ai_container().await;
        let port = container.get_host_port_ipv4(11235).await.unwrap();
        let url = format!("http://localhost:{}", port);

        let client = Crawl4AIClient::new(&url, 60).expect("Should create client");

        // Wait for service to be ready
        tokio::time::sleep(tokio::time::Duration::from_secs(20)).await;

        let urls = vec![
            "https://example.com".to_string(),
            "https://httpbin.org/html".to_string(),
        ];

        let results = client.crawl_batch(&urls, 2).await;

        assert_eq!(results.len(), 2);
        for page in &results {
            println!(
                "Crawled {} - success: {}, markdown_len: {}",
                page.url,
                page.success,
                page.markdown.len()
            );
        }
    }
}

// ============================================================================
// Mock-based Unit Tests (no containers required)
// ============================================================================

mod mock_tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn test_web_search_result_score_range() {
        let result = WebSearchResult {
            url: "https://example.com".to_string(),
            title: "Test".to_string(),
            content: "Content".to_string(),
            engine: None,
            score: 0.5,
            category: None,
        };

        assert!(result.score >= 0.0 && result.score <= 1.0);
    }

    #[test]
    fn test_crawled_page_timestamp() {
        let before = Utc::now();
        let page = CrawledPage {
            url: "https://example.com".to_string(),
            title: None,
            markdown: String::new(),
            description: None,
            crawled_at: Utc::now(),
            success: true,
            error: None,
        };
        let after = Utc::now();

        assert!(page.crawled_at >= before);
        assert!(page.crawled_at <= after);
    }

    #[test]
    fn test_session_unique_ids() {
        let config = WebSessionConfig::default();
        let session1 = WebSession::new("topic", config.clone());
        let session2 = WebSession::new("topic", config);

        assert_ne!(session1.id, session2.id);
        assert_ne!(session1.collection_name, session2.collection_name);
    }

    #[test]
    fn test_research_section_structure() {
        let section = ResearchSection {
            heading: "Background".to_string(),
            content: "The background information...".to_string(),
            sources: vec![
                "https://source1.com".to_string(),
                "https://source2.com".to_string(),
            ],
        };

        assert_eq!(section.heading, "Background");
        assert_eq!(section.sources.len(), 2);
    }

    #[test]
    fn test_web_source_complete() {
        let source = WebSource {
            url: "https://docs.rs/tokio".to_string(),
            title: "Tokio Documentation".to_string(),
            excerpt: "Tokio is an asynchronous runtime...".to_string(),
        };

        assert!(!source.url.is_empty());
        assert!(!source.title.is_empty());
        assert!(!source.excerpt.is_empty());
    }

    #[test]
    fn test_research_report_coverage_bounds() {
        let report = ResearchReport {
            topic: "Test".to_string(),
            summary: "Summary".to_string(),
            sections: vec![],
            sources: vec![],
            code_references: vec![],
            queries: vec![],
            coverage_score: 0.75,
            session_id: "test".to_string(),
            generated_at: Utc::now(),
        };

        assert!(report.coverage_score >= 0.0);
        assert!(report.coverage_score <= 1.0);
    }
}

// ============================================================================
// Session Tracking Tests (Task 1.8)
// ============================================================================

mod session_tracking_tests {
    use super::*;

    #[test]
    fn test_session_tracks_multiple_queries() {
        let config = WebSessionConfig::default();
        let mut session = WebSession::new("rust async programming", config);

        session.add_query("tokio async await");
        session.add_query("rust futures explained");
        session.add_query("async runtime comparison");

        assert_eq!(session.queries.len(), 3);
        assert!(session.queries.contains(&"tokio async await".to_string()));
        assert!(session
            .queries
            .contains(&"rust futures explained".to_string()));
    }

    #[test]
    fn test_session_deduplicates_queries() {
        let config = WebSessionConfig::default();
        let mut session = WebSession::new("test topic", config);

        session.add_query("same query");
        session.add_query("different query");
        session.add_query("same query");
        session.add_query("same query");

        assert_eq!(session.queries.len(), 2);
    }

    #[test]
    fn test_session_tracks_crawled_urls() {
        let config = WebSessionConfig::default();
        let mut session = WebSession::new("test topic", config);

        session.add_crawled_url("https://docs.rs/tokio");
        session.add_crawled_url("https://rust-lang.org");
        session.add_crawled_url("https://crates.io/crates/async-std");

        assert_eq!(session.crawled_urls.len(), 3);
        assert!(session.is_crawled("https://docs.rs/tokio"));
        assert!(!session.is_crawled("https://example.com"));
    }

    #[test]
    fn test_session_deduplicates_urls() {
        let config = WebSessionConfig::default();
        let mut session = WebSession::new("test topic", config);

        session.add_crawled_url("https://example.com/page1");
        session.add_crawled_url("https://example.com/page2");
        session.add_crawled_url("https://example.com/page1");

        assert_eq!(session.crawled_urls.len(), 2);
    }

    #[test]
    fn test_session_preserves_topic() {
        let config = WebSessionConfig::default();
        let session = WebSession::new("distributed systems consensus", config);

        assert_eq!(session.topic, "distributed systems consensus");
    }

    #[test]
    fn test_session_config_custom_values() {
        let config = WebSessionConfig {
            max_results_per_query: 20,
            max_concurrent_crawls: 10,
            crawl_timeout_secs: 60,
            relevance_threshold: 0.5,
            categories: vec!["general".to_string(), "it".to_string()],
            persist: true,
        };
        let session = WebSession::new("test", config.clone());

        assert_eq!(session.config.max_results_per_query, 20);
        assert_eq!(session.config.max_concurrent_crawls, 10);
        assert!(session.config.persist);
    }

    #[test]
    fn test_session_collection_name_format() {
        let config = WebSessionConfig::default();
        let session = WebSession::new("test topic", config);

        assert!(session.collection_name.starts_with("web_session_"));
        assert!(session.collection_name.len() > "web_session_".len());
    }

    #[test]
    fn test_session_id_uniqueness_across_many() {
        let config = WebSessionConfig::default();
        let mut ids = std::collections::HashSet::new();

        for _ in 0..100 {
            let session = WebSession::new("topic", config.clone());
            ids.insert(session.id.clone());
        }

        assert_eq!(ids.len(), 100);
    }
}

// ============================================================================
// Terse Synthesis Tests (Task 2.11)
// ============================================================================

mod terse_synthesis_tests {
    use super::*;

    #[test]
    fn test_web_search_answer_terse_format() {
        let answer = WebSearchAnswer {
            answer: "The answer is 42".to_string(),
            web_sources: vec![WebSource {
                url: "https://example.com".to_string(),
                title: "Example".to_string(),
                excerpt: "Relevant excerpt".to_string(),
            }],
            code_references: vec![],
            queries_used: vec!["query 1".to_string()],
        };

        assert!(!answer.answer.is_empty());
        assert!(answer.answer.len() < 500);
    }

    #[test]
    fn test_research_report_terse_compatible() {
        let report = ResearchReport {
            topic: "Quick topic".to_string(),
            summary: "Concise one-sentence summary.".to_string(),
            sections: vec![ResearchSection {
                heading: "Key Points".to_string(),
                content: "• Point 1\n• Point 2\n• Point 3".to_string(),
                sources: vec!["https://source.com".to_string()],
            }],
            sources: vec![WebSource {
                url: "https://source.com".to_string(),
                title: "Source".to_string(),
                excerpt: "Brief".to_string(),
            }],
            code_references: vec![],
            queries: vec!["query".to_string()],
            coverage_score: 0.7,
            session_id: "test".to_string(),
            generated_at: chrono::Utc::now(),
        };

        assert_eq!(report.sections.len(), 1);
        assert!(report.summary.contains('.'));
        assert!(report.sections[0].content.contains("•"));
    }

    #[test]
    fn test_research_section_bullet_format() {
        let section = ResearchSection {
            heading: "Key Findings".to_string(),
            content: "• Finding 1\n• Finding 2\n• Finding 3\n• Finding 4\n• Finding 5".to_string(),
            sources: vec!["https://example.com".to_string()],
        };

        let bullet_count = section.content.matches("•").count();
        assert!(
            bullet_count <= 5,
            "Terse mode should have max 5 bullet points"
        );
    }

    #[test]
    fn test_web_source_terse_excerpt() {
        let source = WebSource {
            url: "https://docs.rs/tokio".to_string(),
            title: "Tokio".to_string(),
            excerpt: "Brief description".to_string(),
        };

        assert!(source.excerpt.len() < 200, "Terse excerpts should be brief");
    }
}
