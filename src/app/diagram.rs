//! Diagram rendering state: the `<mermaid>` html hook, the render queue and
//! worker pool, and the texture bookkeeping for rasters produced by `raster`.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;

use crate::mermaid::{parse_svg_size, Renderer, Theme};

use super::geometry::{
    bucket_for_scale, bucket_scale, clamp_pan, diagram_inline_size, keep_bucket, popup_fit_size,
    popup_zoom_after_keys, popup_zoom_input, raster_key, reanchor, zoom_anchored, RasterKey,
};
use super::raster::{rasterize, Raster, RasterJob};
use super::table::table_pad;
use super::{catch_worker, lock, MAX_WORKERS};

/// A render job handed to a worker thread: (diagram id, mermaid source, theme).
type Job = (String, String, Theme);

/// A finished render delivered back to the UI thread: (id, theme, outcome).
type DiagramResult = (String, Theme, Result<PathBuf, String>);

/// Everything a worker delivers back to the UI thread.
enum WorkerMsg {
    Diagram(DiagramResult),
    Raster(RasterKey, Result<egui::ColorImage, String>),
}

/// Queue a render for `id` in `theme`, unless it has already failed this session
/// (for the same theme) or is in flight. Returns true when a job was enqueued, in
/// which case the caller must request a repaint so the result is picked up without
/// user input.
fn enqueue_diagram(
    failures: &Failures,
    inflight: &mut HashSet<String>,
    sources: &HashMap<String, String>,
    queue: &Mutex<VecDeque<Job>>,
    id: &str,
    theme: Theme,
) -> bool {
    if failures
        .get(theme.as_str())
        .is_some_and(|m| m.contains_key(id))
        || inflight.contains(id)
    {
        return false;
    }
    if let Some(src) = sources.get(id) {
        inflight.insert(id.to_string());
        lock(queue).push_back((id.to_string(), src.clone(), theme));
        true
    } else {
        false
    }
}

/// Recorded render failures, by theme then diagram id. Keyed this way so the
/// per-frame lookup borrows the id instead of building a `(String, &str)` key.
type Failures = HashMap<&'static str, HashMap<String, String>>;

/// Cached rasters of one diagram, by resolution bucket and display density.
type RasterSlots = BTreeMap<(u16, i32), Raster>;

/// Texture cache keyed theme → diagram id → `(bucket, density)`. Lookups borrow
/// both strings, so the per-frame draw path allocates nothing; only a new id or
/// a new bucket pays for an owned key.
type RasterIndex = HashMap<&'static str, HashMap<String, RasterSlots>>;

#[derive(Default)]
struct Rasters(RasterIndex);

impl Rasters {
    fn get(&self, theme: Theme, id: &str, bucket: u16, density: i32) -> Option<&Raster> {
        self.0.get(theme.as_str())?.get(id)?.get(&(bucket, density))
    }

    fn contains(&self, theme: Theme, id: &str, bucket: u16, density: i32) -> bool {
        self.get(theme, id, bucket, density).is_some()
    }

    /// Mark a bucket as queued under a borrowed id; allocates only for a new id.
    fn insert_pending(&mut self, theme: Theme, id: &str, bucket: u16, density: i32) {
        self.0
            .entry(theme.as_str())
            .or_default()
            .entry(id.to_string())
            .or_default()
            .insert((bucket, density), Raster::Pending);
    }

    /// Store a worker result, which carries the owned key it was queued with.
    fn insert(&mut self, key: RasterKey, raster: Raster) {
        let (id, theme, bucket, density) = key;
        self.0
            .entry(theme)
            .or_default()
            .entry(id)
            .or_default()
            .insert((bucket, density), raster);
    }

    fn any_pending(&self) -> bool {
        self.0
            .values()
            .flat_map(|by_id| by_id.values())
            .any(|slots| {
                slots
                    .values()
                    .any(|raster| matches!(raster, Raster::Pending))
            })
    }

    /// Evict the Ready textures `id`/`theme` no longer needs at `density`: keep
    /// every bucket that is on screen (the inline diagram and the popup can
    /// differ) plus one below each as the best-ready fallback, and drop
    /// textures rasterized at another density. `Pending` and `Failed` entries
    /// are markers, not GPU memory, and dropping them would re-queue or retry
    /// the same work.
    fn prune(&mut self, id: &str, theme: Theme, buckets: &[u16], density: i32) {
        let Some(slots) = self
            .0
            .get_mut(theme.as_str())
            .and_then(|by_id| by_id.get_mut(id))
        else {
            return;
        };
        // A Ready texture is kept only when it is at the density in use and its
        // bucket is on screen (or one below). Textures rasterized for the
        // density the window left are dead memory and go; `Pending`/`Failed`
        // markers stay for every density, because dropping one re-queues work.
        slots.retain(|&(bucket, density_here), raster| {
            !matches!(raster, Raster::Ready(_))
                || (density_here == density && buckets.iter().any(|b| keep_bucket(*b, bucket)))
        });
    }

    fn clear(&mut self) {
        self.0.clear();
    }
}

/// Outcome of looking up (and, when needed, queuing) the raster for a drawn
/// diagram size: the best ready texture and the bucket it was drawn from, the
/// error of a failed raster, or nothing ready yet. The bucket is what the
/// caller keeps (plus one below) in [`DiagramUi::rasters`].
enum RasterDraw {
    Ready(egui::TextureHandle),
    Failed(String),
    Pending,
}

/// An open click-to-zoom overlay: which diagram, how far zoomed in, and how far
/// panned (image top-left relative to the view, redrawn every frame).
pub(crate) struct PopupState {
    pub(crate) id: String,
    pub(crate) zoom: f32,
    pan: egui::Vec2,
}

/// Paint the grey "rendering diagram…" box used by the inline placeholder and
/// the popup while its first raster is still queued.
fn draw_placeholder_box(ui: &egui::Ui, rect: egui::Rect) {
    ui.painter()
        .rect_filled(rect, 0.0, egui::Color32::from_gray(40));
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "rendering diagram…",
        egui::FontId::proportional(16.0),
        egui::Color32::from_gray(180),
    );
}

