//! Main application state and `eframe::App` implementation.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use egui::{CentralPanel, ColorImage, TextureHandle, TextureOptions};
use pdf_core::{
    ColorMode, CompressionOptions, InkTarget, OptimizationConfig, PageOrientation, PageSizePreset,
    PagesPerSheet, RenderedPage,
};

use crate::theme::{ThemePalette, apply_theme};
use crate::ui::{page_grid, preview, sidebar, status_bar, top_bar};
use crate::worker::{WorkerCommand, WorkerEvent, WorkerHandle};

/// UI representation of a single page in the current PDF.
#[derive(Debug, Clone)]
pub struct PageItem {
    /// 1-based page number in the original opened PDF.
    pub orig_page_num: u32,
    /// Whether the page is currently checked/selected for batch actions.
    pub selected: bool,
    /// Whether the user has marked this page for removal.
    pub removed: bool,
}

/// Compression preset selector for the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionPresetChoice {
    None,
    Lossless,
    Starter,
    High,
    Custom,
}

/// View mode for the large center preview stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewViewMode {
    Optimized,
    SideBySide,
    Original,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PreviewKey {
    doc_id: u64,
    page_num: u32,
    page_size: PageSizePreset,
    page_orientation: PageOrientation,
    pages_per_sheet: PagesPerSheet,
    color_mode: ColorMode,
    ink_percent: u8,
    ink_target: InkTarget,
}

/// Loaded Before/After preview textures.
pub struct PreviewState {
    pub before_tex: TextureHandle,
    pub after_tex: TextureHandle,
}

/// Root state for **Nextgenware PDFOptimizer**.
pub struct PdfOptimizerApp {
    worker: WorkerHandle,
    next_doc_id: u64,
    active_doc_id: Option<u64>,
    source_path: Option<PathBuf>,
    original_bytes: usize,
    total_pages: u32,

    pub pages: Vec<PageItem>,
    pub thumbnails: HashMap<u32, TextureHandle>,
    requested_thumbs: HashSet<u32>,
    pub dragged_page_idx: Option<usize>,

    pub dark_mode: bool,
    pub page_size: PageSizePreset,
    pub page_orientation: PageOrientation,
    pub pages_per_sheet: PagesPerSheet,
    pub color_mode: ColorMode,
    pub bw_threshold: u8,
    pub bw_dither: bool,
    pub black_ink_reduction_percent: u8,
    pub ink_target: InkTarget,
    pub print_safe_rasterize: bool,
    pub rasterize_dpi: u16,
    pub compression_choice: CompressionPresetChoice,
    pub custom_compression: CompressionOptions,

    pub active_preview_page: Option<u32>,
    pub preview_view_mode: PreviewViewMode,
    pub preview_zoom: f32,
    pub preview_state: Option<PreviewState>,
    last_preview_key: Option<PreviewKey>,
    last_thumb_layout: (PageSizePreset, PageOrientation),

    optimize_cancel: Option<Arc<AtomicBool>>,
    optimize_progress: Option<(&'static str, f32)>,
    last_output_bytes: Option<u64>,
    status_msg: Option<String>,
}

impl PdfOptimizerApp {
    /// Creates a new application instance and initializes theme & worker thread.
    #[must_use]
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut fonts = egui::FontDefinitions::default();
        egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
        cc.egui_ctx.set_fonts(fonts);

        let dark_mode = true;
        apply_theme(&cc.egui_ctx, dark_mode);
        let worker = WorkerHandle::spawn(cc.egui_ctx.clone());

        Self {
            worker,
            next_doc_id: 1,
            active_doc_id: None,
            source_path: None,
            original_bytes: 0,
            total_pages: 0,
            pages: Vec::new(),
            thumbnails: HashMap::new(),
            requested_thumbs: HashSet::new(),
            dragged_page_idx: None,
            dark_mode,
            page_size: PageSizePreset::Original,
            page_orientation: PageOrientation::Original,
            pages_per_sheet: PagesPerSheet::One,
            color_mode: ColorMode::Original,
            bw_threshold: 128,
            bw_dither: false,
            black_ink_reduction_percent: 0,
            ink_target: InkTarget::All,
            print_safe_rasterize: true,
            rasterize_dpi: 200,
            compression_choice: CompressionPresetChoice::Starter,
            custom_compression: CompressionOptions::default(),
            active_preview_page: None,
            preview_view_mode: PreviewViewMode::Optimized,
            preview_zoom: 1.0,
            preview_state: None,
            last_preview_key: None,
            last_thumb_layout: (PageSizePreset::Original, PageOrientation::Original),
            optimize_cancel: None,
            optimize_progress: None,
            last_output_bytes: None,
            status_msg: None,
        }
    }

    pub fn has_document(&self) -> bool {
        self.active_doc_id.is_some()
    }

