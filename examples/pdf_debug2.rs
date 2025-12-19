//! Debug PDF text extraction using mupdf
use mupdf::Document;

fn main() {
    let pdf_path = "/Users/rh/Documents/pdfs/three/hands-onsystemprogrammingwithgo.pdf";

    println!("Testing mupdf extraction for: {}", pdf_path);

    let bytes = std::fs::read(pdf_path).expect("Failed to read PDF");
    println!(
        "Read {} bytes ({:.1} MB)",
        bytes.len(),
        bytes.len() as f64 / 1024.0 / 1024.0
    );

    let doc = Document::from_bytes(&bytes, "").expect("Failed to open PDF");
    let page_count = doc.page_count().expect("Failed to get page count");

    println!("mupdf reports {} pages", page_count);

    // Extract text from first few pages
    for i in 0..page_count.min(5) {
        let page = doc.load_page(i).expect("Failed to load page");
        let text = page.to_text().unwrap_or_default();
        println!("\n--- Page {} ({} chars) ---", i + 1, text.len());
        let preview: String = text.chars().take(200).collect();
        println!("{}", preview);
    }
}
