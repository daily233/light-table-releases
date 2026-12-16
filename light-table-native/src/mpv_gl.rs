//! OpenGL FBO zero-copy video surface backed by `libmpv` `mpv_render_context`.
//!
//! Renders decoded frames directly into a `glow::Framebuffer` attached to a `glow::Texture`
//! registered in `egui`. No child HWNDs, no airspace clipping, and zero disk writes.

use std::ffi::{c_char, c_int, c_void, CStr};
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use glow::HasContext as _;

use crate::mpv_sys::{
    load_api, mpv_event_end_file, mpv_event_property, mpv_handle, mpv_opengl_fbo,
    mpv_opengl_init_params, mpv_render_context, mpv_render_param, LibMpvApi, MPV_EVENT_END_FILE,
    MPV_EVENT_FILE_LOADED, MPV_EVENT_NONE, MPV_EVENT_PLAYBACK_RESTART,
    MPV_EVENT_PROPERTY_CHANGE, MPV_FORMAT_DOUBLE,
    MPV_FORMAT_FLAG, MPV_FORMAT_INT64, MPV_RENDER_API_TYPE_OPENGL, MPV_RENDER_PARAM_API_TYPE,
    MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME, MPV_RENDER_PARAM_FLIP_Y, MPV_RENDER_PARAM_INVALID,
    MPV_RENDER_PARAM_OPENGL_FBO, MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, MPV_RENDER_UPDATE_FRAME,
};

pub type GlProcResolver = Arc<dyn Fn(&CStr) -> *const c_void + Send + Sync>;

struct WakeState {
    egui_ctx: egui::Context,
    dirty_events: AtomicBool,
    dirty_render: AtomicBool,
}

unsafe extern "C" fn on_mpv_wakeup(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    let state = unsafe { &*(ctx as *const WakeState) };
    state.dirty_events.store(true, Ordering::Release);
    state.egui_ctx.request_repaint();
}

unsafe extern "C" fn on_mpv_render_update(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    let state = unsafe { &*(ctx as *const WakeState) };
    state.dirty_render.store(true, Ordering::Release);
    state.egui_ctx.request_repaint();
}

unsafe extern "C" fn get_proc_addr_trampoline(
    ctx: *mut c_void,
    name: *const c_char,
) -> *mut c_void {
    if ctx.is_null() || name.is_null() {
        return std::ptr::null_mut();
    }
    let resolver = unsafe { &*(ctx as *const GlProcResolver) };
    let cname = unsafe { CStr::from_ptr(name) };
    resolver(cname) as *mut c_void
}

#[derive(Clone, Debug, Default)]
pub struct VideoMeta {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub duration: f64,
    pub frame_count: usize,
    pub pixelformat: String,
    pub colormatrix: String,
    pub primaries: String,
    pub video_codec: String,
    pub audio_codec: String,
    pub hwdec_current: String,
    pub audio_samplerate: i64,
    pub audio_channels: i64,
    pub audio_bitrate: i64,
}

pub enum MpvEventOut {
    Loaded(VideoMeta),
    Error(String),
    TimePos(f64),
    Paused(bool),
    Eof(bool),
    Fps(f64),
    Size(u32, u32),
}

pub struct GlMpvPlayer {
    api: Arc<LibMpvApi>,
    mpv: *mut mpv_handle,
    render_ctx: *mut mpv_render_context,
    wake: Arc<WakeState>,
    _proc_box: Box<GlProcResolver>,
    fbo: glow::Framebuffer,
    tex: glow::Texture,
    tex_id: Option<egui::TextureId>,
    tex_size: (u32, u32),
    near_filter: Option<bool>,
    pub current_path: Option<String>,
    pub meta: VideoMeta,
    pub paused: bool,
    pub time_pos: f64,
    seek_in_flight: Option<std::time::Instant>,
    in_flight_target: Option<(f64, bool)>,
    pending_seek: Option<(f64, bool)>,
    exact_target: Option<(f64, std::time::Instant)>,
}

