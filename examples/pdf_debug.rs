//! Debug PDF text extraction
use ctx::indexer::pdf::{PdfExtractionConfig, PdfExtractor};
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let pdf_path = args
        .get(1)
        .map(|s| s.as_str())
        .unwrap_or("/Users/rh/Documents/pdfs/three/hands-onsystemprogrammingwithgo.pdf");

    println!("Testing PDF extraction for: {}", pdf_path);

    let bytes = std::fs::read(pdf_path).expect("Failed to read PDF");
    println!(
        "Read {} bytes ({:.1} MB)",
        bytes.len(),
        bytes.len() as f64 / 1024.0 / 1024.0
    );

    // Use pdf-extract directly first
    let text = pdf_extract::extract_text_from_mem(&bytes).expect("Failed to extract text");

    println!("\n=== Raw pdf-extract output ===");
    println!("Total characters: {}", text.len());

    // Check for form feed characters
    let form_feeds = text.matches('\x0c').count();
    println!("Form feed chars (0x0C): {}", form_feeds);

    // Split by form feed
    let pages: Vec<&str> = text.split('\x0c').collect();
    println!("Pages after split: {}", pages.len());

    // Show non-empty pages
    let non_empty: Vec<_> = pages.iter().filter(|p| !p.trim().is_empty()).collect();
    println!("Non-empty pages: {}", non_empty.len());

    println!("\n=== Using PdfExtractor ===");
    let config = PdfExtractionConfig {
        capture_images: false,
        image_dpi: 150,
        image_dir: None,
        index_name: "test".to_string(),
    };
    let extractor = PdfExtractor::new(config);

    match extractor.extract_text(Path::new(pdf_path)) {
        Ok(chunks) => {
            println!("Extracted {} chunks (pages)", chunks.len());
            for (i, chunk) in chunks.iter().enumerate().take(5) {
                println!(
                    "\n--- Chunk {} (page {}, {} chars) ---",
                    i + 1,
                    chunk.page_number,
                    chunk.content.len()
                );
                let preview: String = chunk.content.chars().take(150).collect();
                println!("{}", preview);
            }
        }
        Err(e) => {
            eprintln!("Error: {}", e);
        }
    }
}
