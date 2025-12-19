use anyhow::Result;
use sha2::{Digest, Sha256};
use std::path::Path;

/// Metadata for an extracted PDF page
#[derive(Debug, Clone)]
pub struct PdfPageChunk {
    /// The text content of the page
    pub content: String,
    /// 1-based page number
    pub page_number: u32,
    /// Total number of pages in the document
    pub total_pages: u32,
    /// Optional path to rendered page image
    pub image_path: Option<String>,
}

/// Configuration for PDF extraction
#[derive(Debug, Clone)]
pub struct PdfExtractionConfig {
    /// Whether to capture page images
    pub capture_images: bool,
    /// DPI for rendered images (default: 150)
    pub image_dpi: u32,
    /// Directory to store images
    pub image_dir: Option<String>,
    /// Index name for organizing images
    pub index_name: String,
}

impl Default for PdfExtractionConfig {
    fn default() -> Self {
        Self {
            capture_images: false,
            image_dpi: 150,
            image_dir: None,
            index_name: "default".to_string(),
        }
    }
}

/// PDF text extractor using pdf-extract crate
pub struct PdfExtractor {
    config: PdfExtractionConfig,
}

impl PdfExtractor {
    pub fn new(config: PdfExtractionConfig) -> Self {
        Self { config }
    }

    /// Create a new extractor with default configuration
    pub fn with_defaults(index_name: &str) -> Self {
        Self::new(PdfExtractionConfig {
            index_name: index_name.to_string(),
            ..Default::default()
        })
    }

    /// Extract text from a PDF file, returning one chunk per page
    pub fn extract_text(&self, pdf_path: &Path) -> Result<Vec<PdfPageChunk>> {
        let bytes = std::fs::read(pdf_path)?;
        self.extract_text_from_bytes(&bytes, pdf_path)
    }

    /// Extract text from PDF bytes using mupdf for proper page-by-page extraction
    pub fn extract_text_from_bytes(
        &self,
        bytes: &[u8],
        source_path: &Path,
    ) -> Result<Vec<PdfPageChunk>> {
        use mupdf::Document;

        // Load PDF document using mupdf
        let document = Document::from_bytes(bytes, "")
            .map_err(|e| anyhow::anyhow!("Failed to open PDF: {}", e))?;

        let page_count = document
            .page_count()
            .map_err(|e| anyhow::anyhow!("Failed to get page count: {}", e))?;

        let total_pages = page_count as u32;

        tracing::debug!("PDF {} has {} pages", source_path.display(), total_pages);

        let file_hash = if self.config.capture_images {
            Some(self.compute_file_hash(bytes))
        } else {
            None
        };

        // Render images if capture_images is enabled, get count of pages actually rendered
        let pages_with_images = if self.config.capture_images {
            if let Some(ref hash) = file_hash {
                match self.render_pages_to_images(bytes, source_path, hash, total_pages) {
                    Ok(rendered) => rendered,
                    Err(e) => {
                        tracing::warn!(
                            "Failed to render PDF images for {}: {}",
                            source_path.display(),
                            e
                        );
                        0
                    }
                }
            } else {
                0
            }
        } else {
            0
        };

        let mut chunks = Vec::new();

        // Extract text from each page using mupdf
        for page_idx in 0..page_count {
            let page_number = (page_idx + 1) as u32;

            let page = match document.load_page(page_idx) {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(
                        "Failed to load page {} from {}: {}",
                        page_number,
                        source_path.display(),
                        e
                    );
                    continue;
                }
            };

            let content = page.to_text().unwrap_or_default().trim().to_string();

            // Skip empty pages
            if content.is_empty() {
                continue;
            }

            // Only set image_path if the image was actually rendered (within the limit)
            let image_path = if self.config.capture_images && page_number <= pages_with_images {
                file_hash
                    .as_ref()
                    .map(|hash| self.get_image_path(source_path, hash, page_number))
            } else {
                None
            };

            chunks.push(PdfPageChunk {
                content,
                page_number,
                total_pages,
                image_path,
            });
        }

        tracing::debug!(
            "Extracted {} non-empty pages from PDF: {}",
            chunks.len(),
            source_path.display()
        );

