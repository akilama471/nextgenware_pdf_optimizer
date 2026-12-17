//! Modular UI views for Nextgenware PDFOptimizer.

pub mod page_grid;
pub mod preview;
pub mod sidebar;
pub mod status_bar;
pub mod top_bar;

/// Formats a byte count into a human-readable string (KB / MB).
#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}
