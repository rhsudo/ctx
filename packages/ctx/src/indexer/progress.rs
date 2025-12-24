//! Progress reporting for indexing operations.
//!
//! Provides chunk-level progress tracking with throughput display and ETA calculation.

use indicatif::{MultiProgress, ProgressBar, ProgressStyle};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

/// Configuration for progress display.
#[derive(Debug, Clone)]
pub struct ProgressConfig {
    /// Whether to suppress progress output (quiet mode).
    pub quiet: bool,
    /// Update interval for progress display (in chunks).
    pub update_interval: u64,
}

impl Default for ProgressConfig {
    fn default() -> Self {
        Self {
            quiet: false,
            update_interval: 10,
        }
    }
}

/// Shared state for tracking indexing progress across pipeline stages.
#[derive(Clone)]
pub struct IndexingProgress {
    inner: Arc<IndexingProgressInner>,
}

struct IndexingProgressInner {
    /// Multi-progress container for displaying multiple bars.
    #[allow(dead_code)] // Kept for future multi-bar expansion
    multi: MultiProgress,
    /// File-level progress bar.
    file_bar: ProgressBar,
    /// Chunk-level progress bar.
    chunk_bar: ProgressBar,
    /// Phase indicator bar (spinner).
    phase_bar: ProgressBar,
    /// Current chunk count.
    chunks_processed: AtomicU64,
    /// Last update time for throughput calculation.
    start_time: Instant,
    /// Last chunk count at throughput calculation.
    last_throughput_chunks: AtomicU64,
    /// Last throughput calculation time.
    last_throughput_time: AtomicU64, // milliseconds since start
    /// Whether quiet mode is enabled.
    quiet: AtomicBool,
    /// Update interval in chunks.
    update_interval: u64,
}

impl IndexingProgress {
    /// Create a new progress tracker.
    ///
    /// # Arguments
    /// * `total_files` - Total number of files to process.
    /// * `config` - Progress display configuration.
    pub fn new(total_files: u64, config: ProgressConfig) -> Self {
        let multi = MultiProgress::new();

        // Phase indicator (spinner at top)
        let phase_bar = multi.add(ProgressBar::new_spinner());
        phase_bar.set_style(
            ProgressStyle::default_spinner()
                .template("{spinner:.green} {msg}")
                .expect("Invalid progress bar template"),
        );
        phase_bar.enable_steady_tick(std::time::Duration::from_millis(100));

        // File progress bar
        let file_bar = multi.add(ProgressBar::new(total_files));
        file_bar.set_style(
            ProgressStyle::default_bar()
                .template(
                    "{prefix:.bold} [{bar:30.cyan/blue}] {pos}/{len} files ({percent}%) {msg}",
                )
                .expect("Invalid progress bar template")
                .progress_chars("=> "),
        );
        file_bar.set_prefix("Files");

        // Chunk progress bar (indeterminate total, shows count and throughput)
        let chunk_bar = multi.add(ProgressBar::new_spinner());
        chunk_bar.set_style(
            ProgressStyle::default_spinner()
                .template("{prefix:.bold} {pos} chunks ({msg})")
                .expect("Invalid progress bar template"),
        );
        chunk_bar.set_prefix("Chunks");
        chunk_bar.set_message("0.0 chunks/sec");

        // Hide bars in quiet mode
        if config.quiet {
            phase_bar.set_draw_target(indicatif::ProgressDrawTarget::hidden());
            file_bar.set_draw_target(indicatif::ProgressDrawTarget::hidden());
            chunk_bar.set_draw_target(indicatif::ProgressDrawTarget::hidden());
        }

        Self {
            inner: Arc::new(IndexingProgressInner {
                multi,
                file_bar,
                chunk_bar,
                phase_bar,
                chunks_processed: AtomicU64::new(0),
                start_time: Instant::now(),
                last_throughput_chunks: AtomicU64::new(0),
                last_throughput_time: AtomicU64::new(0),
                quiet: AtomicBool::new(config.quiet),
                update_interval: config.update_interval,
            }),
        }
    }

    /// Create a new progress tracker with default configuration.
    pub fn with_defaults(total_files: u64) -> Self {
        Self::new(total_files, ProgressConfig::default())
    }

    /// Set the current processing phase.
    pub fn set_phase(&self, phase: &str) {
        if !self.inner.quiet.load(Ordering::Relaxed) {
            self.inner.phase_bar.set_message(phase.to_string());
        }
    }

    /// Increment file progress by one.
    pub fn inc_file(&self) {
        self.inner.file_bar.inc(1);
    }

