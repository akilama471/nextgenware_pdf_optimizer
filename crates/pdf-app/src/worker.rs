//! Non-blocking background worker for PDF loading, thumbnail rendering, and optimization.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use pdf_core::{
    ColorMode, HayroRenderer, OptimizationConfig, OptimizationPipeline, PdfDocument, RenderedPage,
    apply_color_mode_to_rgba, apply_ink_reduction_to_rgba,
};

/// Commands sent from the UI thread to the background worker.
pub enum WorkerCommand {
    /// Load a PDF from disk.
    OpenFile { doc_id: u64, path: PathBuf },
    /// Render a single page thumbnail.
    RenderThumbnail {
        doc_id: u64,
        page_num: u32,
        max_edge_px: u32,
    },
    /// Render a before/after preview for a single page.
    RenderPreview {
        doc_id: u64,
        page_num: u32,
        color_mode: ColorMode,
        ink_percent: u8,
    },
    /// Run the optimization pipeline and save to `output_path`.
    OptimizeAndSave {
        doc_id: u64,
        output_path: PathBuf,
        config: OptimizationConfig,
        cancel_flag: Arc<AtomicBool>,
    },
}

/// Events sent from the background worker back to the UI thread.
pub enum WorkerEvent {
    /// PDF loaded successfully.
    FileLoaded {
        doc_id: u64,
        path: PathBuf,
        page_count: u32,
        original_bytes: usize,
    },
    /// PDF loading failed.
    LoadFailed(String),
    /// Page thumbnail rendered.
    ThumbnailReady {
        doc_id: u64,
        page_num: u32,
        rendered: RenderedPage,
    },
    /// Before/after preview rendered.
    PreviewReady {
        doc_id: u64,
        page_num: u32,
        before: RenderedPage,
        after: RenderedPage,
    },
    /// Optimization pipeline progress update.
    OptimizeProgress {
        doc_id: u64,
        pass_name: &'static str,
        progress: f32,
    },
    /// Optimization finished and saved.
    OptimizeFinished {
        doc_id: u64,
        output_path: PathBuf,
        output_bytes: u64,
    },
    /// Optimization failed or was cancelled.
    OptimizeFailed { doc_id: u64, error: String },
}

/// Handle to the background worker thread.
pub struct WorkerHandle {
    cmd_tx: Sender<WorkerCommand>,
    evt_rx: Receiver<WorkerEvent>,
}

impl WorkerHandle {
    /// Spawns the background worker thread and returns its handle.
    #[must_use]
    pub fn spawn(egui_ctx: egui::Context) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCommand>();
        let (evt_tx, evt_rx) = mpsc::channel::<WorkerEvent>();

        thread::Builder::new()
            .name("pdf-worker".to_owned())
            .spawn(move || worker_loop(cmd_rx, evt_tx, egui_ctx))
            .expect("failed to spawn pdf worker thread");

        Self { cmd_tx, evt_rx }
    }

    /// Enqueues a command for the background worker.
    pub fn send(&self, cmd: WorkerCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    /// Polls all pending events without blocking.
    pub fn try_recv(&self) -> Option<WorkerEvent> {
        self.evt_rx.try_recv().ok()
    }
}

struct LoadedState {
    doc_id: u64,
    doc: PdfDocument,
    renderer: Option<HayroRenderer>,
}

fn worker_loop(
    cmd_rx: Receiver<WorkerCommand>,
    evt_tx: Sender<WorkerEvent>,
    egui_ctx: egui::Context,
) {
    let mut state: Option<LoadedState> = None;

    let emit = |evt: WorkerEvent| {
        let _ = evt_tx.send(evt);
        egui_ctx.request_repaint();
    };

    while let Ok(cmd) = cmd_rx.recv() {
        match cmd {
            WorkerCommand::OpenFile { doc_id, path } => {
                match PdfDocument::open(&path) {
                    Ok(doc) => {
                        let page_count = doc.page_count();
                        let original_bytes = doc.original_size_bytes();
                        let renderer = HayroRenderer::new(doc.raw_bytes()).ok();
                        state = Some(LoadedState {
                            doc_id,
                            doc,
                            renderer,
                        });
                        emit(WorkerEvent::FileLoaded {
                            doc_id,
                            path,
                            page_count,
                            original_bytes,
                        });
                    }
                    Err(err) => {
                        emit(WorkerEvent::LoadFailed(err.to_string()));
                    }
                }
            }
            WorkerCommand::RenderThumbnail {
                doc_id,
                page_num,
                max_edge_px,
            } => {
                let Some(loaded) = state.as_ref().filter(|s| s.doc_id == doc_id) else {
                    continue;
                };
                if let Some(renderer) = &loaded.renderer
                    && let Ok(rendered) = renderer.render_page_fit(page_num, max_edge_px)
                {
                    emit(WorkerEvent::ThumbnailReady {
                        doc_id,
                        page_num,
                        rendered,
                    });
                }
            }
            WorkerCommand::RenderPreview {
                doc_id,
                page_num,
                color_mode,
                ink_percent,
            } => {
                let Some(loaded) = state.as_ref().filter(|s| s.doc_id == doc_id) else {
                    continue;
                };
                if let Some(renderer) = &loaded.renderer
                    && let Ok(before) = renderer.render_page_fit(page_num, 680)
                {
                    let mut after = before.clone();
                    apply_color_mode_to_rgba(&mut after.rgba, color_mode);
                    apply_ink_reduction_to_rgba(&mut after.rgba, ink_percent);
                    emit(WorkerEvent::PreviewReady {
                        doc_id,
                        page_num,
                        before,
                        after,
                    });
                }
            }
            WorkerCommand::OptimizeAndSave {
                doc_id,
                output_path,
                config,
                cancel_flag,
            } => {
                let Some(loaded) = state.as_ref().filter(|s| s.doc_id == doc_id) else {
                    continue;
                };

                // Clone the parsed document for non-destructive export so the user
                // can continue editing or export again with different settings.
                let mut work_doc = loaded.doc.clone();
                let pipeline = OptimizationPipeline::standard();
                let result = pipeline.run(work_doc.inner_mut(), &config, &cancel_flag, |upd| {
                    emit(WorkerEvent::OptimizeProgress {
                        doc_id,
                        pass_name: upd.pass_name,
                        progress: upd.progress,
                    });
                });

                match result {
                    Ok(_) => match work_doc.save_to_path(&output_path) {
                        Ok(output_bytes) => emit(WorkerEvent::OptimizeFinished {
                            doc_id,
                            output_path,
                            output_bytes,
                        }),
                        Err(err) => emit(WorkerEvent::OptimizeFailed {
                            doc_id,
                            error: err.to_string(),
                        }),
                    },
                    Err(err) => emit(WorkerEvent::OptimizeFailed {
                        doc_id,
                        error: err.to_string(),
                    }),
                }
            }
        }
    }
}
