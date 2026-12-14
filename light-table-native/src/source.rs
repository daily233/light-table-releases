//! Media scanning, natural filename sorting, image-sequence LRU frame cache,
//! and background RAM-only thumbnail generation (for both sequences and mpv videos).

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

use crate::demo::{render_tide_frame, DEMO_COUNT, DEMO_FPS, DEMO_H, DEMO_W};
use crate::mpv_sys::{extract_audio_analysis, extract_sw_thumbnails, AudioAnalysis};

pub const THUMB_W: usize = 160;
pub const THUMB_H: usize = 90;
pub const THUMB_SLOTS_MAX: usize = 96;
const MAX_EDGE: u32 = 2560;
const LRU_FRAMES: usize = 20;

const IMAGE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "bmp", "gif", "tiff", "tif", "tga", "exr", "hdr",
];
const VIDEO_EXTS: &[&str] = &[
    "mp4", "mov", "webm", "m4v", "mkv", "avi", "wmv", "flv", "ts", "mts", "m2ts", "mxf", "mpg",
    "mpeg", "3gp", "ogv", "rmvb", "rm", "vob", "f4v", "asf",
];
const AUDIO_EXTS: &[&str] = &[
    "mp3", "wav", "flac", "aac", "m4a", "ogg", "opus", "wma", "aiff", "aif", "alac", "ape", "wv",
    "mka",
];

pub fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| IMAGE_EXTS.contains(&s.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn is_video_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| VIDEO_EXTS.contains(&s.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn is_audio_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| AUDIO_EXTS.contains(&s.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

#[derive(Default)]
pub struct DropScanResult {
    pub videos: Vec<PathBuf>,
    pub audios: Vec<PathBuf>,
    pub images: Vec<PathBuf>,
    pub had_folder: bool,
}

pub fn scan_paths(paths: &[PathBuf]) -> DropScanResult {
    let mut out = DropScanResult::default();
    let mut folders = Vec::new();
    const MAX_FILES: usize = 600;

    for raw in paths {
        if out.videos.len() + out.audios.len() + out.images.len() >= MAX_FILES {
            break;
        }
        if is_video_path(raw) {
            out.videos.push(raw.clone());
        } else if is_audio_path(raw) {
            out.audios.push(raw.clone());
        } else if is_image_path(raw) {
            out.images.push(raw.clone());
        } else if raw.is_dir() {
            out.had_folder = true;
            folders.push(raw.clone());
        }
    }

    fn walk(dir: &Path, depth: usize, out: &mut DropScanResult) {
        if depth > 3 || out.videos.len() + out.audios.len() + out.images.len() >= 600 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        alphanumeric_sort::sort_path_slice(&mut entries);
        for p in entries {
            if out.videos.len() + out.audios.len() + out.images.len() >= 600 {
                break;
            }
            if is_video_path(&p) {
                out.videos.push(p);
            } else if is_audio_path(&p) {
                out.audios.push(p);
            } else if is_image_path(&p) {
                out.images.push(p);
            } else if p.is_dir() {
                walk(&p, depth + 1, out);
            }
        }
    }

    for folder in folders {
        walk(&folder, 0, &mut out);
    }
    alphanumeric_sort::sort_path_slice(&mut out.images);
    out
}

pub fn scan_sequence_folder(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && is_image_path(p))
        .collect();
    alphanumeric_sort::sort_path_slice(&mut files);
    files
}

fn decode_color_image(path: &Path, max_edge: u32) -> Result<egui::ColorImage, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("读取失败 {}: {e}", path.display()))?;
    let dyn_img =
        image::load_from_memory(&bytes).map_err(|e| format!("解码失败 {}: {e}", path.display()))?;
    let (w, h) = (dyn_img.width(), dyn_img.height());
    let resized = if w.max(h) > max_edge {
        dyn_img.resize(max_edge, max_edge, image::imageops::FilterType::CatmullRom)
    } else {
        dyn_img
    };
    let rgba = resized.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        size,
        rgba.as_raw(),
    ))
}

fn decode_cover_thumb(path: &Path) -> Option<egui::ColorImage> {
    let bytes = std::fs::read(path).ok()?;
    let dyn_img = image::load_from_memory(&bytes).ok()?;
    let thumb = dyn_img.resize_to_fill(
        THUMB_W as u32,
        THUMB_H as u32,
        image::imageops::FilterType::Triangle,
    );
    let rgba = thumb.to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [THUMB_W, THUMB_H],
        rgba.as_raw(),
    ))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SourceKind {
    Video,
    Audio,
    Sequence,
    Demo,
}

