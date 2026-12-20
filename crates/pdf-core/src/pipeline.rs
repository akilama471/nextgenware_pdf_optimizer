//! Extensible optimization pipeline and pass traits.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use lopdf::Document;

use crate::config::OptimizationConfig;
use crate::error::PdfError;

/// Progress update emitted during an optimization run.
#[derive(Debug, Clone)]
pub struct ProgressUpdate {
    /// Human-readable name of the active pass.
    pub pass_name: &'static str,
    /// Overall pipeline progress in `0.0..=1.0`.
    pub progress: f32,
}

/// Statistics produced by a single [`OptimizationPass`].
#[derive(Debug, Clone, Default)]
pub struct PassStats {
    /// Number of pages affected or processed.
    pub pages_processed: u32,
    /// Number of embedded objects/images modified or pruned.
    pub objects_modified: u32,
    /// Short summary note for diagnostics.
    pub note: String,
}

/// Shared execution context passed to each [`OptimizationPass`].
pub struct PipelineContext<'a> {
    cancel_flag: Arc<AtomicBool>,
    on_progress: &'a mut dyn FnMut(f32),
}

impl<'a> PipelineContext<'a> {
    /// Checks whether cancellation has been requested.
    ///
    /// # Errors
    /// Returns [`PdfError::Cancelled`] if the cancel flag is set.
    pub fn check_cancelled(&self) -> Result<(), PdfError> {
        if self.cancel_flag.load(Ordering::Relaxed) {
            return Err(PdfError::Cancelled);
        }
        Ok(())
    }

    /// Reports intra-pass progress in `0.0..=1.0`.
    pub fn report_pass_progress(&mut self, fraction: f32) {
        (self.on_progress)(fraction.clamp(0.0, 1.0));
    }
}

/// A single modular PDF optimization stage.
///
/// Future features (watermarking, rotation, metadata scrubbing, form flattening)
/// implement this trait and plug directly into [`OptimizationPipeline`].
pub trait OptimizationPass: Send + Sync {
    /// Display name of the pass.
    fn name(&self) -> &'static str;

    /// Returns `true` if this pass should run for the given configuration.
    fn is_enabled(&self, config: &OptimizationConfig) -> bool;

    /// Applies the optimization pass in-place on the `lopdf::Document`.
    ///
    /// # Errors
    /// Returns [`PdfError`] if the pass fails or is cancelled.
    fn apply(
        &self,
        doc: &mut Document,
        config: &OptimizationConfig,
        ctx: &mut PipelineContext<'_>,
    ) -> Result<PassStats, PdfError>;
}

/// Summary report returned after executing an [`OptimizationPipeline`].
#[derive(Debug, Clone, Default)]
pub struct PipelineReport {
    /// Per-pass execution stats `(pass_name, stats)`.
    pub pass_stats: Vec<(&'static str, PassStats)>,
}

/// Composable sequence of [`OptimizationPass`] stages.
pub struct OptimizationPipeline {
    passes: Vec<Box<dyn OptimizationPass>>,
}

impl Default for OptimizationPipeline {
    fn default() -> Self {
        Self::standard()
    }
}

impl OptimizationPipeline {
    /// Creates an empty pipeline with no passes.
    #[must_use]
    pub fn empty() -> Self {
        Self { passes: Vec::new() }
    }

    /// Creates the standard Nextgenware PDFOptimizer pipeline with all starter passes.
    #[must_use]
    pub fn standard() -> Self {
        use crate::passes::{
            ColorTransformPass, CompositedRenderPass, CompressionPass, InkReductionPass, NUpPass,
            PageLayoutPass, PageSelectionPass,
        };

        let mut pipeline = Self::empty();
        pipeline.add_pass(PageSelectionPass);
        pipeline.add_pass(PageLayoutPass);
        pipeline.add_pass(NUpPass);
        pipeline.add_pass(CompositedRenderPass);
        pipeline.add_pass(ColorTransformPass);
        pipeline.add_pass(InkReductionPass);
        pipeline.add_pass(CompressionPass);
        pipeline
    }

    /// Appends a pass to the end of the pipeline.
    pub fn add_pass(&mut self, pass: impl OptimizationPass + 'static) {
        self.passes.push(Box::new(pass));
    }

    /// Executes all enabled passes in order on `doc`.
    ///
    /// # Errors
    /// Returns [`PdfError::Cancelled`] if cancelled, or the first pass error encountered.
    pub fn run(
        &self,
        doc: &mut Document,
        config: &OptimizationConfig,
        cancel_flag: &Arc<AtomicBool>,
        mut on_progress: impl FnMut(ProgressUpdate),
    ) -> Result<PipelineReport, PdfError> {
        let enabled: Vec<&dyn OptimizationPass> = self
            .passes
            .iter()
            .map(AsRef::as_ref)
            .filter(|p| p.is_enabled(config))
            .collect();

        let total = enabled.len();
        if total == 0 {
            on_progress(ProgressUpdate {
                pass_name: "Complete",
                progress: 1.0,
            });
            return Ok(PipelineReport::default());
        }

        let mut report = PipelineReport {
            pass_stats: Vec::with_capacity(total),
        };

        for (idx, pass) in enabled.into_iter().enumerate() {
            if cancel_flag.load(Ordering::Relaxed) {
                return Err(PdfError::Cancelled);
            }

            let pass_name = pass.name();
            let base = idx as f32 / total as f32;
            let span = 1.0 / total as f32;

            on_progress(ProgressUpdate {
                pass_name,
                progress: base,
            });

            let mut pass_progress_cb = |frac: f32| {
                on_progress(ProgressUpdate {
                    pass_name,
                    progress: base + frac * span,
                });
            };

            let mut ctx = PipelineContext {
                cancel_flag: Arc::clone(cancel_flag),
                on_progress: &mut pass_progress_cb,
            };

            let stats = pass.apply(doc, config, &mut ctx)?;
            report.pass_stats.push((pass_name, stats));
        }

        on_progress(ProgressUpdate {
            pass_name: "Complete",
            progress: 1.0,
        });

        Ok(report)
    }
}
