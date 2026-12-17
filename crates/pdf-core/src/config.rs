//! Configuration types for PDF optimization passes.

/// Target color conversion mode for PDF pages and embedded images.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorMode {
    /// Preserve original document colors.
    #[default]
    Original,
    /// Convert colors to 8-bit grayscale using ITU-R BT.601 luminance.
    Grayscale,
    /// Convert colors to 1-bit black & white using a luminance threshold.
    BlackAndWhite {
        /// Luminance threshold (`0..=255`). Pixels darker than this become black.
        threshold: u8,
        /// Apply Floyd-Steinberg dithering to raster images for smoother gradients.
        dither: bool,
    },
}

/// Compression preset controlling structural cleanup and image recompression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CompressionPreset {
    /// No compression pass.
    None,
    /// Lossless structural optimization only (prune unused objects, dedup & flate streams).
    Lossless,
    /// Starter balanced preset: lossless cleanup + downsample >150 DPI, JPEG quality 80.
    #[default]
    Starter,
    /// High compression: lossless cleanup + downsample >120 DPI, JPEG quality 65.
    High,
    /// Custom compression parameters.
    Custom(CompressionOptions),
}

/// Fine-grained compression parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompressionOptions {
    /// Prune orphaned/unused PDF objects and renumber object IDs.
    pub prune_unused_objects: bool,
    /// Re-compress content and object streams with Flate (level 9).
    pub recompress_streams: bool,
    /// Strip document metadata (`/Info`, `/Metadata`) and embedded page thumbnails.
    pub strip_metadata: bool,
    /// Target maximum DPI for embedded raster images (`None` disables downsampling).
    pub max_image_dpi: Option<u16>,
    /// JPEG quality (`1..=100`) when re-encoding color/grayscale raster images.
    pub jpeg_quality: u8,
}

impl Default for CompressionOptions {
    fn default() -> Self {
        Self {
            prune_unused_objects: true,
            recompress_streams: true,
            strip_metadata: false,
            max_image_dpi: Some(150),
            jpeg_quality: 80,
        }
    }
}

impl CompressionPreset {
    /// Resolves a preset into concrete [`CompressionOptions`], or `None` if disabled.
    #[must_use]
    pub fn resolve(self) -> Option<CompressionOptions> {
        match self {
            Self::None => None,
            Self::Lossless => Some(CompressionOptions {
                prune_unused_objects: true,
                recompress_streams: true,
                strip_metadata: false,
                max_image_dpi: None,
                jpeg_quality: 90,
            }),
            Self::Starter => Some(CompressionOptions::default()),
            Self::High => Some(CompressionOptions {
                prune_unused_objects: true,
                recompress_streams: true,
                strip_metadata: true,
                max_image_dpi: Some(120),
                jpeg_quality: 65,
            }),
            Self::Custom(opts) => Some(opts),
        }
    }
}

/// Complete configuration for an [`crate::pipeline::OptimizationPipeline`] run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptimizationConfig {
    /// Ordered list of 1-based source page numbers to keep.
    /// When `None`, all pages are kept in their original order.
    pub page_order: Option<Vec<u32>>,
    /// Color conversion mode.
    pub color_mode: ColorMode,
    /// Black ink reduction percentage (`0..=70`). `0` disables ink reduction.
    pub black_ink_reduction_percent: u8,
    /// Compression preset.
    pub compression: CompressionPreset,
}

impl Default for OptimizationConfig {
    fn default() -> Self {
        Self {
            page_order: None,
            color_mode: ColorMode::Original,
            black_ink_reduction_percent: 0,
            compression: CompressionPreset::Starter,
        }
    }
}