impl SourceKind {
    pub fn chip(self) -> &'static str {
        match self {
            Self::Video => "VID",
            Self::Audio => "AUD",
            Self::Sequence => "SEQ",
            Self::Demo => "DEMO",
        }
    }

    pub fn label_cn(self) -> &'static str {
        match self {
            Self::Video => "影片",
            Self::Audio => "音频",
            Self::Sequence | Self::Demo => "序列",
        }
    }

    pub fn is_mpv_backed(self) -> bool {
        matches!(self, Self::Video | Self::Audio)
    }
}

#[derive(Clone)]
pub struct SavedView {
    pub index: usize,
    pub fps: f64,
    pub zoom: f32,
    pub pan: egui::Vec2,
}

impl Default for SavedView {
    fn default() -> Self {
        Self {
            index: 0,
            fps: 24.0,
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
        }
    }
}

enum WorkerMsg {
    FrameDecoded(usize, egui::ColorImage),
    ThumbReady(usize, egui::ColorImage),
}

pub struct MediaEntry {
    pub id: u64,
    pub kind: SourceKind,
    pub title: String,
    pub slug: String,
    pub path: Option<PathBuf>,
    pub files: Vec<PathBuf>,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub count: usize,
    pub duration: f64,
    pub color_spec: String,
    pub saved_view: SavedView,
    // Sequence / Demo frame textures (LRU)
    frame_cache: HashMap<usize, egui::TextureHandle>,
    lru_order: VecDeque<usize>,
    inflight_frames: Vec<usize>,
    // Filmstrip slot thumbnails (up to THUMB_SLOTS_MAX)
    pub thumb_slots: usize,
    pub thumbs: Vec<Option<egui::TextureHandle>>,
    pub waveform: Arc<std::sync::Mutex<Option<AudioAnalysis>>>,
    rx: Option<mpsc::Receiver<WorkerMsg>>,
    tx: Option<mpsc::Sender<WorkerMsg>>,
    cancel: Arc<AtomicBool>,
    egui_ctx: egui::Context,
}

impl Drop for MediaEntry {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl MediaEntry {
    pub fn new_demo(id: u64, ctx: egui::Context) -> Self {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let tx_bg = tx.clone();
        let ctx_bg = ctx.clone();

        std::thread::spawn(move || {
            for i in 0..DEMO_COUNT {
                if cancel_bg.load(Ordering::Relaxed) {
                    break;
                }
                let thumb = render_tide_frame(i, THUMB_W, THUMB_H);
                if tx_bg.send(WorkerMsg::ThumbReady(i, thumb)).is_err() {
                    break;
                }
                ctx_bg.request_repaint();
            }
        });

        Self {
            id,
            kind: SourceKind::Demo,
            title: "潮汐".into(),
            slug: "TIDE".into(),
            path: None,
            files: Vec::new(),
            width: DEMO_W as u32,
            height: DEMO_H as u32,
            fps: DEMO_FPS,
            count: DEMO_COUNT,
            duration: DEMO_COUNT as f64 / DEMO_FPS,
            color_spec: "sRGB · PROCEDURAL".into(),
            saved_view: SavedView {
                fps: DEMO_FPS,
                ..SavedView::default()
            },
            frame_cache: HashMap::new(),
            lru_order: VecDeque::new(),
            inflight_frames: Vec::new(),
            thumb_slots: DEMO_COUNT,
            thumbs: vec![None; DEMO_COUNT],
            waveform: Arc::new(std::sync::Mutex::new(None)),
            rx: Some(rx),
            tx: Some(tx),
            cancel,
            egui_ctx: ctx,
        }
    }

    pub fn new_sequence(
        id: u64,
        mut files: Vec<PathBuf>,
        title: String,
        ctx: egui::Context,
    ) -> Result<Self, String> {
        if files.is_empty() {
            return Err("没有可读取的图片".into());
        }
        alphanumeric_sort::sort_path_slice(&mut files);
        let first_img = decode_color_image(&files[0], MAX_EDGE)?;
        let width = first_img.width() as u32;
        let height = first_img.height() as u32;
        let count = files.len();
        let thumb_slots = count.clamp(1, THUMB_SLOTS_MAX);

        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));