/// Last drawn placeholder for a diagram, in screen coordinates.
#[derive(Clone, Copy)]
struct Placeholder {
    top: f32,
    height: f32,
    viewport_top: f32,
}

/// Shared, interior-mutable state backing the markdown html hook and the worker pool.
pub(crate) struct DiagramUi {
    renderer: Arc<Renderer>,
    sources: HashMap<String, String>,
    pub(crate) theme: Theme,
    pub(crate) zoom: f32,
    /// Reading column in effect this frame, set from the same `col` the viewer
    /// is given via `ui.set_width(col)`.
    column: f32,
    /// Viewport height in effect this frame; inline diagrams cap their display
    /// height to 75% of it.
    viewport_h: f32,
    /// Intrinsic SVG size per diagram id (keyed `id-theme`); `None` when the
    /// file has no parsable size, and absent until first read succeeds.
    sizes: HashMap<String, Option<(f32, f32)>>,
    inflight: HashSet<String>,
    failures: Failures,
    queue: Arc<Mutex<VecDeque<Job>>>,
    result_tx: mpsc::Sender<WorkerMsg>,
    result_rx: mpsc::Receiver<WorkerMsg>,
    active_workers: usize,
    /// Rasterization jobs awaiting a free worker slot.
    raster_queue: Arc<Mutex<VecDeque<RasterJob>>>,
    /// Raster state per [`RasterKey`]; also the "queued/in-flight" marker via
    /// [`Raster::Pending`], so a key is never enqueued twice.
    rasters: Rasters,
    placeholders: HashMap<String, Placeholder>,
    /// Mirror of the app's scroll offset, for the pure re-anchor arithmetic.
    pub(crate) scroll_y: f32,
    /// Scroll offset change to apply after this frame's layout.
    pub(crate) scroll_adjust: f32,
    /// The zoom overlay, when a diagram was clicked open.
    pub(crate) popup: Option<PopupState>,
    /// Input time when the overlay last closed. Document keys ignore quit input
    /// for a short window after this, so a held `q`/`Ctrl+C` cannot close the
    /// overlay and then immediately quit the app on its next repeat.
    pub(crate) popup_closed_at: Option<f64>,
    /// Whether the overlay closed on `Ctrl+C`. Extends the guard above while
    /// that same Ctrl press is still held (X autorepeat starts after ~660 ms).
    pub(crate) popup_closed_with_ctrl: bool,
    /// Set when `popup` was opened this frame, so the opening click is not also
    /// read as a click on the dimmed background that would close it again.
    popup_fresh: bool,
    /// First-run download gate: diagrams are held until Chromium and
    /// mermaid.js are installed, and a failed download shows its reason instead
    /// of caching a "chromium missing" failure that would outlive the install.
    pub(crate) gate: Gate,
}

/// Whether diagram work may run yet. One variant at a time, so "ready with a
/// failure reason" cannot be represented.
pub(crate) enum Gate {
    /// Chromium/mermaid.js are still downloading: draw the "preparing" box.
    Preparing,
    /// The download failed: every diagram shows this reason and queues nothing.
    Failed(String),
    /// Downloads finished: diagrams may render.
    Ready,
}

impl DiagramUi {
    pub(crate) fn new(
        renderer: Arc<Renderer>,
        sources: HashMap<String, String>,
        theme: Theme,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        DiagramUi {
            renderer,
            sources,
            theme,
            zoom: 1.0,
            column: 0.0,
            viewport_h: 0.0,
            sizes: HashMap::new(),
            inflight: HashSet::new(),
            failures: HashMap::new(),
            queue: Arc::new(Mutex::new(VecDeque::new())),
            result_tx: tx,
            result_rx: rx,
            active_workers: 0,
            raster_queue: Arc::new(Mutex::new(VecDeque::new())),
            rasters: Rasters::default(),
            placeholders: HashMap::new(),
            scroll_y: 0.0,
            scroll_adjust: 0.0,
            popup: None,
            popup_closed_at: None,
            popup_closed_with_ctrl: false,
            popup_fresh: false,
            gate: Gate::Ready,
        }
    }

    /// Drop pending work and per-document state on reload. Running workers keep
    /// their `active_workers` slots until they report back in `poll`.
    pub(crate) fn reset_for_reload(&mut self, sources: HashMap<String, String>) {
        self.sources = sources;
        self.sizes.clear();
        self.inflight.clear();
        self.failures.clear();
        lock(&self.queue).clear();
        self.placeholders.clear();
        // Drop every raster with the document: dropping the `TextureHandle`s
        // frees the GPU textures.
        self.rasters.clear();
        lock(&self.raster_queue).clear();
        // A popup whose diagram is gone with the new document closes.
        if self
            .popup
            .as_ref()
            .is_some_and(|p| !self.sources.contains_key(&p.id))
        {
            self.popup = None;
        }
        self.popup_fresh = false;
    }

    /// Close the overlay without recording a close time. Used when an image
    /// overlay opens, so the two never share the foreground.
    pub(crate) fn close_popup(&mut self) {
        self.popup = None;
        self.popup_fresh = false;
    }

    /// Record the document's reading column once per frame, before the viewer
    /// runs. `ui.available_width()` inside the html hook is not that column.
    pub(crate) fn begin_frame(&mut self, column: f32, viewport_h: f32) {
        self.column = column;
        self.viewport_h = viewport_h;
    }

    /// Hold diagram work until the first-run downloads finish.
    pub(crate) fn hold_gate(&mut self) {
        self.gate = Gate::Preparing;
    }

    /// Open the gate after a successful first-run download. A worker may have
    /// raced the gate, so any failure recorded meanwhile is dropped.
    pub(crate) fn open_gate(&mut self) {
        self.gate = Gate::Ready;
        self.failures.clear();
    }

    /// Remember that `id` failed to render in `theme`.
    fn record_failure(&mut self, id: String, theme: Theme, msg: String) {
        self.failures
            .entry(theme.as_str())
            .or_default()
            .insert(id, msg);
    }

    /// The first-run download failed: keep the gate shut and show `message` on
    /// every diagram. Opening it would make each visible diagram queue a render
    /// and retry the download, blocking one after another.
    pub(crate) fn downloads_failed(&mut self, message: String) {
        self.gate = Gate::Failed(message);
    }

