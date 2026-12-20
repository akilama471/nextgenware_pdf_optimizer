//! Error types for the `pdf-core` engine.

use std::path::PathBuf;
use thiserror::Error;

/// Errors returned by PDF loading, rendering, and optimization operations.
#[derive(Debug, Error)]
pub enum PdfError {
    /// Failed to read or write a file on disk.
    #[error("i/o error on {path}: {source}")]
    Io {
        /// File path involved in the I/O operation.
        path: PathBuf,
        /// Underlying OS I/O error.
        #[source]
        source: std::io::Error,
    },

    /// Failed to parse or save a PDF structure via `lopdf`.
    #[error("pdf structure error: {0}")]
    Lopdf(#[from] lopdf::Error),

    /// Failed to render a PDF page via `hayro`.
    #[error("pdf render error: {0}")]
    Render(String),

    /// Failed to decode or encode an embedded image.
    #[error("image processing error: {0}")]
    Image(#[from] image::ImageError),

    /// Invalid user configuration or page selection.
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    /// Operation was cancelled by the caller or user.
    #[error("operation cancelled")]
    Cancelled,
}