    pub fn is_optimizing(&self) -> bool {
        self.optimize_progress.is_some()
    }

    pub fn total_page_count(&self) -> u32 {
        self.total_pages
    }

    pub fn kept_page_count(&self) -> usize {
        self.pages.iter().filter(|p| !p.removed).count()
    }

    pub fn removed_page_count(&self) -> usize {
        self.pages.iter().filter(|p| p.removed).count()
    }

    pub fn selected_active_count(&self) -> usize {
        self.pages.iter().filter(|p| !p.removed && p.selected).count()
    }

    pub fn original_size_bytes(&self) -> usize {
        self.original_bytes
    }

    pub fn last_output_bytes(&self) -> Option<u64> {
        self.last_output_bytes
    }

    pub fn optimize_progress(&self) -> Option<(&'static str, f32)> {
        self.optimize_progress
    }

    pub fn status_message(&self) -> Option<&str> {
        self.status_msg.as_deref()
    }

    pub fn source_file_name(&self) -> Option<String> {
        self.source_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
    }

    pub fn toggle_theme(&mut self, ctx: &egui::Context) {
        self.dark_mode = !self.dark_mode;
        apply_theme(ctx, self.dark_mode);
    }

    pub fn pick_and_open_file(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("PDF Document", &["pdf"])
            .pick_file()
        {
            self.open_file(path);
        }
    }

    pub fn open_file(&mut self, path: PathBuf) {
        let doc_id = self.next_doc_id;
        self.next_doc_id += 1;

        self.active_doc_id = None;
        self.pages.clear();
        self.thumbnails.clear();
        self.requested_thumbs.clear();
        self.active_preview_page = None;
        self.preview_state = None;
        self.last_preview_key = None;
        self.last_output_bytes = None;
        self.status_msg = Some(format!("Loading {}...", path.display()));

        self.worker.send(WorkerCommand::OpenFile { doc_id, path });
    }

    pub fn pick_and_export_file(&mut self) {
        let Some(doc_id) = self.active_doc_id else {
            return;
        };

        let default_name = self
            .source_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map_or_else(
                || "optimized.pdf".to_owned(),
                |s| format!("{}_optimized.pdf", s.to_string_lossy()),
            );

        if let Some(output_path) = rfd::FileDialog::new()
            .add_filter("PDF Document", &["pdf"])
            .set_file_name(&default_name)
            .save_file()
        {
            let config = self.build_config();
            let cancel_flag = Arc::new(AtomicBool::new(false));
            self.optimize_cancel = Some(Arc::clone(&cancel_flag));
            self.optimize_progress = Some(("Starting", 0.0));
            self.status_msg = Some("Optimizing PDF...".to_owned());

            self.worker.send(WorkerCommand::OptimizeAndSave {
                doc_id,
                output_path,
                config,
                cancel_flag,
            });
        }
    }

    pub fn print_optimized_pdf(&mut self) {
        let Some(doc_id) = self.active_doc_id else {
            return;
        };
        let config = self.build_config();
        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.optimize_cancel = Some(Arc::clone(&cancel_flag));
        self.optimize_progress = Some(("Preparing Print", 0.0));
        self.status_msg = Some("Preparing optimized PDF for printing...".to_owned());

        self.worker.send(WorkerCommand::OptimizeAndPrint {
            doc_id,
            config,
            cancel_flag,
        });
    }

    pub fn cancel_optimization(&mut self) {
        if let Some(flag) = &self.optimize_cancel {
            flag.store(true, Ordering::Relaxed);
            self.status_msg = Some("Cancelling...".to_owned());
        }
    }

    pub fn ensure_thumbnail_requested(&mut self, orig_page_num: u32) {
        let Some(doc_id) = self.active_doc_id else {
            return;
        };
        if !self.thumbnails.contains_key(&orig_page_num)
            && self.requested_thumbs.insert(orig_page_num)
        {
            self.worker.send(WorkerCommand::RenderThumbnail {
                doc_id,
                page_num: orig_page_num,
                max_edge_px: 260,
                page_size: self.page_size,
                page_orientation: self.page_orientation,
            });
        }
    }

    pub fn select_preview_page(&mut self, orig_page_num: u32) {
        self.active_preview_page = Some(orig_page_num);
    }

