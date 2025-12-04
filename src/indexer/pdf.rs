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

    /// Extract text from PDF bytes
    pub fn extract_text_from_bytes(&self, bytes: &[u8], source_path: &Path) -> Result<Vec<PdfPageChunk>> {
        let text = pdf_extract::extract_text_from_mem(bytes)
            .map_err(|e| anyhow::anyhow!("Failed to extract PDF text: {}", e))?;

        // pdf-extract returns the full document text with form feed characters between pages
        let pages: Vec<&str> = text.split('\x0c').collect();
        let total_pages = pages.len() as u32;

        let file_hash = if self.config.capture_images {
            Some(self.compute_file_hash(bytes))
        } else {
            None
        };

        // Render images if capture_images is enabled
        #[cfg(feature = "pdf-images")]
        if self.config.capture_images {
            if let Some(ref hash) = file_hash {
                if let Err(e) = self.render_pages_to_images(bytes, source_path, hash, total_pages) {
                    tracing::warn!("Failed to render PDF images for {}: {}", source_path.display(), e);
                }
            }
        }

        #[cfg(not(feature = "pdf-images"))]
        if self.config.capture_images {
            tracing::warn!(
                "PDF image capture requested but the 'pdf-images' feature is not enabled. \
                 Rebuild with --features pdf-images to enable this feature."
            );
        }

        let mut chunks = Vec::new();
        for (idx, page_text) in pages.iter().enumerate() {
            let page_number = (idx + 1) as u32;
            let content = page_text.trim().to_string();

            // Skip empty pages
            if content.is_empty() {
                continue;
            }

            let image_path = if self.config.capture_images {
                file_hash.as_ref().map(|hash| {
                    self.get_image_path(source_path, hash, page_number)
                })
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
            "Extracted {} pages from PDF: {}",
            chunks.len(),
            source_path.display()
        );

        Ok(chunks)
    }

    /// Render PDF pages to images using hayro (pure Rust PDF rasterizer)
    #[cfg(feature = "pdf-images")]
    fn render_pages_to_images(
        &self,
        bytes: &[u8],
        source_path: &Path,
        file_hash: &str,
        total_pages: u32,
    ) -> Result<()> {
        use hayro::{Pdf, InterpreterSettings, RenderSettings, render};
        use image::{ImageBuffer, Rgba};
        use std::sync::Arc;

        // hayro requires Arc-wrapped data
        let data: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(bytes.to_vec());
        let document = Pdf::new(data)
            .map_err(|e| anyhow::anyhow!("Failed to load PDF with hayro: {:?}", e))?;

        // Calculate scale factor from DPI (72 DPI is the PDF standard)
        let scale = self.config.image_dpi as f32 / 72.0;

        let interpreter_settings = InterpreterSettings::default();
        let render_settings = RenderSettings {
            x_scale: scale,
            y_scale: scale,
            ..Default::default()
        };

        let pages = document.pages();
        for page_index in 0..total_pages {
            let image_path = self.get_image_path(source_path, file_hash, page_index + 1);
            let path = std::path::Path::new(&image_path);

            // Create directory if it doesn't exist
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }

            // Get the page and render it
            let page = pages.get(page_index as usize)
                .ok_or_else(|| anyhow::anyhow!("Page {} not found", page_index + 1))?;

            let pixmap = render(&page, &interpreter_settings, &render_settings);

            // Convert hayro pixmap to image::DynamicImage
            let width = pixmap.width() as u32;
            let height = pixmap.height() as u32;
            let data = pixmap.take_u8();

            // hayro returns premultiplied RGBA8 data
            let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
                ImageBuffer::from_raw(width, height, data)
                    .ok_or_else(|| anyhow::anyhow!("Failed to create image buffer"))?;

            img.save(&image_path)
                .map_err(|e| anyhow::anyhow!("Failed to save image {}: {}", image_path, e))?;

            tracing::debug!("Rendered page {} to {}", page_index + 1, image_path);
        }

        tracing::info!(
            "Rendered {} pages from {} to images",
            total_pages,
            source_path.display()
        );

        Ok(())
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
        let base_dir = self.config.image_dir.as_deref().unwrap_or("~/.indexer/pdf_images");
        let base_dir = shellexpand::tilde(base_dir);
        format!(
            "{}/{}/{}/{}.png",
            base_dir,
            self.config.index_name,
            file_hash,
            page_number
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
        #[cfg(feature = "pdf-images")]
        { true }
        #[cfg(not(feature = "pdf-images"))]
        { false }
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
        #[cfg(feature = "pdf-images")]
        assert!(available);
        #[cfg(not(feature = "pdf-images"))]
        assert!(!available);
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