        // Spawn thumbnail worker
        {
            let cancel_bg = Arc::clone(&cancel);
            let tx_bg = tx.clone();
            let ctx_bg = ctx.clone();
            let files_bg = files.clone();
            std::thread::spawn(move || {
                for slot in 0..thumb_slots {
                    if cancel_bg.load(Ordering::Relaxed) {
                        break;
                    }
                    let idx = if count <= 1 || thumb_slots <= 1 {
                        0
                    } else {
                        (slot * (count - 1)) / (thumb_slots - 1)
                    };
                    if let Some(img) = decode_cover_thumb(&files_bg[idx]) {
                        if tx_bg.send(WorkerMsg::ThumbReady(slot, img)).is_err() {
                            break;
                        }
                        ctx_bg.request_repaint();
                    }
                }
            });
        }

        let mut entry = Self {
            id,
            kind: SourceKind::Sequence,
            title,
            slug: "SEQ".into(),
            path: files
                .first()
                .and_then(|p| p.parent().map(Path::to_path_buf)),
            files,
            width,
            height,
            fps: 24.0,
            count,
            duration: count as f64 / 24.0,
            color_spec: "RGBA8".into(),
            saved_view: SavedView::default(),
            frame_cache: HashMap::new(),
            lru_order: VecDeque::new(),
            inflight_frames: Vec::new(),
            thumb_slots,
            thumbs: vec![None; thumb_slots],
            waveform: Arc::new(std::sync::Mutex::new(None)),
            rx: Some(rx),
            tx: Some(tx),
            cancel,
            egui_ctx: ctx,
        };
        entry.insert_frame_tex(0, first_img, false);
        Ok(entry)
    }

    pub fn new_video(id: u64, path: PathBuf, title: String, ctx: egui::Context) -> Self {
        let thumb_slots = 48usize;
        let cancel = Arc::new(AtomicBool::new(false));

        Self {
            id,
            kind: SourceKind::Video,
            title,
            slug: "VID".into(),
            path: Some(path),
            files: Vec::new(),
            width: 1280,
            height: 720,
            fps: 24.0,
            count: 1,
            duration: 0.0,
            color_spec: String::new(),
            saved_view: SavedView::default(),
            frame_cache: HashMap::new(),
            lru_order: VecDeque::new(),
            inflight_frames: Vec::new(),
            thumb_slots,
            thumbs: vec![None; thumb_slots],
            waveform: Arc::new(std::sync::Mutex::new(None)),
            rx: None,
            tx: None,
            cancel,
            egui_ctx: ctx,
        }
    }

    /// Lazily starts background filmstrip thumbnail extraction for the currently active video
    /// (only when filmstrip mode is enabled; never spawned in compact progress-bar mode).
    pub fn ensure_video_thumbs_started(&mut self, pause: Arc<AtomicBool>) {
        if self.kind != SourceKind::Video || self.rx.is_some() {
            return;
        }
        let Some(path) = &self.path else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        let cancel_bg = Arc::clone(&self.cancel);
        let tx_bg = tx.clone();
        let ctx_bg = self.egui_ctx.clone();
        let path_str = path.to_string_lossy().into_owned();
        let thumb_slots = self.thumb_slots;
        self.tx = Some(tx);
        self.rx = Some(rx);

        std::thread::spawn(move || {
            extract_sw_thumbnails(
                &path_str,
                thumb_slots,
                THUMB_W,
                THUMB_H,
                &cancel_bg,
                &pause,
                |slot, rgba| {
                    let img = egui::ColorImage::from_rgba_unmultiplied([THUMB_W, THUMB_H], &rgba);
                    let _ = tx_bg.send(WorkerMsg::ThumbReady(slot, img));
                    ctx_bg.request_repaint();
                },
            );
        });
    }

    pub fn new_audio(id: u64, path: PathBuf, title: String, ctx: egui::Context) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let waveform = Arc::new(std::sync::Mutex::new(None));
        let wf_bg = Arc::clone(&waveform);
        let ctx_bg = ctx.clone();
        let path_str = path.to_string_lossy().into_owned();

        std::thread::spawn(move || {
            if let Some(analysis) = extract_audio_analysis(&path_str, 220) {
                if let Ok(mut guard) = wf_bg.lock() {
                    *guard = Some(analysis);
                }
                ctx_bg.request_repaint();
            }
        });

        Self {
            id,
            kind: SourceKind::Audio,
            title,
            slug: "AUD".into(),
            path: Some(path),
            files: Vec::new(),
            width: 1280,
            height: 720,
            fps: 100.0,
            count: 100,
            duration: 1.0,
            color_spec: "AUDIO".into(),
            saved_view: SavedView {
                fps: 100.0,
                ..SavedView::default()
            },
            frame_cache: HashMap::new(),
            lru_order: VecDeque::new(),
            inflight_frames: Vec::new(),
            thumb_slots: 0,
            thumbs: Vec::new(),
            waveform,
            rx: None,
            tx: None,
            cancel,
            egui_ctx: ctx,
        }
    }

    pub fn poll_worker(&mut self, pixelated: bool) {
        let mut msgs = Vec::new();
        if let Some(rx) = &self.rx {
            while let Ok(msg) = rx.try_recv() {
                msgs.push(msg);
            }
        }
        for msg in msgs {
            match msg {
                WorkerMsg::FrameDecoded(idx, img) => {
                    self.inflight_frames.retain(|&x| x != idx);
                    self.insert_frame_tex(idx, img, pixelated);
                }
                WorkerMsg::ThumbReady(slot, img) => {
                    if slot < self.thumbs.len() {
                        let tex = self.egui_ctx.load_texture(
                            format!("thumb-{}-{slot}", self.id),
                            img,
                            egui::TextureOptions::LINEAR,
                        );
                        self.thumbs[slot] = Some(tex);
                    }
                }
            }
        }
    }

    fn insert_frame_tex(&mut self, idx: usize, img: egui::ColorImage, pixelated: bool) {
        let opts = if pixelated {
            egui::TextureOptions::NEAREST
        } else {
            egui::TextureOptions::LINEAR
        };
        let tex = self
            .egui_ctx
            .load_texture(format!("seq-{}-{idx}", self.id), img, opts);
        self.frame_cache.insert(idx, tex);
        self.lru_order.retain(|&k| k != idx);
        self.lru_order.push_back(idx);
        while self.lru_order.len() > LRU_FRAMES {
            if let Some(old) = self.lru_order.pop_front() {
                self.frame_cache.remove(&old);
            }
        }
    }

    pub fn get_or_request_frame(
        &mut self,
        index: usize,
        pixelated: bool,
    ) -> Option<egui::TextureId> {
        let index = index.min(self.count.saturating_sub(1));
        if self.kind == SourceKind::Demo {
            if !self.frame_cache.contains_key(&index) {
                let img = render_tide_frame(index, DEMO_W, DEMO_H);
                self.insert_frame_tex(index, img, pixelated);
            }
            return self.frame_cache.get(&index).map(|t| t.id());
        }

        if self.kind == SourceKind::Sequence {
            // Prefetch neighbors asynchronously
            for candidate in [index, index.saturating_add(1), index.saturating_sub(1)] {
                if candidate < self.count
                    && !self.frame_cache.contains_key(&candidate)
                    && !self.inflight_frames.contains(&candidate)
                {
                    if let (Some(tx), Some(path)) =
                        (self.tx.clone(), self.files.get(candidate).cloned())
                    {
                        self.inflight_frames.push(candidate);
                        let ctx = self.egui_ctx.clone();
                        std::thread::spawn(move || {
                            if let Ok(img) = decode_color_image(&path, MAX_EDGE) {
                                let _ = tx.send(WorkerMsg::FrameDecoded(candidate, img));
                                ctx.request_repaint();
                            }
                        });
                    }
                }
            }
            if let Some(tex) = self.frame_cache.get(&index) {
                return Some(tex.id());
            }
            // Fallback to nearest cached frame while decoding so scrubbing never flashes black
            return self
                .lru_order
                .iter()
                .rev()
                .min_by_key(|&&k| k.abs_diff(index))
                .and_then(|k| self.frame_cache.get(k))
                .map(|t| t.id());
        }
        None
    }

    pub fn thumb_for_frame(&self, frame: usize) -> Option<egui::TextureId> {
        if self.thumbs.is_empty() || self.count == 0 {
            return None;
        }
        let slot = if self.count <= 1 || self.thumb_slots <= 1 {
            0
        } else {
            ((frame * (self.thumb_slots - 1) + (self.count - 1) / 2) / (self.count - 1))
                .min(self.thumb_slots - 1)
        };
        self.thumbs
            .get(slot)
            .and_then(|t| t.as_ref())
            .map(|t| t.id())
    }
}