    pub fn sync_center_preview(&mut self) {
        let Some(doc_id) = self.active_doc_id else {
            return;
        };
        let Some(page_num) = self.active_preview_page else {
            return;
        };
        let cur_layout = (self.page_size, self.page_orientation);
        if self.last_thumb_layout != cur_layout {
            self.last_thumb_layout = cur_layout;
            self.thumbnails.clear();
            self.requested_thumbs.clear();
        }
        let key = PreviewKey {
            doc_id,
            page_num,
            page_size: self.page_size,
            page_orientation: self.page_orientation,
            pages_per_sheet: self.pages_per_sheet,
            color_mode: self.color_mode,
            ink_percent: self.black_ink_reduction_percent,
            ink_target: self.ink_target,
        };
        if self.last_preview_key != Some(key) {
            self.last_preview_key = Some(key);
            let n = self.pages_per_sheet.count();
            let active: Vec<u32> = self
                .pages
                .iter()
                .filter(|p| !p.removed)
                .map(|p| p.orig_page_num)
                .collect();
            let pos = active.iter().position(|&p| p == page_num).unwrap_or(0);
            let start = (pos / n) * n;
            let sheet_pages = active
                .get(start..(start + n).min(active.len()))
                .unwrap_or(&[page_num])
                .to_vec();

            self.worker.send(WorkerCommand::RenderPreview {
                doc_id,
                page_num,
                sheet_pages,
                page_size: self.page_size,
                page_orientation: self.page_orientation,
                pages_per_sheet: self.pages_per_sheet,
                color_mode: self.color_mode,
                ink_percent: self.black_ink_reduction_percent,
                ink_target: self.ink_target,
            });
        }
    }

    pub fn step_active_preview_page(&mut self, delta: isize) {
        let active: Vec<u32> = self
            .pages
            .iter()
            .filter(|p| !p.removed)
            .map(|p| p.orig_page_num)
            .collect();
        if active.is_empty() {
            return;
        }
        let cur = self
            .active_preview_page
            .and_then(|p| active.iter().position(|&x| x == p))
            .unwrap_or(0);
        let next = cur.saturating_add_signed(delta).min(active.len() - 1);
        self.active_preview_page = Some(active[next]);
    }

    pub fn set_all_selected(&mut self, selected: bool) {
        for p in &mut self.pages {
            if !p.removed {
                p.selected = selected;
            }
        }
    }

    pub fn select_parity(&mut self, odd: bool) {
        let mut active_pos = 0usize;
        for p in &mut self.pages {
            if !p.removed {
                active_pos += 1;
                p.selected = (active_pos % 2 == 1) == odd;
            }
        }
    }

    pub fn remove_selected_pages(&mut self) {
        let active_count = self.kept_page_count();
        let selected_count = self.selected_active_count();
        if selected_count >= active_count {
            self.status_msg = Some("Cannot remove all pages — at least 1 page must remain.".to_owned());
            return;
        }
        for p in &mut self.pages {
            if p.selected {
                p.removed = true;
                p.selected = false;
            }
        }
        if let Some(cur) = self.active_preview_page
            && !self.pages.iter().any(|p| !p.removed && p.orig_page_num == cur)
        {
            self.active_preview_page = self
                .pages
                .iter()
                .find(|p| !p.removed)
                .map(|p| p.orig_page_num);
        }
    }

    pub fn restore_removed_pages(&mut self) {
        for p in &mut self.pages {
            p.removed = false;
        }
    }

    pub fn reset_pages(&mut self) {
        self.pages = (1..=self.total_pages)
            .map(|n| PageItem {
                orig_page_num: n,
                selected: false,
                removed: false,
            })
            .collect();
        self.status_msg = Some("Page order and selection reset.".to_owned());
    }

    pub fn move_page(&mut self, from_idx: usize, to_idx: usize) {
        if from_idx < self.pages.len() && to_idx < self.pages.len() && from_idx != to_idx {
            let item = self.pages.remove(from_idx);
            self.pages.insert(to_idx, item);
        }
    }

    pub fn nudge_active_page(&mut self, page_idx: usize, delta: isize) {
        let active: Vec<usize> = self
            .pages
            .iter()
            .enumerate()
            .filter_map(|(i, p)| (!p.removed).then_some(i))
            .collect();
        let Some(pos) = active.iter().position(|&i| i == page_idx) else {
            return;
        };
        let target_pos = pos.saturating_add_signed(delta);
        if let Some(&target_idx) = active.get(target_pos)
            && target_idx != page_idx
        {
            self.pages.swap(page_idx, target_idx);
        }
    }

    fn build_config(&self) -> OptimizationConfig {
        let kept: Vec<u32> = self
            .pages
            .iter()
            .filter(|p| !p.removed)
            .map(|p| p.orig_page_num)
            .collect();
        let is_default_order = kept.len() == self.total_pages as usize
            && kept.iter().enumerate().all(|(i, &p)| p as usize == i + 1);

        OptimizationConfig {
            page_order: (!is_default_order).then_some(kept),
            page_size: self.page_size,
            page_orientation: self.page_orientation,
            pages_per_sheet: self.pages_per_sheet,
            color_mode: self.color_mode,
            black_ink_reduction_percent: self.black_ink_reduction_percent,
            ink_target: self.ink_target,
            print_safe_rasterize: self.print_safe_rasterize,
            rasterize_dpi: self.rasterize_dpi,
            compression: self.compression_choice.into_preset(self.custom_compression),
        }
    }