impl GlMpvPlayer {
    pub fn new(
        gl: &glow::Context,
        proc_resolver: GlProcResolver,
        egui_ctx: egui::Context,
        with_audio: bool,
    ) -> Result<Self, String> {
        let api = load_api()?;
        unsafe {
            let mpv = (api.create)();
            if mpv.is_null() {
                return Err("mpv_create 失败".into());
            }

            let _ = api.set_opt(mpv, "config", "no");
            let _ = api.set_opt(mpv, "vo", "libmpv");
            let _ = api.set_opt(mpv, "hwdec", "auto-safe");
            let _ = api.set_opt(mpv, "keep-open", "yes");
            let _ = api.set_opt(mpv, "idle", "yes");
            let _ = api.set_opt(mpv, "pause", "yes");
            let _ = api.set_opt(mpv, "aid", if with_audio { "auto" } else { "no" });
            let _ = api.set_opt(mpv, "audio-display", "no");
            let _ = api.set_opt(mpv, "volume-max", "200");
            let _ = api.set_opt(mpv, "volume", "80");
            let _ = api.set_opt(mpv, "sid", "no");
            let _ = api.set_opt(mpv, "osd-level", "0");
            let _ = api.set_opt(mpv, "screenshot-format", "png");
            let _ = api.set_opt(mpv, "screenshot-png-compression", "1");
            let _ = api.set_opt(mpv, "hr-seek", "yes");
            let _ = api.set_opt(mpv, "video-timing-offset", "0");
            // Lightweight OpenGL rendering profile: avoids heavy multi-pass shaders during scrub/playback
            let _ = api.set_opt(mpv, "scale", "bilinear");
            let _ = api.set_opt(mpv, "dscale", "bilinear");
            let _ = api.set_opt(mpv, "cscale", "bilinear");
            let _ = api.set_opt(mpv, "dither-depth", "no");
            let _ = api.set_opt(mpv, "correct-downscaling", "no");
            let _ = api.set_opt(mpv, "linear-downscaling", "no");
            let _ = api.set_opt(mpv, "sigmoid-upscaling", "no");
            let _ = api.set_opt(mpv, "deband", "no");
            // Keep startup readahead small so newly opened videos respond immediately to scrubbing
            let _ = api.set_opt(mpv, "cache", "yes");
            let _ = api.set_opt(mpv, "demuxer-seekable-cache", "yes");
            let _ = api.set_opt(mpv, "demuxer-max-bytes", "64MiB");
            let _ = api.set_opt(mpv, "demuxer-max-back-bytes", "32MiB");
            let _ = api.set_opt(mpv, "hr-seek-framedrop", "yes");
            let _ = api.set_opt(mpv, "vd-lavc-fast", "yes");
            let _ = api.set_opt(mpv, "demuxer-readahead-secs", "2");
            let _ = api.set_opt(mpv, "cache-secs", "2");

            let rc = (api.initialize)(mpv);
            if rc < 0 {
                let msg = api.err_text(rc);
                (api.terminate_destroy)(mpv);
                return Err(format!("mpv_initialize 失败: {msg}"));
            }

            let proc_box = Box::new(proc_resolver);
            let proc_ptr: *mut c_void = (&*proc_box as *const GlProcResolver) as *mut c_void;

            let mut gl_init = mpv_opengl_init_params {
                get_proc_address: Some(get_proc_addr_trampoline),
                get_proc_address_ctx: proc_ptr,
            };

            let mut params = [
                mpv_render_param {
                    type_: MPV_RENDER_PARAM_API_TYPE,
                    data: MPV_RENDER_API_TYPE_OPENGL.as_ptr() as *mut c_void,
                },
                mpv_render_param {
                    type_: MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
                    data: (&mut gl_init as *mut mpv_opengl_init_params).cast(),
                },
                mpv_render_param {
                    type_: MPV_RENDER_PARAM_INVALID,
                    data: std::ptr::null_mut(),
                },
            ];

            let mut render_ctx: *mut mpv_render_context = std::ptr::null_mut();
            let rc = (api.render_context_create)(&mut render_ctx, mpv, params.as_mut_ptr());
            if rc < 0 || render_ctx.is_null() {
                let msg = api.err_text(rc);
                (api.terminate_destroy)(mpv);
                return Err(format!("mpv OpenGL 渲染上下文初始化失败: {msg}"));
            }

            let wake = Arc::new(WakeState {
                egui_ctx,
                dirty_events: AtomicBool::new(false),
                dirty_render: AtomicBool::new(true),
            });
            let wake_ptr = Arc::as_ptr(&wake) as *mut c_void;
            (api.set_wakeup_callback)(mpv, Some(on_mpv_wakeup), wake_ptr);
            (api.render_context_set_update_callback)(
                render_ctx,
                Some(on_mpv_render_update),
                wake_ptr,
            );

            api.observe(mpv, 1, "time-pos", MPV_FORMAT_DOUBLE);
            api.observe(mpv, 2, "pause", MPV_FORMAT_FLAG);
            api.observe(mpv, 3, "eof-reached", MPV_FORMAT_FLAG);
            api.observe(mpv, 4, "duration", MPV_FORMAT_DOUBLE);
            api.observe(mpv, 5, "width", MPV_FORMAT_INT64);
            api.observe(mpv, 6, "height", MPV_FORMAT_INT64);
            api.observe(mpv, 7, "container-fps", MPV_FORMAT_DOUBLE);

            let tex = gl
                .create_texture()
                .map_err(|e| format!("GL texture: {e}"))?;
            let fbo = gl
                .create_framebuffer()
                .map_err(|e| format!("GL framebuffer: {e}"))?;

            let mut player = Self {
                api,
                mpv,
                render_ctx,
                wake,
                _proc_box: proc_box,
                fbo,
                tex,
                tex_id: None,
                tex_size: (0, 0),
                near_filter: None,
                current_path: None,
                meta: VideoMeta::default(),
                paused: true,
                time_pos: 0.0,
                seek_in_flight: None,
                in_flight_target: None,
                pending_seek: None,
                exact_target: None,
            };
            player.resize_fbo(gl, 1280, 720, false);
            Ok(player)
        }
    }

