//! Non-blocking background worker for PDF loading, thumbnail rendering, and optimization.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use pdf_core::{
    ColorMode, CompressionPreset, HayroRenderer, InkTarget, OptimizationConfig,
    OptimizationPipeline, PageOrientation, PageSizePreset, PagesPerSheet, PdfDocument,
    RenderedPage, apply_color_mode_to_rgba, apply_ink_reduction_to_rgba, apply_nup_to_rgba,
    apply_page_layout_to_rgba,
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
        page_size: PageSizePreset,
        page_orientation: PageOrientation,
    },
    /// Render a before/after preview for a single page (or N-up sheet).
    RenderPreview {
        doc_id: u64,
        page_num: u32,
        sheet_pages: Vec<u32>,
        page_size: PageSizePreset,
        page_orientation: PageOrientation,
        pages_per_sheet: PagesPerSheet,
        color_mode: ColorMode,
        ink_percent: u8,
        ink_target: InkTarget,
    },
    /// Run the optimization pipeline and save to `output_path`.
    OptimizeAndSave {
        doc_id: u64,
        output_path: PathBuf,
        config: OptimizationConfig,
        cancel_flag: Arc<AtomicBool>,
    },
    /// Run the optimization pipeline to a temp file and send to the OS printer.
    OptimizeAndPrint {
        doc_id: u64,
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
    /// Before/after preview rendered (`before` is `None` when unchanged for the same page).
    PreviewReady {
        doc_id: u64,
        page_num: u32,
        before: Option<RenderedPage>,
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
    /// Print job was dispatched to the OS.
    PrintLaunched { doc_id: u64, message: String },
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
    let mut cached_preview_base: Option<(u64, u32, RenderedPage)> = None;
    let mut last_sent_before: Option<(u64, u32)> = None;
    let mut cached_thumbs: HashMap<(u64, u32), RenderedPage> = HashMap::new();
    let mut pending: VecDeque<WorkerCommand> = VecDeque::new();

    let emit = |evt: WorkerEvent| {
        let _ = evt_tx.send(evt);
        egui_ctx.request_repaint();
    };

    loop {
        if pending.is_empty() {
            let Ok(first) = cmd_rx.recv() else {
                break;
            };
            pending.push_back(first);
        }

        // Drain any queued commands and coalesce redundant RenderPreview requests
        // so slider drags never build up a laggy backlog.
        while let Ok(next) = cmd_rx.try_recv() {
            if matches!(next, WorkerCommand::RenderPreview { .. }) {
                pending.retain(|c| !matches!(c, WorkerCommand::RenderPreview { .. }));
            }
            pending.push_back(next);
        }

        let Some(cmd) = pending.pop_front() else {
            continue;
        };

        match cmd {
            WorkerCommand::OpenFile { doc_id, path } => {
                cached_preview_base = None;
                last_sent_before = None;
                cached_thumbs.clear();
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
                page_size,
                page_orientation,
            } => {
                let Some(loaded) = state.as_ref().filter(|s| s.doc_id == doc_id) else {
                    continue;
                };
                let base = if let Some(cached) = cached_thumbs.get(&(doc_id, page_num)) {
                    cached.clone()
                } else if let Some(renderer) = &loaded.renderer
                    && let Ok(rendered) = renderer.render_page_fit(page_num, max_edge_px)
                {
                    cached_thumbs.insert((doc_id, page_num), rendered.clone());
                    rendered
                } else {
                    continue;
                };
                let rendered = apply_page_layout_to_rgba(&base, page_size, page_orientation);
                emit(WorkerEvent::ThumbnailReady {
                    doc_id,
                    page_num,
                    rendered,
                });
            }
            WorkerCommand::RenderPreview {
                doc_id,
                page_num,
                sheet_pages,
                page_size,
                page_orientation,
                pages_per_sheet,
                color_mode,
                ink_percent,
                ink_target,
            } => {
                let Some(loaded) = state.as_ref().filter(|s| s.doc_id == doc_id) else {
                    continue;
                };
                let before = if let Some((c_doc, c_page, ref base)) = cached_preview_base
                    && c_doc == doc_id
                    && c_page == page_num
                {
                    base.clone()
                } else if let Some(renderer) = &loaded.renderer
                    && let Ok(rendered) = renderer.render_page_fit(page_num, 1400)
                {
                    cached_preview_base = Some((doc_id, page_num, rendered.clone()));
                    rendered
                } else {
                    continue;
                };

                let after = if ink_percent > 0 && ink_target == InkTarget::ImagesOnly {
                    render_exact_preview_sheet(
                        &loaded.doc,
                        &sheet_pages,
                        page_size,
                        page_orientation,
                        pages_per_sheet,
                        color_mode,
                        ink_percent,
                        ink_target,
                    )
                    .unwrap_or_else(|| {
                        let mut fallback =
                            apply_page_layout_to_rgba(&before, page_size, page_orientation);
                        apply_color_mode_to_rgba(&mut fallback.rgba, color_mode);
                        fallback
                    })
                } else {
                    let mut out = if pages_per_sheet == PagesPerSheet::One {
                        apply_page_layout_to_rgba(&before, page_size, page_orientation)
                    } else {
                        let mut laid_out: Vec<RenderedPage> = Vec::with_capacity(sheet_pages.len());
                        let target_edge = if pages_per_sheet == PagesPerSheet::Two {
                            1000
                        } else {
                            800
                        };
                        for &p in &sheet_pages {
                            if p == page_num {
                                laid_out.push(apply_page_layout_to_rgba(
                                    &before,
                                    page_size,
                                    page_orientation,
                                ));
                            } else if let Some(renderer) = &loaded.renderer
                                && let Ok(r) = renderer.render_page_fit(p, target_edge)
                            {
                                laid_out.push(apply_page_layout_to_rgba(
                                    &r,
                                    page_size,
                                    page_orientation,
                                ));
                            }
                        }
                        let (sw, sh) = laid_out
                            .first()
                            .map_or((before.width, before.height), |p| (p.width, p.height));
                        apply_nup_to_rgba(&laid_out, pages_per_sheet, sw, sh)
                    };
                    apply_color_mode_to_rgba(&mut out.rgba, color_mode);
                    apply_ink_reduction_to_rgba(&mut out.rgba, ink_percent);
                    out
                };

                let before_payload = if last_sent_before == Some((doc_id, page_num)) {
                    None
                } else {
                    last_sent_before = Some((doc_id, page_num));
                    Some(before)
                };

                emit(WorkerEvent::PreviewReady {
                    doc_id,
                    page_num,
                    before: before_payload,
                    after,
                });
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
            WorkerCommand::OptimizeAndPrint {
                doc_id,
                config,
                cancel_flag,
            } => {
                let Some(loaded) = state.as_ref().filter(|s| s.doc_id == doc_id) else {
                    continue;
                };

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
                    Ok(_) => {
                        let temp_path = std::env::temp_dir()
                            .join(format!("nextgenware_pdf_optimizer_print_{doc_id}.pdf"));
                        match work_doc.save_to_path(&temp_path) {
                            Ok(_) => match print_pdf_file(&temp_path) {
                                Ok(message) => emit(WorkerEvent::PrintLaunched { doc_id, message }),
                                Err(error) => emit(WorkerEvent::OptimizeFailed { doc_id, error }),
                            },
                            Err(err) => emit(WorkerEvent::OptimizeFailed {
                                doc_id,
                                error: err.to_string(),
                            }),
                        }
                    }
                    Err(err) => emit(WorkerEvent::OptimizeFailed {
                        doc_id,
                        error: err.to_string(),
                    }),
                }
            }
        }
    }
}

fn print_pdf_file(path: &std::path::Path) -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        let escaped = path.to_string_lossy().replace('\'', "''");
        let print_status = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &format!("Start-Process -FilePath '{escaped}' -Verb Print"),
            ])
            .status();

        if let Ok(status) = print_status
            && status.success()
        {
            return Ok("Sent optimized PDF to default printer.".to_owned());
        }

        // Fallback if no Print shell verb is registered (e.g. Edge as default PDF viewer)
        let open_status = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &format!("Start-Process -FilePath '{escaped}'"),
            ])
            .status()
            .map_err(|e| format!("failed to launch PDF viewer for printing: {e}"))?;

        if open_status.success() {
            Ok("Opened optimized PDF in default viewer (press Ctrl+P to print).".to_owned())
        } else {
            Err("could not launch printer or default PDF viewer".to_owned())
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let status = std::process::Command::new("lp")
            .arg(path)
            .status()
            .map_err(|e| format!("failed to invoke lp: {e}"))?;
        if status.success() {
            Ok("Sent optimized PDF to default printer.".to_owned())
        } else {
            Err("lp exited with an error".to_owned())
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_exact_preview_sheet(
    doc: &PdfDocument,
    sheet_pages: &[u32],
    page_size: PageSizePreset,
    page_orientation: PageOrientation,
    pages_per_sheet: PagesPerSheet,
    color_mode: ColorMode,
    ink_percent: u8,
    ink_target: InkTarget,
) -> Option<RenderedPage> {
    if sheet_pages.is_empty() {
        return None;
    }
    let mut work_doc = doc.clone();
    let config = OptimizationConfig {
        page_order: Some(sheet_pages.to_vec()),
        page_size,
        page_orientation,
        pages_per_sheet,
        color_mode,
        black_ink_reduction_percent: ink_percent,
        ink_target,
        print_safe_rasterize: false,
        compression: CompressionPreset::None,
        ..Default::default()
    };
    let cancel = Arc::new(AtomicBool::new(false));
    OptimizationPipeline::standard()
        .run(work_doc.inner_mut(), &config, &cancel, |_| {})
        .ok()?;
    let mut buf = Vec::new();
    work_doc.inner_mut().save_to(&mut buf).ok()?;
    let renderer = HayroRenderer::new(Arc::from(buf)).ok()?;
    renderer.render_page_fit(1, 1400).ok()
}