    /// Draw a diagram inline, with the same vertical breathing room as a table
    /// above and below. The popup draws its image directly and skips this pad.
    pub(crate) fn show(&mut self, ui: &mut egui::Ui, id: &str) {
        match &self.gate {
            Gate::Ready => {}
            Gate::Failed(msg) => {
                self.draw_error(ui, id, msg);
                return;
            }
            Gate::Preparing => {
                self.draw_preparing(ui);
                return;
            }
        }
        let pad = table_pad(ui.text_style_height(&egui::TextStyle::Body));
        // The html hook runs in a wrapping left-to-right layout, where a bare
        // `add_space` advances horizontally; the vertical wrapper turns the
        // padding into real space above and below the diagram.
        ui.vertical(|ui| {
            ui.add_space(pad);
            self.show_unpadded(ui, id);
            ui.add_space(pad);
        });
    }

    fn draw_preparing(&self, ui: &mut egui::Ui) {
        let height = 120.0;
        let width = self.column.max(240.0);
        let (_, rect) = ui.allocate_space(egui::vec2(width, height));
        ui.painter()
            .rect_filled(rect, 4.0, ui.visuals().faint_bg_color);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "preparing diagrams…",
            egui::FontId::proportional(14.0),
            ui.visuals().weak_text_color(),
        );
    }

    fn show_unpadded(&mut self, ui: &mut egui::Ui, id: &str) {
        if let Some(msg) = self
            .failures
            .get(self.theme.as_str())
            .and_then(|by_id| by_id.get(id))
        {
            self.draw_error(ui, id, msg);
            return;
        }
        match self.renderer.cached(id, self.theme) {
            Some(Ok(svg)) => self.draw_svg(ui, id, &svg, self.theme),
            Some(Err(msg)) => {
                self.placeholders.remove(id);
                self.draw_error(ui, id, &msg);
            }
            None => {
                // Only render diagrams near the viewport; a 120-diagram document
                // would otherwise saturate the workers while the user reads.
                let probe = egui::Rect::from_min_size(
                    ui.cursor().min,
                    egui::vec2(self.column.max(1.0), 400.0),
                )
                .expand(200.0);
                if ui.is_rect_visible(probe) {
                    let enqueued = enqueue_diagram(
                        &self.failures,
                        &mut self.inflight,
                        &self.sources,
                        &self.queue,
                        id,
                        self.theme,
                    );
                    self.maybe_spawn();
                    if enqueued {
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(100));
                    }
                }
                // On a theme switch keep the old theme's image on screen until
                // the new render arrives; never flash a placeholder.
                let other = match self.theme {
                    Theme::Light => Theme::Dark,
                    Theme::Dark => Theme::Light,
                };
                if let Some(Ok(svg)) = self.renderer.cached(id, other) {
                    self.draw_svg(ui, id, &svg, other);
                } else {
                    self.draw_placeholder(ui, id);
                }
            }
        }
    }

    pub(crate) fn poll(&mut self, ctx: &egui::Context) {
        let mut got = false;
        while let Ok(msg) = self.result_rx.try_recv() {
            got = true;
            self.active_workers = self.active_workers.saturating_sub(1);
            match msg {
                WorkerMsg::Diagram((id, theme, result)) => {
                    self.inflight.remove(&id);
                    if let Err(msg) = result {
                        self.record_failure(id, theme, msg);
                    }
                }
                WorkerMsg::Raster(key, Ok(image)) => {
                    if !self.sources.contains_key(&key.0) {
                        // The document changed while this raster was queued:
                        // uploading it would keep a dead texture alive for the
                        // rest of the session (nothing prunes other ids).
                        continue;
                    }
                    // Only the UI thread ever creates a texture.
                    let name = format!("jiaoren-raster-{}-{}-{}-{}", key.0, key.1, key.2, key.3);
                    let handle = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
                    self.rasters.insert(key, Raster::Ready(handle));
                }
                WorkerMsg::Raster(key, Err(msg)) => {
                    if !self.sources.contains_key(&key.0) {
                        continue;
                    }
                    self.rasters.insert(key, Raster::Failed(msg));
                }
            }
        }
        if !self.inflight.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if self.rasters.any_pending() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        if got {
            self.maybe_spawn();
            ctx.request_repaint();
        }
    }

    fn maybe_spawn(&mut self) {
        while self.active_workers < MAX_WORKERS {
            // Diagram renders gate new content, so they go first.
            let job = lock(&self.queue).pop_front();
            if let Some((id, source, theme)) = job {
                self.spawn_diagram(id, source, theme);
                continue;
            }
            let job = lock(&self.raster_queue).pop_front();
            if let Some(job) = job {
                self.spawn_raster(job);
                continue;
            }
            break;
        }
    }

    /// Render one diagram on its own thread. A refused thread is reported as
    /// that diagram's failure: counting a slot that never started would leave
    /// `active_workers` at the cap forever and stop every later render.
    fn spawn_diagram(&mut self, id: String, source: String, theme: Theme) {
        let renderer = Arc::clone(&self.renderer);
        let tx = self.result_tx.clone();
        let fail_id = id.clone();
        let spawned = thread::Builder::new().spawn(move || {
            let res = catch_worker("diagram", || {
                renderer
                    .render(&id, &source, theme)
                    .map_err(|e| e.to_string())
            })
            .and_then(std::convert::identity);
            let _ = tx.send(WorkerMsg::Diagram((id, theme, res)));
        });
        match spawned {
            Ok(_) => self.active_workers += 1,
            Err(e) => {
                // Nothing will report for this job, so drop its marker too: a
                // leftover id keeps `poll` asking for a 100 ms repaint forever.
                self.inflight.remove(&fail_id);
                self.record_failure(fail_id, theme, format!("spawn render worker: {e}"));
            }
        }
    }

    /// Rasterize one queued SVG on its own thread, with the same spawn-failure
    /// rule as [`Self::spawn_diagram`].
    fn spawn_raster(
        &mut self,
        RasterJob {
            key,
            path,
            w,
            h,
            scale,
        }: RasterJob,
    ) {
        let tx = self.result_tx.clone();
        let fail_key = key.clone();
        let spawned = thread::Builder::new().spawn(move || {
            let res = catch_worker("raster", || rasterize(&path, w, h, scale))
                .and_then(std::convert::identity);
            let _ = tx.send(WorkerMsg::Raster(key, res));
        });
        match spawned {
            Ok(_) => self.active_workers += 1,
            Err(e) => {
                self.rasters.insert(
                    fail_key,
                    Raster::Failed(format!("spawn raster worker: {e}")),
                );
            }
        }
    }

    /// Intrinsic SVG size for `id` in `theme`, reading the file once. A missing
    /// file is not cached so a just-rendered diagram is picked up next frame.
    fn intrinsic(&mut self, id: &str, theme: Theme, svg: &Path) -> Option<(f32, f32)> {
        let key = format!("{id}-{}", theme.as_str());
        if let Some(size) = self.sizes.get(&key) {
            return *size;
        }
        match std::fs::read_to_string(svg) {
            Ok(text) => {
                let size = parse_svg_size(&text);
                self.sizes.insert(key, size);
                size
            }
            Err(_) => None,
        }
    }

    /// Intrinsic SVG size for `id` in `theme`, for a placeholder whose file may
    /// not exist yet. The draw path asks for every diagram every frame, so a
    /// missing file must cost one `stat`, not an `open`+`read` that can only
    /// fail; the size is cached once the file appears.
    fn intrinsic_if_present(&mut self, id: &str, theme: Theme, svg: &Path) -> Option<(f32, f32)> {
        let key = format!("{id}-{}", theme.as_str());
        if let Some(size) = self.sizes.get(&key) {
            return *size;
        }
        if !svg.exists() {
            return None;
        }
        self.intrinsic(id, theme, svg)
    }

    /// The texture that covers drawing `id` at `display_width` points: request
    /// the exact bucket lazily, then return the sharpest ready raster at or
    /// below it. A smaller ready raster is still returned (mildly blurred)
    /// while the sharper one renders, so the caller never draws a blank frame.
    fn raster_for(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        svg: &Path,
        theme: Theme,
        intrinsic: (f32, f32),
        display_width: f32,
    ) -> (RasterDraw, u16) {
        let (iw, ih) = intrinsic;
        let ppp = ctx.pixels_per_point();
        // The raster must cover the drawn size at display density, not the
        // SVG's intrinsic CSS size: a small diagram drawn large still gets a
        // raster that matches. `display_width` is in points, so `ppp` appears
        // only here and in `bucket_scale` — never twice.
        let bucket = bucket_for_scale(display_width / iw, iw, ih, ppp);
        let density = (ppp * 100.0).round() as i32;
        // Request lazily (only when this size needs it); the `Pending` marker
        // keeps the same bucket from being queued twice.
        if !self.rasters.contains(theme, id, bucket, density) {
            let scale = bucket_scale(bucket, ppp);
            self.rasters.insert_pending(theme, id, bucket, density);
            lock(&self.raster_queue).push_back(RasterJob {
                key: raster_key(id, theme, bucket, ppp),
                path: svg.to_path_buf(),
                w: iw,
                h: ih,
                scale,
            });
            self.maybe_spawn();
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        let mut failed: Option<&str> = None;
        for b in (1..=bucket).rev() {
            match self.rasters.get(theme, id, b, density) {
                Some(Raster::Ready(tex)) => return (RasterDraw::Ready(tex.clone()), b),
                Some(Raster::Failed(msg)) if failed.is_none() => failed = Some(msg),
                _ => {}
            }
        }
        match failed {
            // One copy, and only while this diagram is failing.
            Some(msg) => (RasterDraw::Failed(msg.to_string()), bucket),
            None => (RasterDraw::Pending, bucket),
        }
    }

    /// Evict the raster textures this diagram/theme no longer needs. Passing
    /// all on-screen buckets matters: pruning to just the inline one while the
    /// popup needs a sharper bucket would evict it and re-render every frame.
    fn prune_rasters(&mut self, id: &str, theme: Theme, buckets: &[u16], ppp: f32) {
        self.rasters
            .prune(id, theme, buckets, (ppp * 100.0).round() as i32);
    }

    fn draw_svg(&mut self, ui: &mut egui::Ui, id: &str, svg: &Path, theme: Theme) {
        let (iw, ih) = self.intrinsic(id, theme, svg).unwrap_or((640.0, 320.0));
        let (dw, dh) = diagram_inline_size((iw, ih), self.column, self.zoom, self.viewport_h);
        let (draw, bucket) = self.raster_for(ui.ctx(), id, svg, theme, (iw, ih), dw);
        // The popup prunes this diagram's union of buckets; doing it here too
        // would evict the sharper texture the popup is about to draw.
        if self.popup.is_none() {
            self.prune_rasters(id, theme, &[bucket], ui.ctx().pixels_per_point());
        }
        match draw {
            RasterDraw::Ready(tex) => {
                let response = ui
                    .allocate_ui_with_layout(
                        egui::vec2(self.column, dh),
                        egui::Layout::top_down(egui::Align::Center),
                        |ui| {
                            ui.add(
                                egui::Image::from_texture(&tex)
                                    .fit_to_exact_size(egui::vec2(dw, dh))
                                    .sense(egui::Sense::click()),
                            )
                        },
                    )
                    .inner;
                if response.clicked() {
                    self.popup = Some(PopupState {
                        id: id.to_string(),
                        zoom: 1.0,
                        pan: egui::Vec2::ZERO,
                    });
                    self.popup_fresh = true;
                    ui.ctx().request_repaint();
                }
                if let Some(ph) = self.placeholders.remove(id) {
                    // While the overlay is up the document must not shift under it.
                    let delta = response.rect.height() - ph.height;
                    if delta != 0.0 && self.popup.is_none() {
                        let new_scroll = reanchor(self.scroll_y, ph.viewport_top, ph.top, delta);
                        self.scroll_adjust += new_scroll - self.scroll_y;
                        ui.ctx().request_repaint();
                    }
                }
            }
            // A failed raster never becomes the `Ready` draw that ends a
            // placeholder; drop it here so a later success cannot re-anchor the
            // document against geometry from an earlier frame.
            RasterDraw::Failed(msg) => {
                self.placeholders.remove(id);
                self.draw_error(ui, id, &msg);
            }
            RasterDraw::Pending => self.draw_placeholder(ui, id),
        }
    }

    /// Draw the zoom overlay for the clicked diagram. Its own input handling:
    /// `Esc`, `q` and `Ctrl+C` close, wheel/`+`/`-` zoom, `h`/`l`/`j`/`k` and
    /// mouse drag pan, and a click on the dimmed background closes. The
    /// document behind it does not scroll.
    pub(crate) fn draw_popup(&mut self, ctx: &egui::Context, column: f32) {
        let input_time = ctx.input(|i| i.time);
        let fresh = std::mem::take(&mut self.popup_fresh);
        let (id, mut zoom, mut pan) = match self.popup.as_ref() {
            Some(p) => (p.id.clone(), p.zoom, p.pan),
            None => return,
        };
        let theme = self.theme;
        let other = match theme {
            Theme::Light => Theme::Dark,
            Theme::Dark => Theme::Light,
        };
        // Use this theme's render, else the other theme's (as the inline path
        // does while a theme switch renders), else show a cached error. Only a
        // diagram with no cached SVG at all closes the overlay.
        let (svg, raster_theme, cached_error) = match self.renderer.cached(&id, theme) {
            Some(Ok(svg)) => (Some(svg), theme, None),
            Some(Err(msg)) => (None, theme, Some(msg)),
            None => match self.renderer.cached(&id, other) {
                Some(Ok(svg)) => (Some(svg), other, None),
                Some(Err(msg)) => (None, other, Some(msg)),
                None => {
                    self.popup = None;
                    return;
                }
            },
        };
        let (esc, quit_key, ctrl_c) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::Q) && !i.modifiers.any(),
                (i.key_pressed(egui::Key::C) && (i.modifiers.command || i.modifiers.ctrl))
                    || i.events.iter().any(|e| matches!(e, egui::Event::Copy)),
            )
        });
        if esc || quit_key || ctrl_c {
            self.popup = None;
            self.popup_closed_at = Some(input_time);
            self.popup_closed_with_ctrl = ctrl_c;
            // Keep the same press from reaching the document next frame: a held
            // `q`/`Ctrl+C` would otherwise quit right after closing the overlay.
            ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
                i.consume_key(egui::Modifiers::NONE, egui::Key::Q);
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::C);
                i.consume_key(egui::Modifiers::CTRL, egui::Key::C);
                // winit turns Ctrl+C into `Copy` and never emits a `Key::C`.
                i.events.retain(|e| !matches!(e, egui::Event::Copy));
            });
            return;
        }
        let (steps, zero, fit, key_pan) = popup_zoom_input(ctx);
        let zoom_before = zoom;
        let reset = zero || fit;
        zoom = popup_zoom_after_keys(zoom, steps, reset);
        pan += key_pan;

        let (iw, ih) = match &svg {
            Some(svg) => self
                .intrinsic(&id, raster_theme, svg)
                .unwrap_or((640.0, 320.0)),
            None => (640.0, 320.0),
        };
        let screen = ctx.content_rect();
        let margin = 10.0;
        let avail =
            (screen.size() - egui::vec2(2.0 * margin, 2.0 * margin)).max(egui::vec2(64.0, 64.0));
        // Keep the popup panel, but no inner padding: the picture reaches its
        // edges and is clipped there when zoomed.
        let pad = 0.0;
        let view = (avail - egui::vec2(2.0 * pad, 2.0 * pad)).max(egui::vec2(1.0, 1.0));
        // Popup zoom 1.0 fits the whole diagram inside `view`; the document
        // column may now be wider than the popup, so it cannot be the only cap.
        let (base_w, base_h) = popup_fit_size((iw, ih), self.zoom, column, view);
        let (dw, dh) = (base_w * zoom, base_h * zoom);
        let (draw, bucket) = match (&svg, &cached_error) {
            (Some(svg), _) => self.raster_for(ctx, &id, svg, raster_theme, (iw, ih), dw),
            (None, Some(msg)) => (RasterDraw::Failed(msg.clone()), 1),
            (None, None) => (RasterDraw::Pending, 1),
        };
        // Keep both the popup's bucket and the inline diagram's (the document
        // is still laid out behind the overlay), each with one below.
        let ppp = ctx.pixels_per_point();
        let inline_w = diagram_inline_size((iw, ih), column, self.zoom, self.viewport_h).0;
        let inline_bucket = bucket_for_scale(inline_w / iw, iw, ih, ppp);
        self.prune_rasters(&id, raster_theme, &[bucket, inline_bucket], ppp);

        let panel = egui::Rect::from_center_size(screen.center(), avail);
        let view_rect = egui::Rect::from_min_size(panel.min + egui::vec2(pad, pad), view);
        let image = egui::vec2(dw, dh);
        // A new popup opens centred. Without this the clamp would push a small
        // image to its edge-at-the-middle bound instead.
        // `a` fits the whole diagram again, like opening it fresh; `0` only
        // resets the scale and leaves the current pan to the clamp.
        if fresh || fit {
            pan = (view - image) * 0.5;
        }
        // Anchor a zoom step at the pointer: the image point under it must stay
        // put. Outside the viewport, zoom around the centre instead.
        if !reset && zoom != zoom_before {
            let anchor = ctx
                .input(|i| i.pointer.hover_pos())
                .filter(|pos| view_rect.contains(*pos))
                .map_or(view * 0.5, |pos| pos - view_rect.min);
            let old_size = egui::vec2(base_w * zoom_before, base_h * zoom_before);
            pan = zoom_anchored(pan, anchor, old_size, image);
        }
        pan = clamp_pan(pan, image, view);
        let dimmed = paint_popup(
            ctx,
            screen,
            panel,
            view_rect,
            view,
            image,
            &mut pan,
            &draw,
            &self.sources,
            &id,
        );
        pan = clamp_pan(pan, image, view);
        self.popup = Some(PopupState { id, zoom, pan });
        // A click on the dim background outside the popup window closes it.
        let inside_panel = ctx
            .input(|i| i.pointer.interact_pos())
            .is_some_and(|pos| panel.contains(pos));
        if dimmed && !fresh && !inside_panel {
            self.popup = None;
            self.popup_closed_at = Some(input_time);
            self.popup_closed_with_ctrl = false;
        }
    }

    fn draw_error(&self, ui: &mut egui::Ui, id: &str, msg: &str) {
        ui.colored_label(egui::Color32::RED, format!("diagram error: {msg}"));
        if let Some(src) = self.sources.get(id) {
            ui.code(src);
        }
    }

    fn draw_placeholder(&mut self, ui: &mut egui::Ui, id: &str) {
        // Use the intrinsic size when a cached SVG (either theme) reveals it, so
        // the placeholder occupies the same space the diagram will.
        let other = match self.theme {
            Theme::Light => Theme::Dark,
            Theme::Dark => Theme::Light,
        };
        let path = self.renderer.svg_path(id, self.theme);
        let other_path = self.renderer.svg_path(id, other);
        let (w, h) = self
            .intrinsic_if_present(id, self.theme, &path)
            .or_else(|| self.intrinsic_if_present(id, other, &other_path))
            .unwrap_or((640.0, 320.0));
        let (w, h) = diagram_inline_size((w, h), self.column, self.zoom, self.viewport_h);
        let viewport_top = ui.clip_rect().top();
        let (rect, _) = ui
            .allocate_ui_with_layout(
                egui::vec2(self.column, h),
                egui::Layout::top_down(egui::Align::Center),
                |ui| ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover()),
            )
            .inner;
        self.placeholders.insert(
            id.to_string(),
            Placeholder {
                top: rect.top(),
                height: rect.height(),
                viewport_top,
            },
        );
        draw_placeholder_box(ui, rect);
    }
}

