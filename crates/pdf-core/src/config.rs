//! Configuration types for PDF optimization passes.

/// Target page size preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PageSizePreset {
    /// Preserve each page's original dimensions.
    #[default]
    Original,
    /// ISO A4 (210 × 297 mm / 595.28 × 841.89 pt).
    A4,
    /// US Letter (8.5 × 11 in / 612 × 792 pt).
    Letter,
    /// US Legal (8.5 × 14 in / 612 × 1008 pt).
    Legal,
    /// ISO A3 (297 × 420 mm / 841.89 × 1190.55 pt).
    A3,
    /// ISO A5 (148 × 210 mm / 419.53 × 595.28 pt).
    A5,
}

impl PageSizePreset {
    /// Returns portrait `(width_pt, height_pt)` in PDF points (1/72 inch),
    /// or `None` for [`Self::Original`].
    #[must_use]
    pub const fn portrait_points(self) -> Option<(f64, f64)> {
        match self {
            Self::Original => None,
            Self::A4 => Some((595.28, 841.89)),
            Self::Letter => Some((612.0, 792.0)),
            Self::Legal => Some((612.0, 1008.0)),
            Self::A3 => Some((841.89, 1190.55)),
            Self::A5 => Some((419.53, 595.28)),
        }
    }
}

/// Target page orientation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PageOrientation {
    /// Preserve each page's original orientation.
    #[default]
    Original,
    /// Force Portrait (`height >= width`).
    Portrait,
    /// Force Landscape (`width >= height`).
    Landscape,
}

/// Number of source pages arranged onto a single output sheet (N-up imposition).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PagesPerSheet {
    /// Normal 1 page per sheet.
    #[default]
    One,
    /// Arrange 2 pages per sheet.
    Two,
    /// Arrange 4 pages per sheet (2x2 grid).
    Four,
}

impl PagesPerSheet {
    /// Returns the numeric count of pages per sheet.
    #[must_use]
    pub const fn count(self) -> usize {
        match self {
            Self::One => 1,
            Self::Two => 2,
            Self::Four => 4,
        }
    }
}

/// Target elements for black ink reduction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InkTarget {
    /// Reduce ink on both vector text/graphics and embedded raster images.
    #[default]
    All,
    /// Reduce ink only on embedded raster images, keeping vector text crisp.
    ImagesOnly,
}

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
    /// Target page size preset.
    pub page_size: PageSizePreset,
    /// Target page orientation.
    pub page_orientation: PageOrientation,
    /// Number of pages arranged per output sheet (1, 2, or 4).
    pub pages_per_sheet: PagesPerSheet,
    /// Color conversion mode.
    pub color_mode: ColorMode,
    /// Black ink reduction percentage (`0..=70`). `0` disables ink reduction.
    pub black_ink_reduction_percent: u8,
    /// Which elements black ink reduction targets.
    pub ink_target: InkTarget,
    /// Render pages through the composited raster pipeline (like a browser print
    /// driver) before saving when Color Mode or Ink Saver is active.
    pub print_safe_rasterize: bool,
    /// Target DPI for `print_safe_rasterize` (default `200`).
    pub rasterize_dpi: u16,
    /// Compression preset.
    pub compression: CompressionPreset,
}

impl Default for OptimizationConfig {
    fn default() -> Self {
        Self {
            page_order: None,
            page_size: PageSizePreset::Original,
            page_orientation: PageOrientation::Original,
            pages_per_sheet: PagesPerSheet::One,
            color_mode: ColorMode::Original,
            black_ink_reduction_percent: 0,
            ink_target: InkTarget::All,
            print_safe_rasterize: true,
            rasterize_dpi: 200,
            compression: CompressionPreset::Starter,
        }
    }
}
