//! Progress output for documentation generation
//!
//! Provides real-time status updates showing agent actions during
//! documentation generation with emoji-prefixed messages.

use std::io::{self, Write};

/// Events that can occur during documentation generation
#[derive(Debug, Clone)]
pub enum ProgressEvent {
    /// Analyzing codebase structure
    Analyzing { message: String },
    /// Planning documentation sections
    Planning { message: String },
    /// Searching codebase for information
    Searching { query: String },
    /// Generating a documentation section
    Generating { section: String, message: String },
    /// Enhancing existing documentation
    Enhancing { section: String, message: String },
    /// Section completed
    SectionComplete { section: String, word_count: usize },
    /// Enhancement completed
    EnhanceComplete { section: String, words_added: usize },
    /// Error occurred
    Error { message: String },
    /// Overall completion
    Complete {
        sections_generated: usize,
        sections_enhanced: usize,
    },
}

/// Progress reporter for documentation generation
pub struct DocgenProgress {
    verbose: bool,
    current_section: Option<String>,
}

impl DocgenProgress {
    pub fn new(verbose: bool) -> Self {
        Self {
            verbose,
            current_section: None,
        }
    }

    /// Report a progress event
    pub fn report(&mut self, event: ProgressEvent) {
        match event {
            ProgressEvent::Analyzing { message } => {
                println!("📚 Docgen: {}", message);
            }
            ProgressEvent::Planning { message } => {
                println!("📝 Planning: {}", message);
            }
            ProgressEvent::Searching { query } => {
                if self.verbose {
                    println!("🔍 Searching: \"{}\"", query);
                }
            }
            ProgressEvent::Generating { section, message } => {
                self.current_section = Some(section.clone());
                println!("✏️  Generating: {}", section);
                if self.verbose {
                    println!("   {}", message);
                }
            }
            ProgressEvent::Enhancing { section, message } => {
                self.current_section = Some(section.clone());
                println!("📝 Enhancing: {}", section);
                if self.verbose {
                    println!("   {}", message);
                }
            }
            ProgressEvent::SectionComplete {
                section,
                word_count,
            } => {
                println!("✅ Generated {} ({} words)", section, word_count);
                self.current_section = None;
            }
            ProgressEvent::EnhanceComplete {
                section,
                words_added,
            } => {
                println!("✅ Enhanced {} (+{} words)", section, words_added);
                self.current_section = None;
            }
            ProgressEvent::Error { message } => {
                eprintln!("❌ Error: {}", message);
            }
            ProgressEvent::Complete {
                sections_generated,
                sections_enhanced,
            } => {
                println!();
                println!("📖 Documentation generation complete!");
                println!("   Sections generated: {}", sections_generated);
                println!("   Sections enhanced: {}", sections_enhanced);
            }
        }
        let _ = io::stdout().flush();
    }

    /// Report analyzing phase
    pub fn analyzing(&mut self, modules: usize, public_items: usize) {
        self.report(ProgressEvent::Analyzing {
            message: format!(
                "Analyzing codebase structure... Found {} modules, {} public items",
                modules, public_items
            ),
        });
    }

    /// Report planning phase
    pub fn planning(&mut self, sections: &[String]) {
        self.report(ProgressEvent::Planning {
            message: format!("Planned sections: {}", sections.join(", ")),
        });
    }

    /// Report a search query
    pub fn searching(&mut self, query: &str) {
        self.report(ProgressEvent::Searching {
            query: query.to_string(),
        });
    }

    /// Report starting generation of a section
    pub fn generating(&mut self, section: &str, detail: &str) {
        self.report(ProgressEvent::Generating {
            section: section.to_string(),
            message: detail.to_string(),
        });
    }

    /// Report starting enhancement of a section
    pub fn enhancing(&mut self, section: &str, detail: &str) {
        self.report(ProgressEvent::Enhancing {
            section: section.to_string(),
            message: detail.to_string(),
        });
    }

    /// Report section generation complete
    pub fn section_complete(&mut self, section: &str, word_count: usize) {
        self.report(ProgressEvent::SectionComplete {
            section: section.to_string(),
            word_count,
        });
    }

    /// Report section enhancement complete
    pub fn enhance_complete(&mut self, section: &str, words_added: usize) {
        self.report(ProgressEvent::EnhanceComplete {
            section: section.to_string(),
            words_added,
        });
    }

    /// Report an error
    pub fn error(&mut self, message: &str) {
        self.report(ProgressEvent::Error {
            message: message.to_string(),
        });
    }

    /// Report overall completion
    pub fn complete(&mut self, sections_generated: usize, sections_enhanced: usize) {
        self.report(ProgressEvent::Complete {
            sections_generated,
            sections_enhanced,
        });
    }

    /// Log verbose detail (only shown in verbose mode)
    pub fn verbose(&self, message: &str) {
        if self.verbose {
            println!("   {}", message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_progress_creation() {
        let progress = DocgenProgress::new(false);
        assert!(!progress.verbose);
        assert!(progress.current_section.is_none());
    }

    #[test]
    fn test_verbose_mode() {
        let progress = DocgenProgress::new(true);
        assert!(progress.verbose);
    }
}