    /// Increment file progress by a specific amount.
    pub fn inc_files(&self, count: u64) {
        self.inner.file_bar.inc(count);
    }

    /// Increment chunk count and update throughput display.
    /// Returns the new total chunk count.
    pub fn inc_chunk(&self) -> u64 {
        let count = self.inner.chunks_processed.fetch_add(1, Ordering::Relaxed) + 1;

        // Update display at intervals
        if count.is_multiple_of(self.inner.update_interval) {
            self.update_chunk_display(count);
        }

        count
    }

    /// Increment chunk count by a batch amount.
    pub fn inc_chunks(&self, batch_size: u64) -> u64 {
        let count = self
            .inner
            .chunks_processed
            .fetch_add(batch_size, Ordering::Relaxed)
            + batch_size;

        // Update display at intervals
        if count.is_multiple_of(self.inner.update_interval) {
            self.update_chunk_display(count);
        }

        count
    }

    /// Get the current chunk count.
    pub fn chunks(&self) -> u64 {
        self.inner.chunks_processed.load(Ordering::Relaxed)
    }

    /// Update the chunk progress display with throughput.
    fn update_chunk_display(&self, count: u64) {
        if self.inner.quiet.load(Ordering::Relaxed) {
            return;
        }

        let elapsed_ms = self.inner.start_time.elapsed().as_millis() as u64;

        // Calculate throughput (chunks/sec) using rolling window
        let last_time = self.inner.last_throughput_time.load(Ordering::Relaxed);
        let last_chunks = self.inner.last_throughput_chunks.load(Ordering::Relaxed);

        // Update every 500ms minimum
        if elapsed_ms - last_time >= 500 {
            let time_delta = (elapsed_ms - last_time) as f64 / 1000.0;
            let chunk_delta = count - last_chunks;

            let throughput = if time_delta > 0.0 {
                chunk_delta as f64 / time_delta
            } else {
                0.0
            };

            // Store current values for next calculation
            self.inner
                .last_throughput_time
                .store(elapsed_ms, Ordering::Relaxed);
            self.inner
                .last_throughput_chunks
                .store(count, Ordering::Relaxed);

            // Update display
            self.inner.chunk_bar.set_position(count);
            self.inner
                .chunk_bar
                .set_message(format!("{:.1} chunks/sec", throughput));
        } else {
            // Just update position without recalculating throughput
            self.inner.chunk_bar.set_position(count);
        }
    }

    /// Mark file processing as complete with a message.
    pub fn finish_files(&self, message: &str) {
        self.inner.file_bar.finish_with_message(message.to_string());
    }

    /// Mark all progress as complete.
    pub fn finish(&self, message: &str) {
        self.inner.phase_bar.finish_with_message(message.to_string());
        self.inner.file_bar.finish_and_clear();

        let final_count = self.inner.chunks_processed.load(Ordering::Relaxed);
        let elapsed = self.inner.start_time.elapsed().as_secs_f64();
        let avg_throughput = if elapsed > 0.0 {
            final_count as f64 / elapsed
        } else {
            0.0
        };

        self.inner.chunk_bar.finish_with_message(format!(
            "avg {:.1} chunks/sec",
            avg_throughput
        ));
    }

    /// Finish with an error state.
    pub fn finish_with_error(&self, message: &str) {
        self.inner.phase_bar.abandon_with_message(message.to_string());
        self.inner.file_bar.abandon();
        self.inner.chunk_bar.abandon();
    }

    /// Check if quiet mode is enabled.
    pub fn is_quiet(&self) -> bool {
        self.inner.quiet.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_progress_creation() {
        let progress = IndexingProgress::with_defaults(10);
        assert_eq!(progress.chunks(), 0);
    }

    #[test]
    fn test_chunk_increment() {
        let progress = IndexingProgress::new(
            10,
            ProgressConfig {
                quiet: true, // Quiet mode for testing
                update_interval: 1,
            },
        );

        assert_eq!(progress.inc_chunk(), 1);
        assert_eq!(progress.inc_chunk(), 2);
        assert_eq!(progress.chunks(), 2);
    }

    #[test]
    fn test_batch_increment() {
        let progress = IndexingProgress::new(
            10,
            ProgressConfig {
                quiet: true,
                update_interval: 1,
            },
        );

        assert_eq!(progress.inc_chunks(5), 5);
        assert_eq!(progress.inc_chunks(3), 8);
        assert_eq!(progress.chunks(), 8);
    }

    #[test]
    fn test_quiet_mode() {
        let progress = IndexingProgress::new(
            10,
            ProgressConfig {
                quiet: true,
                update_interval: 10,
            },
        );

        assert!(progress.is_quiet());
    }
}