/// Paint one frame of the diagram overlay: dimmed background, popup panel,
/// drag pan and the raster, error (with its source) or pending placeholder.
/// Returns whether the dimmed background was clicked, which the caller reads as
/// "close".
#[expect(
    clippy::too_many_arguments,
    reason = "one frame of overlay geometry, raster state and sources"
)]
fn paint_popup(
    ctx: &egui::Context,
    screen: egui::Rect,
    panel: egui::Rect,
    view_rect: egui::Rect,
    view: egui::Vec2,
    image: egui::Vec2,
    pan: &mut egui::Vec2,
    draw: &RasterDraw,
    sources: &HashMap<String, String>,
    id: &str,
) -> bool {
    egui::Area::new(egui::Id::new("jiaoren-diagram-popup"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .constrain(false)
        .fade_in(false)
        .show(ctx, |ui| {
            let response = ui.allocate_rect(screen, egui::Sense::click());
            let painter = ui.painter().clone();
            painter.rect_filled(screen, 0.0, egui::Color32::from_black_alpha(160));
            // The popup panel stays; only the inner padding is gone. No border:
            // the panel fill alone frames the picture.
            painter.rect_filled(panel, 0.0, ui.visuals().window_fill);
            let drag = ui.interact(
                view_rect,
                egui::Id::new("jiaoren-diagram-popup-drag"),
                egui::Sense::drag(),
            );
            let dragging = drag.dragged();
            if dragging {
                *pan = clamp_pan(*pan + drag.drag_delta(), image, view);
            }
            drag.on_hover_cursor(if dragging {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
            let clipped = painter.with_clip_rect(view_rect);
            let image_rect = egui::Rect::from_min_size(view_rect.min + *pan, image);
            match draw {
                RasterDraw::Ready(tex) => {
                    clipped.image(
                        tex.id(),
                        image_rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
                RasterDraw::Failed(msg) => {
                    let galley = clipped.layout(
                        format!("diagram error: {msg}"),
                        egui::FontId::proportional(14.0),
                        egui::Color32::RED,
                        image.x.max(1.0),
                    );
                    clipped.galley(image_rect.min, galley, egui::Color32::RED);
                    if let Some(src) = sources.get(id) {
                        let galley = clipped.layout(
                            src.clone(),
                            egui::FontId::monospace(12.0),
                            egui::Color32::from_gray(180),
                            image.x.max(1.0),
                        );
                        clipped.galley(
                            image_rect.min + egui::vec2(0.0, 20.0),
                            galley,
                            egui::Color32::from_gray(180),
                        );
                    }
                }
                RasterDraw::Pending => {
                    clipped.rect_filled(image_rect, 0.0, egui::Color32::from_gray(40));
                    clipped.text(
                        image_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "rendering diagram…",
                        egui::FontId::proportional(16.0),
                        egui::Color32::from_gray(180),
                    );
                }
            }
            response.clicked()
        })
        .inner
}

#[cfg(test)]
mod tests {
    mod diagram {
        use super::super::*;

        fn sources() -> HashMap<String, String> {
            HashMap::from([("abc".to_string(), "graph TD; A-->B;".to_string())])
        }

        #[test]
        fn a_failed_first_run_download_keeps_diagrams_gated() {
            let d = std::env::temp_dir().join(format!("jiaoren-gate-{}", std::process::id()));
            let r = Arc::new(Renderer {
                chromium: None,
                mermaid_js: d.join("mermaid.min.js"),
                cache_dir: d,
                validated: std::sync::OnceLock::new(),
            });
            let mut ui = DiagramUi::new(r, sources(), Theme::Light);
            ui.hold_gate();
            ui.downloads_failed("chromium not available".into());
            // A failed download must not open the gate: every visible diagram
            // shows the contained error instead of queueing a render.
            assert!(matches!(
                &ui.gate,
                Gate::Failed(msg) if msg == "chromium not available"
            ));
            assert!(lock(&ui.queue).is_empty());
            // A successful download still opens it and clears the reason.
            ui.open_gate();
            assert!(matches!(ui.gate, Gate::Ready));
        }

        #[test]
        fn holding_the_gate_clears_a_previous_failure_reason() {
            let d = std::env::temp_dir().join(format!("jiaoren-gate2-{}", std::process::id()));
            let r = Arc::new(Renderer {
                chromium: None,
                mermaid_js: d.join("mermaid.min.js"),
                cache_dir: d,
                validated: std::sync::OnceLock::new(),
            });
            let mut ui = DiagramUi::new(r, HashMap::new(), Theme::Light);
            ui.downloads_failed("chromium not available".into());
            ui.hold_gate();
            // The three states are exclusive: a retry cannot leave the old
            // reason on screen while the gate is "preparing".
            assert!(matches!(ui.gate, Gate::Preparing));
            ui.open_gate();
            assert!(matches!(ui.gate, Gate::Ready));
        }

        #[test]
        fn lock_recovers_poisoned_mutex_and_keeps_queued_work() {
            let queue = Mutex::new(VecDeque::new());
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _guard = queue.lock().unwrap();
                panic!("poison the queue");
            }));
            assert!(queue.is_poisoned());
            let failures = HashMap::new();
            let mut inflight = HashSet::new();
            assert!(enqueue_diagram(
                &failures,
                &mut inflight,
                &sources(),
                &queue,
                "abc",
                Theme::Light
            ));
            assert_eq!(lock(&queue).len(), 1);
        }

        #[test]
        fn enqueue_diagram_queues_once_then_skips_inflight() {
            let failures = HashMap::new();
            let mut inflight = HashSet::new();
            let queue = Mutex::new(VecDeque::new());
            // A successful enqueue signals "must repaint" (returns true).
            assert!(enqueue_diagram(
                &failures,
                &mut inflight,
                &sources(),
                &queue,
                "abc",
                Theme::Light
            ));
            assert!(!enqueue_diagram(
                &failures,
                &mut inflight,
                &sources(),
                &queue,
                "abc",
                Theme::Light
            ));
            assert_eq!(queue.lock().unwrap().len(), 1);
        }

        #[test]
        fn failed_id_is_never_requeued() {
            // A failed render must not be queued again this session, even though the
            // on-disk cache never got a png/err (.err is only written for diagram errors).
            let failures = HashMap::from([(
                "light",
                HashMap::from([("abc".to_string(), "chromium not found".to_string())]),
            )]);
            let mut inflight = HashSet::new();
            let queue = Mutex::new(VecDeque::new());
            assert!(!enqueue_diagram(
                &failures,
                &mut inflight,
                &sources(),
                &queue,
                "abc",
                Theme::Light
            ));
            assert!(inflight.is_empty());
            assert!(queue.lock().unwrap().is_empty());
        }

        #[test]
        fn failure_is_theme_scoped() {
            // A Light-mode failure must not suppress the same id under Dark.
            let failures = HashMap::from([(
                "light",
                HashMap::from([("abc".to_string(), "boom".to_string())]),
            )]);
            let mut inflight = HashSet::new();
            let queue = Mutex::new(VecDeque::new());
            assert!(!enqueue_diagram(
                &failures,
                &mut inflight,
                &sources(),
                &queue,
                "abc",
                Theme::Light
            ));
            assert!(enqueue_diagram(
                &failures,
                &mut inflight,
                &sources(),
                &queue,
                "abc",
                Theme::Dark
            ));
            assert_eq!(queue.lock().unwrap().len(), 1);
        }

        #[test]
        fn missing_source_is_not_queued() {
            let failures = HashMap::new();
            let mut inflight = HashSet::new();
            let queue = Mutex::new(VecDeque::new());
            assert!(!enqueue_diagram(
                &failures,
                &mut inflight,
                &sources(),
                &queue,
                "unknown",
                Theme::Light
            ));
            assert!(inflight.is_empty());
        }

        #[test]
        fn failed_raster_is_reported_and_not_requeued() {
            let d = std::env::temp_dir().join(format!("jiaoren-failed-{}", std::process::id()));
            let r = Arc::new(Renderer {
                chromium: None,
                mermaid_js: d.join("mermaid.min.js"),
                cache_dir: d,
                validated: std::sync::OnceLock::new(),
            });
            let mut ui = DiagramUi::new(r, sources(), Theme::Light);
            let ctx = egui::Context::default();
            let key = raster_key("abc", Theme::Light, 1, ctx.pixels_per_point());
            ui.rasters
                .insert(key.clone(), Raster::Failed("boom".to_string()));
            let (draw, bucket) = ui.raster_for(
                &ctx,
                "abc",
                Path::new("/nope.svg"),
                Theme::Light,
                (86.0, 166.0),
                86.0,
            );
            assert_eq!(bucket, 1);
            assert!(matches!(draw, RasterDraw::Failed(msg) if msg == "boom"));
            // The recorded failure stays put: no retry of the same bucket.
            assert!(matches!(
                ui.rasters.get(
                    Theme::Light,
                    "abc",
                    1,
                    (ctx.pixels_per_point() * 100.0).round() as i32
                ),
                Some(Raster::Failed(_))
            ));
            assert!(lock(&ui.raster_queue).is_empty());
        }

        #[test]
        fn never_spawns_more_than_the_worker_cap() {
            let d = std::env::temp_dir().join(format!("jiaoren-cap-{}", std::process::id()));
            let r = Arc::new(Renderer {
                chromium: None,
                mermaid_js: d.join("mermaid.min.js"),
                cache_dir: d.clone(),
                validated: std::sync::OnceLock::new(),
            });
            let mut ui = DiagramUi::new(r, HashMap::new(), Theme::Light);
            // Raster jobs on a missing file fail fast and touch no network or
            // browser, so the cap is exercised without spawning Chromium.
            for i in 0..MAX_WORKERS + 2 {
                let key = raster_key(&format!("id{i}"), Theme::Light, 1, 1.0);
                lock(&ui.raster_queue).push_back(RasterJob {
                    key,
                    path: d.join("missing.svg"),
                    w: 10.0,
                    h: 10.0,
                    scale: 1.0,
                });
            }
            ui.maybe_spawn();
            assert_eq!(ui.active_workers, MAX_WORKERS);
            assert_eq!(lock(&ui.raster_queue).len(), 2);
            // Drain, so the test leaves no thread behind and the counter settles.
            let ctx = egui::Context::default();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while ui.active_workers > 0 && std::time::Instant::now() < deadline {
                ui.poll(&ctx);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert_eq!(ui.active_workers, 0);
            let _ = std::fs::remove_dir_all(&d);
        }

        #[test]
        fn drops_a_raster_for_a_diagram_the_document_no_longer_has() {
            let d = std::env::temp_dir().join(format!("jiaoren-stale-{}", std::process::id()));
            let r = Arc::new(Renderer {
                chromium: None,
                mermaid_js: d.join("mermaid.min.js"),
                cache_dir: d,
                validated: std::sync::OnceLock::new(),
            });
            let mut ui = DiagramUi::new(r, sources(), Theme::Light);
            let ctx = egui::Context::default();
            let key = raster_key("gone", Theme::Light, 1, ctx.pixels_per_point());
            ui.result_tx
                .send(WorkerMsg::Raster(
                    key.clone(),
                    Ok(egui::ColorImage::filled([2, 2], egui::Color32::RED)),
                ))
                .unwrap();
            ui.poll(&ctx);
            // The id is not in this document's sources: the texture must not be
            // uploaded, because nothing prunes textures for other ids.
            assert!(!ui.rasters.contains(
                Theme::Light,
                "gone",
                1,
                (ctx.pixels_per_point() * 100.0).round() as i32
            ));
            assert_eq!(ui.active_workers, 0);
        }

        #[test]
        fn a_failed_raster_drops_the_placeholder_so_a_later_success_does_not_reanchor() {
            let d = std::env::temp_dir().join(format!("jiaoren-ph-{}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            let svg = d.join("abc.svg");
            std::fs::write(
                &svg,
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50"></svg>"#,
            )
            .unwrap();
            let r = Arc::new(Renderer {
                chromium: None,
                mermaid_js: d.join("mermaid.min.js"),
                cache_dir: d.clone(),
                validated: std::sync::OnceLock::new(),
            });
            let mut ui = DiagramUi::new(r, sources(), Theme::Light);
            ui.column = 900.0;
            ui.zoom = 1.0;
            ui.viewport_h = 600.0;
            let ctx = egui::Context::default();
            let ppp = ctx.pixels_per_point();
            let (iw, ih) =
                crate::mermaid::parse_svg_size(&std::fs::read_to_string(&svg).unwrap()).unwrap();
            let (dw, _dh) = diagram_inline_size((iw, ih), ui.column, ui.zoom, ui.viewport_h);
            let bucket = bucket_for_scale(dw / iw, iw, ih, ppp);
            let key = raster_key("abc", Theme::Light, bucket, ppp);

            // A placeholder drawn earlier above the viewport, whose height is
            // far from the final image: if it survives a failure it re-anchors.
            ui.placeholders.insert(
                "abc".to_string(),
                Placeholder {
                    top: -50.0,
                    height: 1.0,
                    viewport_top: 0.0,
                },
            );
            ui.rasters
                .insert(key.clone(), Raster::Failed("boom".to_string()));
            let mut out = ctx.run_ui(egui::RawInput::default(), |frame_ui| {
                ui.draw_svg(frame_ui, "abc", &svg, Theme::Light);
            });
            out.textures_delta.clear();
            assert!(
                !ui.placeholders.contains_key("abc"),
                "a failed raster must drop the placeholder it can no longer end"
            );

            // The same id now draws successfully (e.g. the other theme's SVG).
            let texture = ctx.load_texture(
                "placeholder-probe",
                egui::ColorImage::filled([1, 1], egui::Color32::RED),
                egui::TextureOptions::LINEAR,
            );
            ui.rasters.insert(key, Raster::Ready(texture));
            let mut out = ctx.run_ui(egui::RawInput::default(), |frame_ui| {
                ui.draw_svg(frame_ui, "abc", &svg, Theme::Light);
            });
            out.textures_delta.clear();
            assert_eq!(
                ui.scroll_adjust, 0.0,
                "a stale placeholder must not re-anchor the document"
            );
            let _ = std::fs::remove_dir_all(&d);
        }

        #[test]
        fn prune_drops_ready_textures_at_another_display_density() {
            let ctx = egui::Context::default();
            let texture = |name: &str| {
                ctx.load_texture(
                    name,
                    egui::ColorImage::filled([1, 1], egui::Color32::RED),
                    egui::TextureOptions::LINEAR,
                )
            };
            let mut rasters = Rasters::default();
            rasters.insert(
                raster_key("abc", Theme::Light, 1, 1.0),
                Raster::Ready(texture("old-density")),
            );
            rasters.insert(
                raster_key("abc", Theme::Light, 1, 2.0),
                Raster::Ready(texture("new-density")),
            );
            rasters.insert(raster_key("abc", Theme::Light, 3, 1.0), Raster::Pending);
            rasters.prune("abc", Theme::Light, &[1], 200);
            // The bucket on screen keeps its texture at the current density...
            assert!(rasters.get(Theme::Light, "abc", 1, 200).is_some());
            // ...the same bucket at the density the window left is evicted...
            assert!(rasters.get(Theme::Light, "abc", 1, 100).is_none());
            // ...and a queued marker is work, not memory, so it stays.
            assert!(matches!(
                rasters.get(Theme::Light, "abc", 3, 100),
                Some(Raster::Pending)
            ));
        }

        #[test]
        fn reload_drops_queued_jobs() {
            let d = std::env::temp_dir().join(format!("jiaoren-reload-{}", std::process::id()));
            let r = Arc::new(Renderer {
                chromium: None,
                mermaid_js: d.join("mermaid.min.js"),
                cache_dir: d,
                validated: std::sync::OnceLock::new(),
            });
            let mut ui = DiagramUi::new(r, sources(), Theme::Light);
            assert!(enqueue_diagram(
                &ui.failures,
                &mut ui.inflight,
                &ui.sources,
                &ui.queue,
                "abc",
                Theme::Light
            ));
            assert_eq!(ui.queue.lock().unwrap().len(), 1);
            ui.reset_for_reload(HashMap::new());
            assert!(ui.queue.lock().unwrap().is_empty());
            assert!(ui.inflight.is_empty());
            assert!(ui.sources.is_empty());
        }
    }
}