    pub fn ensure_registered(&mut self, frame: &mut eframe::Frame) -> egui::TextureId {
        if let Some(id) = self.tex_id {
            id
        } else {
            let id = frame.register_native_glow_texture(self.tex);
            self.tex_id = Some(id);
            id
        }
    }

    pub fn texture_id(&self) -> Option<egui::TextureId> {
        self.tex_id
    }

    fn resize_fbo(&mut self, gl: &glow::Context, w: u32, h: u32, pixelated: bool) {
        let w = w.clamp(16, 4096);
        let h = h.clamp(16, 4096);
        let size_changed = self.tex_size != (w, h);
        let filter_changed = self.near_filter != Some(pixelated);
        if !size_changed && !filter_changed {
            return;
        }
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(self.tex));
            if size_changed {
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    w as i32,
                    h as i32,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(None),
                );
                self.tex_size = (w, h);
            }
            let filter = if pixelated {
                glow::NEAREST as i32
            } else {
                glow::LINEAR as i32
            };
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, filter);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, filter);
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );

            if size_changed {
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(self.tex),
                    0,
                );
                gl.clear_color(0.0, 0.0, 0.0, 1.0);
                gl.clear(glow::COLOR_BUFFER_BIT);
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            self.near_filter = Some(pixelated);
            self.wake.dirty_render.store(true, Ordering::Release);
        }
    }

    pub fn open(&mut self, path: &str) -> Result<(), String> {
        self.current_path = Some(path.to_string());
        self.paused = true;
        self.seek_in_flight = None;
        self.in_flight_target = None;
        self.pending_seek = None;
        self.exact_target = None;
        self.time_pos = 0.0;
        unsafe {
            let _ = self.api.set_prop_str(self.mpv, "pause", "yes");
            self.api.cmd(self.mpv, &["loadfile", path, "replace"])?;
        }
        self.wake.dirty_events.store(true, Ordering::Release);
        self.wake.dirty_render.store(true, Ordering::Release);
        Ok(())
    }

    pub fn play(&mut self) {
        self.exact_target = None;
        if self.meta.duration > 0.0 && self.time_pos >= self.meta.duration - 0.05 {
            self.seek_seconds(0.0);
        }
        unsafe {
            let _ = self.api.set_prop_flag_async(self.mpv, "pause", false);
        }
        self.paused = false;
    }

    pub fn set_volume(&mut self, volume: f64, muted: bool) {
        unsafe {
            let _ = self.api.set_prop_f64_async(self.mpv, "volume", volume.clamp(0.0, 200.0));
            let _ = self.api.set_prop_flag_async(self.mpv, "mute", muted);
        }
    }

    pub fn pause(&mut self) {
        unsafe {
            let _ = self.api.set_prop_flag_async(self.mpv, "pause", true);
        }
        self.paused = true;
    }

    pub fn seek_seconds(&mut self, seconds: f64) {
        self.seek_seconds_mode(seconds, true);
    }

    pub fn seek_seconds_mode(&mut self, seconds: f64, exact: bool) {
        let s = seconds.max(0.0);
        self.time_pos = s;
        let target = (s, exact);
        self.exact_target = exact.then(|| (s, std::time::Instant::now()));
        // Returning to A while A is decoding cancels an unsent B.
        self.pending_seek = (self.in_flight_target != Some(target)).then_some(target);
        self.flush_seek();
    }

    fn finish_seek(&mut self) {
        self.seek_in_flight = None;
        self.in_flight_target = None;
        self.flush_seek();
    }

    fn flush_seek(&mut self) {
        let Some(target @ (seconds, exact)) = self.pending_seek else { return };
        if let Some(start) = self.seek_in_flight {
            // Allow slow long-GOP decodes to finish. Wake even when paused.
            let remaining = std::time::Duration::from_millis(180)
                .saturating_sub(start.elapsed());
            if !remaining.is_zero() {
                self.wake.egui_ctx.request_repaint_after(remaining);
                return;
            }
        }
        self.pending_seek = None;
        let text = format!("{seconds:.6}");
        let mode = if exact { "absolute+exact" } else { "absolute+keyframes" };
        let result = unsafe { self.api.cmd_async(self.mpv, 0, &["seek", &text, mode]) };
        if result.is_ok() {
            self.seek_in_flight = Some(std::time::Instant::now());
            self.in_flight_target = Some(target);
        } else {
            self.seek_in_flight = None;
            self.in_flight_target = None;
            self.exact_target = None;
        }
    }

    pub fn step(&mut self, delta: i32) {
        self.pending_seek = None;
        self.finish_seek();
        self.exact_target = None;
        self.pause();
        let cmd = if delta >= 0 {
            "frame-step"
        } else {
            "frame-back-step"
        };
        let count = delta.unsigned_abs().clamp(1, 10);
        unsafe {
            for _ in 0..count {
                let _ = self.api.cmd_async(self.mpv, 0, &[cmd]);
            }
        }
        self.wake.dirty_render.store(true, Ordering::Release);
    }

    pub fn set_loop(&mut self, enabled: bool) {
        unsafe {
            let _ =
                self.api
                    .set_prop_str(self.mpv, "loop-file", if enabled { "inf" } else { "no" });
        }
    }

    pub fn stop(&mut self) {
        self.pending_seek = None;
        self.finish_seek();
        self.exact_target = None;
        self.current_path = None;
        unsafe {
            let _ = self.api.cmd_async(self.mpv, 0, &["stop"]);
        }
    }

    pub fn screenshot_to_file(&self, path: &str) -> Result<(), String> {
        unsafe {
            self.api
                .cmd(self.mpv, &["screenshot-to-file", path, "video"])
        }
    }

    pub fn refresh_hwdec(&mut self) {
        unsafe {
            if let Some(hw) = self.api.get_prop_str(self.mpv, "hwdec-current") {
                if !hw.is_empty() {
                    self.meta.hwdec_current = hw;
                }
            }
        }
    }

    pub fn poll_events(&mut self) -> Vec<MpvEventOut> {
        let mut audio_restarted = false;
        let mut out = Vec::new();
        self.wake.dirty_events.store(false, Ordering::Release);
        unsafe {
            loop {
                let ev = (self.api.wait_event)(self.mpv, 0.0);
                if ev.is_null() {
                    break;
                }
                let id = (*ev).event_id;
                if id == MPV_EVENT_NONE {
                    break;
                }
                match id {
                    MPV_EVENT_PLAYBACK_RESTART if self.meta.video_codec.is_empty() => {
                        audio_restarted = true;
                    }
                    MPV_EVENT_FILE_LOADED => {
                        let width = self
                            .api
                            .get_prop_i64(self.mpv, "width")
                            .unwrap_or(1280)
                            .max(1) as u32;
                        let height = self
                            .api
                            .get_prop_i64(self.mpv, "height")
                            .unwrap_or(720)
                            .max(1) as u32;
                        let container_fps = self
                            .api
                            .get_prop_f64(self.mpv, "container-fps")
                            .unwrap_or(0.0);
                        let est_fps = self
                            .api
                            .get_prop_f64(self.mpv, "estimated-vf-fps")
                            .unwrap_or(0.0);
                        let fps = if container_fps > 0.1 {
                            container_fps
                        } else if est_fps > 0.1 {
                            est_fps
                        } else {
                            24.0
                        };
                        let duration = self
                            .api
                            .get_prop_f64(self.mpv, "duration")
                            .unwrap_or(0.0)
                            .max(0.0);
                        let frame_count = ((duration * fps).round() as usize).max(1);
                        let pixelformat = self
                            .api
                            .get_prop_str(self.mpv, "video-params/pixelformat")
                            .unwrap_or_default();
                        let colormatrix = self
                            .api
                            .get_prop_str(self.mpv, "video-params/colormatrix")
                            .unwrap_or_default();
                        let primaries = self
                            .api
                            .get_prop_str(self.mpv, "video-params/primaries")
                            .unwrap_or_default();
                        let video_codec = self
                            .api
                            .get_prop_str(self.mpv, "video-codec")
                            .unwrap_or_default();
                        let audio_codec = self
                            .api
                            .get_prop_str(self.mpv, "audio-codec-name")
                            .unwrap_or_default();
                        let hwdec_current = self
                            .api
                            .get_prop_str(self.mpv, "hwdec-current")
                            .unwrap_or_default();
                        let audio_samplerate = self
                            .api
                            .get_prop_i64(self.mpv, "audio-params/samplerate")
                            .unwrap_or(0);
                        let audio_channels = self
                            .api
                            .get_prop_i64(self.mpv, "audio-params/channel-count")
                            .unwrap_or(0);
                        let audio_bitrate = self
                            .api
                            .get_prop_i64(self.mpv, "audio-bitrate")
                            .unwrap_or(0);
                        let meta = VideoMeta {
                            path: self.current_path.clone().unwrap_or_default(),
                            width,
                            height,
                            fps: (fps * 1000.0).round() / 1000.0,
                            duration,
                            frame_count,
                            pixelformat,
                            colormatrix,
                            primaries,
                            video_codec,
                            audio_codec,
                            hwdec_current,
                            audio_samplerate,
                            audio_channels,
                            audio_bitrate,
                        };
                        self.meta = meta.clone();
                        self.wake.dirty_render.store(true, Ordering::Release);
                        out.push(MpvEventOut::Loaded(meta));
                    }
                    MPV_EVENT_END_FILE => {
                        if !(*ev).data.is_null() {
                            let info = &*((*ev).data as *const mpv_event_end_file);
                            if info.error < 0 {
                                out.push(MpvEventOut::Error(format!(
                                    "mpv 无法解码该文件：{}",
                                    self.api.err_text(info.error)
                                )));
                            }
                        }
                    }
                    MPV_EVENT_PROPERTY_CHANGE => {
                        if (*ev).data.is_null() {
                            continue;
                        }
                        let prop = &*((*ev).data as *const mpv_event_property);
                        if prop.name.is_null() || prop.data.is_null() {
                            continue;
                        }
                        let name = CStr::from_ptr(prop.name).to_string_lossy();
                        match name.as_ref() {
                            "time-pos" if prop.format == MPV_FORMAT_DOUBLE => {
                                if self.pending_seek.is_some() {
                                    continue;
                                }
                                let t = *(prop.data as *const f64);
                                if let Some((target, sent)) = self.exact_target {
                                    // Older frames may render but must not move the playhead.
                                    if self.paused && (t - target).abs() > 0.5 / self.meta.fps.max(1.0)
                                        && sent.elapsed() < std::time::Duration::from_secs(2)
                                    {
                                        continue;
                                    }
                                    self.exact_target = None;
                                }
                                self.time_pos = t;
                                out.push(MpvEventOut::TimePos(t));
                            }
                            "pause" if prop.format == MPV_FORMAT_FLAG => {
                                let p = *(prop.data as *const c_int) != 0;
                                self.paused = p;
                                out.push(MpvEventOut::Paused(p));
                            }
                            "eof-reached" if prop.format == MPV_FORMAT_FLAG => {
                                let eof = *(prop.data as *const c_int) != 0;
                                out.push(MpvEventOut::Eof(eof));
                            }
                            "container-fps" if prop.format == MPV_FORMAT_DOUBLE => {
                                let f = *(prop.data as *const f64);
                                if f > 0.1 {
                                    self.meta.fps = (f * 1000.0).round() / 1000.0;
                                    out.push(MpvEventOut::Fps(self.meta.fps));
                                }
                            }
                            "width" if prop.format == MPV_FORMAT_INT64 => {
                                let w = *(prop.data as *const i64);
                                if w > 0 {
                                    self.meta.width = w as u32;
                                    out.push(MpvEventOut::Size(self.meta.width, self.meta.height));
                                }
                            }
                            "height" if prop.format == MPV_FORMAT_INT64 => {
                                let h = *(prop.data as *const i64);
                                if h > 0 {
                                    self.meta.height = h as u32;
                                    out.push(MpvEventOut::Size(self.meta.width, self.meta.height));
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        }
        // Drain the entire batch before dispatching another command.
        if audio_restarted {
            self.finish_seek();
        } else if self.meta.video_codec.is_empty() {
            self.flush_seek();
        }
        out
    }

    /// Render any pending video frame into our OpenGL FBO texture.
    pub fn render_if_needed(&mut self, gl: &glow::Context, pixelated: bool, max_w: u32, max_h: u32) {
        let raw_w = self.meta.width.max(320);
        let raw_h = self.meta.height.max(180);
        // Compute a single uniform scale so the FBO ALWAYS matches the video's exact aspect ratio
        // (eliminating stretching and internal mpv letterboxing black bars).
        let scale = ((max_w.max(320) as f64 / raw_w as f64)
            .min(max_h.max(180) as f64 / raw_h as f64))
        .clamp(0.1, 1.0);
        let desired_w = ((raw_w as f64 * scale).round() as u32).clamp(320.min(raw_w), raw_w);
        let desired_h = (((desired_w as f64) * (raw_h as f64) / (raw_w as f64)).round() as u32)
            .clamp(180.min(raw_h), raw_h);

        let cur_aspect_mismatch = self.tex_size.0 == 0
            || self.tex_size.1 == 0
            || ((self.tex_size.0 as f64 / self.tex_size.1 as f64)
                - (raw_w as f64 / raw_h as f64))
                .abs()
                > 0.01;
        let width_diff = (desired_w as i32 - self.tex_size.0 as i32).abs();
        let (target_w, target_h) = if cur_aspect_mismatch
            || width_diff >= 48
            || (desired_w == raw_w && self.tex_size.0 != raw_w)
        {
            (desired_w, desired_h)
        } else {
            self.tex_size
        };

        let prev_size = self.tex_size;
        self.resize_fbo(gl, target_w, target_h, pixelated);
        let resized = self.tex_size != prev_size;

        let flagged = self.wake.dirty_render.swap(false, Ordering::AcqRel);
        unsafe {
            let flags = (self.api.render_context_update)(self.render_ctx);
            if !resized && !flagged && (flags & MPV_RENDER_UPDATE_FRAME) == 0 {
                self.flush_seek();
                return;
            }

            let raw_fbo: NonZeroU32 = self.fbo.0;
            let mut fbo_desc = mpv_opengl_fbo {
                fbo: raw_fbo.get() as c_int,
                w: self.tex_size.0 as c_int,
                h: self.tex_size.1 as c_int,
                internal_format: glow::RGBA8 as c_int,
            };
            let mut flip_y: c_int = 0;
            let mut block_time: c_int = 0;

            let mut params = [
                mpv_render_param {
                    type_: MPV_RENDER_PARAM_OPENGL_FBO,
                    data: (&mut fbo_desc as *mut mpv_opengl_fbo).cast(),
                },
                mpv_render_param {
                    type_: MPV_RENDER_PARAM_FLIP_Y,
                    data: (&mut flip_y as *mut c_int).cast(),
                },
                mpv_render_param {
                    type_: MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                    data: (&mut block_time as *mut c_int).cast(),
                },
                mpv_render_param {
                    type_: MPV_RENDER_PARAM_INVALID,
                    data: std::ptr::null_mut(),
                },
            ];

            let rc = (self.api.render_context_render)(self.render_ctx, params.as_mut_ptr());
            (self.api.render_context_report_swap)(self.render_ctx);

            // Restore clean GL bindings so egui_glow's subsequent pass is unaffected
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.use_program(None);
            // A resize or dirty flag alone can redraw the previous texture.
            if rc >= 0 && flags & MPV_RENDER_UPDATE_FRAME != 0 {
                self.finish_seek();
            } else {
                self.flush_seek();
            }
        }
    }

    pub fn destroy(&mut self, gl: Option<&glow::Context>) {
        unsafe {
            if !self.render_ctx.is_null() {
                (self.api.render_context_set_update_callback)(
                    self.render_ctx,
                    None,
                    std::ptr::null_mut(),
                );
                (self.api.render_context_free)(self.render_ctx);
                self.render_ctx = std::ptr::null_mut();
            }
            if !self.mpv.is_null() {
                (self.api.set_wakeup_callback)(self.mpv, None, std::ptr::null_mut());
                (self.api.terminate_destroy)(self.mpv);
                self.mpv = std::ptr::null_mut();
            }
            if let Some(gl) = gl {
                gl.delete_framebuffer(self.fbo);
                // Note: self.tex is owned by egui_glow if registered; delete only if unregistered.
                if self.tex_id.is_none() {
                    gl.delete_texture(self.tex);
                }
            }
        }
    }
}