    fn poll_worker(&mut self, ctx: &egui::Context) {
        while let Some(evt) = self.worker.try_recv() {
            match evt {
                WorkerEvent::FileLoaded {
                    doc_id,
                    path,
                    page_count,
                    original_bytes,
                } => {
                    self.active_doc_id = Some(doc_id);
                    self.source_path = Some(path);
                    self.total_pages = page_count;
                    self.original_bytes = original_bytes;
                    self.reset_pages();
                    self.active_preview_page = (page_count > 0).then_some(1);
                    self.last_preview_key = None;
                    self.status_msg = Some(format!("Loaded {page_count} pages."));
                }
                WorkerEvent::LoadFailed(error) => {
                    self.status_msg = Some(format!("Load failed: {error}"));
                }
                WorkerEvent::ThumbnailReady {
                    doc_id,
                    page_num,
                    rendered,
                } => {
                    if self.active_doc_id == Some(doc_id) {
                        let tex = upload_texture(
                            ctx,
                            &format!("thumb_{doc_id}_{page_num}"),
                            rendered,
                        );
                        self.thumbnails.insert(page_num, tex);
                    }
                }
                WorkerEvent::PreviewReady {
                    doc_id,
                    page_num,
                    before,
                    after,
                } => {
                    if self.active_doc_id == Some(doc_id) {
                        let after_tex = upload_texture(
                            ctx,
                            &format!("prev_after_{doc_id}_{page_num}"),
                            after,
                        );
                        let before_tex = match before {
                            Some(b) => upload_texture(
                                ctx,
                                &format!("prev_before_{doc_id}_{page_num}"),
                                b,
                            ),
                            None => self
                                .preview_state
                                .as_ref()
                                .map_or_else(|| after_tex.clone(), |p| p.before_tex.clone()),
                        };
                        self.preview_state = Some(PreviewState {
                            before_tex,
                            after_tex,
                        });
                        self.status_msg = None;
                    }
                }
                WorkerEvent::OptimizeProgress {
                    doc_id,
                    pass_name,
                    progress,
                } => {
                    if self.active_doc_id == Some(doc_id) {
                        self.optimize_progress = Some((pass_name, progress));
                    }
                }
                WorkerEvent::OptimizeFinished {
                    doc_id,
                    output_path,
                    output_bytes,
                } => {
                    if self.active_doc_id == Some(doc_id) {
                        self.optimize_progress = None;
                        self.optimize_cancel = None;
                        self.last_output_bytes = Some(output_bytes);
                        self.status_msg = Some(format!("Saved to {}", output_path.display()));
                    }
                }
                WorkerEvent::PrintLaunched { doc_id, message } => {
                    if self.active_doc_id == Some(doc_id) {
                        self.optimize_progress = None;
                        self.optimize_cancel = None;
                        self.status_msg = Some(message);
                    }
                }
                WorkerEvent::OptimizeFailed { doc_id, error } => {
                    if self.active_doc_id == Some(doc_id) {
                        self.optimize_progress = None;
                        self.optimize_cancel = None;
                        self.status_msg = Some(format!("Export failed: {error}"));
                    }
                }
            }
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| {
                    p.extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
                })
                .collect()
        });
        if let Some(first) = dropped.into_iter().next() {
            self.open_file(first);
        }
    }
}

impl eframe::App for PdfOptimizerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_worker(&ctx);
        self.handle_dropped_files(&ctx);
        self.sync_center_preview();

        let is_dragging_file = ctx.input(|i| !i.raw.hovered_files.is_empty());
        let palette = ThemePalette::for_mode(self.dark_mode);

        top_bar::show_top_bar(ui, self, &palette);
        status_bar::show_status_bar(ui, self, &palette);
        sidebar::show_sidebar(ui, self, &palette);

        if self.has_document() {
            page_grid::show_left_thumbnail_sidebar(ui, self, &palette);
        }

        CentralPanel::default().show(ui, |ui| {
            if self.has_document() {
                preview::show_center_preview(ui, self, &palette);
            } else {
                top_bar::show_empty_state(ui, self, &palette, is_dragging_file);
            }
        });

        if is_dragging_file && self.has_document() {
            top_bar::show_drag_overlay(&ctx, &palette);
        }
    }
}

fn upload_texture(ctx: &egui::Context, name: &str, page: RenderedPage) -> TextureHandle {
    let color_image = ColorImage::from_rgba_unmultiplied(
        [page.width as usize, page.height as usize],
        &page.rgba,
    );
    ctx.load_texture(name, color_image, TextureOptions::LINEAR)
}
