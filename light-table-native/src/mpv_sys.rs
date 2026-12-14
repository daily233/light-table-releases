//! Dynamic C ABI loader for `libmpv` (`libmpv-2.dll` on Windows).
//!
//! Uses `libloading` at runtime so no static import `.lib` or C headers are required
//! during compilation. Supports both the OpenGL Render API (`mpv_render_context_render`
//! into an FBO) for zero-copy main/compare playback and the Software Render API (`sw`)
//! for background filmstrip thumbnail extraction without touching disk (DLP-safe).

#![allow(non_camel_case_types, dead_code)]

use std::ffi::{c_char, c_int, c_uchar, c_void, CStr, CString};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

pub type mpv_handle = c_void;
pub type mpv_render_context = c_void;

pub const MPV_FORMAT_NONE: c_int = 0;
pub const MPV_FORMAT_STRING: c_int = 1;
pub const MPV_FORMAT_OSD_STRING: c_int = 2;
pub const MPV_FORMAT_FLAG: c_int = 3;
pub const MPV_FORMAT_INT64: c_int = 4;
pub const MPV_FORMAT_DOUBLE: c_int = 5;

pub const MPV_EVENT_NONE: c_int = 0;
pub const MPV_EVENT_SHUTDOWN: c_int = 1;
pub const MPV_EVENT_GET_PROPERTY_REPLY: c_int = 3;
pub const MPV_EVENT_SET_PROPERTY_REPLY: c_int = 4;
pub const MPV_EVENT_COMMAND_REPLY: c_int = 5;
pub const MPV_EVENT_START_FILE: c_int = 6;
pub const MPV_EVENT_END_FILE: c_int = 7;
pub const MPV_EVENT_FILE_LOADED: c_int = 8;
pub const MPV_EVENT_VIDEO_RECONFIG: c_int = 17;
pub const MPV_EVENT_SEEK: c_int = 20;
pub const MPV_EVENT_PLAYBACK_RESTART: c_int = 21;
pub const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;

pub const MPV_RENDER_PARAM_INVALID: c_int = 0;
pub const MPV_RENDER_PARAM_API_TYPE: c_int = 1;
pub const MPV_RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
pub const MPV_RENDER_PARAM_OPENGL_FBO: c_int = 3;
pub const MPV_RENDER_PARAM_FLIP_Y: c_int = 4;
pub const MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;
pub const MPV_RENDER_PARAM_SKIP_RENDERING: c_int = 13;
pub const MPV_RENDER_PARAM_SW_SIZE: c_int = 17;
pub const MPV_RENDER_PARAM_SW_FORMAT: c_int = 18;
pub const MPV_RENDER_PARAM_SW_STRIDE: c_int = 19;
pub const MPV_RENDER_PARAM_SW_POINTER: c_int = 20;

pub const MPV_RENDER_UPDATE_FRAME: u64 = 1 << 0;