        Ok(chunks)
    }

    /// Render PDF pages to images using mupdf (battle-tested C library with Rust bindings)
    /// Returns the number of pages that were rendered (for setting image_path on chunks)
    fn render_pages_to_images(
        &self,
        bytes: &[u8],
        source_path: &Path,
        file_hash: &str,
        total_pages: u32,
    ) -> Result<u32> {
        use mupdf::{Colorspace, Document, Matrix};

        // Safety check: skip very large PDFs to avoid OOM
        const MAX_PDF_SIZE_MB: usize = 100;
        const MAX_PAGES_TO_RENDER: u32 = 200;

        let pdf_size_mb = bytes.len() / (1024 * 1024);
        if pdf_size_mb > MAX_PDF_SIZE_MB {
            tracing::warn!(
                "Skipping image rendering for {} - PDF too large ({} MB > {} MB limit)",
                source_path.display(),
                pdf_size_mb,
                MAX_PDF_SIZE_MB
            );
            return Ok(0);
        }

        let pages_to_render = total_pages.min(MAX_PAGES_TO_RENDER);
        if total_pages > MAX_PAGES_TO_RENDER {
            tracing::warn!(
                "PDF {} has {} pages, only rendering first {} to avoid memory issues",
                source_path.display(),
                total_pages,
                MAX_PAGES_TO_RENDER
            );
        }

        tracing::info!(
            "Rendering {} pages from {} ({} MB) to images at {} DPI",
            pages_to_render,
            source_path.display(),
            pdf_size_mb,
            self.config.image_dpi
        );

        // Load PDF document from bytes
        let document = Document::from_bytes(bytes, "")?;

        // Calculate scale factor from DPI (72 DPI is the PDF standard)
        let scale = self.config.image_dpi as f32 / 72.0;
        let transform = Matrix::new_scale(scale, scale);

        // Get RGB colorspace for rendering
        let colorspace = Colorspace::device_rgb();

        for page_index in 0..pages_to_render as i32 {
            let image_path = self.get_image_path(source_path, file_hash, (page_index + 1) as u32);
            let path = std::path::Path::new(&image_path);

            // Skip if image already exists
            if path.exists() {
                tracing::debug!("Skipping page {} - image already exists", page_index + 1);
                continue;
            }

            // Create directory if it doesn't exist
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }

            // Get the page and render it to a pixmap
            let page = document.load_page(page_index)?;

            tracing::debug!("Rendering page {} of {}", page_index + 1, pages_to_render);

            // Render page to pixmap with alpha channel
            let pixmap = page.to_pixmap(&transform, &colorspace, true, true)?;

            // Save as PNG
            pixmap.save_as(&image_path, mupdf::ImageFormat::PNG)?;

            tracing::debug!("Rendered page {} to {}", page_index + 1, image_path);
        }

        tracing::info!(
            "Rendered {} pages from {} to images",
            pages_to_render,
            source_path.display()
        );

        Ok(pages_to_render)
    }

    /// Compute SHA256 hash of file content for unique identification
    fn compute_file_hash(&self, bytes: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        let result = hasher.finalize();
        hex::encode(&result[..8]) // Use first 8 bytes for shorter hash
    }

    /// Get the path where a page image would be stored
    fn get_image_path(&self, _source_path: &Path, file_hash: &str, page_number: u32) -> String {
        let base_dir = self
            .config
            .image_dir
            .as_deref()
            .unwrap_or("~/.ctx/pdf_images");
        let base_dir = shellexpand::tilde(base_dir);
        format!(
            "{}/{}/{}/{}.png",
            base_dir, self.config.index_name, file_hash, page_number
        )
    }

    /// Check if a file is a PDF based on extension
    pub fn is_pdf(path: &Path) -> bool {
        path.extension()
            .map(|ext| ext.eq_ignore_ascii_case("pdf"))
            .unwrap_or(false)
    }

    /// Check if PDF image rendering is available
    pub fn image_rendering_available() -> bool {
        true
    }
}

/// Hex encoding helper (to avoid external dependency)
mod hex {
    pub fn encode(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{:02x}", b)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_pdf() {
        assert!(PdfExtractor::is_pdf(Path::new("document.pdf")));
        assert!(PdfExtractor::is_pdf(Path::new("document.PDF")));
        assert!(PdfExtractor::is_pdf(Path::new("/path/to/document.pdf")));
        assert!(!PdfExtractor::is_pdf(Path::new("document.txt")));
        assert!(!PdfExtractor::is_pdf(Path::new("document.rs")));
    }

    #[test]
    fn test_pdf_extraction_config_default() {
        let config = PdfExtractionConfig::default();
        assert!(!config.capture_images);
        assert_eq!(config.image_dpi, 150);
        assert!(config.image_dir.is_none());
    }

