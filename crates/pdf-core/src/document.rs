//! PDF document loading and saving abstractions.

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lopdf::Document;

use crate::error::PdfError;

/// In-memory representation of an opened PDF document.
///
/// Stores both the parsed `lopdf::Document` for structural editing and the
/// original raw bytes behind an `Arc<[u8]>` so rendering and background workers
/// can share it with zero copies.
#[derive(Clone)]
pub struct PdfDocument {
    source_path: Option<PathBuf>,
    raw_bytes: Arc<[u8]>,
    doc: Document,
}

impl PdfDocument {
    /// Loads a PDF from a file path on disk.
    ///
    /// # Errors
    /// Returns [`PdfError::Io`] if the file cannot be read, or [`PdfError::Lopdf`]
    /// if the PDF structure is invalid.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, PdfError> {
        let path_ref = path.as_ref();
        let bytes = fs::read(path_ref).map_err(|source| PdfError::Io {
            path: path_ref.to_path_buf(),
            source,
        })?;
        let raw_bytes: Arc<[u8]> = Arc::from(bytes);
        let doc = Document::load_mem(&raw_bytes)?;
        Ok(Self {
            source_path: Some(path_ref.to_path_buf()),
            raw_bytes,
            doc,
        })
    }

    /// Loads a PDF directly from an in-memory byte buffer.
    ///
    /// # Errors
    /// Returns [`PdfError::Lopdf`] if the PDF bytes cannot be parsed.
    pub fn from_bytes(bytes: impl Into<Arc<[u8]>>) -> Result<Self, PdfError> {
        let raw_bytes = bytes.into();
        let doc = Document::load_mem(&raw_bytes)?;
        Ok(Self {
            source_path: None,
            raw_bytes,
            doc,
        })
    }

    /// Returns the original file path if opened from disk.
    #[must_use]
    pub fn source_path(&self) -> Option<&Path> {
        self.source_path.as_deref()
    }

    /// Returns the original file size in bytes.
    #[must_use]
    pub fn original_size_bytes(&self) -> usize {
        self.raw_bytes.len()
    }

    /// Returns a shared handle to the raw PDF bytes.
    #[must_use]
    pub fn raw_bytes(&self) -> Arc<[u8]> {
        Arc::clone(&self.raw_bytes)
    }

    /// Returns the total number of pages in the document.
    #[must_use]
    pub fn page_count(&self) -> u32 {
        u32::try_from(self.doc.get_pages().len()).unwrap_or(u32::MAX)
    }

    /// Returns a mutable reference to the underlying `lopdf::Document`.
    pub fn inner_mut(&mut self) -> &mut Document {
        &mut self.doc
    }

    /// Returns a shared reference to the underlying `lopdf::Document`.
    #[must_use]
    pub fn inner(&self) -> &Document {
        &self.doc
    }

    /// Saves the current `lopdf::Document` to the given output path and returns
    /// the written byte count.
    ///
    /// # Errors
    /// Returns [`PdfError::Io`] or [`PdfError::Lopdf`] on write failure.
    pub fn save_to_path(&mut self, path: impl AsRef<Path>) -> Result<u64, PdfError> {
        let path_ref = path.as_ref();
        let file = File::create(path_ref).map_err(|source| PdfError::Io {
            path: path_ref.to_path_buf(),
            source,
        })?;
        let mut writer = BufWriter::new(file);
        self.doc.save_to(&mut writer).map_err(|source| PdfError::Io {
            path: path_ref.to_path_buf(),
            source,
        })?;
        let metadata = fs::metadata(path_ref).map_err(|source| PdfError::Io {
            path: path_ref.to_path_buf(),
            source,
        })?;
        Ok(metadata.len())
    }
}