pub const MPV_RENDER_API_TYPE_OPENGL: &[u8] = b"opengl\0";
pub const MPV_RENDER_API_TYPE_SW: &[u8] = b"sw\0";

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_event {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_event_property {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_event_end_file {
    pub reason: c_int,
    pub error: c_int,
    pub playlist_entry_id: i64,
    pub playlist_insert_id: i64,
    pub playlist_insert_num_entries: c_int,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_render_param {
    pub type_: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_opengl_init_params {
    pub get_proc_address:
        Option<unsafe extern "C" fn(ctx: *mut c_void, name: *const c_char) -> *mut c_void>,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_opengl_fbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

pub type WakeupCallback = unsafe extern "C" fn(d: *mut c_void);
pub type RenderUpdateCallback = unsafe extern "C" fn(cb_ctx: *mut c_void);

pub struct LibMpvApi {
    _lib: libloading::Library,
    pub create: unsafe extern "C" fn() -> *mut mpv_handle,
    pub initialize: unsafe extern "C" fn(ctx: *mut mpv_handle) -> c_int,
    pub terminate_destroy: unsafe extern "C" fn(ctx: *mut mpv_handle),
    pub error_string: unsafe extern "C" fn(error: c_int) -> *const c_char,
    pub free: unsafe extern "C" fn(data: *mut c_void),
    pub set_option_string: unsafe extern "C" fn(
        ctx: *mut mpv_handle,
        name: *const c_char,
        data: *const c_char,
    ) -> c_int,
    pub command: unsafe extern "C" fn(ctx: *mut mpv_handle, args: *mut *const c_char) -> c_int,
    pub command_async: unsafe extern "C" fn(
        ctx: *mut mpv_handle,
        reply_userdata: u64,
        args: *mut *const c_char,
    ) -> c_int,
    pub set_property: unsafe extern "C" fn(
        ctx: *mut mpv_handle,
        name: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int,
    pub set_property_string: unsafe extern "C" fn(
        ctx: *mut mpv_handle,
        name: *const c_char,
        data: *const c_char,
    ) -> c_int,
    pub set_property_async: unsafe extern "C" fn(
        ctx: *mut mpv_handle,
        reply_userdata: u64,
        name: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int,
    pub get_property: unsafe extern "C" fn(
        ctx: *mut mpv_handle,
        name: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int,
    pub get_property_string:
        unsafe extern "C" fn(ctx: *mut mpv_handle, name: *const c_char) -> *mut c_char,
    pub observe_property: unsafe extern "C" fn(
        mpv: *mut mpv_handle,
        reply_userdata: u64,
        name: *const c_char,
        format: c_int,
    ) -> c_int,
    pub wait_event: unsafe extern "C" fn(ctx: *mut mpv_handle, timeout: f64) -> *mut mpv_event,
    pub set_wakeup_callback:
        unsafe extern "C" fn(ctx: *mut mpv_handle, cb: Option<WakeupCallback>, d: *mut c_void),
    pub render_context_create: unsafe extern "C" fn(
        res: *mut *mut mpv_render_context,
        mpv: *mut mpv_handle,
        params: *mut mpv_render_param,
    ) -> c_int,
    pub render_context_set_update_callback: unsafe extern "C" fn(
        ctx: *mut mpv_render_context,
        callback: Option<RenderUpdateCallback>,
        callback_ctx: *mut c_void,
    ),
    pub render_context_update: unsafe extern "C" fn(ctx: *mut mpv_render_context) -> u64,
    pub render_context_render:
        unsafe extern "C" fn(ctx: *mut mpv_render_context, params: *mut mpv_render_param) -> c_int,
    pub render_context_report_swap: unsafe extern "C" fn(ctx: *mut mpv_render_context),
    pub render_context_free: unsafe extern "C" fn(ctx: *mut mpv_render_context),
}

// Safety: libmpv client and render functions follow documented thread-safety rules;
// function pointers and the loaded dynamic library handle remain valid for the process lifetime.
unsafe impl Send for LibMpvApi {}
unsafe impl Sync for LibMpvApi {}

static GLOBAL_API: OnceLock<Result<Arc<LibMpvApi>, String>> = OnceLock::new();

pub fn load_api() -> Result<Arc<LibMpvApi>, String> {
    GLOBAL_API
        .get_or_init(|| unsafe { load_library().map(Arc::new) })
        .clone()
}

fn candidate_paths() -> Vec<PathBuf> {
    let mut list = Vec::new();
    if let Ok(custom) = std::env::var("LIGHTTABLE_MPV_DLL") {
        if !custom.trim().is_empty() {
            list.push(PathBuf::from(custom));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            #[cfg(windows)]
            {
                list.push(dir.join("libmpv-2.dll"));
                list.push(dir.join("mpv-2.dll"));
                list.push(dir.join("mpv").join("libmpv-2.dll"));
                list.push(dir.join("resources").join("mpv").join("libmpv-2.dll"));
            }
            #[cfg(target_os = "macos")]
            {
                list.push(dir.join("libmpv.2.dylib"));
                list.push(dir.join("libmpv.dylib"));
            }
            #[cfg(all(unix, not(target_os = "macos")))]
            {
                list.push(dir.join("libmpv.so.2"));
                list.push(dir.join("libmpv.so"));
            }
        }
    }
    #[cfg(windows)]
    {
        list.push(PathBuf::from("libmpv-2.dll"));
        list.push(PathBuf::from("mpv-2.dll"));
        list.push(PathBuf::from(r"C:\Program Files\MPV Player\libmpv-2.dll"));
    }
    #[cfg(target_os = "macos")]
    {
        list.push(PathBuf::from("/opt/homebrew/lib/libmpv.dylib"));
        list.push(PathBuf::from("/usr/local/lib/libmpv.dylib"));
        list.push(PathBuf::from("libmpv.2.dylib"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        list.push(PathBuf::from("libmpv.so.2"));
        list.push(PathBuf::from("libmpv.so"));
    }
    list
}

unsafe fn load_library() -> Result<LibMpvApi, String> {
    let mut last_err = String::new();
    let mut loaded = None;
    for candidate in candidate_paths() {
        match libloading::Library::new(&candidate) {
            Ok(lib) => {
                loaded = Some(lib);
                break;
            }
            Err(err) => {
                last_err = format!("{} ({err})", candidate.display());
            }
        }
    }
    let lib = loaded.ok_or_else(|| {
        format!("未找到 libmpv-2.dll（请确认与 LightTable.exe 在同一目录）：{last_err}")
    })?;

    macro_rules! sym {
        ($name:literal) => {
            *lib.get($name.as_bytes())
                .map_err(|e| format!("libmpv 缺少符号 {}: {e}", $name))?
        };
    }

    Ok(LibMpvApi {
        create: sym!("mpv_create"),
        initialize: sym!("mpv_initialize"),
        terminate_destroy: sym!("mpv_terminate_destroy"),
        error_string: sym!("mpv_error_string"),
        free: sym!("mpv_free"),
        set_option_string: sym!("mpv_set_option_string"),
        command: sym!("mpv_command"),
        command_async: sym!("mpv_command_async"),
        set_property: sym!("mpv_set_property"),
        set_property_string: sym!("mpv_set_property_string"),
        set_property_async: sym!("mpv_set_property_async"),
        get_property: sym!("mpv_get_property"),
        get_property_string: sym!("mpv_get_property_string"),
        observe_property: sym!("mpv_observe_property"),
        wait_event: sym!("mpv_wait_event"),
        set_wakeup_callback: sym!("mpv_set_wakeup_callback"),
        render_context_create: sym!("mpv_render_context_create"),
        render_context_set_update_callback: sym!("mpv_render_context_set_update_callback"),
        render_context_update: sym!("mpv_render_context_update"),
        render_context_render: sym!("mpv_render_context_render"),
        render_context_report_swap: sym!("mpv_render_context_report_swap"),
        render_context_free: sym!("mpv_render_context_free"),
        _lib: lib,
    })
}

impl LibMpvApi {
    pub fn err_text(&self, code: c_int) -> String {
        if code >= 0 {
            return String::new();
        }
        unsafe {
            let ptr = (self.error_string)(code);
            if ptr.is_null() {
                format!("mpv error {code}")
            } else {
                CStr::from_ptr(ptr).to_string_lossy().into_owned()
            }
        }
    }

    pub unsafe fn set_opt(
        &self,
        ctx: *mut mpv_handle,
        name: &str,
        val: &str,
    ) -> Result<(), String> {
        let cname = CString::new(name).map_err(|e| e.to_string())?;
        let cval = CString::new(val).map_err(|e| e.to_string())?;
        let rc = (self.set_option_string)(ctx, cname.as_ptr(), cval.as_ptr());
        if rc < 0 {
            Err(format!("set_option({name}={val}): {}", self.err_text(rc)))
        } else {
            Ok(())
        }
    }

    pub unsafe fn set_prop_str(
        &self,
        ctx: *mut mpv_handle,
        name: &str,
        val: &str,
    ) -> Result<(), String> {
        let cname = CString::new(name).map_err(|e| e.to_string())?;
        let cval = CString::new(val).map_err(|e| e.to_string())?;
        let rc = (self.set_property_string)(ctx, cname.as_ptr(), cval.as_ptr());
        if rc < 0 {
            Err(format!("set_property({name}={val}): {}", self.err_text(rc)))
        } else {
            Ok(())
        }
    }

    pub unsafe fn set_prop_flag_async(
        &self,
        ctx: *mut mpv_handle,
        name: &str,
        flag: bool,
    ) -> Result<(), String> {
        let cname = CString::new(name).map_err(|e| e.to_string())?;
        let mut v: c_int = if flag { 1 } else { 0 };
        let rc = (self.set_property_async)(
            ctx,
            0,
            cname.as_ptr(),
            MPV_FORMAT_FLAG,
            (&mut v as *mut c_int).cast(),
        );
        if rc < 0 {
            Err(self.err_text(rc))
        } else {
            Ok(())
        }
    }

    pub unsafe fn set_prop_f64_async(
        &self,
        ctx: *mut mpv_handle,
        name: &str,
        mut val: f64,
    ) -> Result<(), String> {
        let cname = CString::new(name).map_err(|e| e.to_string())?;
        let rc = (self.set_property_async)(
            ctx,
            0,
            cname.as_ptr(),
            MPV_FORMAT_DOUBLE,
            (&mut val as *mut f64).cast(),
        );
        if rc < 0 {
            Err(self.err_text(rc))
        } else {
            Ok(())
        }
    }

    pub unsafe fn get_prop_f64(&self, ctx: *mut mpv_handle, name: &str) -> Option<f64> {
        let cname = CString::new(name).ok()?;
        let mut val: f64 = 0.0;
        let rc = (self.get_property)(
            ctx,
            cname.as_ptr(),
            MPV_FORMAT_DOUBLE,
            (&mut val as *mut f64).cast(),
        );
        if rc >= 0 {
            Some(val)
        } else {
            None
        }
    }

    pub unsafe fn get_prop_i64(&self, ctx: *mut mpv_handle, name: &str) -> Option<i64> {
        let cname = CString::new(name).ok()?;
        let mut val: i64 = 0;
        let rc = (self.get_property)(
            ctx,
            cname.as_ptr(),
            MPV_FORMAT_INT64,
            (&mut val as *mut i64).cast(),
        );
        if rc >= 0 {
            Some(val)
        } else {
            None
        }
    }

    pub unsafe fn get_prop_str(&self, ctx: *mut mpv_handle, name: &str) -> Option<String> {
        let cname = CString::new(name).ok()?;
        let ptr = (self.get_property_string)(ctx, cname.as_ptr());
        if ptr.is_null() {
            None
        } else {
            let s = CStr::from_ptr(ptr).to_string_lossy().into_owned();
            (self.free)(ptr.cast());
            Some(s)
        }
    }

    pub unsafe fn cmd(&self, ctx: *mut mpv_handle, args: &[&str]) -> Result<(), String> {
        let cstrings: Vec<CString> = args
            .iter()
            .map(|s| CString::new(*s).map_err(|e| e.to_string()))
            .collect::<Result<_, _>>()?;
        let mut ptrs: Vec<*const c_char> = cstrings.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        let rc = (self.command)(ctx, ptrs.as_mut_ptr());
        if rc < 0 {
            Err(self.err_text(rc))
        } else {
            Ok(())
        }
    }

    pub unsafe fn cmd_async(
        &self,
        ctx: *mut mpv_handle,
        userdata: u64,
        args: &[&str],
    ) -> Result<(), String> {
        let cstrings: Vec<CString> = args
            .iter()
            .map(|s| CString::new(*s).map_err(|e| e.to_string()))
            .collect::<Result<_, _>>()?;
        let mut ptrs: Vec<*const c_char> = cstrings.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        let rc = (self.command_async)(ctx, userdata, ptrs.as_mut_ptr());
        if rc < 0 {
            Err(self.err_text(rc))
        } else {
            Ok(())
        }
    }

    pub unsafe fn observe(&self, ctx: *mut mpv_handle, userdata: u64, name: &str, format: c_int) {
        if let Ok(cname) = CString::new(name) {
            let _ = (self.observe_property)(ctx, userdata, cname.as_ptr(), format);
        }
    }
}

/// Extract filmstrip thumbnails entirely in RAM using `MPV_RENDER_API_TYPE_SW` (zero disk writes).
pub fn extract_sw_thumbnails(
    path: &str,
    slot_count: usize,
    thumb_w: usize,
    thumb_h: usize,
    cancel: &std::sync::atomic::AtomicBool,
    pause: &std::sync::atomic::AtomicBool,
    mut on_thumb: impl FnMut(usize, Vec<u8>),
) {
    // Delay 600ms so the main GPU player finishes opening, indexing, and first-frame decode first
    for _ in 0..12 {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    while pause.load(std::sync::atomic::Ordering::Relaxed) {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }

    let Ok(api) = load_api() else {
        return;
    };
    unsafe {
        let mpv = (api.create)();
        if mpv.is_null() {
            return;
        }
        let _ = api.set_opt(mpv, "config", "no");
        let _ = api.set_opt(mpv, "vo", "libmpv");
        let _ = api.set_opt(mpv, "aid", "no");
        let _ = api.set_opt(mpv, "sid", "no");
        let _ = api.set_opt(mpv, "pause", "yes");
        let _ = api.set_opt(mpv, "keep-open", "yes");
        let _ = api.set_opt(mpv, "hwdec", "no");
        let _ = api.set_opt(mpv, "hr-seek", "no");
        let _ = api.set_opt(mpv, "vd-lavc-threads", "1");
        let _ = api.set_opt(mpv, "vd-lavc-fast", "yes");
        let _ = api.set_opt(mpv, "vd-lavc-skiploopfilter", "all");

        if (api.initialize)(mpv) < 0 {
            (api.terminate_destroy)(mpv);
            return;
        }

        let mut render_ctx: *mut mpv_render_context = std::ptr::null_mut();
        let mut init_params = [
            mpv_render_param {
                type_: MPV_RENDER_PARAM_API_TYPE,
                data: MPV_RENDER_API_TYPE_SW.as_ptr() as *mut c_void,
            },
            mpv_render_param {
                type_: MPV_RENDER_PARAM_INVALID,
                data: std::ptr::null_mut(),
            },
        ];
        if (api.render_context_create)(&mut render_ctx, mpv, init_params.as_mut_ptr()) < 0
            || render_ctx.is_null()
        {
            (api.terminate_destroy)(mpv);
            return;
        }

        if api.cmd(mpv, &["loadfile", path, "replace"]).is_err() {
            (api.render_context_free)(render_ctx);
            (api.terminate_destroy)(mpv);
            return;
        }

        // Wait up to 8s for file-loaded
        let mut loaded = false;
        let start = std::time::Instant::now();
        while start.elapsed().as_secs_f32() < 8.0
            && !cancel.load(std::sync::atomic::Ordering::Relaxed)
        {
            let ev = (api.wait_event)(mpv, 0.05);
            if ev.is_null() {
                continue;
            }
            let id = (*ev).event_id;
            if id == MPV_EVENT_FILE_LOADED {
                loaded = true;
                break;
            }
            if id == MPV_EVENT_END_FILE || id == MPV_EVENT_SHUTDOWN {
                break;
            }
        }

        if loaded && !cancel.load(std::sync::atomic::Ordering::Relaxed) {
            let duration = api.get_prop_f64(mpv, "duration").unwrap_or(0.0).max(0.0);
            let mut size = [thumb_w as c_int, thumb_h as c_int];
            let format = b"rgb0\0";
            let mut stride: usize = thumb_w * 4;
            let mut raw = vec![0u8; stride * thumb_h];

            for slot in 0..slot_count {
                while pause.load(std::sync::atomic::Ordering::Relaxed) {
                    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(40));
                }
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                let ratio = if slot_count <= 1 {
                    0.0
                } else {
                    slot as f64 / (slot_count - 1) as f64
                };
                let t = (duration * ratio).min((duration - 0.02).max(0.0));
                let t_str = format!("{t:.3}");
                let _ = api.cmd(mpv, &["seek", &t_str, "absolute+keyframes"]);

                // Wait briefly for seek restart / frame decode
                let seek_wait = std::time::Instant::now();
                while seek_wait.elapsed().as_millis() < 220 {
                    let ev = (api.wait_event)(mpv, 0.015);
                    if !ev.is_null() && (*ev).event_id == MPV_EVENT_PLAYBACK_RESTART {
                        break;
                    }
                }

                let mut render_params = [
                    mpv_render_param {
                        type_: MPV_RENDER_PARAM_SW_SIZE,
                        data: size.as_mut_ptr().cast(),
                    },
                    mpv_render_param {
                        type_: MPV_RENDER_PARAM_SW_FORMAT,
                        data: format.as_ptr() as *mut c_void,
                    },
                    mpv_render_param {
                        type_: MPV_RENDER_PARAM_SW_STRIDE,
                        data: (&mut stride as *mut usize).cast(),
                    },
                    mpv_render_param {
                        type_: MPV_RENDER_PARAM_SW_POINTER,
                        data: (raw.as_mut_ptr() as *mut c_uchar).cast(),
                    },
                    mpv_render_param {
                        type_: MPV_RENDER_PARAM_INVALID,
                        data: std::ptr::null_mut(),
                    },
                ];

                if (api.render_context_render)(render_ctx, render_params.as_mut_ptr()) >= 0 {
                    let mut rgba = raw.clone();
                    for px in rgba.chunks_exact_mut(4) {
                        px[3] = 255;
                    }
                    on_thumb(slot, rgba);
                }
            }
        }

        (api.render_context_free)(render_ctx);
        (api.terminate_destroy)(mpv);
    }
}

#[derive(Clone)]
pub struct AudioAnalysis {
    pub peaks: Vec<f32>,
    pub spec_fps: f32,
    pub spec_bands: usize,
    pub spec_frames: Vec<u8>,
}

/// Fast background audio analyzer using headless libmpv (`ao=pcm`, 8kHz mono s16).
/// Extracts both 220 global waveform peaks and a 32-band 25fps FFT spectrum timeline.
pub fn extract_audio_analysis(path: &str, bars: usize) -> Option<AudioAnalysis> {
    let api = load_api().ok()?;
    let bars = bars.clamp(32, 512);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp_pcm = std::env::temp_dir().join(format!("lighttable_wf_{ts}.pcm"));
    let pcm_str = temp_pcm.to_string_lossy().to_string();

    const SR: usize = 8000;
    unsafe {
        let mpv = (api.create)();
        if mpv.is_null() {
            return None;
        }
        let _ = api.set_opt(mpv, "config", "no");
        let _ = api.set_opt(mpv, "vo", "null");
        let _ = api.set_opt(mpv, "vid", "no");
        let _ = api.set_opt(mpv, "audio-display", "no");
        let _ = api.set_opt(mpv, "ao", "pcm");
        let _ = api.set_opt(mpv, "ao-pcm-waveheader", "no");
        let _ = api.set_opt(mpv, "ao-pcm-file", &pcm_str);
        let _ = api.set_opt(mpv, "audio-channels", "mono");
        let _ = api.set_opt(mpv, "audio-samplerate", "8000");
        let _ = api.set_opt(mpv, "audio-format", "s16");
        let _ = api.set_opt(mpv, "untimed", "yes");
        let _ = api.set_opt(mpv, "osd-level", "0");

        if (api.initialize)(mpv) < 0 {
            (api.terminate_destroy)(mpv);
            let _ = std::fs::remove_file(&temp_pcm);
            return None;
        }

        if api.cmd(mpv, &["loadfile", path, "replace"]).is_ok() {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
            while std::time::Instant::now() < deadline {
                let ev = (api.wait_event)(mpv, 0.05);
                if ev.is_null() {
                    break;
                }
                let id = (*ev).event_id;
                if id == MPV_EVENT_END_FILE || id == MPV_EVENT_SHUTDOWN {
                    break;
                }
            }
        }
        (api.terminate_destroy)(mpv);
    }

    let bytes = std::fs::read(&temp_pcm).ok();
    let _ = std::fs::remove_file(&temp_pcm);
    let bytes = bytes?;
    let sample_count = bytes.len() / 2;
    if sample_count < bars {
        return None;
    }

    // 1) Global 220-bar waveform peaks
    let mut peaks = Vec::with_capacity(bars);
    let mut max_peak = 0.001f32;
    for i in 0..bars {
        let start = (i * sample_count) / bars;
        let end = (((i + 1) * sample_count) / bars)
            .max(start + 1)
            .min(sample_count);
        let mut sum_sq = 0.0f64;
        let mut local_max = 0.0f32;
        for s_idx in start..end {
            let off = s_idx * 2;
            let sample = i16::from_le_bytes([bytes[off], bytes[off + 1]]) as f32 / 32768.0;
            let a = sample.abs();
            if a > local_max {
                local_max = a;
            }
            sum_sq += (sample as f64) * (sample as f64);
        }
        let rms = (sum_sq / (end - start) as f64).sqrt() as f32;
        let val = rms * 0.65 + local_max * 0.35;
        if val > max_peak {
            max_peak = val;
        }
        peaks.push(val);
    }
    for v in &mut peaks {
        *v = ((*v / max_peak).powf(0.85)).clamp(0.06, 1.0);
    }

    // 2) 32-band 25fps FFT spectrum timeline (256-pt radix-2 FFT, 8kHz -> 31.25Hz/bin)
    const SPEC_FPS: usize = 25;
    const SPEC_BANDS: usize = 32;
    const FFT_N: usize = 256;
    let hop = SR / SPEC_FPS; // 320 samples per frame
    let num_frames = (sample_count / hop).min(SPEC_FPS * 1800); // cap at 30 min
    let mut raw_spec = vec![0.0f32; num_frames * SPEC_BANDS];
    let mut band_max = 0.001f32;

    // Precompute Hann window
    let mut hann = [0.0f32; FFT_N];
    for (i, w) in hann.iter_mut().enumerate() {
        *w = 0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / (FFT_N - 1) as f32).cos());
    }
    // Log-spaced bin edges across bins 1..127
    let mut bin_edges = [1usize; SPEC_BANDS + 1];
    for b in 0..=SPEC_BANDS {
        let t = b as f32 / SPEC_BANDS as f32;
        let bin = (1.0 * (126.0f32).powf(t)).round() as usize;
        bin_edges[b] = bin.clamp(1, 127);
    }
    for b in 0..SPEC_BANDS {
        if bin_edges[b + 1] <= bin_edges[b] {
            bin_edges[b + 1] = (bin_edges[b] + 1).min(127);
        }
    }

    let mut re = [0.0f32; FFT_N];
    let mut im = [0.0f32; FFT_N];
    for f in 0..num_frames {
        let base = f * hop;
        for i in 0..FFT_N {
            let s_idx = base + i;
            let sample = if s_idx < sample_count {
                let off = s_idx * 2;
                i16::from_le_bytes([bytes[off], bytes[off + 1]]) as f32 / 32768.0
            } else {
                0.0
            };
            re[i] = sample * hann[i];
            im[i] = 0.0;
        }
        fft_256(&mut re, &mut im);
        for b in 0..SPEC_BANDS {
            let b0 = bin_edges[b];
            let b1 = bin_edges[b + 1].max(b0 + 1).min(128);
            let mut sum = 0.0f32;
            for k in b0..b1 {
                sum += (re[k] * re[k] + im[k] * im[k]).sqrt();
            }
            let avg = sum / (b1 - b0) as f32;
            let v = (1.0 + avg * 18.0).ln();
            if v > band_max {
                band_max = v;
            }
            raw_spec[f * SPEC_BANDS + b] = v;
        }
    }

    let mut spec_frames = Vec::with_capacity(raw_spec.len());
    for v in raw_spec {
        let norm = (v / band_max).powf(0.85).clamp(0.0, 1.0);
        spec_frames.push((norm * 255.0).round() as u8);
    }

    Some(AudioAnalysis {
        peaks,
        spec_fps: SPEC_FPS as f32,
        spec_bands: SPEC_BANDS,
        spec_frames,
    })
}

fn fft_256(re: &mut [f32; 256], im: &mut [f32; 256]) {
    let n = 256usize;
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let ang = -2.0 * std::f32::consts::PI / len as f32;
        let wlen_re = ang.cos();
        let wlen_im = ang.sin();
        let mut i = 0;
        while i < n {
            let mut w_re = 1.0f32;
            let mut w_im = 0.0f32;
            for k in 0..(len / 2) {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + len / 2] * w_re - im[i + k + len / 2] * w_im;
                let v_im = re[i + k + len / 2] * w_im + im[i + k + len / 2] * w_re;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + len / 2] = u_re - v_re;
                im[i + k + len / 2] = u_im - v_im;
                let nw_re = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = nw_re;
            }
            i += len;
        }
        len <<= 1;
    }
}