    #[test]
    fn test_compute_file_hash() {
        let extractor = PdfExtractor::with_defaults("test");
        let hash1 = extractor.compute_file_hash(b"test content");
        let hash2 = extractor.compute_file_hash(b"test content");
        let hash3 = extractor.compute_file_hash(b"different content");

        assert_eq!(hash1, hash2);
        assert_ne!(hash1, hash3);
        assert_eq!(hash1.len(), 16); // 8 bytes = 16 hex chars
    }

    #[test]
    fn test_get_image_path() {
        let config = PdfExtractionConfig {
            capture_images: true,
            image_dpi: 150,
            image_dir: Some("/tmp/pdf_images".to_string()),
            index_name: "myindex".to_string(),
        };
        let extractor = PdfExtractor::new(config);

        let path = extractor.get_image_path(Path::new("/docs/manual.pdf"), "abc123", 5);
        assert_eq!(path, "/tmp/pdf_images/myindex/abc123/5.png");
    }

    #[test]
    fn test_get_image_path_default_dir() {
        let config = PdfExtractionConfig {
            capture_images: true,
            image_dpi: 150,
            image_dir: None,
            index_name: "testindex".to_string(),
        };
        let extractor = PdfExtractor::new(config);

        let path = extractor.get_image_path(Path::new("/docs/doc.pdf"), "hash123", 1);
        assert!(path.contains("testindex"));
        assert!(path.contains("hash123"));
        assert!(path.ends_with("/1.png"));
    }

    #[test]
    fn test_pdf_page_chunk_structure() {
        let chunk = PdfPageChunk {
            content: "Page content here".to_string(),
            page_number: 3,
            total_pages: 10,
            image_path: Some("/tmp/images/hash/3.png".to_string()),
        };

        assert_eq!(chunk.page_number, 3);
        assert_eq!(chunk.total_pages, 10);
        assert!(chunk.image_path.is_some());
    }

    #[test]
    fn test_pdf_extraction_config_with_capture() {
        let config = PdfExtractionConfig {
            capture_images: true,
            image_dpi: 300,
            image_dir: Some("/custom/path".to_string()),
            index_name: "custom_index".to_string(),
        };

        assert!(config.capture_images);
        assert_eq!(config.image_dpi, 300);
        assert_eq!(config.image_dir, Some("/custom/path".to_string()));
        assert_eq!(config.index_name, "custom_index");
    }

    #[test]
    fn test_with_defaults_sets_index_name() {
        let extractor = PdfExtractor::with_defaults("my_project");
        let path = extractor.get_image_path(Path::new("/doc.pdf"), "hash", 1);
        assert!(path.contains("my_project"));
    }

    #[test]
    fn test_image_rendering_available() {
        let available = PdfExtractor::image_rendering_available();
        assert!(available);
    }

    #[test]
    fn test_file_hash_deterministic() {
        let extractor = PdfExtractor::with_defaults("test");
        let content = b"The quick brown fox jumps over the lazy dog";

        let mut hashes = Vec::new();
        for _ in 0..10 {
            hashes.push(extractor.compute_file_hash(content));
        }

        assert!(hashes.iter().all(|h| h == &hashes[0]));
    }

    #[test]
    fn test_image_path_different_pages() {
        let config = PdfExtractionConfig {
            capture_images: true,
            image_dpi: 150,
            image_dir: Some("/images".to_string()),
            index_name: "idx".to_string(),
        };
        let extractor = PdfExtractor::new(config);

        let path1 = extractor.get_image_path(Path::new("doc.pdf"), "hash", 1);
        let path2 = extractor.get_image_path(Path::new("doc.pdf"), "hash", 2);
        let path3 = extractor.get_image_path(Path::new("doc.pdf"), "hash", 3);

        assert_ne!(path1, path2);
        assert_ne!(path2, path3);
        assert!(path1.ends_with("/1.png"));
        assert!(path2.ends_with("/2.png"));
        assert!(path3.ends_with("/3.png"));
    }

    #[test]
    fn test_image_path_different_hashes() {
        let config = PdfExtractionConfig {
            capture_images: true,
            image_dpi: 150,
            image_dir: Some("/images".to_string()),
            index_name: "idx".to_string(),
        };
        let extractor = PdfExtractor::new(config);

        let path1 = extractor.get_image_path(Path::new("doc.pdf"), "hash1", 1);
        let path2 = extractor.get_image_path(Path::new("doc.pdf"), "hash2", 1);

        assert_ne!(path1, path2);
        assert!(path1.contains("hash1"));
        assert!(path2.contains("hash2"));
    }
}
