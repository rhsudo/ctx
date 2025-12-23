//! Benchmarks for search functionality
//!
//! Run with: cargo bench --bench search_bench
//!
//! These benchmarks measure the performance of search operations
//! to track regressions and ensure performance targets are met.

use criterion::{black_box, criterion_group, criterion_main, Criterion, BenchmarkId, Throughput};
use std::time::Duration;

/// Benchmark configuration
const SAMPLE_SIZE: usize = 20;
const MEASUREMENT_TIME_SECS: u64 = 5;
const WARM_UP_SECS: u64 = 1;

/// Benchmark search engine creation
fn bench_search_setup(c: &mut Criterion) {
    let mut group = c.benchmark_group("search_setup");
    group.sample_size(SAMPLE_SIZE);
    group.measurement_time(Duration::from_secs(MEASUREMENT_TIME_SECS));
    group.warm_up_time(Duration::from_secs(WARM_UP_SECS));

    // Benchmark configuration loading
    group.bench_function("load_config", |b| {
        b.iter(|| {
            // Placeholder - replace with actual config loading
            let config = std::collections::HashMap::<String, String>::new();
            black_box(config)
        })
    });

    group.finish();
}

/// Benchmark search query parsing
fn bench_query_parsing(c: &mut Criterion) {
    let mut group = c.benchmark_group("query_parsing");
    group.sample_size(SAMPLE_SIZE * 2);

    let queries = vec![
        ("simple", "find auth"),
        ("medium", "authentication login function implementation"),
        ("complex", "async fn handle_request(ctx: &Context, params: SearchParams) -> Result<Response, Error>"),
        ("with_filters", "lang:rust type:function authenticate"),
    ];

    for (name, query) in queries {
        group.throughput(Throughput::Elements(1));
        group.bench_with_input(BenchmarkId::new("parse", name), query, |b, query| {
            b.iter(|| {
                // Placeholder - replace with actual query parsing
                let tokens: Vec<&str> = query.split_whitespace().collect();
                black_box(tokens)
            })
        });
    }

    group.finish();
}

/// Benchmark embedding generation (mock)
fn bench_embedding_generation(c: &mut Criterion) {
    let mut group = c.benchmark_group("embedding_generation");
    group.sample_size(SAMPLE_SIZE);
    group.measurement_time(Duration::from_secs(MEASUREMENT_TIME_SECS * 2));

    let text_sizes = vec![
        ("small_100", 100),
        ("medium_500", 500),
        ("large_2000", 2000),
        ("xlarge_4000", 4000),
    ];

    for (name, size) in text_sizes {
        let text = "a".repeat(size);
        group.throughput(Throughput::Bytes(size as u64));
        group.bench_with_input(BenchmarkId::new("generate", name), &text, |b, text| {
            b.iter(|| {
                // Placeholder - simulates embedding generation overhead
                // Replace with actual embedding call when available
                let mut hash: u64 = 0;
                for byte in text.as_bytes() {
                    hash = hash.wrapping_mul(31).wrapping_add(*byte as u64);
                }
                black_box(hash)
            })
        });
    }

    group.finish();
}

/// Benchmark result ranking/sorting
fn bench_result_ranking(c: &mut Criterion) {
    let mut group = c.benchmark_group("result_ranking");
    group.sample_size(SAMPLE_SIZE);

    let result_counts = vec![10, 50, 100, 500, 1000];

    for count in result_counts {
        // Create mock results
        let results: Vec<(String, f64)> = (0..count)
            .map(|i| (format!("file_{}.rs", i), rand::random::<f64>()))
            .collect();

        group.throughput(Throughput::Elements(count as u64));
        group.bench_with_input(
            BenchmarkId::new("sort_by_score", count),
            &results,
            |b, results| {
                b.iter(|| {
                    let mut sorted = results.clone();
                    sorted.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
                    black_box(sorted)
                })
            },
        );
    }

    group.finish();
}

/// Benchmark RRF (Reciprocal Rank Fusion) merging
fn bench_rrf_merge(c: &mut Criterion) {
    let mut group = c.benchmark_group("rrf_merge");
    group.sample_size(SAMPLE_SIZE);

    let sizes = vec![
        ("small", 10, 10),
        ("medium", 50, 50),
        ("large", 100, 100),
    ];

    for (name, semantic_count, lexical_count) in sizes {
        let semantic: Vec<(String, f64)> = (0..semantic_count)
            .map(|i| (format!("file_{}.rs", i), 1.0 - (i as f64 / semantic_count as f64)))
            .collect();

        let lexical: Vec<(String, f64)> = (0..lexical_count)
            .map(|i| {
                (
                    format!("file_{}.rs", i * 2), // Overlap half
                    1.0 - (i as f64 / lexical_count as f64),
                )
            })
            .collect();

        group.bench_with_input(
            BenchmarkId::new("merge", name),
            &(semantic.clone(), lexical.clone()),
            |b, (semantic, lexical)| {
                b.iter(|| {
                    // Simple RRF implementation
                    let k = 60.0;
                    let mut scores: std::collections::HashMap<String, f64> =
                        std::collections::HashMap::new();

                    for (i, (file, _)) in semantic.iter().enumerate() {
                        *scores.entry(file.clone()).or_default() += 1.0 / (k + i as f64 + 1.0);
                    }

                    for (i, (file, _)) in lexical.iter().enumerate() {
                        *scores.entry(file.clone()).or_default() += 1.0 / (k + i as f64 + 1.0);
                    }

                    let mut merged: Vec<_> = scores.into_iter().collect();
                    merged.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
                    black_box(merged)
                })
            },
        );
    }

    group.finish();
}

/// Benchmark file path matching/filtering
fn bench_file_matching(c: &mut Criterion) {
    let mut group = c.benchmark_group("file_matching");
    group.sample_size(SAMPLE_SIZE);

    let patterns = vec![
        ("exact", "src/main.rs"),
        ("wildcard", "*.rs"),
        ("glob", "src/**/*.rs"),
        ("complex", "src/**/test_*.rs"),
    ];

    let files: Vec<String> = (0..1000)
        .map(|i| format!("src/module{}/file_{}.rs", i / 10, i))
        .collect();

    for (name, pattern) in patterns {
        group.bench_with_input(BenchmarkId::new("match", name), &files, |b, files| {
            b.iter(|| {
                // Simple pattern matching (placeholder for actual glob matching)
                let matched: Vec<_> = files
                    .iter()
                    .filter(|f| {
                        if pattern.contains("*") {
                            f.ends_with(".rs")
                        } else {
                            f.contains(pattern)
                        }
                    })
                    .collect();
                black_box(matched)
            })
        });
    }

    group.finish();
}

criterion_group!(
    benches,
    bench_search_setup,
    bench_query_parsing,
    bench_embedding_generation,
    bench_result_ranking,
    bench_rrf_merge,
    bench_file_matching,
);

criterion_main!(benches);
