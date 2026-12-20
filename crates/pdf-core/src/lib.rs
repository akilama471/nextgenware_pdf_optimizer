//! Core PDF optimization and rendering engine for **Nextgenware PDFOptimizer**.

pub mod config;
pub mod document;
pub mod error;
pub mod passes;
pub mod pipeline;
pub mod render;

pub use config::{
    ColorMode, CompressionOptions, CompressionPreset, InkTarget, OptimizationConfig,
    PageOrientation, PageSizePreset, PagesPerSheet,
};
pub use document::PdfDocument;
pub use error::PdfError;
pub use passes::color_mode::apply_color_mode_to_rgba;
pub use passes::ink_saver::apply_ink_reduction_to_rgba;
pub use passes::nup::apply_nup_to_rgba;
pub use passes::page_layout::apply_page_layout_to_rgba;
pub use pipeline::{
    OptimizationPass, OptimizationPipeline, PassStats, PipelineContext, PipelineReport,
    ProgressUpdate,
};
pub use render::{HayroRenderer, RenderedPage};
