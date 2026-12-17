//! Main LIGHT TABLE application: custom frameless window chrome, single/dual/wipe/onion
//! GPU gate viewer, vertical logarithmic zoom rail, and sprocket filmstrip with hover loupe.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use egui::{
    pos2, vec2, Align, Align2, Area, CentralPanel, Color32, Context, CursorIcon, FontFamily,
    FontId, Frame, Id, Key, Layout, Margin, MouseWheelUnit, Order, Panel, Pos2, Rect,
    ResizeDirection, Sense, Stroke, StrokeKind, TextureId, Ui, Vec2, ViewportCommand,
};

use crate::mpv_gl::{GlMpvPlayer, GlProcResolver, MpvEventOut};
use crate::settings::AppSettings;
use crate::source::{
    scan_paths, scan_sequence_folder, MediaEntry, SavedView, SourceKind, THUMB_H, THUMB_W,
};
use crate::theme::{
    apply_theme, format_tc, line_bright, line_color, line_soft, ACCENT, ACCENT_SOFT, DECK, FAINT,
    INK, MUTED, PANEL, PAPER,
};
use crate::updater::{spawn_github_update, spawn_silent_update_check, UpdateMsg};
use crate::win_window::WinWindowController;

const MIN_ZOOM: f32 = 1.0;
const MAX_ZOOM: f32 = 8.0;
const MAX_LIBRARY: usize = 64;
const FPS_OPTIONS: &[f64] = &[12.0, 15.0, 23.976, 24.0, 25.0, 29.97, 30.0, 50.0, 60.0, 120.0];

const CHANGELOG_ENTRIES: &[(&str, &[&str])] = &[
    (
        "v2.4.11",
        &[
            "并排、划像和叠加对比时，可将视频、图片或序列帧拖到 A 屏或 B 屏，悬停时高亮目标屏",
            "修复 Windows 最大化或全屏时仍能从窗口边缘拖动缩放的问题",
        ],
    ),
    (
        "v2.4.10",
        &[
            "在帧间切换 Windows 全屏窗口，保留原画面并减少 OpenGL 进出全屏时的黑闪",
            "精简右下角时间码，点击仍可切换到独立帧数模式",
        ],
    ),
    (
        "v2.4.9",
        &[
            "同步全屏切换与窗口调整，减少进出全屏时画面连跳和边框闪烁",
            "主视频与对比视频按原始比例保持稳定的渲染尺寸，避免缩放窗口时反复清空纹理",
        ],
    ),
    (
        "v2.4.8",
        &[
            "进度条、胶片条和画布快拖时预览关键帧，慢拖和 Shift 微调保持精确，停顿约 90 毫秒或松手时自动对准目标帧",
            "增加前后寻址缓存，优化长视频往返拖动和解码响应",
            "新增 120 fps 选项，播放和交互期间支持高刷重绘",
        ],
    ),
    (
        "v2.4.7",
        &[
            "进度条、音频条、波形、胶片和画布拖动时精确预览当前帧，合并连续定位请求，按住不动或松手时不重复解码",
            "当前时间与总时长同步切换时间码、分秒毫秒和帧数格式，帧数模式隐藏重复计数",
        ],
    ),
    (
        "v2.4.6",
        &[
            "进度条即时跟随指针，松手精确定位，画布黑边也可拖动，时间码旁显示总时长",
        ],
    ),
    (
        "v2.4.5",
        &[
            "彻底移除画布上方的 GATE 标题与分辨率文字，以及画布上下 12px 黑边留白与黑色底框，视频画面 100% 纯净贴边铺满",
        ],
    ),
    (
        "v2.4.4",
        &[
            "修复动态 FBO 宽高独立对齐导致视频画面轻微拉伸与内部黑边的 bug，改为严格按视频原片宽高比等比缩放",
            "移除非全屏/最大化状态下画布上下多余的 28px 黑边留白，最大化时画面撑满整个可用画布",
        ],
    ),
    (
        "v2.4.3",
        &[
            "修复全屏模式会被 Windows 任务栏或 MyDock 栏挡住的问题（全屏启用 HWND_TOPMOST 置顶覆盖，退出全屏自动恢复正常层级）",
            "移除中间视频画布周围的黑色边框与四角框线，只保留纯粹视频画面，彻底消除放大/缩小时的边框跳闪",
        ],
    ),
    (
        "v2.4.2",
        &[
            "重构 mpv 拖拽定位为「单飞合并 Seek（Single-Flight Coalescing）」：同一时刻最多只执行 1 个解码任务，中间过时拖动位置自动合并丢弃，彻底消除大跨度拖动画面冻结与松手延迟",
        ],
    ),
    (
        "v2.4.1",
        &[
            "修复清爽模式拖动进度条时画面不实时更新的 bug（拖动自动暂停、跳过重复帧并按 33ms 节流 seek，实时跟手刷新画面）",
            "限制 mpv 启动预读缓存为 2 秒（demuxer-readahead-secs=2），显著改善刚打开视频瞬间的拖拽跟手度",
        ],
    ),
    (
        "v2.4.0",
        &[
            "新增「清爽进度条 / 胶片缩略图」一键切换（底栏 FPS 右侧），清爽模式收窄底栏释放 60px+ 给画布，且完全不抽缩略图，打开视频秒播秒拖",
            "优化缩略图后台抽帧：延迟 600ms 启动、仅给当前激活视频按需抽图、限制单线程（vd-lavc-threads=1），拖动画面或进度条时自动暂停让路",
        ],
    ),
    (
        "v2.3.9",
        &[
            "重调画布横向拖拽审帧手感：线性精细区扩大至 120px（每 12px 精准步进 1 帧），大幅调慢大跨度加速曲线并降低上限，拖动更稳更跟手",
        ],
    ),
    (
        "v2.3.8",
        &[
            "彻底修复软件挂在后台或最小化时，双击新视频无法弹出到前台的 Windows 前台锁问题（新进程 AllowSetForegroundWindow 移交权限 + IPC 后台线程即时唤醒恢复 + AttachThreadInput 置顶聚焦）",
        ],
    ),
    (
        "v2.3.7",
        &[
            "修复画布空闲悬停时 winit 仍被 Windows 原始鼠标消息（WM_INPUT）唤醒重绘的 bug，彻底消除晃鼠标导致的 GPU 上升",
        ],
    ),
    (
        "v2.3.6",
        &[
            "升级画布空闲悬停策略为「0 重绘」：鼠标在中间画布无按键晃动时不再触发 OpenGL 重绘（GPU 占用直降近 0%），点击/拖拽/滚轮瞬间自动补发精确坐标",
            "顶栏按钮悬停节流至 30Hz，底部胶片时间轴与窗口边缘保持全速丝滑响应",
        ],
    ),
    (
        "v2.3.5",
        &[
            "新增「按窗口物理像素动态 FBO」（小窗口 1:1 点对点省电渲染、放大自动升档至原片清晰度、按 64px 档位防闪烁）",
            "新增画布空闲悬停 WM_MOUSEMOVE 节流，彻底解决鼠标在画布上晃动导致的 20% GPU 空转",
            "快拖审帧（跨度 >5 帧）优化为 35Hz 轻量关键帧 seek，慢拖逐帧保持 60Hz 精确解码，进一步压低拖拽 GPU 占用",
        ],
    ),
    (
        "v2.3.4",
        &[
            "拖拽审帧新增 60Hz（16ms）智能节流 + 动静分离（慢拖精确帧 / 快拖关键帧 / 松手精确停帧），大幅降低拖拽时的 GPU 占用",
            "优化 mpv OpenGL 渲染管线为轻量化硬件采样，并强制开启 VSync、关闭冗余抖动着色器，显著降低播放与悬停时的 GPU 负载",
        ],
    ),
    (
        "v2.3.3",
        &[
            "移除自定义鼠标，全面恢复轻量化 Windows 原生系统指针",
            "限制音频频谱/波形刷新率为 30 FPS，大幅降低播放时的 GPU 占用",
        ],
    ),
    (
        "v2.3.2",
        &[
            "重绘审帧拖拽鼠标为方案 2 原图样式（亮化胶片 3 帧 + 四角取景框 + 橙色竖指针）",
            "修复所有按钮/菜单点击手势（Pointer）、放大抓手（Grab）与窗口边缘缩放（Resize）的触发逻辑，彻底消除抓手与边缘图标混乱",
        ],
    ),
    (
        "v2.3.1",
        &[
            "重构自定义鼠标为 Windows 原生硬件级 HCURSOR（WM_SETCURSOR 驱动），彻底消除掉帧与拖影，0ms 延迟、与系统外部鼠标速度 100% 一致",
        ],
    ),
    (
        "v2.3.0",
        &[
            "新增 LIGHT TABLE 专属「剪辑工作室手势系」高清矢量鼠标（默认/点击/高对比审帧/抓手/缩放 5 态，仅在软件内生效，可在设置中开关）",
            "修复右下角放大/缩小按钮，改为每次精准步进 0.1×",
        ],
    ),
    (
        "v2.2.5",
        &[
            "修复单实例模式下双击新视频时，已打开或最小化的窗口不会自动弹出到前台的问题",
            "修复在所有下拉菜单（最近/专辑/设置/更新说明等）内滚轮滚动时误调音量的问题",
        ],
    ),
    (
        "v2.2.4",
        &[
            "安装/更新完成后自动刷新 Windows 图标缓存（SHChangeNotify + ie4uinit），新图标即时生效",
            "进一步加高播放列表下拉菜单，支持同屏显示更多视频与音频条目",
        ],
    ),
    (
        "v2.2.3",
        &[
            "更换全新「暗房检片灯台 + 橙色指针」多分辨率应用与安装程序图标",
            "设置菜单新增「更新说明」，完整记录 v2.0.0 至今的版本演进",
            "加高素材库下拉菜单高度，支持同时浏览更多视频与音频条目",
        ],
    ),
    (
        "v2.2.2",
        &[
            "新增「专辑 / 播放列表」功能，支持将拖入的音频/视频保存为专辑并一键调用",
            "调慢横向拖拽审帧速度并扩大精细区间，拖动更顺手可控",
        ],
    ),
    (
        "v2.2.1",
        &[
            "音频画布支持一键切换「实时频谱」（64 根对称 FFT 律动 + 慢落峰值条）与「全局波形」",
            "全局波形新增播放头低音律动脉冲",
        ],
    ),
    (
        "v2.2.0",
        &[
            "新增全格式音频直读（MP3 / WAV / FLAC / AAC / M4A / OGG / OPUS / WMA / AIFF）",
            "新增录音棚镜像条形波与底部极简时间轨，左右键快进/快退 ±5 秒",
        ],
    ),
    (
        "v2.1.8 – v2.1.9",
        &[
            "更新安装时永久保留配置文件（settings.ini），最近打开与专辑不再丢失",
            "双击画面改为播放 / 暂停",
            "检测与下载更新时实时显示百分比与 MB 进度",
            "「+ 导入」与「最近」图标移至左上角，移除内置样片",
        ],
    ),
    (
        "v2.1.5 – v2.1.7",
        &[
            "去掉右侧缩放条，中间区域 100% 全宽作为画布；新增 ` 键一键铺满画布",
            "顶栏精简为极简矢量图标 + 设置齿轮菜单，彻底解决窄窗口重叠",
            "放大画面时自动铺满整个画布；修复按 1 键复位与最近打开记录写入",
        ],
    ),
    (
        "v2.1.0 – v2.1.4",
        &[
            "真正无边框全屏 + 底部半透明悬浮控制条 + 2.5 秒静止自动隐藏鼠标",
            "新增配置持久化、最近打开、单/多实例切换、静默更新红点提示",
            "新增按 S 原画质无损 PNG 截图（支持保存或直接复制到剪贴板）",
            "新增按 I 媒体信息 HUD、时间码点击切换、, / . 单帧步进与 Alt+滚轮缩放",
        ],
    ),
    (
        "v2.0.5 – v2.0.8",
        &[
            "内置 GitHub 公开仓库一键自动更新（绕开浏览器 MOTW，免 SmartScreen 警告）",
            "修复最大化拖动标题栏自动还原并跟手拖动，支持 Ctrl+滚轮缩放底部时间轴",
        ],
    ),
    (
        "v2.0.0 – v2.0.4",
        &[
            "全新 Rust + OpenGL + libmpv 原生 GPU 检片台架构，支持 4K 硬解直读",
            "新增播放列表（顺序 / 列循 / 单循）、200% 音量放大与全局滚轮调音量",
            "新增 Caspian 代码签名、免 UAC 用户级单文件安装程序与完整卸载清理",
        ],
    ),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum TimecodeMode {
    Smpte,
    Clock,
    Frames,
}

impl TimecodeMode {
    fn next(self) -> Self {
        match self {
            Self::Smpte => Self::Clock,
            Self::Clock => Self::Frames,
            Self::Frames => Self::Smpte,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Smpte => "Smpte",
            Self::Clock => "Clock",
            Self::Frames => "Frames",
        }
    }

    fn from_str(s: &str) -> Self {
        match s {
            "Clock" => Self::Clock,
            "Frames" => Self::Frames,
            _ => Self::Smpte,
        }
    }

    fn label_cn(self) -> &'static str {
        match self {
            Self::Smpte => "SMPTE 时间码",
            Self::Clock => "分秒毫秒",
            Self::Frames => "帧数",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PlayMode {
    /// 单曲循环
    LoopOne,
    /// 顺序播放（播完末尾停止）
    Sequential,
    /// 列表循环（播完末尾回到第一项）
    LoopAll,
}

impl PlayMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::LoopOne => "LoopOne",
            Self::Sequential => "Sequential",
            Self::LoopAll => "LoopAll",
        }
    }

    fn from_str(s: &str) -> Self {
        match s {
            "Sequential" => Self::Sequential,
            "LoopAll" => Self::LoopAll,
            _ => Self::LoopOne,
        }
    }

    fn next(self) -> Self {
        match self {
            Self::LoopOne => Self::Sequential,
            Self::Sequential => Self::LoopAll,
            Self::LoopAll => Self::LoopOne,
        }
    }

    fn short_label(self) -> &'static str {
        match self {
            Self::LoopOne => "单循",
            Self::Sequential => "顺序",
            Self::LoopAll => "列循",
        }
    }

    fn label_cn(self) -> &'static str {
        match self {
            Self::LoopOne => "单曲循环",
            Self::Sequential => "顺序播放",
            Self::LoopAll => "列表循环",
        }
    }

    fn mpv_loop_file(self) -> bool {
        self == Self::LoopOne
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CompareMode {
    Off,
    SideBySide,
    Wipe,
    Onion,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DropSide {
    A,
    B,
}

impl CompareMode {
    fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::SideBySide => "双屏并排",
            Self::Wipe => "A/B 卷帘",
            Self::Onion => "叠化对比",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpenPopover {
    None,
    Sources,
    Import,
    Recent,
    Albums,
    Settings,
    Changelog,
    Keys,
    ComparePick,
    FpsPick,
}

enum DialogResult {
    Videos(Vec<PathBuf>),
    Audios(Vec<PathBuf>),
    Images(Vec<PathBuf>),
    Folder(PathBuf),
}

struct ScrubDrag {
    start_x: f32,
    start_index: usize,
    badge_pos: Pos2,
    badge_frame: usize,
    delta_frames: isize,
    speed_mult: f32,
    fine: bool,
    width: f32,
}

pub struct LightTableApp {
    gl: Option<std::sync::Arc<glow::Context>>,
    mpv_main: Option<GlMpvPlayer>,
    mpv_compare: Option<GlMpvPlayer>,
    mpv_init_error: Option<String>,

    library: Vec<MediaEntry>,
    next_id: u64,
    active_id: Option<u64>,

    // Primary playback state
    index: usize,
    fps: f64,
    playing: bool,
    play_mode: PlayMode,
    volume: f32,
    muted: bool,
    zoom: f32,
    pan: Vec2,
    gate_size: Vec2,
    last_stage_size: Vec2,
    last_seq_tick: Instant,
    seq_accum: f64,
    suppress_mpv_time_until: Instant,

    // Compare state
    compare_mode: CompareMode,
    compare_id: Option<u64>,
    compare_index: usize,
    compare_playing: bool,
    compare_sync: bool,
    compare_drop_rects: Option<(Rect, Rect)>,
    wipe_ratio: f32,
    onion_alpha: f32,

    // Interactive states
    popover: OpenPopover,
    scrub_drag: Option<ScrubDrag>,
    pan_drag_origin: Option<(Pos2, Vec2, egui::PointerButton)>,
    filmstrip_drag: bool,
    filmstrip_scroll_x: f32,
    filmstrip_zoom: f32,
    loupe: Option<(usize, f32)>,
    zoom_flash_until: Instant,
    hint_until: Instant,
    toast: Option<(String, Instant)>,
    fullscreen: bool,
    win_ctrl: WinWindowController,
    last_pointer_move: Instant,
    last_pointer_pos: Option<Pos2>,

    dialog_tx: mpsc::Sender<DialogResult>,
    dialog_rx: mpsc::Receiver<DialogResult>,
    ipc_rx: mpsc::Receiver<Vec<PathBuf>>,
    update_tx: mpsc::Sender<UpdateMsg>,
    update_rx: mpsc::Receiver<UpdateMsg>,
    update_checking: bool,
    available_update: Option<String>,
    pending_start_drag_at: Option<Instant>,
    settings: AppSettings,
    timecode_mode: TimecodeMode,
    show_info_hud: bool,
    audio_viz_spectrum: bool,
    viz_smooth: [f32; 32],
    viz_peaks: [f32; 32],
    album_name_input: String,
    thumb_pause: std::sync::Arc<std::sync::atomic::AtomicBool>,
    last_scrub_activity: Instant,
    scrub_preview: bool,
}

impl LightTableApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        startup_paths: Vec<PathBuf>,
        ipc_rx: mpsc::Receiver<Vec<PathBuf>>,
    ) -> Self {
        apply_theme(&cc.egui_ctx);

        let settings = AppSettings::load();
        let init_play_mode = PlayMode::from_str(&settings.play_mode);
        let init_tc_mode = TimecodeMode::from_str(&settings.timecode_mode);
        let init_volume = settings.volume;
        let init_muted = settings.muted;
        let init_show_hud = settings.show_info_hud;

        let gl = cc.gl.clone();
        let mut mpv_main = None;
        let mut mpv_compare = None;
        let mut mpv_init_error = None;

        if let (Some(gl_ctx), Some(proc_fn)) = (cc.gl.as_ref(), cc.get_proc_address.as_ref()) {
            let resolver: GlProcResolver = std::sync::Arc::clone(proc_fn);
            match GlMpvPlayer::new(
                gl_ctx,
                std::sync::Arc::clone(&resolver),
                cc.egui_ctx.clone(),
                true,
            ) {
                Ok(mut player) => {
                    player.set_volume(init_volume as f64, init_muted);
                    player.set_loop(init_play_mode.mpv_loop_file());
                    mpv_main = Some(player);
                    if let Ok(mut cmp) =
                        GlMpvPlayer::new(gl_ctx, resolver, cc.egui_ctx.clone(), false)
                    {
                        cmp.set_loop(init_play_mode.mpv_loop_file());
                        mpv_compare = Some(cmp);
                    }
                }
                Err(err) => {
                    mpv_init_error = Some(err);
                }
            }
        }

        let (dialog_tx, dialog_rx) = mpsc::channel();
        let (update_tx, update_rx) = mpsc::channel();
        let now = Instant::now();
        let win_ctrl = WinWindowController::new(cc);

        // Silent background update check on startup (shows subtle dot if newer version exists)
        spawn_silent_update_check(update_tx.clone(), cc.egui_ctx.clone());

        let mut app = Self {
            gl,
            mpv_main,
            mpv_compare,
            mpv_init_error,
            library: Vec::new(),
            next_id: 1,
            active_id: None,
            index: 0,
            fps: 24.0,
            playing: false,
            play_mode: init_play_mode,
            volume: init_volume,
            muted: init_muted,
            zoom: 1.0,
            pan: Vec2::ZERO,
            gate_size: vec2(900.0, 506.0),
            last_stage_size: vec2(900.0, 506.0),
            last_seq_tick: now,
            seq_accum: 0.0,
            suppress_mpv_time_until: now,
            compare_mode: CompareMode::Off,
            compare_id: None,
            compare_index: 0,
            compare_playing: false,
            compare_sync: true,
            compare_drop_rects: None,
            wipe_ratio: 0.5,
            onion_alpha: 0.5,
            popover: OpenPopover::None,
            scrub_drag: None,
            pan_drag_origin: None,
            filmstrip_drag: false,
            filmstrip_scroll_x: 0.0,
            filmstrip_zoom: 1.0,
            loupe: None,
            zoom_flash_until: now,
            hint_until: now + Duration::from_secs(9),
            toast: None,
            fullscreen: false,
            win_ctrl,
            last_pointer_move: now,
            last_pointer_pos: None,
            dialog_tx,
            dialog_rx,
            ipc_rx,
            update_tx,
            update_rx,
            update_checking: false,
            available_update: None,
            pending_start_drag_at: None,
            settings,
            timecode_mode: init_tc_mode,
            show_info_hud: init_show_hud,
            audio_viz_spectrum: true,
            viz_smooth: [0.04; 32],
            viz_peaks: [0.04; 32],
            album_name_input: String::new(),
            thumb_pause: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            last_scrub_activity: now - Duration::from_secs(1),
            scrub_preview: false,
        };

        if !startup_paths.is_empty() {
            app.ingest_dropped_paths(&cc.egui_ctx, &startup_paths);
        }

        app
    }

    fn persist_settings(&mut self) {
        self.settings.volume = self.volume;
        self.settings.muted = self.muted;
        self.settings.play_mode = self.play_mode.as_str().to_string();
        self.settings.timecode_mode = self.timecode_mode.as_str().to_string();
        self.settings.show_info_hud = self.show_info_hud;
        self.settings.save();
    }

    fn record_recent(&mut self, path: PathBuf) {
        self.settings.push_recent(path);
        self.persist_settings();
    }

    fn zoom_one_to_one(&mut self) {
        let target = if let Some(e) = self.active_entry() {
            let ratio_w = e.width as f32 / self.gate_size.x.max(1.0);
            let ratio_h = e.height as f32 / self.gate_size.y.max(1.0);
            ratio_w.max(ratio_h).clamp(MIN_ZOOM, MAX_ZOOM)
        } else {
            1.0
        };
        self.set_view(target, Vec2::ZERO);
        self.show_short_toast(format!("1:1 原始像素 · {:.2}×", self.zoom));
    }

    fn capture_screenshot(&mut self) {
        let Some((kind, entry_path, seq_file)) = self.active_entry().map(|e| {
            (
                e.kind,
                e.path.clone(),
                e.files.get(self.index).cloned(),
            )
        }) else {
            self.show_short_toast("当前没有可截图的画面");
            return;
        };
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let dir = entry_path
            .as_ref()
            .and_then(|p| p.parent().map(PathBuf::from))
            .or_else(|| std::env::var_os("USERPROFILE").map(|u| PathBuf::from(u).join("Pictures")))
            .unwrap_or_else(std::env::temp_dir);
        let stem = entry_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .unwrap_or("LightTable");
        let filename = format!("{stem}_f{:05}_{ts}.png", self.index);
        let dest = dir.join(&filename);

        let saved = match kind {
            SourceKind::Video => self
                .mpv_main
                .as_ref()
                .map(|m| m.screenshot_to_file(&dest.to_string_lossy()))
                .unwrap_or_else(|| Err("libmpv 未就绪".into())),
            SourceKind::Sequence => {
                if let Some(src_path) = seq_file {
                    image::open(&src_path)
                        .and_then(|img| img.save(&dest))
                        .map_err(|e| e.to_string())
                } else {
                    Err("未找到当前序列帧文件".into())
                }
            }
            SourceKind::Audio => {
                self.show_short_toast("音频文件无需截图");
                return;
            }
            SourceKind::Demo => {
                self.show_short_toast("内置样片暂不支持截图");
                return;
            }
        };

        match saved {
            Ok(()) => {
                self.show_toast(format!("已保存原画质截图 · {filename}"));
            }
            Err(e) => self.show_toast(format!("截图失败：{e}")),
        }
    }

    fn capture_screenshot_to_clipboard(&mut self) {
        let Some((kind, seq_file)) = self
            .active_entry()
            .map(|e| (e.kind, e.files.get(self.index).cloned()))
        else {
            self.show_short_toast("当前没有可截图的画面");
            return;
        };
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let temp_png = std::env::temp_dir().join(format!("lighttable_clip_{ts}.png"));

        let saved = match kind {
            SourceKind::Video => self
                .mpv_main
                .as_ref()
                .map(|m| m.screenshot_to_file(&temp_png.to_string_lossy()))
                .unwrap_or_else(|| Err("libmpv 未就绪".into())),
            SourceKind::Sequence => {
                if let Some(src_path) = seq_file {
                    image::open(&src_path)
                        .and_then(|img| img.save(&temp_png))
                        .map_err(|e| e.to_string())
                } else {
                    Err("未找到当前序列帧文件".into())
                }
            }
            SourceKind::Audio => {
                self.show_short_toast("音频文件无需截图");
                return;
            }
            SourceKind::Demo => {
                self.show_short_toast("内置样片暂不支持截图");
                return;
            }
        };

        if let Err(e) = saved {
            self.show_toast(format!("截图失败：{e}"));
            return;
        }

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            let script = r#"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$img = [System.Drawing.Image]::FromFile($env:LT_CLIP_PNG)
[System.Windows.Forms.Clipboard]::SetImage($img)
$img.Dispose()
Remove-Item -LiteralPath $env:LT_CLIP_PNG -Force -ErrorAction SilentlyContinue
"#;
            let res = std::process::Command::new("powershell.exe")
                .creation_flags(CREATE_NO_WINDOW)
                .env("LT_CLIP_PNG", temp_png.to_string_lossy().as_ref())
                .args(["-NoProfile", "-STA", "-ExecutionPolicy", "Bypass", "-Command", script])
                .status();
            match res {
                Ok(st) if st.success() => self.show_toast("已复制当前帧到剪贴板"),
                _ => self.show_toast("复制到剪贴板失败"),
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = std::fs::remove_file(&temp_png);
            self.show_toast("剪贴板截图仅支持 Windows 版本");
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now() + Duration::from_millis(3200)));
    }

    fn show_short_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now() + Duration::from_millis(1100)));
    }

    fn active_entry(&self) -> Option<&MediaEntry> {
        let id = self.active_id?;
        self.library.iter().find(|e| e.id == id)
    }

    fn active_entry_mut(&mut self) -> Option<&mut MediaEntry> {
        let id = self.active_id?;
        self.library.iter_mut().find(|e| e.id == id)
    }

    fn frame_count(&self) -> usize {
        self.active_entry().map(|e| e.count.max(1)).unwrap_or(0)
    }

    fn clamp_pan(zoom: f32, pan: Vec2, gate_size: Vec2) -> Vec2 {
        let max_x = ((zoom - 1.0).max(0.0) * gate_size.x) * 0.5;
        let max_y = ((zoom - 1.0).max(0.0) * gate_size.y) * 0.5;
        vec2(pan.x.clamp(-max_x, max_x), pan.y.clamp(-max_y, max_y))
    }

    fn set_view(&mut self, next_zoom: f32, next_pan: Vec2) {
        let z = next_zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        if (z - self.zoom).abs() > 0.001 {
            self.zoom_flash_until = Instant::now() + Duration::from_millis(1400);
        }
        self.zoom = z;
        self.pan = Self::clamp_pan(z, next_pan, self.gate_size);
    }

    fn reset_view(&mut self) {
        self.set_view(1.0, Vec2::ZERO);
    }

    fn save_current_view(&mut self) {
        let view = SavedView {
            index: self.index,
            fps: self.fps,
            zoom: self.zoom,
            pan: self.pan,
        };
        if let Some(entry) = self.active_entry_mut() {
            entry.saved_view = view;
        }
    }

    fn pause_playback(&mut self) {
        self.playing = false;
        if let Some(mpv) = &mut self.mpv_main {
            mpv.pause();
        }
        if self.compare_sync {
            self.compare_playing = false;
            if let Some(cmp) = &mut self.mpv_compare {
                cmp.pause();
            }
        }
    }

    fn set_play_mode(&mut self, mode: PlayMode) {
        self.play_mode = mode;
        let loop_file = mode.mpv_loop_file();
        if let Some(mpv) = &mut self.mpv_main {
            mpv.set_loop(loop_file);
        }
        if let Some(cmp) = &mut self.mpv_compare {
            cmp.set_loop(loop_file);
        }
        self.persist_settings();
        self.show_short_toast(format!("播放模式 · {}", mode.label_cn()));
    }

    fn cycle_play_mode(&mut self) {
        self.set_play_mode(self.play_mode.next());
    }

    fn activate_entry(&mut self, id: u64) {
        self.activate_entry_with_options(id, false, false);
    }

    fn activate_entry_with_options(&mut self, id: u64, from_start: bool, autoplay: bool) {
        if self.active_id == Some(id) && !from_start {
            if autoplay && !self.playing {
                self.toggle_play();
            }
            return;
        }
        self.pause_playback();
        self.save_current_view();

        let Some(pos) = self.library.iter().position(|e| e.id == id) else {
            return;
        };
        let kind = self.library[pos].kind;
        let title = self.library[pos].title.clone();
        let saved = self.library[pos].saved_view.clone();
        let path_opt = self.library[pos].path.clone();
        let entry_fps = self.library[pos].fps;
        let total = self.library[pos].count.max(1);

        if kind.is_mpv_backed() {
            if let Some(path) = path_opt {
                if let Some(mpv) = &mut self.mpv_main {
                    if let Err(err) = mpv.open(&path.to_string_lossy()) {
                        self.show_toast(err);
                        return;
                    }
                    mpv.set_loop(self.play_mode.mpv_loop_file());
                } else {
                    let reason = self
                        .mpv_init_error
                        .clone()
                        .unwrap_or_else(|| "libmpv 未就绪".into());
                    self.show_toast(reason);
                    return;
                }
            }
        } else if let Some(mpv) = &mut self.mpv_main {
            mpv.stop();
        }

        self.scrub_preview = false;
        self.active_id = Some(id);
        self.fps = if kind.is_mpv_backed() {
            entry_fps
        } else {
            saved.fps
        };
        self.index = if from_start {
            0
        } else {
            saved.index.min(total.saturating_sub(1))
        };
        self.zoom = saved.zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        self.pan = Self::clamp_pan(self.zoom, saved.pan, self.gate_size);
        self.hint_until = Instant::now() + Duration::from_secs(7);

        if kind.is_mpv_backed() && self.index > 0 {
            let t = self.index as f64 / self.fps.max(1.0);
            if let Some(mpv) = &mut self.mpv_main {
                mpv.seek_seconds(t);
            }
        }

        if autoplay {
            self.playing = true;
            self.last_seq_tick = Instant::now();
            self.seq_accum = 0.0;
            if kind.is_mpv_backed() {
                if let Some(mpv) = &mut self.mpv_main {
                    mpv.play();
                }
            }
        }

        self.show_toast(if kind == SourceKind::Demo {
            format!("切回内置样片 · {title}")
        } else {
            format!("切到素材 · {title}")
        });
    }

    fn advance_playlist(&mut self) {
        if self.library.is_empty() {
            self.playing = false;
            return;
        }
        let cur_pos = self
            .active_id
            .and_then(|id| self.library.iter().position(|e| e.id == id))
            .unwrap_or(0);

        if cur_pos + 1 < self.library.len() {
            let next_id = self.library[cur_pos + 1].id;
            self.activate_entry_with_options(next_id, true, true);
        } else if self.play_mode == PlayMode::LoopAll {
            if self.library.len() == 1 {
                self.index = 0;
                self.playing = true;
                self.last_seq_tick = Instant::now();
                self.seq_accum = 0.0;
                if self
                    .active_entry()
                    .map(|e| e.kind.is_mpv_backed())
                    .unwrap_or(false)
                {
                    if let Some(mpv) = &mut self.mpv_main {
                        mpv.seek_seconds(0.0);
                        mpv.play();
                    }
                }
            } else {
                let first_id = self.library[0].id;
                self.activate_entry_with_options(first_id, true, true);
            }
        } else {
            self.playing = false;
            self.show_short_toast("播放列表已播完");
        }
    }

    fn step_playlist(&mut self, dir: isize) {
        if self.library.len() <= 1 {
            return;
        }
        let cur_pos = self
            .active_id
            .and_then(|id| self.library.iter().position(|e| e.id == id))
            .unwrap_or(0);
        let len = self.library.len() as isize;
        let next_pos = (cur_pos as isize + dir).rem_euclid(len) as usize;
        let next_id = self.library[next_pos].id;
        let was_playing = self.playing;
        self.activate_entry_with_options(next_id, true, was_playing);
    }

    fn move_entry(&mut self, id: u64, dir: isize) {
        let Some(pos) = self.library.iter().position(|e| e.id == id) else {
            return;
        };
        let target = pos as isize + dir;
        if target < 0 || target >= self.library.len() as isize {
            return;
        }
        self.library.swap(pos, target as usize);
    }

    fn push_entry(&mut self, entry: MediaEntry) {
        self.pause_playback();
        self.save_current_view();

        let id = entry.id;
        let kind = entry.kind;
        let fps = entry.fps;
        let path_opt = entry.path.clone();
        if let Some(p) = path_opt.clone() {
            self.record_recent(p);
        }

        if self.library.len() >= MAX_LIBRARY {
            let remove_idx = if self.library.first().map(|e| Some(e.id)) == Some(self.active_id) {
                1.min(self.library.len() - 1)
            } else {
                0
            };
            self.library.remove(remove_idx);
        }

        self.library.push(entry);
        self.active_id = Some(id);
        self.filmstrip_drag = false;
        self.scrub_drag = None;
        self.scrub_preview = false;
        self.pan_drag_origin = None;
        self.index = 0;
        self.fps = fps;
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.hint_until = Instant::now() + Duration::from_secs(9);

        if kind.is_mpv_backed() {
            if let (Some(path), Some(mpv)) = (path_opt, self.mpv_main.as_mut()) {
                match mpv.open(&path.to_string_lossy()) {
                    Ok(()) => mpv.set_loop(self.play_mode.mpv_loop_file()),
                    Err(err) => self.show_toast(err),
                }
            } else if let Some(err) = self.mpv_init_error.clone() {
                self.show_toast(err);
            }
        } else if let Some(mpv) = &mut self.mpv_main {
            mpv.stop();
        }
    }

    fn remove_entry(&mut self, id: u64) {
        if self.compare_id == Some(id) {
            self.compare_id = None;
            if let Some(cmp) = &mut self.mpv_compare {
                cmp.stop();
            }
        }
        let was_active = self.active_id == Some(id);
        self.library.retain(|e| e.id != id);
        if was_active {
            self.pause_playback();
            if let Some(first_id) = self.library.first().map(|e| e.id) {
                self.active_id = None;
                self.activate_entry(first_id);
            } else {
                self.active_id = None;
                self.index = 0;
                if let Some(mpv) = &mut self.mpv_main {
                    mpv.stop();
                }
            }
        }
    }

    fn load_demo(&mut self, ctx: &Context) {
        if let Some(existing) = self
            .library
            .iter()
            .find(|e| e.kind == SourceKind::Demo)
            .map(|e| e.id)
        {
            self.activate_entry(existing);
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        let entry = MediaEntry::new_demo(id, ctx.clone());
        self.push_entry(entry);
        self.show_toast("已载入内置序列帧 · 潮汐");
    }

    fn load_video_path(&mut self, ctx: &Context, path: PathBuf) {
        if self.mpv_main.is_none() {
            let msg = self
                .mpv_init_error
                .clone()
                .unwrap_or_else(|| "未找到 libmpv-2.dll，无法解码视频".into());
            self.show_toast(msg);
            return;
        }
        let title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("影片")
            .to_string();
        let id = self.next_id;
        self.next_id += 1;
        let entry = MediaEntry::new_video(id, path, title, ctx.clone());
        self.push_entry(entry);
    }

    fn load_sequence_paths(&mut self, ctx: &Context, files: Vec<PathBuf>, title: String) {
        let id = self.next_id;
        self.next_id += 1;
        match MediaEntry::new_sequence(id, files, title, ctx.clone()) {
            Ok(entry) => {
                let count = entry.count;
                let w = entry.width;
                let h = entry.height;
                self.push_entry(entry);
                self.show_toast(format!("已载入 {count} 帧序列 · {w} × {h}"));
            }
            Err(err) => self.show_toast(err),
        }
    }

    fn load_video_paths(&mut self, ctx: &Context, paths: Vec<PathBuf>) {
        self.import_videos(ctx, paths, None);
    }

    fn import_videos(&mut self, ctx: &Context, paths: Vec<PathBuf>, side: Option<DropSide>) {
        if paths.is_empty() {
            return;
        }
        if side == Some(DropSide::B) && self.mpv_compare.is_none() {
            self.show_toast("B 屏视频解码器未就绪");
            return;
        }
        if side != Some(DropSide::B) && self.mpv_main.is_none() {
            let msg = self
                .mpv_init_error
                .clone()
                .unwrap_or_else(|| "未找到 libmpv-2.dll，无法解码视频".into());
            self.show_toast(msg);
            return;
        }
        let count = paths.len();
        let mut first_new_id = None;
        for path in paths.into_iter().take(MAX_LIBRARY) {
            let title = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("影片")
                .to_string();
            let id = self.next_id;
            self.next_id += 1;
            if first_new_id.is_none() {
                first_new_id = Some(id);
            }
            if side.is_some() {
                self.make_compare_room(first_new_id);
            } else if self.library.len() >= MAX_LIBRARY {
                let remove_idx = if self.library.first().map(|e| Some(e.id)) == Some(self.active_id)
                {
                    1.min(self.library.len() - 1)
                } else {
                    0
                };
                self.library.remove(remove_idx);
            }
            self.settings.push_recent(path.clone());
            let entry = MediaEntry::new_video(id, path, title, ctx.clone());
            self.library.push(entry);
        }
        self.persist_settings();
        if let Some(id) = first_new_id {
            if let Some(side) = side {
                self.assign_drop(id, side);
            } else {
                self.activate_entry_with_options(id, true, false);
            }
        }
        if count > 1 {
            self.show_toast(format!("已添加 {count} 个视频到播放列表"));
        }
    }

    fn load_audio_paths(&mut self, ctx: &Context, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        if self.mpv_main.is_none() {
            let msg = self
                .mpv_init_error
                .clone()
                .unwrap_or_else(|| "未找到 libmpv-2.dll，无法解码音频".into());
            self.show_toast(msg);
            return;
        }
        let count = paths.len();
        let mut first_new_id = None;
        for path in paths.into_iter().take(MAX_LIBRARY) {
            let title = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("音频")
                .to_string();
            let id = self.next_id;
            self.next_id += 1;
            if first_new_id.is_none() {
                first_new_id = Some(id);
            }
            if self.library.len() >= MAX_LIBRARY {
                let remove_idx = if self.library.first().map(|e| Some(e.id)) == Some(self.active_id)
                {
                    1.min(self.library.len() - 1)
                } else {
                    0
                };
                self.library.remove(remove_idx);
            }
            self.settings.push_recent(path.clone());
            let entry = MediaEntry::new_audio(id, path, title, ctx.clone());
            self.library.push(entry);
        }
        self.persist_settings();
        if let Some(id) = first_new_id {
            self.activate_entry_with_options(id, true, true);
        }
        if count > 1 {
            self.show_toast(format!("已添加 {count} 个音频到播放列表"));
        }
    }

    // Protect both current sources and the first item of a multi-file drop.
    fn make_compare_room(&mut self, first: Option<u64>) {
        if self.library.len() >= MAX_LIBRARY {
            if let Some(i) = self.library.iter().position(|entry| {
                let id = Some(entry.id);
                id != self.active_id && id != self.compare_id && id != first
            }) {
                self.library.remove(i);
            }
        }
    }

    fn assign_drop(&mut self, id: u64, side: DropSide) {
        match side {
            DropSide::A => self.activate_entry_with_options(id, true, false),
            DropSide::B => self.select_compare_entry(Some(id)),
        }
        if self.compare_sync {
            self.sync_compare_to_frame(self.index);
        }
    }

    fn drop_target(&self, ctx: &Context) -> Option<(DropSide, Rect)> {
        if self.compare_mode == CompareMode::Off {
            return None;
        }
        let (a, b) = self.compare_drop_rects?;
        let pos = self.win_ctrl.cursor_client_pos(ctx)?;
        Some(if pos.x >= (a.right() + b.left()) * 0.5 {
            (DropSide::B, b)
        } else {
            (DropSide::A, a)
        })
    }

    fn ingest_dropped_paths(&mut self, ctx: &Context, paths: &[PathBuf]) {
        self.import_paths(ctx, paths, None);
    }

    fn import_paths(&mut self, ctx: &Context, paths: &[PathBuf], side: Option<DropSide>) {
        let scan = scan_paths(paths);
        if !scan.videos.is_empty() {
            self.import_videos(ctx, scan.videos, side);
            return;
        }
        if !scan.audios.is_empty() && (side.is_none() || scan.images.is_empty()) {
            self.load_audio_paths(ctx, scan.audios);
            return;
        }
        if !scan.images.is_empty() {
            let label = format!("拖入 · {} 帧", scan.images.len());
            if let Some(side) = side {
                let id = self.next_id;
                match MediaEntry::new_sequence(id, scan.images, label, ctx.clone()) {
                    Ok(entry) => {
                        self.next_id += 1;
                        self.make_compare_room(None);
                        self.library.push(entry);
                        self.assign_drop(id, side);
                    }
                    Err(err) => self.show_toast(err),
                }
            } else {
                self.load_sequence_paths(ctx, scan.images, label);
            }
            return;
        }
        self.show_toast("这个位置没有可读取的视频、音频或图片");
    }

    fn select_compare_entry(&mut self, id: Option<u64>) {
        self.compare_id = id;
        self.compare_index = self.index;
        self.compare_playing = false;
        if let Some(cmp) = &mut self.mpv_compare {
            cmp.stop();
        }
        let Some(target_id) = id else {
            return;
        };
        if let Some(entry) = self.library.iter().find(|e| e.id == target_id) {
            if entry.kind == SourceKind::Video {
                if let (Some(path), Some(cmp)) = (entry.path.as_ref(), self.mpv_compare.as_mut()) {
                    let _ = cmp.open(&path.to_string_lossy());
                    cmp.set_loop(self.play_mode.mpv_loop_file());
                    if self.compare_sync {
                        let t = self.index as f64 / self.fps.max(1.0);
                        cmp.seek_seconds(t);
                    }
                }
            }
        }
    }

    fn scrub_to_frame(&mut self, target: usize, fine: bool, finished: bool) {
        if target == self.index {
            if fine || finished {
                self.settle_scrub();
            }
            return;
        }
        let now = Instant::now();
        let frames = target.abs_diff(self.index);
        let jump_secs = frames as f64 / self.fps.max(1.0);
        let elapsed = now.duration_since(self.last_scrub_activity).as_secs_f64();
        self.last_scrub_activity = now;
        // Keep short inspections exact even at high pointer sample rates.
        let rapid = frames > 5 && jump_secs >= 0.25 && elapsed < 0.05
            && jump_secs > 30.0 * elapsed;
        let exact = finished || fine || !(jump_secs > 1.5 || rapid);
        self.seek_frame_mode(target, exact);
    }

    fn settle_scrub(&mut self) {
        if self.scrub_preview {
            self.seek_frame(self.index);
        }
    }

    fn seek_frame(&mut self, target_frame: usize) {
        self.seek_frame_mode(target_frame, true);
    }

    fn seek_frame_mode(&mut self, target_frame: usize, exact: bool) {
        self.scrub_preview = !exact;
        let total = self.frame_count();
        if total == 0 {
            return;
        }
        let next = target_frame.min(total - 1);
        self.index = next;
        if self
            .active_entry()
            .map(|e| e.kind.is_mpv_backed())
            .unwrap_or(false)
        {
            let secs = next as f64 / self.fps.max(1.0);
            self.suppress_mpv_time_until = Instant::now() + Duration::from_millis(140);
            if let Some(mpv) = &mut self.mpv_main {
                mpv.seek_seconds_mode(secs, exact);
            }
        }
        if self.compare_sync && self.compare_mode != CompareMode::Off {
            self.sync_compare_to_frame_mode(next, exact);
        }
    }

    fn sync_volume(&mut self) {
        let (v, m) = (self.volume as f64, self.muted);
        if let Some(mpv) = &mut self.mpv_main {
            mpv.set_volume(v, m);
        }
    }

    fn adjust_volume(&mut self, delta: f32) {
        if delta.abs() < 0.01 {
            return;
        }
        if delta > 0.0 && self.muted {
            self.muted = false;
        }
        self.volume = (self.volume + delta).clamp(0.0, 200.0);
        self.sync_volume();
        if self.muted || self.volume <= 0.0 {
            self.show_short_toast("音量 · 静音 (0%)");
        } else if self.volume > 100.0 {
            self.show_short_toast(format!("音量放大 · {:.0}%", self.volume));
        } else {
            self.show_short_toast(format!("音量 · {:.0}%", self.volume));
        }
    }

    fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        self.sync_volume();
        if self.muted {
            self.show_short_toast("已静音");
        } else {
            self.show_short_toast(format!("音量 · {:.0}%", self.volume));
        }
    }

    fn sync_compare_to_frame(&mut self, target_frame: usize) {
        self.sync_compare_to_frame_mode(target_frame, true);
    }

    fn sync_compare_to_frame_mode(&mut self, target_frame: usize, exact: bool) {
        let Some(cid) = self.compare_id else {
            return;
        };
        let Some((ckind, ccount, cfps)) = self
            .library
            .iter()
            .find(|e| e.id == cid)
            .map(|e| (e.kind, e.count.max(1), e.fps.max(1.0)))
        else {
            return;
        };
        let clamped = target_frame.min(ccount - 1);
        self.compare_index = clamped;
        if ckind.is_mpv_backed() {
            if let Some(cmp) = &mut self.mpv_compare {
                cmp.seek_seconds_mode(clamped as f64 / cfps, exact);
            }
        }
    }

    fn step_frames(&mut self, delta: isize) {
        let total = self.frame_count();
        if total == 0 {
            return;
        }
        if self.active_entry().map(|e| e.kind) == Some(SourceKind::Audio) {
            let step_ticks = if delta.abs() >= 10 {
                delta.signum() * 1000 // ±10s with Shift
            } else {
                delta.signum() * 500 // ±5s normal
            };
            let next = (self.index as isize + step_ticks).clamp(0, (total as isize) - 1) as usize;
            self.seek_frame(next);
            return;
        }
        self.pause_playback();
        let cur = self.index as isize;
        let next = (cur + delta).clamp(0, (total as isize) - 1) as usize;
        if self.scrub_preview {
            self.seek_frame(next);
        } else if self.active_entry().map(|e| e.kind) == Some(SourceKind::Video) && delta.abs() <= 10 {
            self.index = next;
            self.suppress_mpv_time_until = Instant::now() + Duration::from_millis(140);
            if let Some(mpv) = &mut self.mpv_main {
                mpv.step(delta as i32);
            }
            if self.compare_sync && self.compare_mode != CompareMode::Off {
                self.sync_compare_to_frame(next);
            }
        } else {
            self.seek_frame(next);
        }
    }

    fn toggle_play(&mut self) {
        let Some(kind) = self.active_entry().map(|e| e.kind) else {
            return;
        };
        self.settle_scrub();
        self.playing = !self.playing;
        let total = self.frame_count();
        if self.playing {
            if self.index + 1 >= total {
                self.seek_frame(0);
            }
            self.last_seq_tick = Instant::now();
            self.seq_accum = 0.0;
            if kind.is_mpv_backed() {
                if let Some(mpv) = &mut self.mpv_main {
                    mpv.play();
                }
            }
            if self.compare_sync && self.compare_mode != CompareMode::Off {
                self.compare_playing = true;
                if let Some(cmp) = &mut self.mpv_compare {
                    cmp.play();
                }
            }
        } else {
            if kind.is_mpv_backed() {
                if let Some(mpv) = &mut self.mpv_main {
                    mpv.pause();
                }
            }
            if self.compare_sync {
                self.compare_playing = false;
                if let Some(cmp) = &mut self.mpv_compare {
                    cmp.pause();
                }
            }
        }
    }

    fn spawn_pick_audio(&self) {
        let tx = self.dialog_tx.clone();
        std::thread::spawn(move || {
            let files = rfd::FileDialog::new()
                .set_title("打开音频（支持多选加入播放列表）")
                .add_filter(
                    "音频",
                    &[
                        "mp3", "wav", "flac", "aac", "m4a", "ogg", "opus", "wma", "aiff", "aif",
                        "alac", "mka",
                    ],
                )
                .add_filter("所有文件", &["*"])
                .pick_files();
            if let Some(list) = files {
                if !list.is_empty() {
                    let _ = tx.send(DialogResult::Audios(list));
                }
            }
        });
    }

    fn spawn_pick_video(&self) {
        let tx = self.dialog_tx.clone();
        std::thread::spawn(move || {
            let files = rfd::FileDialog::new()
                .set_title("打开影片（支持多选加入播放列表）")
                .add_filter(
                    "影片",
                    &[
                        "mp4", "mov", "webm", "m4v", "mkv", "avi", "wmv", "flv", "ts", "mts",
                        "m2ts", "mxf", "mpg", "mpeg", "3gp", "ogv", "rmvb", "vob",
                    ],
                )
                .add_filter("所有文件", &["*"])
                .pick_files();
            if let Some(list) = files {
                if !list.is_empty() {
                    let _ = tx.send(DialogResult::Videos(list));
                }
            }
        });
    }

    fn spawn_pick_images(&self) {
        let tx = self.dialog_tx.clone();
        std::thread::spawn(move || {
            let files = rfd::FileDialog::new()
                .set_title("打开序列帧图片")
                .add_filter(
                    "序列帧图片",
                    &[
                        "png", "jpg", "jpeg", "webp", "bmp", "gif", "tiff", "tif", "tga", "exr",
                        "hdr",
                    ],
                )
                .pick_files();
            if let Some(list) = files {
                if !list.is_empty() {
                    let _ = tx.send(DialogResult::Images(list));
                }
            }
        });
    }

    fn spawn_pick_folder(&self) {
        let tx = self.dialog_tx.clone();
        std::thread::spawn(move || {
            if let Some(dir) = rfd::FileDialog::new()
                .set_title("打开序列帧文件夹")
                .pick_folder()
            {
                let _ = tx.send(DialogResult::Folder(dir));
            }
        });
    }

    fn handle_shortcuts(&mut self, ctx: &Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let mut toggle_play = false;
        let mut step_by: Option<isize> = None;
        let mut go_home = false;
        let mut go_end = false;
        let mut zoom_mul: Option<f32> = None;
        let mut zoom_exact: Option<f32> = None;
        let mut zoom_1to1 = false;
        let mut reset_v = false;
        let mut toggle_fill = false;
        let mut toggle_fs = false;
        let mut escape = false;
        let mut vol_delta: f32 = 0.0;
        let mut toggle_mute = false;
        let mut toggle_hud = false;
        let mut do_screenshot = false;

        ctx.input(|i| {
            let shift = i.modifiers.shift;
            if i.key_pressed(Key::Space) {
                toggle_play = true;
            }
            if i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::Period) {
                step_by = Some(if shift { 10 } else { 1 });
            }
            if i.key_pressed(Key::ArrowLeft) || i.key_pressed(Key::Comma) {
                step_by = Some(if shift { -10 } else { -1 });
            }
            if i.key_pressed(Key::ArrowUp) {
                vol_delta += 5.0;
            }
            if i.key_pressed(Key::ArrowDown) {
                vol_delta -= 5.0;
            }
            if i.key_pressed(Key::M) {
                toggle_mute = true;
            }
            if i.key_pressed(Key::I) {
                toggle_hud = true;
            }
            if i.key_pressed(Key::S) && !i.modifiers.ctrl && !i.modifiers.alt {
                do_screenshot = true;
            }
            if i.key_pressed(Key::Home) {
                go_home = true;
            }
            if i.key_pressed(Key::End) {
                go_end = true;
            }
            if i.key_pressed(Key::Num1) {
                reset_v = true;
            }
            if i.key_pressed(Key::Num2) {
                zoom_exact = Some(2.0);
            }
            if i.key_pressed(Key::Num3) {
                zoom_exact = Some(3.0);
            }
            if i.key_pressed(Key::Num4) {
                zoom_exact = Some(4.0);
            }
            if i.key_pressed(Key::Num0) {
                reset_v = true;
            }
            if i.key_pressed(Key::Backtick) {
                toggle_fill = true;
            }
            if i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals) {
                zoom_mul = Some(1.25);
            }
            if i.key_pressed(Key::Minus) {
                zoom_mul = Some(1.0 / 1.25);
            }
            if i.key_pressed(Key::F)
                || i.key_pressed(Key::F11)
                || (i.modifiers.alt && i.key_pressed(Key::Enter))
            {
                toggle_fs = true;
            }
            if i.key_pressed(Key::Escape) {
                escape = true;
            }
        });

        if toggle_play {
            self.toggle_play();
        }
        if let Some(d) = step_by {
            self.step_frames(d);
        }
        if vol_delta.abs() > 0.01 {
            self.adjust_volume(vol_delta);
        }
        if toggle_mute {
            self.toggle_mute();
        }
        if toggle_hud {
            self.show_info_hud = !self.show_info_hud;
            if self.show_info_hud {
                if let Some(mpv) = &mut self.mpv_main {
                    mpv.refresh_hwdec();
                }
            }
            self.persist_settings();
        }
        if do_screenshot {
            if self.settings.screenshot_to_clipboard {
                self.capture_screenshot_to_clipboard();
            } else {
                self.capture_screenshot();
            }
        }
        if go_home {
            self.pause_playback();
            self.seek_frame(0);
        }
        if go_end {
            let end = self.frame_count().saturating_sub(1);
            self.pause_playback();
            self.seek_frame(end);
        }
        if zoom_1to1 {
            self.zoom_one_to_one();
        }
        if let Some(z) = zoom_exact {
            let p = self.pan;
            self.set_view(z, p);
        }
        if let Some(m) = zoom_mul {
            let z = self.zoom * m;
            let p = self.pan;
            self.set_view(z, p);
        }
        if reset_v {
            self.reset_view();
        }
        if toggle_fill {
            if self.zoom > 1.01 {
                self.reset_view();
                self.show_short_toast("画面适配窗口 (1.0×)");
            } else {
                let aspect = self
                    .active_entry()
                    .map(|e| e.width.max(1) as f32 / e.height.max(1) as f32)
                    .unwrap_or(16.0 / 9.0);
                let sw = self.last_stage_size.x.max(120.0);
                let sh = self.last_stage_size.y.max(90.0);
                let fit_w = sw.min(sh * aspect);
                let fit_h = fit_w / aspect;
                let fill_zoom = (sw / fit_w.max(1.0))
                    .max(sh / fit_h.max(1.0))
                    .clamp(1.01, MAX_ZOOM);
                self.set_view(fill_zoom, Vec2::ZERO);
                self.show_short_toast(format!("画面铺满画布 ({:.2}×)", self.zoom));
            }
        }
        if toggle_fs {
            self.win_ctrl.toggle_fullscreen(ctx);
        }
        if escape {
            if self.popover != OpenPopover::None {
                self.popover = OpenPopover::None;
            } else if self.win_ctrl.fullscreen {
                self.win_ctrl.set_fullscreen(ctx, false);
            }
        }
    }

    /// Global mouse wheel:
    /// - Plain wheel adjusts volume anywhere on the window (0%~200%).
    /// - Ctrl + wheel zooms the bottom timeline/filmstrip (1.0x~16.0x) for fast seeking.
    /// - Alt + wheel smoothly zooms the video canvas (1.0x~8.0x).
    fn handle_global_wheel_volume(&mut self, ctx: &Context) {
        if self.popover != OpenPopover::None {
            return;
        }
        let (wheel_vol_delta, timeline_zoom_steps, view_zoom_steps) = ctx.input(|i| {
            if i.modifiers.shift {
                return (0.0, 0.0, 0.0);
            }
            let mut vol_sum = 0.0f32;
            let mut zoom_sum = 0.0f32;
            let mut view_sum = 0.0f32;
            for ev in &i.events {
                if let egui::Event::MouseWheel { unit, delta, .. } = ev {
                    if delta.y.abs() >= delta.x.abs() && delta.y.abs() > 0.001 {
                        if i.modifiers.ctrl {
                            zoom_sum += match unit {
                                MouseWheelUnit::Line => delta.y,
                                MouseWheelUnit::Point => delta.y * 0.025,
                                MouseWheelUnit::Page => delta.y * 3.0,
                            };
                        } else if i.modifiers.alt {
                            view_sum += match unit {
                                MouseWheelUnit::Line => delta.y,
                                MouseWheelUnit::Point => delta.y * 0.025,
                                MouseWheelUnit::Page => delta.y * 3.0,
                            };
                        } else {
                            vol_sum += match unit {
                                MouseWheelUnit::Line => delta.y * 5.0,
                                MouseWheelUnit::Point => delta.y * 0.12,
                                MouseWheelUnit::Page => delta.y * 20.0,
                            };
                        }
                    }
                }
            }
            (vol_sum, zoom_sum, view_sum)
        });
        if timeline_zoom_steps.abs() > 0.01 {
            let next_zoom = (self.filmstrip_zoom * (timeline_zoom_steps * 0.22).exp())
                .clamp(1.0, 16.0);
            if (next_zoom - self.filmstrip_zoom).abs() > 0.005 {
                self.filmstrip_zoom = next_zoom;
                if next_zoom <= 1.02 {
                    self.filmstrip_scroll_x = 0.0;
                    self.show_short_toast("进度条缩放 · 全局适配 (1.0×)");
                } else {
                    self.show_short_toast(format!("进度条缩放 · {:.1}×", next_zoom));
                }
            }
        } else if view_zoom_steps.abs() > 0.01 {
            let next_zoom = (self.zoom * (view_zoom_steps * 0.14).exp()).clamp(MIN_ZOOM, MAX_ZOOM);
            let pan = self.pan;
            self.set_view(next_zoom, pan);
        } else if wheel_vol_delta.abs() > 0.01 {
            self.adjust_volume(wheel_vol_delta);
        }
    }

    fn tick_updates(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.win_ctrl.ensure_hwnd(frame);
        self.win_ctrl.ensure_initial_fit(ctx);

        if let Some(at) = self.pending_start_drag_at {
            if Instant::now() >= at {
                self.pending_start_drag_at = None;
                if ctx.input(|i| i.pointer.primary_down()) {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(8));
            }
        }

        // Single-instance IPC: open paths forwarded from a second launch and bring window to front
        while let Ok(paths) = self.ipc_rx.try_recv() {
            if !paths.is_empty() {
                self.ingest_dropped_paths(ctx, &paths);
            }
            self.win_ctrl.bring_to_front(ctx);
        }

        // GitHub self-updater notifications
        while let Ok(msg) = self.update_rx.try_recv() {
            match msg {
                UpdateMsg::Status(s) => {
                    self.toast = Some((s, Instant::now() + Duration::from_secs(30)));
                }
                UpdateMsg::Available(ver) => {
                    self.available_update = Some(ver);
                }
                UpdateMsg::Done(s) => {
                    self.update_checking = false;
                    self.available_update = None;
                    self.show_toast(s);
                }
                UpdateMsg::Error(e) => {
                    self.update_checking = false;
                    self.show_toast(e);
                }
            }
        }

        if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
            if self
                .last_pointer_pos
                .map(|prev| (prev - pos).length() > 1.5)
                .unwrap_or(true)
            {
                self.last_pointer_pos = Some(pos);
                self.last_pointer_move = Instant::now();
            }
        }

        // File dialogs
        while let Ok(res) = self.dialog_rx.try_recv() {
            match res {
                DialogResult::Videos(list) => {
                    if list.len() == 1 {
                        self.load_video_path(ctx, list.into_iter().next().unwrap());
                    } else {
                        self.load_video_paths(ctx, list);
                    }
                }
                DialogResult::Audios(list) => {
                    self.load_audio_paths(ctx, list);
                }
                DialogResult::Images(list) => {
                    let title = format!("序列帧 · {}", list.len());
                    self.load_sequence_paths(ctx, list, title);
                }
                DialogResult::Folder(dir) => {
                    let files = scan_sequence_folder(&dir);
                    if files.is_empty() {
                        self.show_toast("该文件夹里没有可读取的图片序列");
                    } else {
                        let name = dir.file_name().and_then(|s| s.to_str()).unwrap_or("文件夹");
                        let title = format!("{name} · {} 帧", files.len());
                        self.load_sequence_paths(ctx, files, title);
                    }
                }
            }
        }

        // OS Drag & drop
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        if !dropped.is_empty() {
            let side = self.drop_target(ctx).map(|(side, _)| side);
            self.import_paths(ctx, &dropped, side);
        }

        let pixelated = self.zoom >= 4.0;
        for entry in &mut self.library {
            entry.poll_worker(pixelated);
        }

        // Poll primary mpv events & render FBO
        let mut toast_to_show: Option<String> = None;
        let was_playing_before_poll = self.playing;
        let mut mpv_hit_eof = false;
        let events = match &mut self.mpv_main {
            Some(mpv) => {
                mpv.ensure_registered(frame);
                mpv.poll_events()
            }
            None => Vec::new(),
        };
        {
            for ev in events {
                match ev {
                    MpvEventOut::Loaded(meta) => {
                        if let Some(entry) = self
                            .library
                            .iter_mut()
                            .find(|e| Some(e.id) == self.active_id && e.kind.is_mpv_backed())
                        {
                            if entry.kind == SourceKind::Audio {
                                entry.fps = 100.0;
                                entry.duration = meta.duration;
                                entry.count = ((meta.duration * 100.0).round() as usize).max(1);
                                let codec = if meta.audio_codec.is_empty() {
                                    "AUDIO".into()
                                } else {
                                    meta.audio_codec.to_uppercase()
                                };
                                let sr = if meta.audio_samplerate > 0 {
                                    format!("{:.1} kHz", meta.audio_samplerate as f64 / 1000.0)
                                } else {
                                    String::new()
                                };
                                entry.color_spec = format!("{codec} {sr}").trim().to_string();
                                self.fps = 100.0;
                                toast_to_show = Some(format!(
                                    "已载入音频 · {} · {:.1}s",
                                    entry.color_spec, meta.duration
                                ));
                            } else {
                                entry.width = meta.width;
                                entry.height = meta.height;
                                entry.fps = meta.fps;
                                entry.duration = meta.duration;
                                entry.count = meta.frame_count;
                                entry.color_spec =
                                    format!("{} {}", meta.pixelformat, meta.colormatrix)
                                        .trim()
                                        .to_uppercase();
                                self.fps = meta.fps;
                                toast_to_show = Some(format!(
                                    "已载入 · {} × {} · {:.2} FPS",
                                    meta.width, meta.height, meta.fps
                                ));
                            }
                        }
                    }
                    MpvEventOut::Error(err) => toast_to_show = Some(err),
                    MpvEventOut::TimePos(t) => {
                        if !self.filmstrip_drag && self.scrub_drag.is_none()
                            && Instant::now() >= self.suppress_mpv_time_until
                            && self
                                .active_entry()
                                .map(|e| e.kind.is_mpv_backed())
                                .unwrap_or(false)
                        {
                            let total = self.frame_count();
                            let next = ((t * self.fps).round().max(0.0) as usize)
                                .min(total.saturating_sub(1));
                            self.index = next;
                            if self.compare_sync {
                                self.compare_index = next;
                            }
                        }
                    }
                    MpvEventOut::Paused(paused) => {
                        if self
                            .active_entry()
                            .map(|e| e.kind.is_mpv_backed())
                            .unwrap_or(false)
                        {
                            self.playing = !paused;
                        }
                    }
                    MpvEventOut::Eof(eof) => {
                        if eof && !self.play_mode.mpv_loop_file() {
                            mpv_hit_eof = true;
                        }
                    }
                    MpvEventOut::Fps(f) => {
                        self.fps = f;
                        if let Some(entry) = self.active_entry_mut() {
                            entry.fps = f;
                        }
                    }
                    MpvEventOut::Size(w, h) => {
                        if let Some(entry) = self.active_entry_mut() {
                            entry.width = w;
                            entry.height = h;
                        }
                    }
                }
            }
            if let (Some(mpv), Some(gl)) = (&mut self.mpv_main, &self.gl) {
                mpv.render_if_needed(gl, pixelated);
            }
        }
        if let Some(msg) = toast_to_show {
            self.show_toast(msg);
        }
        if mpv_hit_eof && !self.filmstrip_drag && self.scrub_drag.is_none()
            && (was_playing_before_poll || self.playing) {
            self.advance_playlist();
        }

        // Poll compare mpv events & render FBO
        if let Some(cmp) = &mut self.mpv_compare {
            cmp.ensure_registered(frame);
            for ev in cmp.poll_events() {
                match ev {
                    MpvEventOut::Loaded(meta) => {
                        if let Some(entry) = self
                            .library
                            .iter_mut()
                            .find(|e| Some(e.id) == self.compare_id && e.kind == SourceKind::Video)
                        {
                            entry.width = meta.width;
                            entry.height = meta.height;
                            entry.fps = meta.fps;
                            entry.duration = meta.duration;
                            entry.count = meta.frame_count;
                            // Only now are B's actual frame count and frame rate available.
                            if self.compare_sync && self.compare_mode != CompareMode::Off {
                                self.compare_index = self.index.min(entry.count.saturating_sub(1));
                                cmp.seek_seconds(self.compare_index as f64 / entry.fps.max(1.0));
                                if self.playing {
                                    cmp.play();
                                }
                            }
                        }
                    }
                    MpvEventOut::TimePos(t) => {
                        if !self.compare_sync {
                            let cfps = cmp.meta.fps.max(1.0);
                            let total = cmp.meta.frame_count.max(1);
                            self.compare_index =
                                ((t * cfps).round().max(0.0) as usize).min(total - 1);
                        }
                    }
                    MpvEventOut::Paused(p) => self.compare_playing = !p,
                    _ => {}
                }
            }
            if self.compare_mode != CompareMode::Off {
                if let Some(gl) = &self.gl {
                    cmp.render_if_needed(gl, pixelated);
                }
            }
        }

        // Sequence / Demo playback ticker
        if self.playing {
            if let Some(kind) = self.active_entry().map(|e| e.kind) {
                if !kind.is_mpv_backed() {
                    let now = Instant::now();
                    let dt = (now - self.last_seq_tick).as_secs_f64().min(0.25);
                    self.last_seq_tick = now;
                    self.seq_accum += dt * self.fps.max(1.0);
                    let total = self.frame_count().max(1);
                    let mut seq_hit_eof = false;
                    while self.seq_accum >= 1.0 {
                        self.seq_accum -= 1.0;
                        if self.index + 1 >= total {
                            if self.play_mode == PlayMode::LoopOne {
                                self.index = 0;
                            } else {
                                self.index = total - 1;
                                seq_hit_eof = true;
                                break;
                            }
                        } else {
                            self.index += 1;
                        }
                    }
                    if seq_hit_eof {
                        self.advance_playlist();
                    }
                    if self.compare_sync {
                        self.sync_compare_to_frame(self.index);
                    }
                    ctx.request_repaint();
                } else {
                    ctx.request_repaint_after(Duration::from_millis(8));
                }
            }
        }
    }

    fn resolve_entry_texture(&mut self, entry_id: u64, frame_idx: usize) -> Option<TextureId> {
        let pixelated = self.zoom >= 4.0;
        let kind = self.library.iter().find(|e| e.id == entry_id)?.kind;
        if kind == SourceKind::Video {
            if Some(entry_id) == self.active_id {
                return self.mpv_main.as_ref()?.texture_id();
            }
            if Some(entry_id) == self.compare_id {
                return self.mpv_compare.as_ref()?.texture_id();
            }
            return None;
        }
        let entry = self.library.iter_mut().find(|e| e.id == entry_id)?;
        entry.get_or_request_frame(frame_idx, pixelated)
    }

    fn paint_resize_edges(&self, ctx: &Context) {
        if self.fullscreen || self.win_ctrl.fullscreen || self.win_ctrl.maximized {
            return;
        }
        let rect = ctx.content_rect();
        let border = 5.0;
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let Some(pos) = pointer else {
            return;
        };

        let left = pos.x - rect.left() < border;
        let right = rect.right() - pos.x < border;
        let top = pos.y - rect.top() < border;
        let bottom = rect.bottom() - pos.y < border;

        let dir = match (left, right, top, bottom) {
            (true, _, true, _) => Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe)),
            (_, true, true, _) => Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw)),
            (true, _, _, true) => Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw)),
            (_, true, _, true) => Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe)),
            (true, _, _, _) => Some((ResizeDirection::West, CursorIcon::ResizeHorizontal)),
            (_, true, _, _) => Some((ResizeDirection::East, CursorIcon::ResizeHorizontal)),
            (_, _, true, _) => Some((ResizeDirection::North, CursorIcon::ResizeVertical)),
            (_, _, _, true) => Some((ResizeDirection::South, CursorIcon::ResizeVertical)),
            _ => None,
        };

        if let Some((resize_dir, cursor)) = dir {
            ctx.set_cursor_icon(cursor);
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(resize_dir));
            }
        }
    }

    fn ui_top_bar(&mut self, ui: &mut Ui) {
        let bar_rect = ui.max_rect();
        ui.painter().line_segment(
            [
                pos2(bar_rect.left(), bar_rect.bottom() - 0.5),
                pos2(bar_rect.right(), bar_rect.bottom() - 0.5),
            ],
            Stroke::new(1.0, line_soft()),
        );

        let drag_resp = ui.interact(bar_rect, Id::new("titlebar_drag"), Sense::click_and_drag());

        let mut sources_btn_rect = Rect::NOTHING;
        let mut import_btn_rect = Rect::NOTHING;
        let mut keys_btn_rect = Rect::NOTHING;
        let mut occupied_rects: Vec<Rect> = Vec::with_capacity(8);

        ui.horizontal_centered(|ui| {
            ui.add_space(18.0);
            // Brand mark
            let (mark_rect, _) = ui.allocate_exact_size(vec2(3.0, 18.0), Sense::hover());
            ui.painter().rect_filled(mark_rect, 0.0, ACCENT);
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new("LIGHT TABLE")
                    .font(FontId::new(14.5, FontFamily::Proportional))
                    .strong()
                    .color(PAPER),
            );
            ui.add_space(4.0);
            let (sep_rect, _) = ui.allocate_exact_size(vec2(1.0, 13.0), Sense::hover());
            ui.painter().rect_filled(sep_rect, 0.0, line_color());
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("检片台")
                    .font(FontId::new(11.0, FontFamily::Proportional))
                    .color(MUTED),
            );

            ui.add_space(10.0);

            // Left-side minimalist `+` (Import) icon button
            let (imp_rect, imp_resp) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
            import_btn_rect = imp_rect;
            occupied_rects.push(imp_rect);
            let imp_open = self.popover == OpenPopover::Import;
            if imp_resp.hovered() || imp_open {
                ui.painter().rect(
                    imp_rect,
                    0.0,
                    Color32::from_rgba_unmultiplied(241, 234, 223, 12),
                    Stroke::new(1.0, if imp_open { line_bright() } else { line_color() }),
                    StrokeKind::Inside,
                );
            }
            let ic = imp_rect.center();
            let imp_col = if imp_resp.hovered() || imp_open { PAPER } else { MUTED };
            ui.painter().line_segment(
                [pos2(ic.x - 5.5, ic.y), pos2(ic.x + 5.5, ic.y)],
                Stroke::new(1.5, imp_col),
            );
            ui.painter().line_segment(
                [pos2(ic.x, ic.y - 5.5), pos2(ic.x, ic.y + 5.5)],
                Stroke::new(1.5, imp_col),
            );
            if imp_resp.on_hover_text("导入素材（视频 / 序列帧 / 文件夹）").clicked() {
                self.popover = if imp_open {
                    OpenPopover::None
                } else {
                    OpenPopover::Import
                };
            }

            // Left-side minimalist Clock (Recent Files) icon button
            let (rec_rect, rec_resp) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
            occupied_rects.push(rec_rect);
            let rec_open = self.popover == OpenPopover::Recent;
            if rec_resp.hovered() || rec_open {
                ui.painter().rect(
                    rec_rect,
                    0.0,
                    Color32::from_rgba_unmultiplied(241, 234, 223, 12),
                    Stroke::new(1.0, if rec_open { line_bright() } else { line_color() }),
                    StrokeKind::Inside,
                );
            }
            let rc = rec_rect.center();
            let rec_col = if rec_resp.hovered() || rec_open { PAPER } else { MUTED };
            ui.painter().circle_stroke(rc, 6.2, Stroke::new(1.3, rec_col));
            ui.painter().line_segment(
                [rc, pos2(rc.x, rc.y - 3.6)],
                Stroke::new(1.3, rec_col),
            );
            ui.painter().line_segment(
                [rc, pos2(rc.x + 2.8, rc.y + 1.4)],
                Stroke::new(1.3, rec_col),
            );
            if rec_resp.on_hover_text("最近打开的文件").clicked() {
                self.popover = if rec_open {
                    OpenPopover::None
                } else {
                    OpenPopover::Recent
                };
            }
            ui.ctx()
                .data_mut(|d| d.insert_temp(Id::new("anchor_recent"), rec_rect));

            // Left-side minimalist Disc/Playlist (Albums) icon button
            let (alb_rect, alb_resp) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
            occupied_rects.push(alb_rect);
            let alb_open = self.popover == OpenPopover::Albums;
            if alb_resp.hovered() || alb_open {
                ui.painter().rect(
                    alb_rect,
                    0.0,
                    Color32::from_rgba_unmultiplied(241, 234, 223, 12),
                    Stroke::new(1.0, if alb_open { line_bright() } else { line_color() }),
                    StrokeKind::Inside,
                );
            }
            let ac = alb_rect.center();
            let alb_col = if alb_resp.hovered() || alb_open { PAPER } else { MUTED };
            ui.painter().circle_stroke(ac, 6.2, Stroke::new(1.3, alb_col));
            ui.painter().circle_filled(ac, 1.8, alb_col);
            if alb_resp
                .on_hover_text("专辑 / 保存的播放列表")
                .clicked()
            {
                self.popover = if alb_open {
                    OpenPopover::None
                } else {
                    OpenPopover::Albums
                };
            }
            ui.ctx()
                .data_mut(|d| d.insert_temp(Id::new("anchor_albums"), alb_rect));

            // Center source switcher
            let avail = ui.available_width();
            let center_w = 290.0f32.min((avail - 230.0).max(160.0));
            let left_pad = ((avail - 220.0 - center_w) * 0.5).max(12.0);
            ui.add_space(left_pad);

            let (src_rect, src_resp) =
                ui.allocate_exact_size(vec2(center_w, 30.0), Sense::click());
            sources_btn_rect = src_rect;
            occupied_rects.push(src_rect);
            let src_open = self.popover == OpenPopover::Sources;
            let bg = if src_resp.hovered() || src_open {
                Color32::from_rgba_unmultiplied(241, 234, 223, 15)
            } else {
                Color32::from_rgba_unmultiplied(241, 234, 223, 6)
            };
            let border = if src_resp.hovered() || src_open {
                line_bright()
            } else {
                line_color()
            };
            ui.painter().rect(
                src_rect,
                0.0,
                bg,
                Stroke::new(1.0, border),
                StrokeKind::Inside,
            );

            let (dot_color, name_txt, kind_txt) = if let Some(entry) = self.active_entry() {
                let c = match entry.kind {
                    SourceKind::Video | SourceKind::Audio => ACCENT,
                    SourceKind::Sequence | SourceKind::Demo => {
                        Color32::from_rgba_unmultiplied(241, 234, 223, 140)
                    }
                };
                (c, entry.title.clone(), entry.kind.label_cn())
            } else {
                (PAPER, "LIGHT TABLE".into(), "检片台")
            };
            let dot_rect = Rect::from_center_size(
                pos2(src_rect.left() + 14.0, src_rect.center().y),
                vec2(5.0, 5.0),
            );
            ui.painter().rect_filled(dot_rect, 0.0, dot_color);
            ui.painter().text(
                pos2(src_rect.left() + 26.0, src_rect.center().y),
                Align2::LEFT_CENTER,
                name_txt,
                FontId::new(12.5, FontFamily::Proportional),
                PAPER,
            );
            ui.painter().text(
                pos2(src_rect.right() - 24.0, src_rect.center().y),
                Align2::RIGHT_CENTER,
                kind_txt,
                FontId::new(10.0, FontFamily::Monospace),
                MUTED,
            );
            // Caret chevron
            let cx = src_rect.right() - 12.0;
            let cy = src_rect.center().y;
            ui.painter().line_segment(
                [pos2(cx - 3.5, cy - 1.5), pos2(cx, cy + 2.0)],
                Stroke::new(1.2, MUTED),
            );
            ui.painter().line_segment(
                [pos2(cx, cy + 2.0), pos2(cx + 3.5, cy - 1.5)],
                Stroke::new(1.2, MUTED),
            );
            if src_resp.clicked() {
                self.popover = if src_open {
                    OpenPopover::None
                } else {
                    OpenPopover::Sources
                };
            }

            // Right actions
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(10.0);

                // Window controls: Close, Maximize, Fullscreen, Minimize
                let close_resp = win_chrome_button(ui, "close").on_hover_text("关闭");
                occupied_rects.push(close_resp.rect);
                if close_resp.clicked() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                }

                let max_kind = if self.win_ctrl.maximized {
                    "restore"
                } else {
                    "max"
                };
                let max_resp = win_chrome_button(ui, max_kind).on_hover_text(if self.win_ctrl.maximized {
                    "向下还原"
                } else {
                    "最大化"
                });
                occupied_rects.push(max_resp.rect);
                if max_resp.clicked() {
                    self.win_ctrl.toggle_maximize(ui.ctx());
                }

                let fs_resp = win_chrome_button(ui, "fs").on_hover_text("沉浸全屏 (F / F11)");
                occupied_rects.push(fs_resp.rect);
                if fs_resp.clicked() {
                    self.win_ctrl.toggle_fullscreen(ui.ctx());
                }

                let min_resp = win_chrome_button(ui, "min").on_hover_text("最小化");
                occupied_rects.push(min_resp.rect);
                if min_resp.clicked() {
                    self.win_ctrl.minimize(ui.ctx());
                }

                ui.add_space(6.0);

                // 1) Settings gear icon button (`设置` — holds Single-instance, Screenshot mode, Shortcuts, Check Update)
                let (set_rect, set_resp) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
                keys_btn_rect = set_rect;
                occupied_rects.push(set_rect);
                let set_open = self.popover == OpenPopover::Settings;
                let set_hi = set_resp.hovered() || set_open || self.update_checking;
                if set_hi {
                    ui.painter().rect(
                        set_rect,
                        0.0,
                        if set_open || self.update_checking {
                            ACCENT_SOFT
                        } else {
                            Color32::from_rgba_unmultiplied(241, 234, 223, 12)
                        },
                        Stroke::new(
                            1.0,
                            if set_open || self.update_checking {
                                ACCENT
                            } else {
                                line_color()
                            },
                        ),
                        StrokeKind::Inside,
                    );
                }
                let set_col = if set_hi || self.available_update.is_some() {
                    PAPER
                } else {
                    MUTED
                };
                // Minimalist gear icon (center circle + 6 short spokes)
                let sc = set_rect.center();
                ui.painter().circle_stroke(sc, 3.6, Stroke::new(1.3, set_col));
                for k in 0..6 {
                    let ang = (k as f32) * std::f32::consts::FRAC_PI_3;
                    let (s, c) = ang.sin_cos();
                    ui.painter().line_segment(
                        [pos2(sc.x + c * 4.4, sc.y + s * 4.4), pos2(sc.x + c * 6.8, sc.y + s * 6.8)],
                        Stroke::new(1.4, set_col),
                    );
                }
                if self.available_update.is_some() && !self.update_checking {
                    ui.painter().circle_filled(
                        pos2(set_rect.right() - 5.0, set_rect.top() + 6.0),
                        3.2,
                        ACCENT,
                    );
                }
                let set_hover = if let Some(ver) = &self.available_update {
                    format!("设置与更新（发现新版本 v{ver}）")
                } else {
                    "设置（单实例 / 截图模式 / 快捷键 / 检查更新）".into()
                };
                if set_resp.on_hover_text(set_hover).clicked() {
                    self.popover = if set_open {
                        OpenPopover::None
                    } else {
                        OpenPopover::Settings
                    };
                }
                ui.ctx()
                    .data_mut(|d| d.insert_temp(Id::new("anchor_settings"), set_rect));

                // 2) Compare mode minimalist split-screen icon button
                let cmp_active = self.compare_mode != CompareMode::Off;
                let (cmp_rect, cmp_resp) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
                occupied_rects.push(cmp_rect);
                if cmp_active || cmp_resp.hovered() {
                    ui.painter().rect(
                        cmp_rect,
                        0.0,
                        if cmp_active {
                            ACCENT_SOFT
                        } else {
                            Color32::from_rgba_unmultiplied(241, 234, 223, 12)
                        },
                        Stroke::new(1.0, if cmp_active { ACCENT } else { line_color() }),
                        StrokeKind::Inside,
                    );
                }
                let cc = cmp_rect.center();
                let cmp_col = if cmp_active {
                    ACCENT
                } else if cmp_resp.hovered() {
                    PAPER
                } else {
                    MUTED
                };
                let box_r = Rect::from_center_size(cc, vec2(13.0, 10.0));
                ui.painter().rect_stroke(box_r, 0.0, Stroke::new(1.3, cmp_col), StrokeKind::Inside);
                ui.painter().line_segment(
                    [pos2(cc.x, box_r.top()), pos2(cc.x, box_r.bottom())],
                    Stroke::new(1.3, cmp_col),
                );
                let cmp_hover = if cmp_active {
                    format!("双屏对比 · 当前：{}（点击切换）", self.compare_mode.label())
                } else {
                    "双屏对比（A/B 卷帘 / 并排 / 叠化）".into()
                };
                if cmp_resp.on_hover_text(cmp_hover).clicked() {
                    self.compare_mode = match self.compare_mode {
                        CompareMode::Off => {
                            if self.compare_id.is_none() {
                                let fallback = self
                                    .library
                                    .iter()
                                    .find(|e| Some(e.id) != self.active_id)
                                    .or_else(|| self.library.first())
                                    .map(|e| e.id);
                                self.select_compare_entry(fallback);
                            }
                            CompareMode::Wipe
                        }
                        CompareMode::Wipe => CompareMode::SideBySide,
                        CompareMode::SideBySide => CompareMode::Onion,
                        CompareMode::Onion => CompareMode::Off,
                    };
                }
            });
        });

        // Only honor titlebar drag / double-click maximize when pointer is outside all buttons
        let pointer_on_btn = ui
            .ctx()
            .input(|i| i.pointer.press_origin().or_else(|| i.pointer.hover_pos()))
            .map(|p| occupied_rects.iter().any(|r| r.expand(2.0).contains(p)))
            .unwrap_or(false);
        if !pointer_on_btn {
            if drag_resp.double_clicked() {
                self.win_ctrl.toggle_maximize(ui.ctx());
            } else if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                let ratio = ui
                    .ctx()
                    .input(|i| i.pointer.press_origin().or_else(|| i.pointer.hover_pos()))
                    .map(|p| ((p.x - bar_rect.left()) / bar_rect.width().max(1.0)).clamp(0.1, 0.9))
                    .unwrap_or(0.5);
                if self.win_ctrl.restore_for_drag(ui.ctx(), ratio) {
                    self.pending_start_drag_at = Some(Instant::now() + Duration::from_millis(24));
                    ui.ctx().request_repaint_after(Duration::from_millis(8));
                } else {
                    ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
                }
            }
        }

        // Store anchor rects in egui temp memory for floating popovers
        ui.ctx().data_mut(|d| {
            d.insert_temp(Id::new("anchor_sources"), sources_btn_rect);
            d.insert_temp(Id::new("anchor_import"), import_btn_rect);
            d.insert_temp(Id::new("anchor_keys"), keys_btn_rect);
        });
    }

    fn ui_zoom_rail(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let center_x = rect.center().x;

        ui.painter().text(
            pos2(center_x, rect.center().y - 96.0),
            Align2::CENTER_BOTTOM,
            "ZOOM",
            FontId::new(9.5, FontFamily::Monospace),
            MUTED,
        );

        let track_h = 156.0f32.min((rect.height() - 80.0).max(72.0));
        let track_top = rect.center().y - track_h * 0.5;
        let track_rect = Rect::from_min_size(pos2(center_x - 16.0, track_top), vec2(32.0, track_h));

        let resp = ui.interact(
            track_rect,
            Id::new("zoom_rail_slider"),
            Sense::click_and_drag(),
        );
        if resp.clicked() || resp.dragged() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let ratio = ((pos.y - track_top) / track_h).clamp(0.0, 1.0);
                let next_zoom = 2.0f32.powf(3.0 * (1.0 - ratio));
                let p = self.pan;
                self.set_view(next_zoom, p);
            }
        }

        // Vertical rail line
        ui.painter().line_segment(
            [
                pos2(center_x, track_top),
                pos2(center_x, track_top + track_h),
            ],
            Stroke::new(1.0, line_color()),
        );

        // Ticks: 8x, 4x, 2x, 1x
        for (ratio, label) in [
            (0.0, "8×"),
            (1.0 / 3.0, "4×"),
            (2.0 / 3.0, "2×"),
            (1.0, "1×"),
        ] {
            let y = track_top + ratio * track_h;
            ui.painter().line_segment(
                [pos2(center_x - 5.0, y), pos2(center_x + 5.0, y)],
                Stroke::new(1.0, line_color()),
            );
            ui.painter().text(
                pos2(center_x + 9.0, y),
                Align2::LEFT_CENTER,
                label,
                FontId::new(9.0, FontFamily::Monospace),
                FAINT,
            );
        }

        // Current thumb
        let thumb_ratio = (1.0 - self.zoom.log2() / 3.0).clamp(0.0, 1.0);
        let thumb_y = track_top + thumb_ratio * track_h;
        let thumb_rect = Rect::from_center_size(pos2(center_x, thumb_y), vec2(12.0, 4.0));
        ui.painter().rect_filled(thumb_rect, 0.0, ACCENT);

        let flash = Instant::now() < self.zoom_flash_until;
        ui.painter().text(
            pos2(center_x, track_top + track_h + 18.0),
            Align2::CENTER_TOP,
            format!("{:.1}×", self.zoom),
            FontId::new(10.5, FontFamily::Monospace),
            if flash { ACCENT } else { MUTED },
        );
    }

    fn ui_deck(&mut self, ui: &mut Ui) {
        let deck_rect = ui.max_rect();
        if !self.fullscreen {
            ui.painter().rect_filled(deck_rect, 0.0, INK);
        }

        // Raised inset dock card: 20px bottom cushion + 22px side margins so controls sit comfortably high
        let card_rect = Rect::from_min_max(
            pos2(deck_rect.left() + 22.0, deck_rect.top() + 2.0),
            pos2(deck_rect.right() - 22.0, deck_rect.bottom() - 20.0),
        );
        let card_fill = if self.fullscreen {
            Color32::from_rgba_unmultiplied(18, 18, 16, 204)
        } else {
            DECK
        };
        ui.painter().rect(
            card_rect,
            0.0,
            card_fill,
            Stroke::new(1.0, line_color()),
            StrokeKind::Inside,
        );

        let has_source = self.active_entry().is_some();
        let count = self.frame_count();
        let fps = self.fps.max(1.0);

        // Row 1 (TOP of dock, closest to stage): Transport + Volume + Zoom/Fullscreen
        let tp_rect = Rect::from_min_size(
            pos2(card_rect.left(), card_rect.top() + 7.0),
            vec2(card_rect.width(), 32.0),
        );
        self.paint_transport_row(ui, tp_rect, has_source, fps);

        let sep_y = tp_rect.bottom() + 4.0;
        ui.painter().line_segment(
            [
                pos2(card_rect.left() + 14.0, sep_y),
                pos2(card_rect.right() - 14.0, sep_y),
            ],
            Stroke::new(1.0, line_soft()),
        );

        // Row 2: Media meta + timecode + FPS selector
        let meta_rect = Rect::from_min_size(
            pos2(card_rect.left(), sep_y + 4.0),
            vec2(card_rect.width(), 24.0),
        );
        self.paint_meta_row(ui, meta_rect);

        // Row 3: Compact sleek progress bar (18px) OR Sprocket FilmStrip (64px)
        let strip_h = if self.settings.compact_timeline {
            18.0
        } else {
            64.0
        };
        let strip_rect = Rect::from_min_size(
            pos2(card_rect.left() + 16.0, meta_rect.bottom() + 4.0),
            vec2((card_rect.width() - 32.0).max(120.0), strip_h),
        );
        if has_source {
            if self.settings.compact_timeline {
                self.paint_compact_progress_bar(ui, strip_rect, count);
            } else {
                self.paint_filmstrip(ui, strip_rect, count);
            }
        } else {
            ui.painter()
                .rect_filled(strip_rect, 0.0, Color32::from_rgb(8, 8, 7));
            ui.painter().rect_stroke(
                strip_rect,
                0.0,
                Stroke::new(1.0, line_soft()),
                StrokeKind::Inside,
            );
            if !self.settings.compact_timeline {
                ui.painter().text(
                    strip_rect.center(),
                    Align2::CENTER_CENTER,
                    "等待素材 · 拖入视频或序列帧",
                    FontId::new(11.5, FontFamily::Proportional),
                    FAINT,
                );
            }
        }
    }

    fn track_input(&mut self, resp: &egui::Response, track: Rect, count: usize) {
        let held = resp.is_pointer_button_down_on() || resp.dragged();
        let finished = resp.drag_stopped() || resp.clicked();
        if count == 0 || !(held || finished) {
            return;
        }
        if !self.filmstrip_drag {
            self.pause_playback();
        }
        self.filmstrip_drag = held && !finished;
        let last = count.saturating_sub(1);
        let target = resp.ctx.input(|i| i.pointer.interact_pos()).map_or(self.index, |p| {
            let ratio = ((p.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0);
            (ratio * last as f32).round() as usize
        });
        self.scrub_to_frame(target, resp.ctx.input(|i| i.modifiers.shift), finished);
    }

    fn paint_compact_progress_bar(&mut self, ui: &mut Ui, rect: Rect, count: usize) {
        let resp = ui.interact(rect, Id::new("compact_prog_bar"), Sense::click_and_drag());
        let cy = rect.center().y;
        let track = Rect::from_min_max(
            pos2(rect.left(), cy - 2.5),
            pos2(rect.right(), cy + 2.5),
        );
        ui.painter()
            .rect_filled(track, 2.0, Color32::from_rgba_unmultiplied(241, 234, 223, 28));

        self.track_input(&resp, track, count);
        let ratio = if count > 1 {
            (self.index as f32 / (count - 1) as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let fill_x = track.left() + track.width() * ratio;
        let filled = Rect::from_min_max(track.left_top(), pos2(fill_x, track.bottom()));
        ui.painter().rect_filled(filled, 2.0, ACCENT);

        let knob_r = if resp.hovered() || resp.dragged() {
            5.5
        } else {
            4.0
        };
        ui.painter()
            .circle_filled(pos2(fill_x, cy), knob_r, PAPER);
        ui.painter()
            .circle_stroke(pos2(fill_x, cy), knob_r, Stroke::new(1.2, ACCENT));
    }

    fn paint_meta_row(&mut self, ui: &mut Ui, rect: Rect) {
        let left_x = rect.left() + 18.0;
        let right_x = rect.right() - 18.0;
        let cy = rect.center().y;

        let (chip, title, slug, count, res_str, is_video) = if let Some(e) = self.active_entry() {
            (
                e.kind.chip(),
                e.title.clone(),
                if e.color_spec.is_empty() {
                    e.slug.clone()
                } else {
                    e.color_spec.clone()
                },
                e.count,
                format!("{} × {}", e.width, e.height),
                e.kind == SourceKind::Video,
            )
        } else {
            (
                "LOGO",
                "LIGHT TABLE".into(),
                "检片台".into(),
                0,
                "—".into(),
                false,
            )
        };

        // Chip badge
        let chip_rect = Rect::from_min_size(pos2(left_x, cy - 9.0), vec2(40.0, 18.0));
        ui.painter().rect(
            chip_rect,
            0.0,
            ACCENT_SOFT,
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(228, 85, 45, 110)),
            StrokeKind::Inside,
        );
        ui.painter().text(
            chip_rect.center(),
            Align2::CENTER_CENTER,
            chip,
            FontId::new(9.5, FontFamily::Monospace),
            ACCENT,
        );

        let title_galley =
            ui.painter()
                .layout_no_wrap(title, FontId::new(12.5, FontFamily::Proportional), PAPER);
        let title_pos = pos2(chip_rect.right() + 10.0, cy - title_galley.size().y * 0.5);
        let slug_x = title_pos.x + title_galley.size().x + 10.0;
        ui.painter().galley(title_pos, title_galley, PAPER);
        ui.painter().text(
            pos2(slug_x, cy),
            Align2::LEFT_CENTER,
            slug,
            FontId::new(10.0, FontFamily::Monospace),
            MUTED,
        );

        // Center specs + FPS selector
        let secs = if count > 0 {
            count as f64 / self.fps.max(1.0)
        } else {
            0.0
        };
        let mid_txt = format!("{count} 帧  ·  {secs:.1} 秒  ·  {res_str}  ·  ");
        let mid_x = rect.center().x - 36.0;
        ui.painter().text(
            pos2(mid_x, cy),
            Align2::RIGHT_CENTER,
            mid_txt,
            FontId::new(11.0, FontFamily::Monospace),
            MUTED,
        );

        let fps_rect = Rect::from_min_size(pos2(mid_x + 4.0, cy - 10.0), vec2(84.0, 20.0));
        let fps_resp = ui.interact(fps_rect, Id::new("fps_pick_btn"), Sense::click());
        ui.painter().rect(
            fps_rect,
            0.0,
            if fps_resp.hovered() && !is_video {
                Color32::from_rgba_unmultiplied(241, 234, 223, 14)
            } else {
                Color32::TRANSPARENT
            },
            Stroke::new(1.0, line_color()),
            StrokeKind::Inside,
        );
        ui.painter().text(
            fps_rect.center(),
            Align2::CENTER_CENTER,
            format!("{:.3} FPS", self.fps)
                .replace(".000 ", " ")
                .replace("00 ", " "),
            FontId::new(10.5, FontFamily::Monospace),
            if is_video { MUTED } else { PAPER },
        );
        if fps_resp.clicked() && self.active_entry().is_some() {
            if is_video {
                self.show_toast(format!("视频帧率由源文件决定 · {:.2} FPS", self.fps));
            } else {
                self.popover = if self.popover == OpenPopover::FpsPick {
                    OpenPopover::None
                } else {
                    OpenPopover::FpsPick
                };
            }
        }
        ui.ctx()
            .data_mut(|d| d.insert_temp(Id::new("anchor_fps"), fps_rect));

        // 1-click toggle: Compact progress bar (清爽) vs Filmstrip thumbnails (缩略图)
        let tl_rect = Rect::from_min_size(pos2(fps_rect.right() + 8.0, cy - 9.0), vec2(52.0, 18.0));
        let tl_resp = ui.interact(tl_rect, Id::new("timeline_mode_btn"), Sense::click());
        let tl_fill = if self.settings.compact_timeline {
            ACCENT_SOFT
        } else if tl_resp.hovered() {
            Color32::from_rgba_unmultiplied(241, 234, 223, 18)
        } else {
            Color32::from_rgba_unmultiplied(241, 234, 223, 6)
        };
        let tl_border = if self.settings.compact_timeline {
            ACCENT
        } else if tl_resp.hovered() {
            line_bright()
        } else {
            line_color()
        };
        ui.painter().rect(
            tl_rect,
            0.0,
            tl_fill,
            Stroke::new(1.0, tl_border),
            StrokeKind::Inside,
        );
        ui.painter().text(
            tl_rect.center(),
            Align2::CENTER_CENTER,
            if self.settings.compact_timeline {
                "进度条"
            } else {
                "缩略图"
            },
            FontId::new(10.0, FontFamily::Proportional),
            if self.settings.compact_timeline {
                ACCENT
            } else {
                PAPER
            },
        );
        if tl_resp.clicked() {
            self.settings.compact_timeline = !self.settings.compact_timeline;
            self.persist_settings();
            self.show_short_toast(if self.settings.compact_timeline {
                "清爽模式 · 极简进度条（更大画布 · 不抽缩略图）"
            } else {
                "胶片模式 · 已开启时间轴缩略图"
            });
        }

        let current = if count > 0 { self.index } else { 0 };
        let total_seconds = self.active_entry()
            .filter(|e| e.kind.is_mpv_backed() && e.duration > 0.0)
            .map_or(secs, |e| e.duration);
        let format_time = |frame: usize, seconds: f64| match self.timecode_mode {
            TimecodeMode::Smpte => format_tc(frame, self.fps),
            TimecodeMode::Clock => {
                let ms = (seconds * 1000.0).round() as u64;
                format!("{:02}:{:02}.{:03}", ms / 60000, ms / 1000 % 60, ms % 1000)
            }
            TimecodeMode::Frames => format!("F{frame:05}"),
        };
        let tc = format_time(current, current as f64 / self.fps.max(1.0));
        let duration = format_time(count, total_seconds);
        let available = (right_x - tl_rect.right() - 14.0).max(1.0);
        let layout = |text: String, size| ui.painter().layout_no_wrap(
            text, FontId::new(size, FontFamily::Monospace), ACCENT);
        let label = format!("{tc} / {duration}");
        let mut tc_galley = layout(label, 12.0);
        if tc_galley.size().x > available {
            tc_galley = layout(format!("{tc} / {duration}"), 11.5);
        }
        if tc_galley.size().x > available {
            let size = 11.5 * available / tc_galley.size().x;
            tc_galley = layout(format!("{tc} / {duration}"), size);
        }
        let tc_pos = pos2(right_x - tc_galley.size().x, cy - tc_galley.size().y * 0.5);
        let tc_hit = Rect::from_min_max(
            pos2(tc_pos.x - 6.0, rect.top() + 2.0),
            pos2(right_x, rect.bottom() - 2.0),
        );
        let tc_resp = ui.interact(tc_hit, Id::new("tc_mode_toggle"), Sense::click());
        if tc_resp.hovered() {
            ui.painter().rect_filled(
                tc_hit,
                0.0,
                Color32::from_rgba_unmultiplied(241, 234, 223, 10),
            );
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        ui.painter().galley(tc_pos, tc_galley, ACCENT);
        if tc_resp
            .on_hover_text("点击切换时间显示：SMPTE 时间码 / 分秒毫秒 / 帧数")
            .clicked()
        {
            self.timecode_mode = self.timecode_mode.next();
            self.persist_settings();
            self.show_short_toast(format!("时间显示 · {}", self.timecode_mode.label_cn()));
        }
    }

    fn paint_filmstrip(&mut self, ui: &mut Ui, viewport_rect: Rect, count: usize) {
        if self.active_entry().map(|e| e.kind) == Some(SourceKind::Audio) {
            self.paint_audio_time_track(ui, viewport_rect, count);
            return;
        }
        let slots = count.clamp(1, 480);
        let strip_w =
            (viewport_rect.width() * self.filmstrip_zoom.clamp(1.0, 16.0)).max(viewport_rect.width());
        let cell = (strip_w / slots as f32).max(2.0);
        let max_scroll = (strip_w - viewport_rect.width()).max(0.0);

        let x_of_frame = |frame: usize| -> f32 {
            if count <= 1 {
                strip_w * 0.5
            } else {
                ((frame as f32 + 0.5) / count as f32) * strip_w
            }
        };
        let frame_at_x = |x: f32| -> usize {
            let f = ((x / strip_w.max(1.0)) * count as f32).floor() as isize;
            f.clamp(0, (count as isize - 1).max(0)) as usize
        };

        // Keep playhead visible inside scroll window
        let play_x = x_of_frame(self.index);
        let pad_x = (viewport_rect.width() / 3.0).min(80.0);
        if !self.filmstrip_drag {
            if play_x < self.filmstrip_scroll_x + pad_x {
                self.filmstrip_scroll_x = (play_x - pad_x).clamp(0.0, max_scroll);
            } else if play_x > self.filmstrip_scroll_x + viewport_rect.width() - pad_x {
                self.filmstrip_scroll_x =
                    (play_x - viewport_rect.width() + pad_x).clamp(0.0, max_scroll);
            }
        }

        let resp = ui.interact(
            viewport_rect,
            Id::new("filmstrip_interact"),
            Sense::click_and_drag(),
        );

        // Horizontal wheel or Shift + wheel scrolls the filmstrip; plain vertical wheel is reserved for global volume
        if resp.hovered() {
            let (scroll_delta, shift) = ui
                .ctx()
                .input(|i| (i.smooth_scroll_delta, i.modifiers.shift));
            if scroll_delta.x.abs() > 0.1 && scroll_delta.x.abs() > scroll_delta.y.abs() {
                self.filmstrip_scroll_x =
                    (self.filmstrip_scroll_x - scroll_delta.x).clamp(0.0, max_scroll);
            } else if shift && scroll_delta.y.abs() > 0.1 {
                self.filmstrip_scroll_x =
                    (self.filmstrip_scroll_x - scroll_delta.y).clamp(0.0, max_scroll);
            }
        }

        if resp.drag_started() || resp.clicked() {
            self.pause_playback();
            self.filmstrip_drag = resp.dragged();
        }
        if resp.drag_stopped() {
            self.filmstrip_drag = false;
        }

        if let Some(pointer) = resp.interact_pointer_pos()
            .or_else(|| resp.drag_stopped().then(|| ui.ctx().input(|i| i.pointer.interact_pos())).flatten())
            .or_else(|| {
            if resp.hovered() {
                ui.ctx().input(|i| i.pointer.hover_pos())
            } else {
                None
            }
        }) {
            // Auto-scroll near strip edges while dragging
            if resp.dragged() {
                if pointer.x > viewport_rect.right() - 36.0 {
                    self.filmstrip_scroll_x =
                        (self.filmstrip_scroll_x + 9.0).clamp(0.0, max_scroll);
                    ui.ctx().request_repaint();
                } else if pointer.x < viewport_rect.left() + 36.0 {
                    self.filmstrip_scroll_x =
                        (self.filmstrip_scroll_x - 9.0).clamp(0.0, max_scroll);
                    ui.ctx().request_repaint();
                }
            }
            let rel_x =
                (pointer.x - viewport_rect.left() + self.filmstrip_scroll_x).clamp(0.0, strip_w);
            let hover_frame = frame_at_x(rel_x);
            if resp.clicked() || resp.dragged() || resp.drag_stopped() {
                self.scrub_to_frame(hover_frame, ui.ctx().input(|i| i.modifiers.shift),
                    resp.clicked() || resp.drag_stopped());
            }
            self.loupe = Some((hover_frame, pointer.x));
        } else {
            self.loupe = None;
        }

        let painter = ui.painter().with_clip_rect(viewport_rect);
        painter.rect_filled(viewport_rect, 0.0, Color32::from_rgb(7, 7, 7));

        let first_slot = ((self.filmstrip_scroll_x / cell).floor() as usize).saturating_sub(1);
        let last_slot =
            (((self.filmstrip_scroll_x + viewport_rect.width()) / cell).ceil() as usize + 1)
                .min(slots);

        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        for slot in first_slot..last_slot {
            let sx = viewport_rect.left() + slot as f32 * cell - self.filmstrip_scroll_x;
            let cell_rect = Rect::from_min_size(
                pos2(sx + 2.0, viewport_rect.top() + 14.0),
                vec2((cell - 4.0).max(2.0), 36.0),
            );
            let frame_idx = if count <= 1 || slots <= 1 {
                0
            } else {
                (slot * (count - 1)) / (slots - 1)
            };
            if let Some(tex_id) = self
                .active_entry()
                .and_then(|e| e.thumb_for_frame(frame_idx))
            {
                painter.image(tex_id, cell_rect, uv, Color32::WHITE);
            } else {
                painter.rect_filled(
                    cell_rect,
                    0.0,
                    if slot % 2 == 0 {
                        Color32::from_rgb(14, 14, 13)
                    } else {
                        Color32::from_rgb(17, 17, 16)
                    },
                );
            }
            painter.line_segment(
                [
                    pos2(sx, viewport_rect.top() + 14.0),
                    pos2(sx, viewport_rect.top() + 50.0),
                ],
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(0, 0, 0, 150)),
            );
        }

        // Film sprocket holes top & bottom
        let hole_color = Color32::from_rgba_unmultiplied(241, 234, 223, 40);
        let start_hole = ((self.filmstrip_scroll_x / 12.0).floor() * 12.0) as i32;
        let end_hole = (self.filmstrip_scroll_x + viewport_rect.width()) as i32 + 12;
        let mut hx = start_hole;
        while hx < end_hole {
            let screen_x = viewport_rect.left() + hx as f32 - self.filmstrip_scroll_x + 4.0;
            if screen_x >= viewport_rect.left() - 6.0 && screen_x <= viewport_rect.right() + 6.0 {
                painter.rect_filled(
                    Rect::from_min_size(pos2(screen_x, viewport_rect.top() + 3.5), vec2(4.0, 5.0)),
                    0.0,
                    hole_color,
                );
                painter.rect_filled(
                    Rect::from_min_size(
                        pos2(screen_x, viewport_rect.bottom() - 8.5),
                        vec2(4.0, 5.0),
                    ),
                    0.0,
                    hole_color,
                );
            }
            hx += 12;
        }

        painter.rect_stroke(
            viewport_rect,
            0.0,
            Stroke::new(1.0, line_soft()),
            StrokeKind::Inside,
        );

        // Playhead indicator
        let head_screen_x = viewport_rect.left() + x_of_frame(self.index) - self.filmstrip_scroll_x;
        if head_screen_x >= viewport_rect.left() && head_screen_x <= viewport_rect.right() {
            painter.line_segment(
                [
                    pos2(head_screen_x, viewport_rect.top()),
                    pos2(head_screen_x, viewport_rect.bottom()),
                ],
                Stroke::new(2.0, ACCENT),
            );
            painter.rect_filled(
                Rect::from_center_size(
                    pos2(head_screen_x, viewport_rect.top() + 2.5),
                    vec2(8.0, 5.0),
                ),
                0.0,
                ACCENT,
            );
        }

        // Hover Loupe preview above filmstrip
        if let Some((loupe_frame, cursor_x)) = self.loupe {
            if let Some(tex_id) = self
                .active_entry()
                .and_then(|e| e.thumb_for_frame(loupe_frame))
            {
                let lw = THUMB_W as f32;
                let lh = THUMB_H as f32 + 22.0;
                let lx =
                    (cursor_x - lw * 0.5).clamp(viewport_rect.left(), viewport_rect.right() - lw);
                let ly = viewport_rect.top() - lh - 8.0;
                let lrect = Rect::from_min_size(pos2(lx, ly), vec2(lw, lh));
                let fg = ui.ctx().layer_painter(egui::LayerId::new(
                    Order::Foreground,
                    Id::new("filmstrip_loupe"),
                ));
                fg.rect(
                    lrect,
                    0.0,
                    PANEL,
                    Stroke::new(1.0, line_bright()),
                    StrokeKind::Inside,
                );
                let img_rect = Rect::from_min_size(
                    pos2(lx + 3.0, ly + 3.0),
                    vec2(lw - 6.0, THUMB_H as f32 - 4.0),
                );
                fg.image(tex_id, img_rect, uv, Color32::WHITE);
                fg.text(
                    pos2(lrect.center().x, lrect.bottom() - 10.0),
                    Align2::CENTER_CENTER,
                    format!(
                        "{loupe_frame:03} FRAME · {}",
                        format_tc(loupe_frame, self.fps)
                    ),
                    FontId::new(9.5, FontFamily::Monospace),
                    PAPER,
                );
            }
        }
    }

    fn paint_transport_row(&mut self, ui: &mut Ui, rect: Rect, enabled: bool, _fps: f64) {
        let inner = rect.shrink2(vec2(16.0, 0.0));
        let right_zone_w = 236.0;
        let left_max_x = (inner.right() - right_zone_w - 8.0).max(inner.left() + 260.0);

        // Right-side controls rendered in an explicit right sub-rect so they NEVER get pushed off-screen
        let right_rect = Rect::from_min_max(
            pos2((inner.right() - right_zone_w).max(inner.left()), inner.top()),
            inner.right_bottom(),
        );
        let mut right_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(right_rect)
                .layout(Layout::right_to_left(Align::Center)),
        );
        let fs_label = if self.fullscreen { "退出全屏" } else { "全屏" };
        let fs_w = if self.fullscreen { 64.0 } else { 46.0 };
        if transport_text_btn(&mut right_ui, fs_label, fs_w, true, self.fullscreen).clicked() {
            self.win_ctrl.toggle_fullscreen(right_ui.ctx());
        }
        if transport_text_btn(&mut right_ui, "适应", 44.0, enabled, false).clicked() {
            self.reset_view();
        }
        if transport_text_btn(&mut right_ui, "＋", 26.0, enabled, false).clicked() {
            let p = self.pan;
            let next = ((self.zoom + 0.1) * 10.0).round() / 10.0;
            self.set_view(next, p);
        }
        if transport_text_btn(
            &mut right_ui,
            &format!("{:.1}×", self.zoom),
            46.0,
            enabled,
            self.zoom > 1.01,
        )
        .clicked()
        {
            self.reset_view();
        }
        if transport_text_btn(&mut right_ui, "−", 26.0, enabled, false).clicked() {
            let p = self.pan;
            let next = ((self.zoom - 0.1) * 10.0).round() / 10.0;
            self.set_view(next, p);
        }

        // Left-side transport + volume + clipped hint
        let left_rect = Rect::from_min_max(inner.left_top(), pos2(left_max_x, inner.bottom()));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(left_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        child.set_clip_rect(left_rect);

        // Play / Pause
        if transport_icon_btn(
            &mut child,
            if self.playing { "pause" } else { "play" },
            enabled,
            self.playing,
        )
        .clicked()
        {
            self.toggle_play();
        }
        // Step -1
        if transport_icon_btn(&mut child, "prev", enabled, false).clicked() {
            self.step_frames(-1);
        }
        // Step +1
        if transport_icon_btn(&mut child, "next", enabled, false).clicked() {
            self.step_frames(1);
        }
        // Play mode toggle: LoopOne / Sequential / LoopAll
        let mode_btn = transport_text_btn(
            &mut child,
            self.play_mode.short_label(),
            48.0,
            enabled,
            true,
        )
        .on_hover_text(format!(
            "播放模式：{}（点击切换：单曲循环 → 顺序播放 → 列表循环）",
            self.play_mode.label_cn()
        ));
        if mode_btn.clicked() {
            self.cycle_play_mode();
        }

        // Volume: mute toggle + slider (mouse wheel works anywhere on the whole app!)
        child.add_space(6.0);
        let vol_label = if self.muted || self.volume <= 0.0 {
            "静音"
        } else {
            "音量"
        };
        if transport_text_btn(&mut child, vol_label, 44.0, true, self.muted).clicked() {
            self.toggle_mute();
        }
        child.spacing_mut().slider_width = 104.0;
        let vol_resp = child
            .add(egui::Slider::new(&mut self.volume, 0.0..=200.0).show_value(false))
            .on_hover_text(format!("音量 {:.0}%（上限 200%，界面任意处滚轮可调）", self.volume));
        if vol_resp.changed() {
            if self.volume > 0.0 {
                self.muted = false;
            }
            self.sync_volume();
        }
        let vol_color = if !self.muted && self.volume > 100.0 {
            ACCENT
        } else {
            MUTED
        };
        child.label(
            egui::RichText::new(format!(
                "{:>3.0}%",
                if self.muted { 0.0 } else { self.volume }
            ))
            .font(FontId::new(10.5, FontFamily::Monospace))
            .color(vol_color),
        );

        if child.available_width() > 140.0 {
            child.add_space(6.0);
            let (div_r, _) = child.allocate_exact_size(vec2(1.0, 14.0), Sense::hover());
            child.painter().rect_filled(div_r, 0.0, line_soft());
            child.add_space(6.0);

            let note = if !enabled {
                "拖入素材开始"
            } else if self.compare_mode != CompareMode::Off {
                "对比已开启 · 顶栏可切换 卷帘 / 并排 / 叠化"
            } else {
                "滚轮调音量(200%) · 画面拖拽加速快进退 · Ctrl+滚轮缩放"
            };
            child.add(
                egui::Label::new(
                    egui::RichText::new(note)
                        .font(FontId::new(11.0, FontFamily::Proportional))
                        .color(MUTED),
                )
                .truncate(),
            );
        }
    }

    fn ui_stage(&mut self, ui: &mut Ui) {
        self.compare_drop_rects = None;
        let stage_rect = ui.max_rect();
        self.last_stage_size = stage_rect.size();
        ui.painter().rect_filled(stage_rect, 0.0, INK);

        let pad = if self.fullscreen || self.compare_mode == CompareMode::Off {
            vec2(0.0, 0.0)
        } else {
            vec2(14.0, 6.0)
        };
        let mut work_rect = stage_rect.shrink2(pad);
        if self.compare_mode != CompareMode::Off {
            let bar_rect = Rect::from_min_size(work_rect.left_top(), vec2(work_rect.width(), 34.0));
            self.ui_compare_toolbar(ui, bar_rect);
            work_rect.min.y += 40.0;
        }

        if self.active_entry().map(|e| e.kind) == Some(SourceKind::Audio) {
            self.paint_audio_stage(ui, work_rect);
        } else if self.compare_mode == CompareMode::SideBySide {
            let gap = 14.0;
            let half_w = ((work_rect.width() - gap) * 0.5).max(120.0);
            let left_stage =
                Rect::from_min_size(work_rect.left_top(), vec2(half_w, work_rect.height()));
            let right_stage = Rect::from_min_size(
                pos2(work_rect.left() + half_w + gap, work_rect.top()),
                vec2(half_w, work_rect.height()),
            );
            self.compare_drop_rects = Some((left_stage, right_stage));
            self.paint_single_gate(
                ui,
                left_stage,
                self.active_id,
                self.index,
                Some("A · 主画面"),
                true,
            );
            self.paint_single_gate(
                ui,
                right_stage,
                self.compare_id,
                self.compare_index,
                Some("B · 对比画面"),
                false,
            );
        } else {
            self.paint_primary_or_composite_gate(ui, work_rect);
        }

        if self.show_info_hud {
            self.paint_info_hud(ui, work_rect);
        }
    }

    fn paint_audio_time_track(&mut self, ui: &mut Ui, rect: Rect, count: usize) {
        let painter = ui.painter();
        painter.rect(
            rect,
            0.0,
            Color32::from_rgb(15, 15, 13),
            Stroke::new(1.0, line_soft()),
            StrokeKind::Inside,
        );

        let track = Rect::from_center_size(rect.center(), vec2((rect.width() - 36.0).max(40.0), 6.0));
        let resp = ui.interact(rect, Id::new("audio_time_track"), Sense::click_and_drag());
        self.track_input(&resp, track, count);
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }

        // Subtle tick marks along the track
        for i in 0..=20 {
            let x = track.left() + track.width() * (i as f32 / 20.0);
            let h = if i % 5 == 0 { 8.0 } else { 4.0 };
            painter.line_segment(
                [pos2(x, track.bottom() + 4.0), pos2(x, track.bottom() + 4.0 + h)],
                Stroke::new(1.0, line_soft()),
            );
        }

        // Base track
        painter.rect_filled(track, 3.0, Color32::from_rgb(44, 42, 38));

        let progress = if count > 1 {
            (self.index as f32 / (count - 1) as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let fill_w = track.width() * progress;
        if fill_w > 0.5 {
            painter.rect_filled(
                Rect::from_min_size(track.left_top(), vec2(fill_w, track.height())),
                3.0,
                ACCENT,
            );
        }

        // Playhead knob
        let head_x = track.left() + fill_w;
        painter.circle_filled(pos2(head_x, track.center().y), 6.0, PAPER);
        painter.circle_stroke(pos2(head_x, track.center().y), 6.0, Stroke::new(1.5, ACCENT));

        // Hover preview line & time
        if let Some(pos) = resp.hover_pos() {
            let ratio = ((pos.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0);
            let hx = track.left() + track.width() * ratio;
            painter.line_segment(
                [pos2(hx, rect.top() + 8.0), pos2(hx, rect.bottom() - 8.0)],
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(241, 234, 223, 110)),
            );
            let sec = (ratio as f64) * (count as f64 / self.fps.max(1.0));
            let mins = (sec / 60.0).floor() as u64;
            let rem = sec - (mins as f64) * 60.0;
            painter.text(
                pos2(hx, rect.top() + 14.0),
                Align2::CENTER_CENTER,
                format!("{mins:02}:{rem:05.2}"),
                FontId::new(10.0, FontFamily::Monospace),
                PAPER,
            );
        }
    }

    fn paint_audio_stage(&mut self, ui: &mut Ui, work_rect: Rect) {
        let Some((title, spec, count, wf_arc)) = self.active_entry().map(|e| {
            (
                e.title.clone(),
                e.color_spec.clone(),
                e.count.max(1),
                std::sync::Arc::clone(&e.waveform),
            )
        }) else {
            return;
        };

        let analysis_opt = wf_arc.lock().ok().and_then(|g| g.clone());
        let progress = if count > 1 {
            (self.index as f32 / (count - 1) as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let cur_secs = self
            .mpv_main
            .as_ref()
            .map(|m| m.time_pos.max(0.0) as f32)
            .unwrap_or_else(|| (self.index as f32) / self.fps.max(1.0) as f32);

        // Update 32-band smoothed spectrum & peak-hold caps
        let mut bass_energy = 0.0f32;
        if let Some(ref a) = analysis_opt {
            let total_frames = a.spec_frames.len() / a.spec_bands.max(1);
            let f_idx = ((cur_secs * a.spec_fps).floor() as usize).min(total_frames.saturating_sub(1));
            for b in 0..32 {
                let target = if self.playing && total_frames > 0 && b < a.spec_bands {
                    a.spec_frames[f_idx * a.spec_bands + b] as f32 / 255.0
                } else {
                    0.04
                };
                let cur = self.viz_smooth[b];
                let alpha = if target > cur { 0.45 } else { 0.18 };
                let next = cur + (target - cur) * alpha;
                self.viz_smooth[b] = next;
                if next >= self.viz_peaks[b] {
                    self.viz_peaks[b] = next;
                } else {
                    self.viz_peaks[b] = (self.viz_peaks[b] - 0.014).max(next);
                }
                if b < 6 {
                    bass_energy += next;
                }
            }
            bass_energy /= 6.0;
        }
        if self.playing {
            ui.ctx().request_repaint_after(Duration::from_millis(8));
        }

        // Centered studio visualizer box
        let wf_w = (work_rect.width() - 96.0).clamp(260.0, 980.0);
        let wf_h = 200.0f32.min((work_rect.height() - 150.0).max(96.0));
        let wf_rect = Rect::from_center_size(work_rect.center() + vec2(0.0, 22.0), vec2(wf_w, wf_h));

        // Title & audio metadata above visualizer
        let painter = ui.painter();
        painter.text(
            pos2(wf_rect.center().x, wf_rect.top() - 72.0),
            Align2::CENTER_CENTER,
            &title,
            FontId::new(20.0, FontFamily::Proportional),
            PAPER,
        );
        let mut meta_line = spec;
        if let Some(mpv) = &self.mpv_main {
            let mut parts = Vec::new();
            if !mpv.meta.audio_codec.is_empty() {
                parts.push(mpv.meta.audio_codec.to_uppercase());
            }
            if mpv.meta.audio_samplerate > 0 {
                parts.push(format!(
                    "{:.1} kHz",
                    mpv.meta.audio_samplerate as f64 / 1000.0
                ));
            }
            if mpv.meta.audio_channels > 0 {
                parts.push(if mpv.meta.audio_channels == 2 {
                    "Stereo".into()
                } else {
                    format!("{}ch", mpv.meta.audio_channels)
                });
            }
            if mpv.meta.audio_bitrate > 0 {
                parts.push(format!("{} kbps", mpv.meta.audio_bitrate / 1000));
            }
            if !parts.is_empty() {
                meta_line = parts.join("  ·  ");
            }
        }
        painter.text(
            pos2(wf_rect.center().x, wf_rect.top() - 48.0),
            Align2::CENTER_CENTER,
            meta_line,
            FontId::new(11.0, FontFamily::Monospace),
            MUTED,
        );

        // Mode switch pill (`实时频谱` | `全局波形`)
        let pill_w = 68.0;
        let pill_h = 22.0;
        let pill_y = wf_rect.top() - 28.0;
        let left_pill = Rect::from_min_size(
            pos2(wf_rect.center().x - pill_w - 2.0, pill_y),
            vec2(pill_w, pill_h),
        );
        let right_pill = Rect::from_min_size(
            pos2(wf_rect.center().x + 2.0, pill_y),
            vec2(pill_w, pill_h),
        );
        let lp_resp = ui.interact(left_pill, Id::new("viz_mode_spec"), Sense::click());
        let rp_resp = ui.interact(right_pill, Id::new("viz_mode_wave"), Sense::click());
        for (r, resp, label, active) in [
            (left_pill, &lp_resp, "实时频谱", self.audio_viz_spectrum),
            (right_pill, &rp_resp, "全局波形", !self.audio_viz_spectrum),
        ] {
            ui.painter().rect(
                r,
                0.0,
                if active {
                    ACCENT_SOFT
                } else if resp.hovered() {
                    Color32::from_rgba_unmultiplied(241, 234, 223, 12)
                } else {
                    Color32::TRANSPARENT
                },
                Stroke::new(1.0, if active { ACCENT } else { line_soft() }),
                StrokeKind::Inside,
            );
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::new(10.5, FontFamily::Proportional),
                if active || resp.hovered() { PAPER } else { MUTED },
            );
        }
        if lp_resp.clicked() {
            self.audio_viz_spectrum = true;
        }
        if rp_resp.clicked() {
            self.audio_viz_spectrum = false;
        }

        let painter = ui.painter();
        let mid_y = wf_rect.top() + wf_rect.height() * 0.64;
        let up_max = (mid_y - wf_rect.top() - 6.0).max(20.0);
        let down_max = (wf_rect.bottom() - mid_y - 4.0).max(12.0);

        painter.line_segment(
            [pos2(wf_rect.left(), mid_y), pos2(wf_rect.right(), mid_y)],
            Stroke::new(1.0, line_soft()),
        );

        if self.audio_viz_spectrum {
            // Mode 1: 64-bar symmetric live FFT spectrum (bass in center, highs radiating outward)
            let resp = ui.interact(wf_rect, Id::new("audio_spec_stage"), Sense::click());
            if resp.double_clicked() {
                self.toggle_play();
            }
            let total_bars = 64usize;
            let step = wf_rect.width() / total_bars as f32;
            let bar_w = (step * 0.62).clamp(2.5, 9.0);
            for i in 0..total_bars {
                // Mirror band 0 (bass) at center (31/32), band 31 (treble) at edges (0/63)
                let band = if i < 32 { 31 - i } else { i - 32 };
                let amp = self.viz_smooth[band].clamp(0.04, 1.0);
                let pk = self.viz_peaks[band].clamp(0.04, 1.0);
                let x = wf_rect.left() + (i as f32 + 0.5) * step;

                let h_up = (amp * up_max).max(2.0);
                let h_dn = (amp * down_max).max(1.5);
                let pk_y = mid_y - (pk * up_max).max(2.0) - 3.0;

                painter.rect_filled(
                    Rect::from_min_max(
                        pos2(x - bar_w * 0.5, mid_y - h_up),
                        pos2(x + bar_w * 0.5, mid_y - 0.5),
                    ),
                    1.0,
                    ACCENT,
                );
                // Peak-hold cap
                painter.rect_filled(
                    Rect::from_min_max(
                        pos2(x - bar_w * 0.5, pk_y - 1.5),
                        pos2(x + bar_w * 0.5, pk_y + 0.5),
                    ),
                    0.5,
                    Color32::from_rgba_unmultiplied(241, 234, 223, 200),
                );
                // 45% mirrored reflection
                painter.rect_filled(
                    Rect::from_min_max(
                        pos2(x - bar_w * 0.5, mid_y + 0.5),
                        pos2(x + bar_w * 0.5, mid_y + h_dn),
                    ),
                    1.0,
                    Color32::from_rgba_unmultiplied(228, 85, 45, 105),
                );
            }
        } else {
            // Mode 2: 220-bar global studio waveform with playhead beat pulse & click/drag seek
            let resp = ui.interact(
                wf_rect,
                Id::new("audio_waveform_stage"),
                Sense::click_and_drag(),
            );
            if resp.double_clicked() {
                self.toggle_play();
            } else {
                self.track_input(&resp, wf_rect, count);
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }

            let bars: Vec<f32> = analysis_opt
                .map(|a| a.peaks)
                .unwrap_or_else(|| vec![0.12; 180]);
            let n = bars.len().max(1);
            let step = wf_rect.width() / n as f32;
            let bar_w = (step * 0.64).clamp(1.5, 4.0);
            let head_bar = progress * (n as f32);

            for (i, &amp) in bars.iter().enumerate() {
                let x = wf_rect.left() + (i as f32 + 0.5) * step;
                let bar_ratio = (i as f32 + 0.5) / n as f32;
                let played = bar_ratio <= progress;
                let dist = ((i as f32) - head_bar).abs();
                let pulse = if self.playing && dist < 7.0 {
                    1.0 + (1.0 - dist / 7.0) * bass_energy * 0.45
                } else {
                    1.0
                };
                let top_col = if played {
                    ACCENT
                } else {
                    Color32::from_rgb(76, 72, 64)
                };
                let bot_col = if played {
                    Color32::from_rgba_unmultiplied(228, 85, 45, 110)
                } else {
                    Color32::from_rgba_unmultiplied(76, 72, 64, 95)
                };

                let h_up = (amp * pulse * up_max).clamp(2.0, up_max);
                let h_dn = (amp * pulse * down_max).clamp(1.5, down_max);
                painter.rect_filled(
                    Rect::from_min_max(
                        pos2(x - bar_w * 0.5, mid_y - h_up),
                        pos2(x + bar_w * 0.5, mid_y - 0.5),
                    ),
                    1.0,
                    top_col,
                );
                painter.rect_filled(
                    Rect::from_min_max(
                        pos2(x - bar_w * 0.5, mid_y + 0.5),
                        pos2(x + bar_w * 0.5, mid_y + h_dn),
                    ),
                    1.0,
                    bot_col,
                );
            }

            let head_x = wf_rect.left() + wf_rect.width() * progress;
            painter.line_segment(
                [pos2(head_x, wf_rect.top()), pos2(head_x, wf_rect.bottom())],
                Stroke::new(1.5, PAPER),
            );

            if let Some(pos) = resp.hover_pos() {
                let ratio = ((pos.x - wf_rect.left()) / wf_rect.width().max(1.0)).clamp(0.0, 1.0);
                let hx = wf_rect.left() + wf_rect.width() * ratio;
                painter.line_segment(
                    [pos2(hx, wf_rect.top()), pos2(hx, wf_rect.bottom())],
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(241, 234, 223, 120)),
                );
                let sec = (ratio as f64) * (count as f64 / self.fps.max(1.0));
                let mins = (sec / 60.0).floor() as u64;
                let rem = sec - (mins as f64) * 60.0;
                painter.text(
                    pos2(hx, wf_rect.bottom() + 14.0),
                    Align2::CENTER_CENTER,
                    format!("{mins:02}:{rem:05.2}"),
                    FontId::new(10.5, FontFamily::Monospace),
                    ACCENT,
                );
            }
        }
    }

    fn paint_info_hud(&self, ui: &Ui, work_rect: Rect) {
        let Some(entry) = self.active_entry() else {
            return;
        };
        let mut lines: Vec<(String, String)> = Vec::new();
        lines.push(("素材".into(), entry.title.clone()));
        lines.push((
            "规格".into(),
            format!(
                "{} × {}  ·  {:.3} FPS  ·  {} 帧",
                entry.width, entry.height, self.fps, entry.count
            ),
        ));
        if entry.kind == SourceKind::Video {
            if let Some(mpv) = &self.mpv_main {
                let codec = if mpv.meta.video_codec.is_empty() {
                    "—".into()
                } else {
                    mpv.meta.video_codec.clone()
                };
                let hw = if mpv.meta.hwdec_current.is_empty() || mpv.meta.hwdec_current == "no" {
                    "软解 (CPU)".into()
                } else {
                    format!("硬解 ({})", mpv.meta.hwdec_current)
                };
                lines.push(("解码".into(), format!("{codec}  ·  {hw}")));
                let pix = if mpv.meta.pixelformat.is_empty() {
                    "—"
                } else {
                    &mpv.meta.pixelformat
                };
                let cm = if mpv.meta.colormatrix.is_empty() {
                    "—"
                } else {
                    &mpv.meta.colormatrix
                };
                let pri = if mpv.meta.primaries.is_empty() {
                    "—"
                } else {
                    &mpv.meta.primaries
                };
                lines.push(("色彩".into(), format!("{pix}  ·  {cm} / {pri}")));
                if !mpv.meta.audio_codec.is_empty() {
                    lines.push(("音频".into(), mpv.meta.audio_codec.clone()));
                }
            }
        }
        lines.push((
            "视图".into(),
            format!(
                "{:.2}×  ·  帧 {} / {}  ·  {}",
                self.zoom,
                self.index,
                entry.count,
                format_tc(self.index, self.fps)
            ),
        ));

        let row_h = 18.0;
        let pad_x = 12.0;
        let pad_y = 10.0;
        let box_w = 340.0;
        let box_h = pad_y * 2.0 + 18.0 + (lines.len() as f32) * row_h;
        let hud_rect = Rect::from_min_size(
            pos2(work_rect.left() + 12.0, work_rect.top() + 12.0),
            vec2(box_w, box_h),
        );
        let painter = ui.painter();
        painter.rect(
            hud_rect,
            0.0,
            Color32::from_rgba_unmultiplied(12, 12, 10, 218),
            Stroke::new(1.0, line_color()),
            StrokeKind::Inside,
        );
        painter.text(
            pos2(hud_rect.left() + pad_x, hud_rect.top() + pad_y + 5.0),
            Align2::LEFT_CENTER,
            "MEDIA INFO  ·  [I] 隐藏",
            FontId::new(10.0, FontFamily::Monospace),
            ACCENT,
        );
        for (idx, (k, v)) in lines.iter().enumerate() {
            let y = hud_rect.top() + pad_y + 22.0 + (idx as f32) * row_h;
            painter.text(
                pos2(hud_rect.left() + pad_x, y),
                Align2::LEFT_CENTER,
                k,
                FontId::new(11.0, FontFamily::Proportional),
                MUTED,
            );
            painter.text(
                pos2(hud_rect.left() + pad_x + 42.0, y),
                Align2::LEFT_CENTER,
                v,
                FontId::new(11.0, FontFamily::Monospace),
                PAPER,
            );
        }
    }

    fn ui_compare_toolbar(&mut self, ui: &mut Ui, rect: Rect) {
        ui.painter()
            .rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(20, 20, 18, 220));
        ui.painter().rect_stroke(
            rect,
            0.0,
            Stroke::new(1.0, line_color()),
            StrokeKind::Inside,
        );

        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(vec2(12.0, 2.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );

        child.label(
            egui::RichText::new("B · 对比")
                .font(FontId::new(11.0, FontFamily::Monospace))
                .color(ACCENT),
        );

        // Compare source selector
        let cmp_title = self
            .compare_id
            .and_then(|id| self.library.iter().find(|e| e.id == id))
            .map(|e| e.title.clone())
            .unwrap_or_else(|| "选择对比素材…".into());
        let (pick_rect, pick_resp) = child.allocate_exact_size(vec2(180.0, 24.0), Sense::click());
        child.painter().rect(
            pick_rect,
            0.0,
            if pick_resp.hovered() {
                Color32::from_rgba_unmultiplied(241, 234, 223, 14)
            } else {
                Color32::TRANSPARENT
            },
            Stroke::new(1.0, line_color()),
            StrokeKind::Inside,
        );
        child.painter().text(
            pos2(pick_rect.left() + 8.0, pick_rect.center().y),
            Align2::LEFT_CENTER,
            cmp_title,
            FontId::new(11.5, FontFamily::Proportional),
            PAPER,
        );
        if pick_resp.clicked() {
            self.popover = if self.popover == OpenPopover::ComparePick {
                OpenPopover::None
            } else {
                OpenPopover::ComparePick
            };
        }
        child
            .ctx()
            .data_mut(|d| d.insert_temp(Id::new("anchor_compare"), pick_rect));

        child.add_space(6.0);

        // Mode tabs: Wipe / SideBySide / Onion / Off
        for mode in [
            CompareMode::Wipe,
            CompareMode::SideBySide,
            CompareMode::Onion,
            CompareMode::Off,
        ] {
            let active = self.compare_mode == mode;
            if transport_text_btn(&mut child, mode.label(), 68.0, true, active).clicked() {
                self.compare_mode = mode;
            }
        }

        if self.compare_mode == CompareMode::Onion {
            child.add_space(8.0);
            child.label(
                egui::RichText::new("B 透明度")
                    .font(FontId::new(10.5, FontFamily::Proportional))
                    .color(MUTED),
            );
            child.add(
                egui::Slider::new(&mut self.onion_alpha, 0.0..=1.0)
                    .show_value(false)
                    .trailing_fill(true),
            );
        }

        child.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if transport_text_btn(ui, "帧同步", 56.0, true, self.compare_sync).clicked() {
                self.compare_sync = !self.compare_sync;
                if self.compare_sync {
                    self.sync_compare_to_frame(self.index);
                }
            }
        });
    }

    fn compute_gate_rect(stage_rect: Rect, aspect: f32, _fullscreen: bool) -> Rect {
        let avail_w = stage_rect.width().max(120.0);
        let avail_h = stage_rect.height().max(90.0);
        let mut w = avail_w.min(avail_h * aspect);
        let mut h = w / aspect;
        if h > avail_h {
            h = avail_h;
            w = h * aspect;
        }
        Rect::from_center_size(stage_rect.center(), vec2(w.floor(), h.floor()))
    }

    fn paint_primary_or_composite_gate(&mut self, ui: &mut Ui, stage_rect: Rect) {
        let aspect = self
            .active_entry()
            .map(|e| e.width.max(1) as f32 / e.height.max(1) as f32)
            .unwrap_or(16.0 / 9.0);
        let gate_rect = Self::compute_gate_rect(stage_rect, aspect, self.fullscreen);
        if matches!(self.compare_mode, CompareMode::Wipe | CompareMode::Onion) {
            let split = if self.compare_mode == CompareMode::Wipe {
                gate_rect.left() + gate_rect.width() * self.wipe_ratio
            } else {
                stage_rect.center().x
            };
            self.compare_drop_rects = Some((
                Rect::from_min_max(stage_rect.min, pos2(split, stage_rect.bottom())),
                Rect::from_min_max(pos2(split, stage_rect.top()), stage_rect.max),
            ));
        }
        self.gate_size = gate_rect.size();
        self.pan = Self::clamp_pan(self.zoom, self.pan, self.gate_size);

        let zoomed = self.zoom > 1.001;
        let view_rect = if zoomed { stage_rect } else { gate_rect };

        // Gate interaction: Left-drag scrub, Middle-drag (or Alt+Left) pan, Wheel zoom, Double-click play/pause
        self.handle_gate_input(ui, stage_rect, Id::new("primary_gate"));

        let active_tex = self
            .active_id
            .and_then(|id| self.resolve_entry_texture(id, self.index));
        let compare_tex = if self.compare_mode != CompareMode::Off {
            self.compare_id
                .and_then(|id| self.resolve_entry_texture(id, self.compare_index))
        } else {
            None
        };

        let img_rect = self.transformed_image_rect(gate_rect);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

        let clipped = ui.painter().with_clip_rect(view_rect);
        if let Some(tex_a) = active_tex {
            clipped.image(tex_a, img_rect, uv, Color32::WHITE);
        }

        if let Some(tex_b) = compare_tex {
            match self.compare_mode {
                CompareMode::Wipe => {
                    let split_x = gate_rect.left() + gate_rect.width() * self.wipe_ratio;
                    let right_clip = Rect::from_min_max(
                        pos2(split_x, gate_rect.top()),
                        gate_rect.right_bottom(),
                    );
                    ui.painter().with_clip_rect(right_clip).image(
                        tex_b,
                        img_rect,
                        uv,
                        Color32::WHITE,
                    );

                    // Interactive wipe handle
                    let handle_rect = Rect::from_center_size(
                        pos2(split_x, gate_rect.center().y),
                        vec2(18.0, gate_rect.height()),
                    );
                    let w_resp = ui.interact(handle_rect, Id::new("wipe_divider"), Sense::drag());
                    if w_resp.hovered() || w_resp.dragged() {
                        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                    }
                    if w_resp.dragged() {
                        if let Some(pos) = w_resp.interact_pointer_pos() {
                            self.wipe_ratio = ((pos.x - gate_rect.left())
                                / gate_rect.width().max(1.0))
                            .clamp(0.02, 0.98);
                        }
                    }
                    clipped.line_segment(
                        [
                            pos2(split_x, gate_rect.top()),
                            pos2(split_x, gate_rect.bottom()),
                        ],
                        Stroke::new(1.5, ACCENT),
                    );
                    let knob = Rect::from_center_size(
                        pos2(split_x, gate_rect.center().y),
                        vec2(20.0, 32.0),
                    );
                    clipped.rect(
                        knob,
                        0.0,
                        PANEL,
                        Stroke::new(1.0, ACCENT),
                        StrokeKind::Inside,
                    );
                    clipped.text(
                        knob.center(),
                        Align2::CENTER_CENTER,
                        "A|B",
                        FontId::new(8.5, FontFamily::Monospace),
                        PAPER,
                    );
                }
                CompareMode::Onion => {
                    let a = (self.onion_alpha.clamp(0.0, 1.0) * 255.0) as u8;
                    let tint = Color32::from_rgba_unmultiplied(255, 255, 255, a);
                    clipped.image(tex_b, img_rect, uv, tint);
                }
                _ => {}
            }
        }

        // Empty state logo inside gate
        if self.active_entry().is_none() {
            self.paint_empty_logo(&clipped, gate_rect);
        }

        // Gate corners & border ALWAYS sit cleanly above the GPU video texture!
        self.paint_gate_chrome(&clipped, gate_rect);

        // Scrubbing badge & hint overlay (works on BOTH sequences and videos now!)
        if self.active_entry().is_some() && Instant::now() < self.hint_until {
            let hint = if self.zoom > 1.01 {
                "拖动快进快退（幅度越大越快）· 滚轮调音量 · 中键平移 · 双击复位"
            } else {
                "横向拖动画面（幅度越大越快）· 滚轮调音量 · Ctrl+滚轮或双击缩放"
            };
            let h_rect = Rect::from_center_size(
                pos2(gate_rect.center().x, gate_rect.bottom() - 24.0),
                vec2(386.0, 24.0),
            );
            clipped.rect_filled(h_rect, 0.0, Color32::from_rgba_unmultiplied(10, 10, 9, 185));
            clipped.text(
                h_rect.center(),
                Align2::CENTER_CENTER,
                hint,
                FontId::new(11.0, FontFamily::Proportional),
                MUTED,
            );
        }

        if let Some(scrub) = &self.scrub_drag {
            let badge_txt = if scrub.speed_mult >= 1.6 {
                format!(
                    "{:03}F  {:+}  ({:.1}×)",
                    scrub.badge_frame, scrub.delta_frames, scrub.speed_mult
                )
            } else if scrub.delta_frames != 0 {
                format!("{:03} FRAME  {:+}", scrub.badge_frame, scrub.delta_frames)
            } else {
                format!("{:03} FRAME", scrub.badge_frame)
            };
            let bw = (badge_txt.len() as f32 * 6.8 + 22.0).max(96.0);
            let half_bw = bw * 0.5 + 6.0;
            let bx = scrub.badge_pos.x.clamp(
                gate_rect.left() + half_bw,
                (gate_rect.right() - half_bw).max(gate_rect.left() + half_bw),
            );
            let by =
                (scrub.badge_pos.y - 28.0).clamp(gate_rect.top() + 20.0, gate_rect.bottom() - 20.0);
            let b_rect = Rect::from_center_size(pos2(bx, by), vec2(bw, 24.0));
            clipped.rect(
                b_rect,
                0.0,
                Color32::from_rgba_unmultiplied(14, 14, 12, 234),
                Stroke::new(1.0, ACCENT),
                StrokeKind::Inside,
            );
            clipped.text(
                b_rect.center(),
                Align2::CENTER_CENTER,
                badge_txt,
                FontId::new(10.5, FontFamily::Monospace),
                PAPER,
            );
        }
    }

    fn paint_single_gate(
        &mut self,
        ui: &mut Ui,
        stage_rect: Rect,
        entry_id: Option<u64>,
        frame_idx: usize,
        header: Option<&str>,
        interactive_scrub: bool,
    ) {
        let aspect = entry_id
            .and_then(|id| self.library.iter().find(|e| e.id == id))
            .map(|e| e.width.max(1) as f32 / e.height.max(1) as f32)
            .unwrap_or(16.0 / 9.0);
        let gate_rect = Self::compute_gate_rect(stage_rect, aspect, self.fullscreen);
        if interactive_scrub {
            self.gate_size = gate_rect.size();
            self.handle_gate_input(ui, stage_rect, Id::new("side_gate_a"));
        } else {
            self.handle_gate_input(ui, stage_rect, Id::new("side_gate_b"));
        }

        if let Some(hdr) = header {
            let name = entry_id
                .and_then(|id| self.library.iter().find(|e| e.id == id))
                .map(|e| e.title.as_str())
                .unwrap_or("未选择");
            ui.painter().text(
                pos2(gate_rect.left(), gate_rect.top() - 6.0),
                Align2::LEFT_BOTTOM,
                format!("{hdr} · {name}"),
                FontId::new(10.0, FontFamily::Proportional),
                MUTED,
            );
        }

        let clipped = ui.painter().with_clip_rect(gate_rect);
        if let Some(id) = entry_id {
            if let Some(tex) = self.resolve_entry_texture(id, frame_idx) {
                let img_rect = self.transformed_image_rect(gate_rect);
                clipped.image(
                    tex,
                    img_rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
        } else {
            clipped.text(
                gate_rect.center(),
                Align2::CENTER_CENTER,
                "从上方对比栏选择对比素材",
                FontId::new(12.0, FontFamily::Proportional),
                MUTED,
            );
        }
        self.paint_gate_chrome(&clipped, gate_rect);
    }

    fn transformed_image_rect(&self, gate_rect: Rect) -> Rect {
        let scaled = gate_rect.size() * self.zoom;
        let center = gate_rect.center() + self.pan;
        Rect::from_center_size(center, scaled)
    }

    fn handle_gate_input(&mut self, ui: &mut Ui, gate_rect: Rect, id: Id) {
        let resp = ui.interact(gate_rect, id, Sense::click_and_drag());
        if self.active_entry().is_none() {
            return;
        }

        // Cursor feedback
        if resp.hovered() {
            let alt_or_mid = ui.ctx().input(|i| {
                i.modifiers.alt || i.pointer.button_down(egui::PointerButton::Middle)
            });
            if self.pan_drag_origin.is_some() || alt_or_mid {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            } else if self.zoom > 1.01 && self.scrub_drag.is_none() {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            } else {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
        }

        // Double click toggles play / pause
        if resp.double_clicked() {
            self.toggle_play();
            return;
        }

        // Middle mouse button (or Alt + Left) pans view
        // Capture the initiating button. Changing Alt mid-gesture must not change modes.
        if self.pan_drag_origin.is_none() && self.scrub_drag.is_none()
            && resp.is_pointer_button_down_on()
        {
            ui.ctx().input(|i| {
                let button = if i.pointer.button_down(egui::PointerButton::Middle) {
                    egui::PointerButton::Middle
                } else if i.modifiers.alt && i.pointer.primary_down() {
                    egui::PointerButton::Primary
                } else {
                    return;
                };
                if let Some(origin) = i.pointer.press_origin() {
                    self.pan_drag_origin = Some((origin, self.pan, button));
                }
            });
        }
        if let Some((origin, pan, button)) = self.pan_drag_origin {
            let (down, pos) = ui.ctx().input(|i| (i.pointer.button_down(button), i.pointer.interact_pos()));
            if let Some(pos) = pos {
                self.set_view(self.zoom, pan + (pos - origin));
                // Rebase at the clamped position so reversing at an edge is immediate.
                self.pan_drag_origin = Some((pos, self.pan, button));
            }
            if !down {
                self.pan_drag_origin = None;
            }
            return;
        }

        // Primary mouse drag scrubs: small drag = frame-by-frame, larger drag amplitude = progressive acceleration!
        if resp.drag_started_by(egui::PointerButton::Primary) {
            if let Some(pos) = resp.interact_pointer_pos() {
                self.pause_playback();
                let now = Instant::now();
                self.hint_until = now;
                self.scrub_drag = Some(ScrubDrag {
                    start_x: ui.ctx().input(|i| i.pointer.press_origin()).unwrap_or(pos).x,
                    start_index: self.index,
                    badge_pos: pos,
                    badge_frame: self.index,
                    delta_frames: 0,
                    speed_mult: 1.0,
                    fine: ui.ctx().input(|i| i.modifiers.shift),
                    width: gate_rect.width(),
                });
            }
        }
        if resp.dragged_by(egui::PointerButton::Primary) || resp.drag_stopped() {
            if let (Some(pos), Some((start_x, start_index, fine, width))) = (
                ui.ctx().input(|i| i.pointer.interact_pos()),
                self.scrub_drag
                    .as_ref()
                    .map(|s| (s.start_x, s.start_index, s.fine, s.width)),
            ) {
                let total_u = self.frame_count().max(1);
                let (delta, speed_mult) = compute_accelerated_scrub_delta(
                    pos.x - start_x,
                    width,
                    total_u,
                    fine,
                );
                let total = total_u as isize;
                let next = (start_index as isize + delta).clamp(0, total - 1) as usize;
                self.scrub_to_frame(next, fine || ui.ctx().input(|i| i.modifiers.shift), resp.drag_stopped());
                if let Some(s) = &mut self.scrub_drag {
                    s.badge_pos = pos;
                    s.badge_frame = next;
                    s.delta_frames = next as isize - start_index as isize;
                    s.speed_mult = speed_mult;
                }
            }
        }
        if resp.drag_stopped() {
            self.scrub_drag = None;
        }
    }

    fn paint_gate_chrome(&self, _painter: &egui::Painter, _gate_rect: Rect) {
        // Pure borderless video canvas: no black frame or corner reticles that flash on zoom
    }

    fn paint_empty_logo(&self, painter: &egui::Painter, gate_rect: Rect) {
        let c = gate_rect.center();
        painter.rect_filled(
            Rect::from_center_size(pos2(c.x, c.y - 42.0), vec2(4.0, 24.0)),
            0.0,
            ACCENT,
        );
        painter.text(
            pos2(c.x, c.y - 8.0),
            Align2::CENTER_CENTER,
            "LIGHT TABLE",
            FontId::new(22.0, FontFamily::Proportional),
            PAPER,
        );
        painter.text(
            pos2(c.x, c.y + 18.0),
            Align2::CENTER_CENTER,
            "检片台 · NATIVE GPU",
            FontId::new(11.5, FontFamily::Monospace),
            MUTED,
        );
        painter.text(
            pos2(c.x, c.y + 46.0),
            Align2::CENTER_CENTER,
            "拖入视频或序列帧，或从右上角「导入素材」开始",
            FontId::new(12.0, FontFamily::Proportional),
            FAINT,
        );
    }

    fn ui_popovers(&mut self, ctx: &Context) {
        if self.popover == OpenPopover::None {
            return;
        }

        let pop_frame = Frame::NONE
            .fill(PANEL)
            .stroke(Stroke::new(1.0, line_bright()))
            .inner_margin(Margin::same(10));

        let mut close_after = false;

        match self.popover {
            OpenPopover::Sources => {
                let anchor: Rect = ctx
                    .data(|d| d.get_temp(Id::new("anchor_sources")))
                    .unwrap_or_else(|| Rect::from_min_size(pos2(360.0, 44.0), vec2(200.0, 1.0)));
                let resp = Area::new(Id::new("pop_sources"))
                    .order(Order::Foreground)
                    .fixed_pos(pos2(
                        (anchor.center().x - 205.0).max(12.0),
                        anchor.bottom() + 6.0,
                    ))
                    .show(ctx, |ui| {
                        pop_frame.show(ui, |ui| {
                            ui.set_width(410.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "播放列表 · {}",
                                        self.library.len()
                                    ))
                                    .font(FontId::new(10.5, FontFamily::Monospace))
                                    .color(MUTED),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let can_step = self.library.len() > 1;
                                    if transport_text_btn(ui, "下一项", 50.0, can_step, false)
                                        .clicked()
                                    {
                                        self.step_playlist(1);
                                    }
                                    if transport_text_btn(ui, "上一项", 50.0, can_step, false)
                                        .clicked()
                                    {
                                        self.step_playlist(-1);
                                    }
                                });
                            });
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if transport_text_btn(ui, "+ 添加视频", 76.0, true, false)
                                        .clicked()
                                    {
                                        self.spawn_pick_video();
                                        close_after = true;
                                    }
                                });
                            });
                            ui.add_space(6.0);
                            if self.library.is_empty() {
                                ui.label(
                                    egui::RichText::new(
                                        "播放列表为空，点击「+ 添加视频」或直接拖入多个文件",
                                    )
                                    .font(FontId::new(11.5, FontFamily::Proportional))
                                    .color(MUTED),
                                );
                            }
                            let snapshot: Vec<(u64, String, SourceKind, u32, u32, usize)> = self
                                .library
                                .iter()
                                .map(|e| {
                                    (e.id, e.title.clone(), e.kind, e.width, e.height, e.count)
                                })
                                .collect();
                            let total_items = snapshot.len();
                            let mut to_activate = None;
                            let mut to_remove = None;
                            let mut to_move: Option<(u64, isize)> = None;
                            let list_h = (ctx.content_rect().height() - 120.0).clamp(380.0, 620.0);
                            egui::ScrollArea::vertical()
                                .min_scrolled_height(list_h.min(420.0))
                                .max_height(list_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    for (idx, (id, title, kind, w, h, count)) in
                                        snapshot.into_iter().enumerate()
                                    {
                                        let selected = self.active_id == Some(id);
                                        ui.horizontal(|ui| {
                                            let (row_r, row_resp) = ui.allocate_exact_size(
                                                vec2(280.0, 38.0),
                                                Sense::click(),
                                            );
                                            if selected || row_resp.hovered() {
                                                ui.painter().rect_filled(
                                                    row_r,
                                                    0.0,
                                                    if selected {
                                                        ACCENT_SOFT
                                                    } else {
                                                        Color32::from_rgba_unmultiplied(
                                                            241, 234, 223, 12,
                                                        )
                                                    },
                                                );
                                                ui.painter().rect_filled(
                                                    Rect::from_min_size(
                                                        row_r.left_top(),
                                                        vec2(2.0, row_r.height()),
                                                    ),
                                                    0.0,
                                                    ACCENT,
                                                );
                                            }
                                            ui.painter().text(
                                                pos2(row_r.left() + 8.0, row_r.center().y),
                                                Align2::LEFT_CENTER,
                                                format!("{:02}", idx + 1),
                                                FontId::new(10.0, FontFamily::Monospace),
                                                if selected { ACCENT } else { MUTED },
                                            );
                                            ui.painter().text(
                                                pos2(row_r.left() + 30.0, row_r.top() + 11.0),
                                                Align2::LEFT_CENTER,
                                                title,
                                                FontId::new(12.5, FontFamily::Proportional),
                                                PAPER,
                                            );
                                            ui.painter().text(
                                                pos2(row_r.left() + 30.0, row_r.bottom() - 10.0),
                                                Align2::LEFT_CENTER,
                                                format!(
                                                    "{} · {w}×{h} · {count} 帧",
                                                    kind.label_cn()
                                                ),
                                                FontId::new(9.5, FontFamily::Monospace),
                                                MUTED,
                                            );
                                            if row_resp.clicked() {
                                                to_activate = Some(id);
                                            }
                                            if transport_text_btn(ui, "↑", 24.0, idx > 0, false)
                                                .on_hover_text("上移")
                                                .clicked()
                                            {
                                                to_move = Some((id, -1));
                                            }
                                            if transport_text_btn(
                                                ui,
                                                "↓",
                                                24.0,
                                                idx + 1 < total_items,
                                                false,
                                            )
                                            .on_hover_text("下移")
                                            .clicked()
                                            {
                                                to_move = Some((id, 1));
                                            }
                                            if transport_text_btn(ui, "移除", 42.0, true, false)
                                                .clicked()
                                            {
                                                to_remove = Some(id);
                                            }
                                        });
                                    }
                                });
                            if let Some((id, dir)) = to_move {
                                self.move_entry(id, dir);
                            }
                            if let Some(id) = to_activate {
                                self.activate_entry(id);
                                close_after = true;
                            }
                            if let Some(id) = to_remove {
                                self.remove_entry(id);
                            }
                        });
                    });
                if clicked_outside(ctx, resp.response.rect, anchor) {
                    close_after = true;
                }
            }
            OpenPopover::Import => {
                let anchor: Rect = ctx
                    .data(|d| d.get_temp(Id::new("anchor_import")))
                    .unwrap_or_else(|| Rect::from_min_size(pos2(800.0, 44.0), vec2(88.0, 1.0)));
                let resp = Area::new(Id::new("pop_import"))
                    .order(Order::Foreground)
                    .fixed_pos(pos2(anchor.left().max(12.0), anchor.bottom() + 6.0))
                    .show(ctx, |ui| {
                        pop_frame.show(ui, |ui| {
                            ui.set_width(270.0);
                            ui.label(
                                egui::RichText::new("从文件载入")
                                    .font(FontId::new(10.0, FontFamily::Monospace))
                                    .color(MUTED),
                            );
                            if menu_item_card(
                                ui,
                                "视频文件",
                                "MP4 / MOV / MKV / ProRes / MXF 等直读，不转码",
                            ) {
                                self.spawn_pick_video();
                                close_after = true;
                            }
                            if menu_item_card(
                                ui,
                                "音频文件",
                                "MP3 / WAV / FLAC / M4A / OGG 等波形直读",
                            ) {
                                self.spawn_pick_audio();
                                close_after = true;
                            }
                            if menu_item_card(
                                ui,
                                "序列帧图片",
                                "多选 PNG / JPG / WebP / TIFF / EXR，自然排序",
                            ) {
                                self.spawn_pick_images();
                                close_after = true;
                            }
                            if menu_item_card(ui, "整个文件夹", "读取文件夹内的整套图片序列")
                            {
                                self.spawn_pick_folder();
                                close_after = true;
                            }
                        });
                    });
                if clicked_outside(ctx, resp.response.rect, anchor) {
                    close_after = true;
                }
            }
            OpenPopover::Keys => {
                let anchor: Rect = ctx
                    .data(|d| d.get_temp(Id::new("anchor_keys")))
                    .unwrap_or_else(|| Rect::from_min_size(pos2(900.0, 44.0), vec2(30.0, 1.0)));
                let resp = Area::new(Id::new("pop_keys"))
                    .order(Order::Foreground)
                    .fixed_pos(pos2(
                        (anchor.right() - 270.0).max(12.0),
                        anchor.bottom() + 6.0,
                    ))
                    .show(ctx, |ui| {
                        pop_frame.show(ui, |ui| {
                            ui.set_width(250.0);
                            ui.label(
                                egui::RichText::new("键盘与鼠标")
                                    .font(FontId::new(10.0, FontFamily::Monospace))
                                    .color(MUTED),
                            );
                            ui.add_space(4.0);
                            egui::Grid::new("keys_grid")
                                .num_columns(2)
                                .spacing([16.0, 6.0])
                                .show(ui, |ui| {
                                    for (k, desc) in [
                                        ("空格", "播放 / 暂停"),
                                        ("← / →", "上一帧 / 下一帧 (Shift 跳十帧)"),
                                        ("鼠标滚轮 / ↑↓", "界面任意位置调节音量"),
                                        ("M", "静音切换"),
                                        ("左键拖动画面", "快进快退 (拖拽幅度越大越快)"),
                                        ("Shift + 左键拖动", "逐帧精细微调"),
                                        ("Ctrl + 滚轮", "缩放底部进度条 (1×~16×)"),
                                        ("双击画面 / 1~4 / 0", "放大复位 / 1×~4× 定倍"),
                                        ("1 2 3 4 / 0", "1×~4× 定倍 / 适应复位"),
                                        ("F / F11 / Esc", "沉浸全屏 / 退出全屏"),
                                    ] {
                                        ui.label(
                                            egui::RichText::new(k)
                                                .font(FontId::new(11.0, FontFamily::Monospace))
                                                .color(ACCENT),
                                        );
                                        ui.label(
                                            egui::RichText::new(desc)
                                                .font(FontId::new(11.5, FontFamily::Proportional))
                                                .color(PAPER),
                                        );
                                        ui.end_row();
                                    }
                                });
                        });
                    });
                if clicked_outside(ctx, resp.response.rect, anchor) {
                    close_after = true;
                }
            }
            OpenPopover::ComparePick => {
                let anchor: Rect = ctx
                    .data(|d| d.get_temp(Id::new("anchor_compare")))
                    .unwrap_or_else(|| Rect::from_min_size(pos2(120.0, 82.0), vec2(180.0, 1.0)));
                let resp = Area::new(Id::new("pop_compare_pick"))
                    .order(Order::Foreground)
                    .fixed_pos(pos2(anchor.left(), anchor.bottom() + 4.0))
                    .show(ctx, |ui| {
                        pop_frame.show(ui, |ui| {
                            ui.set_width(250.0);
                            ui.label(
                                egui::RichText::new("选择 B 画面对比素材")
                                    .font(FontId::new(10.0, FontFamily::Monospace))
                                    .color(MUTED),
                            );
                            let items: Vec<(u64, String, SourceKind)> = self
                                .library
                                .iter()
                                .map(|e| (e.id, e.title.clone(), e.kind))
                                .collect();
                            let mut chosen: Option<Option<u64>> = None;
                            if menu_item_card(ui, "清空 B 画面", "暂停对比源") {
                                chosen = Some(None);
                            }
                            for (id, title, kind) in items {
                                if menu_item_card(ui, &title, kind.label_cn()) {
                                    chosen = Some(Some(id));
                                }
                            }
                            if let Some(sel) = chosen {
                                self.select_compare_entry(sel);
                                close_after = true;
                            }
                        });
                    });
                if clicked_outside(ctx, resp.response.rect, anchor) {
                    close_after = true;
                }
            }
            OpenPopover::FpsPick => {
                let anchor: Rect = ctx
                    .data(|d| d.get_temp(Id::new("anchor_fps")))
                    .unwrap_or_else(|| Rect::from_min_size(pos2(500.0, 500.0), vec2(80.0, 1.0)));
                let resp = Area::new(Id::new("pop_fps_pick"))
                    .order(Order::Foreground)
                    .fixed_pos(pos2(anchor.left(), (anchor.top() - 230.0).max(40.0)))
                    .show(ctx, |ui| {
                        pop_frame.show(ui, |ui| {
                            ui.set_width(110.0);
                            for &val in FPS_OPTIONS {
                                let active = (self.fps - val).abs() < 0.01;
                                if transport_text_btn(ui, &format!("{val} FPS"), 90.0, true, active)
                                    .clicked()
                                {
                                    self.fps = val;
                                    if let Some(entry) = self.active_entry_mut() {
                                        entry.fps = val;
                                        entry.duration = entry.count as f64 / val;
                                    }
                                    close_after = true;
                                }
                            }
                        });
                    });
                if clicked_outside(ctx, resp.response.rect, anchor) {
                    close_after = true;
                }
            }
            OpenPopover::Recent => {
                let anchor: Rect = ctx
                    .data(|d| d.get_temp(Id::new("anchor_recent")))
                    .unwrap_or_else(|| Rect::from_min_size(pos2(720.0, 44.0), vec2(52.0, 1.0)));
                let resp = Area::new(Id::new("pop_recent"))
                    .order(Order::Foreground)
                    .fixed_pos(pos2(anchor.left().max(12.0), anchor.bottom() + 6.0))
                    .show(ctx, |ui| {
                        pop_frame.show(ui, |ui| {
                            ui.set_width(290.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("最近打开")
                                        .font(FontId::new(10.0, FontFamily::Monospace))
                                        .color(ACCENT),
                                );
                                if !self.settings.recent_paths.is_empty() {
                                    ui.with_layout(
                                        Layout::right_to_left(Align::Center),
                                        |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new("清空")
                                                            .font(FontId::new(
                                                                10.0,
                                                                FontFamily::Proportional,
                                                            ))
                                                            .color(MUTED),
                                                    )
                                                    .frame(false),
                                                )
                                                .clicked()
                                            {
                                                self.settings.recent_paths.clear();
                                                self.persist_settings();
                                            }
                                        },
                                    );
                                }
                            });
                            ui.separator();
                            if self.settings.recent_paths.is_empty() {
                                ui.add_space(6.0);
                                ui.label(
                                    egui::RichText::new("暂无最近打开记录")
                                        .font(FontId::new(11.5, FontFamily::Proportional))
                                        .color(MUTED),
                                );
                                ui.add_space(6.0);
                            } else {
                                let recents: Vec<PathBuf> = self.settings.recent_paths.clone();
                                egui::ScrollArea::vertical()
                                    .max_height(320.0)
                                    .show(ui, |ui| {
                                        for p in recents {
                                            let name = p
                                                .file_name()
                                                .and_then(|s| s.to_str())
                                                .unwrap_or("素材")
                                                .to_string();
                                            let full_dir = p
                                                .parent()
                                                .and_then(|d| d.to_str())
                                                .unwrap_or("")
                                                .to_string();
                                            let short_dir = compact_middle(&full_dir, 36);
                                            if menu_item_card_with_hover(
                                                ui,
                                                &name,
                                                &short_dir,
                                                &p.to_string_lossy(),
                                            ) {
                                                self.ingest_dropped_paths(ctx, &[p]);
                                                close_after = true;
                                            }
                                        }
                                    });
                            }
                        });
                    });
                if clicked_outside(ctx, resp.response.rect, anchor) {
                    close_after = true;
                }
            }
            OpenPopover::Albums => {
                let anchor: Rect = ctx
                    .data(|d| d.get_temp(Id::new("anchor_albums")))
                    .unwrap_or_else(|| Rect::from_min_size(pos2(240.0, 44.0), vec2(30.0, 1.0)));
                let resp = Area::new(Id::new("pop_albums"))
                    .order(Order::Foreground)
                    .fixed_pos(pos2(anchor.left().max(12.0), anchor.bottom() + 6.0))
                    .show(ctx, |ui| {
                        pop_frame.show(ui, |ui| {
                            ui.set_width(300.0);
                            ui.label(
                                egui::RichText::new("专辑 · 播放列表")
                                    .font(FontId::new(10.0, FontFamily::Monospace))
                                    .color(ACCENT),
                            );
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                let edit = ui.add(
                                    egui::TextEdit::singleline(&mut self.album_name_input)
                                        .desired_width(188.0)
                                        .hint_text("输入专辑名保存当前列表…"),
                                );
                                let save_clicked =
                                    transport_text_btn(ui, "保存当前", 78.0, !self.library.is_empty(), true)
                                        .clicked()
                                        || (edit.lost_focus()
                                            && ui.input(|i| i.key_pressed(Key::Enter)));
                                if save_clicked {
                                    let paths: Vec<PathBuf> = self
                                        .library
                                        .iter()
                                        .filter_map(|e| e.path.clone())
                                        .collect();
                                    if paths.is_empty() {
                                        self.show_short_toast("当前播放列表为空");
                                    } else {
                                        let name = if self.album_name_input.trim().is_empty() {
                                            format!("专辑 {}", self.settings.albums.len() + 1)
                                        } else {
                                            self.album_name_input.trim().to_string()
                                        };
                                        self.settings.save_album(name.clone(), paths.clone());
                                        self.persist_settings();
                                        self.album_name_input.clear();
                                        self.show_toast(format!(
                                            "已保存专辑「{name}」· {} 项",
                                            paths.len()
                                        ));
                                    }
                                }
                            });
                            ui.separator();
                            if self.settings.albums.is_empty() {
                                ui.add_space(6.0);
                                ui.label(
                                    egui::RichText::new("暂无已保存的专辑（拖入音频或视频后点上方「保存当前」）")
                                        .font(FontId::new(11.0, FontFamily::Proportional))
                                        .color(MUTED),
                                );
                                ui.add_space(6.0);
                            } else {
                                let albums = self.settings.albums.clone();
                                let mut to_load: Option<(String, Vec<PathBuf>)> = None;
                                let mut to_delete: Option<String> = None;
                                egui::ScrollArea::vertical()
                                    .max_height(300.0)
                                    .show(ui, |ui| {
                                        for alb in albums {
                                            ui.horizontal(|ui| {
                                                let sub = format!("{} 项素材 · 点击载入播放", alb.paths.len());
                                                let mut sub_ui = ui.new_child(
                                                    egui::UiBuilder::new().max_rect(
                                                        Rect::from_min_size(
                                                            ui.cursor().min,
                                                            vec2(258.0, 42.0),
                                                        ),
                                                    ),
                                                );
                                                if menu_item_card(&mut sub_ui, &alb.name, &sub) {
                                                    to_load = Some((alb.name.clone(), alb.paths.clone()));
                                                }
                                                ui.allocate_space(vec2(258.0, 42.0));
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            egui::RichText::new("×")
                                                                .font(FontId::new(
                                                                    13.0,
                                                                    FontFamily::Monospace,
                                                                ))
                                                                .color(MUTED),
                                                        )
                                                        .frame(false),
                                                    )
                                                    .on_hover_text("删除该专辑")
                                                    .clicked()
                                                {
                                                    to_delete = Some(alb.name.clone());
                                                }
                                            });
                                        }
                                    });
                                if let Some((name, paths)) = to_load {
                                    self.pause_playback();
                                    self.library.clear();
                                    self.active_id = None;
                                    let scan = scan_paths(&paths);
                                    if !scan.videos.is_empty() {
                                        self.load_video_paths(ctx, scan.videos);
                                    }
                                    if !scan.audios.is_empty() {
                                        self.load_audio_paths(ctx, scan.audios);
                                    }
                                    self.show_toast(format!("已载入专辑「{name}」"));
                                    close_after = true;
                                }
                                if let Some(del_name) = to_delete {
                                    self.settings.albums.retain(|a| a.name != del_name);
                                    self.persist_settings();
                                    self.show_short_toast(format!("已删除专辑「{del_name}」"));
                                }
                            }
                        });
                    });
                if clicked_outside(ctx, resp.response.rect, anchor) {
                    close_after = true;
                }
            }
            OpenPopover::Settings => {
                let anchor: Rect = ctx
                    .data(|d| d.get_temp(Id::new("anchor_settings")))
                    .unwrap_or_else(|| Rect::from_min_size(pos2(860.0, 44.0), vec2(30.0, 1.0)));
                let resp = Area::new(Id::new("pop_settings"))
                    .order(Order::Foreground)
                    .fixed_pos(pos2(
                        (anchor.right() - 270.0).max(12.0),
                        anchor.bottom() + 6.0,
                    ))
                    .show(ctx, |ui| {
                        pop_frame.show(ui, |ui| {
                            ui.set_width(250.0);
                            ui.label(
                                egui::RichText::new("设置与工具")
                                    .font(FontId::new(10.0, FontFamily::Monospace))
                                    .color(ACCENT),
                            );
                            let si_title = if self.settings.single_instance {
                                "窗口模式 · 单实例（当前）"
                            } else {
                                "窗口模式 · 多实例（当前）"
                            };
                            let si_sub = if self.settings.single_instance {
                                "双击新视频复用本窗口（点击切换多实例）"
                            } else {
                                "双击新视频打开新窗口（点击切换单实例）"
                            };
                            if menu_item_card(ui, si_title, si_sub) {
                                self.settings.single_instance = !self.settings.single_instance;
                                self.persist_settings();
                                self.show_short_toast(if self.settings.single_instance {
                                    "已切换 · 单实例模式"
                                } else {
                                    "已切换 · 多实例模式"
                                });
                            }

                            let sc_title = if self.settings.screenshot_to_clipboard {
                                "按 S 截图 · 复制到剪贴板"
                            } else {
                                "按 S 截图 · 保存原画 PNG"
                            };
                            let sc_sub = if self.settings.screenshot_to_clipboard {
                                "点击切换为保存到素材同目录"
                            } else {
                                "点击切换为直接复制到剪贴板"
                            };
                            if menu_item_card(ui, sc_title, sc_sub) {
                                self.settings.screenshot_to_clipboard =
                                    !self.settings.screenshot_to_clipboard;
                                self.persist_settings();
                                self.show_short_toast(if self.settings.screenshot_to_clipboard {
                                    "按 S 截图 · 复制到剪贴板"
                                } else {
                                    "按 S 截图 · 保存原画 PNG"
                                });
                            }

                            ui.separator();
                            if menu_item_card(ui, "快捷键与操作说明", "查看播放、缩放、截图与对比快捷键")
                            {
                                self.popover = OpenPopover::Keys;
                            }
                            if menu_item_card(ui, "更新说明", "查看 v2.0.0 至今的完整版本更新记录")
                            {
                                self.popover = OpenPopover::Changelog;
                            }

                            let upd_title = if self.update_checking {
                                "正在检查更新…".into()
                            } else if let Some(ver) = &self.available_update {
                                format!("发现新版本 v{ver} · 点击更新")
                            } else {
                                "检查更新".into()
                            };
                            let upd_sub = format!("当前版本 v{}", env!("CARGO_PKG_VERSION"));
                            if menu_item_card(ui, &upd_title, &upd_sub) && !self.update_checking {
                                self.update_checking = true;
                                spawn_github_update(self.update_tx.clone(), ctx.clone());
                                close_after = true;
                            }
                        });
                    });
                if clicked_outside(ctx, resp.response.rect, anchor) {
                    close_after = true;
                }
            }
            OpenPopover::Changelog => {
                let screen = ctx.content_rect();
                let modal_h = (screen.height() - 140.0).clamp(300.0, 520.0);
                let resp = Area::new(Id::new("pop_changelog"))
                    .order(Order::Foreground)
                    .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
                    .show(ctx, |ui| {
                        pop_frame.show(ui, |ui| {
                            ui.set_width(440.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "LIGHT TABLE 更新说明  ·  当前 v{}",
                                        env!("CARGO_PKG_VERSION")
                                    ))
                                    .font(FontId::new(11.0, FontFamily::Monospace))
                                    .color(ACCENT),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("关闭 [Esc]")
                                                    .font(FontId::new(
                                                        10.5,
                                                        FontFamily::Proportional,
                                                    ))
                                                    .color(MUTED),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        close_after = true;
                                    }
                                });
                            });
                            ui.separator();
                            egui::ScrollArea::vertical()
                                .max_height(modal_h)
                                .show(ui, |ui| {
                                    for (ver, notes) in CHANGELOG_ENTRIES {
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new(*ver)
                                                .font(FontId::new(12.0, FontFamily::Monospace))
                                                .strong()
                                                .color(PAPER),
                                        );
                                        for line in *notes {
                                            ui.label(
                                                egui::RichText::new(format!("  · {line}"))
                                                    .font(FontId::new(
                                                        11.0,
                                                        FontFamily::Proportional,
                                                    ))
                                                    .color(MUTED),
                                            );
                                        }
                                        ui.add_space(4.0);
                                    }
                                });
                        });
                    });
                if clicked_outside(
                    ctx,
                    resp.response.rect,
                    Rect::from_min_size(screen.left_top(), Vec2::ZERO),
                ) {
                    close_after = true;
                }
            }
            OpenPopover::None => {}
        }

        if close_after {
            self.popover = OpenPopover::None;
        }
    }

    fn ui_toast_and_drop_overlay(&mut self, ctx: &Context) {
        // Drag-hover full window highlight
        let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering_files {
            let (screen, label, inset, border_width) = if self.compare_mode != CompareMode::Off {
                // OLE can suppress mouse moves, so keep sampling even when paused.
                ctx.request_repaint_after(Duration::from_millis(16));
                match self.drop_target(ctx) {
                    Some((DropSide::A, rect)) => (rect, "松手载入 A 屏", 2.0, 3.0),
                    Some((DropSide::B, rect)) => (rect, "松手载入 B 屏", 2.0, 3.0),
                    None => (ctx.content_rect(), "松手导入素材", 18.0, 1.5),
                }
            } else {
                (ctx.content_rect(), "松手导入视频、序列帧或文件夹", 18.0, 1.5)
            };
            let fg = ctx.layer_painter(egui::LayerId::new(Order::Foreground, Id::new("drop_mask")));
            fg.rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(10, 10, 9, 210));
            fg.rect_stroke(
                screen.shrink(inset),
                0.0,
                Stroke::new(border_width, ACCENT),
                StrokeKind::Inside,
            );
            fg.text(
                screen.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::new(16.0, FontFamily::Proportional),
                PAPER,
            );
        }

        // Toast notification
        if let Some((msg, until)) = &self.toast {
            if Instant::now() < *until {
                let screen = ctx.content_rect();
                Area::new(Id::new("toast_area"))
                    .order(Order::Foreground)
                    .interactable(false)
                    .anchor(Align2::CENTER_TOP, vec2(0.0, 56.0))
                    .constrain_to(screen)
                    .show(ctx, |ui| {
                        Frame::NONE
                            .fill(Color32::from_rgba_unmultiplied(20, 20, 18, 242))
                            .stroke(Stroke::new(1.0, ACCENT))
                            .inner_margin(Margin::symmetric(14, 7))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(msg)
                                            .font(FontId::new(12.0, FontFamily::Proportional))
                                            .color(PAPER),
                                    )
                                    .extend(),
                                );
                            });
                    });
                ctx.request_repaint_after(Duration::from_millis(200));
            } else {
                self.toast = None;
            }
        }
    }
}

impl eframe::App for LightTableApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        INK.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Egui has already captured this frame's viewport. Keep its layout
        // consistent even if a shortcut or a panel button resizes the HWND.
        self.win_ctrl.sync_fullscreen();
        self.fullscreen = self.win_ctrl.fullscreen;
        self.handle_shortcuts(&ctx);
        self.handle_global_wheel_volume(&ctx);
        self.tick_updates(&ctx, frame);

        // Pause background thumbnailer whenever user is actively scrubbing/dragging
        let cooldown = Duration::from_millis(300).saturating_sub(self.last_scrub_activity.elapsed());
        if !cooldown.is_zero() {
            ctx.request_repaint_after(cooldown);
        }
        let user_busy = self.scrub_drag.is_some() || self.filmstrip_drag || !cooldown.is_zero();
        self.thumb_pause
            .store(user_busy, std::sync::atomic::Ordering::Relaxed);

        // Only lazily start thumbnail extraction for the currently active video when filmstrip mode is ON
        if !self.settings.compact_timeline {
            let pause_flag = std::sync::Arc::clone(&self.thumb_pause);
            if let Some(entry) = self.active_entry_mut() {
                entry.ensure_video_thumbs_started(pause_flag);
            }
        }

        let dock_h = if self.settings.compact_timeline {
            112.0
        } else {
            168.0
        };

        let fs_idle_secs = self.last_pointer_move.elapsed().as_secs_f32();
        let screen = ctx.content_rect();
        let hover_pos = ctx.input(|i| i.pointer.hover_pos());
        let near_bottom = hover_pos
            .map(|p| p.y >= screen.bottom() - (dock_h + 6.0))
            .unwrap_or(false);

        if !self.fullscreen {
            Panel::top("lt_top_bar")
                .exact_size(46.0)
                .frame(Frame::NONE.fill(INK))
                .show(ui, |ui| self.ui_top_bar(ui));

            Panel::bottom("lt_deck")
                .exact_size(dock_h)
                .frame(Frame::NONE.fill(INK))
                .show(ui, |ui| self.ui_deck(ui));
        }

        // In fullscreen, CentralPanel always fills 100% of the screen edge-to-edge without jumping
        CentralPanel::no_frame().show(ui, |ui| self.ui_stage(ui));

        // Fullscreen translucent floating bottom dock: ONLY appears when pointer moves to bottom edge
        if self.fullscreen {
            let show_fs_deck =
                near_bottom || self.filmstrip_drag || self.popover == OpenPopover::FpsPick;
            if show_fs_deck {
                Area::new(Id::new("fs_floating_deck"))
                    .order(Order::Foreground)
                    .fixed_pos(pos2(screen.left(), screen.bottom() - dock_h))
                    .show(&ctx, |ui| {
                        Frame::NONE.show(ui, |ui| {
                            ui.set_min_size(vec2(screen.width(), dock_h));
                            ui.set_max_size(vec2(screen.width(), dock_h));
                            self.ui_deck(ui);
                        });
                    });
            } else if fs_idle_secs < 2.5 {
                let rem = (2.55 - fs_idle_secs).max(0.05);
                ctx.request_repaint_after(Duration::from_secs_f32(rem));
            } else if self.popover == OpenPopover::None {
                ctx.set_cursor_icon(CursorIcon::None);
            }
        }

        // Outer window border in frameless mode
        if !self.fullscreen {
            let r = ctx.content_rect();
            ctx.layer_painter(egui::LayerId::new(Order::Foreground, Id::new("win_border")))
                .rect_stroke(r, 0.0, Stroke::new(1.0, line_soft()), StrokeKind::Inside);
        }

        self.ui_popovers(&ctx);
        self.ui_toast_and_drop_overlay(&ctx);
        self.paint_resize_edges(&ctx);

        // Throttle idle (no-button) WM_MOUSEMOVE inside the center canvas so hovering doesn't spin GPU at 20%+
        let ppp = ctx.pixels_per_point().max(1.0);
        // Handle releases outside the original widget as well as stationary holds.
        let dragging = self.filmstrip_drag || self.scrub_drag.is_some();
        if dragging && !ctx.input(|i| i.pointer.any_down()) {
            self.filmstrip_drag = false;
            self.scrub_drag = None;
        }
        if self.scrub_preview {
            let remaining = Duration::from_millis(90).saturating_sub(self.last_scrub_activity.elapsed());
            if remaining.is_zero() || (!self.filmstrip_drag && self.scrub_drag.is_none()) {
                self.settle_scrub();
            } else {
                ctx.request_repaint_after(remaining);
            }
        }
        if self.playing
            || (self.compare_mode != CompareMode::Off && self.compare_playing)
            || (dragging && ctx.input(|i| i.pointer.delta() != Vec2::ZERO))
        {
            ctx.request_repaint_after(Duration::from_millis(8));
        }

        let cr = ctx.content_rect();
        let top_pad = if self.fullscreen { 12.0 } else { 52.0 };
        let bot_pad = dock_h + 12.0;
        let edge_pad = 12.0;
        let idle_throttle_ok = !self.fullscreen
            && self.popover == OpenPopover::None
            && self.scrub_drag.is_none()
            && self.pan_drag_origin.is_none()
            && !self.filmstrip_drag;
        self.win_ctrl.set_idle_mouse_throttle(
            idle_throttle_ok,
            ((cr.left() + edge_pad) * ppp) as i32,
            ((cr.top() + top_pad) * ppp) as i32,
            ((cr.right() - edge_pad) * ppp) as i32,
            ((cr.bottom() - bot_pad) * ppp) as i32,
        );
    }

    fn on_exit(&mut self, gl: Option<&glow::Context>) {
        self.persist_settings();
        if let Some(mut cmp) = self.mpv_compare.take() {
            cmp.destroy(gl);
        }
        if let Some(mut main) = self.mpv_main.take() {
            main.destroy(gl);
        }
    }
}

/// Computes non-linear frame delta and instantaneous speed multiplier from horizontal drag `dx`:
/// - Small amplitude (`|dx| <= 30px`): linear 1 frame per 6px for single-frame accuracy.
/// - Larger amplitude (`|dx| > 30px`): progressive power-law acceleration (`u^2.05`) scaled with clip length,
///   giving smooth, controllable fast scrubbing across long clips.
fn compute_accelerated_scrub_delta(
    dx: f32,
    gate_w: f32,
    total_frames: usize,
    fine: bool,
) -> (isize, f32) {
    if fine {
        return (((dx / 24.0).round() as isize), 0.5);
    }
    let d = dx.abs() as f64;
    if d < 1.0 {
        return (0, 1.0);
    }
    let sign = dx.signum() as f64;
    let base_deriv = 1.0 / 12.0;
    let linear = d * base_deriv;
    if d <= 120.0 {
        return ((sign * linear).round() as isize, 1.0);
    }

    let ref_w = gate_w.max(480.0) as f64;
    let span = ((total_frames as f64) * 0.06).clamp(36.0, 1_800.0);
    let u = (d - 120.0) / ref_w;
    let accel = span * u.powf(1.65);
    let total_delta = sign * (linear + accel);

    // Instantaneous derivative ratio relative to base (1/12 frames/px)
    let inst_deriv = base_deriv + (1.65 * span * u.powf(0.65)) / ref_w;
    let speed_mult = ((inst_deriv / base_deriv) as f32).clamp(1.0, 24.0);
    (total_delta.round() as isize, speed_mult)
}

fn clicked_outside(ctx: &Context, pop_rect: Rect, trigger_rect: Rect) -> bool {
    ctx.input(|i| {
        if i.pointer.any_pressed() {
            if let Some(pos) = i.pointer.interact_pos() {
                return !pop_rect.contains(pos) && !trigger_rect.contains(pos);
            }
        }
        false
    })
}

fn compact_middle(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars || max_chars < 8 {
        return s.to_string();
    }
    let head = (max_chars - 3) / 2;
    let tail = max_chars - 3 - head;
    let left: String = chars[..head].iter().collect();
    let right: String = chars[chars.len() - tail..].iter().collect();
    format!("{left}...{right}")
}

fn menu_item_card(ui: &mut Ui, title: &str, subtitle: &str) -> bool {
    menu_item_card_with_hover(ui, title, subtitle, "")
}

fn menu_item_card_with_hover(ui: &mut Ui, title: &str, subtitle: &str, hover: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            0.0,
            Color32::from_rgba_unmultiplied(241, 234, 223, 14),
        );
        ui.painter().rect_filled(
            Rect::from_min_size(rect.left_top(), vec2(2.0, rect.height())),
            0.0,
            ACCENT,
        );
    }
    let clipped = ui.painter().with_clip_rect(rect.shrink2(vec2(6.0, 0.0)));
    clipped.text(
        pos2(rect.left() + 8.0, rect.top() + 12.0),
        Align2::LEFT_CENTER,
        title,
        FontId::new(12.5, FontFamily::Proportional),
        PAPER,
    );
    clipped.text(
        pos2(rect.left() + 8.0, rect.bottom() - 10.0),
        Align2::LEFT_CENTER,
        subtitle,
        FontId::new(10.0, FontFamily::Proportional),
        MUTED,
    );
    let resp = if hover.is_empty() {
        resp
    } else {
        resp.on_hover_text(hover)
    };
    resp.clicked()
}

fn win_chrome_button(ui: &mut Ui, kind: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(34.0, 28.0), Sense::click());
    if resp.hovered() {
        let fill = if kind == "close" {
            ACCENT
        } else {
            Color32::from_rgba_unmultiplied(241, 234, 223, 18)
        };
        ui.painter().rect_filled(rect, 0.0, fill);
    }
    let stroke = Stroke::new(1.2, if resp.hovered() { PAPER } else { MUTED });
    let c = rect.center();
    match kind {
        "min" => {
            ui.painter()
                .line_segment([pos2(c.x - 4.5, c.y), pos2(c.x + 4.5, c.y)], stroke);
        }
        "max" => {
            ui.painter().rect_stroke(
                Rect::from_center_size(c, vec2(8.5, 8.5)),
                0.0,
                stroke,
                StrokeKind::Inside,
            );
        }
        "restore" => {
            ui.painter().rect_stroke(
                Rect::from_center_size(pos2(c.x - 1.0, c.y + 1.0), vec2(7.5, 7.5)),
                0.0,
                stroke,
                StrokeKind::Inside,
            );
            ui.painter().line_segment(
                [pos2(c.x - 2.5, c.y - 4.2), pos2(c.x + 4.2, c.y - 4.2)],
                stroke,
            );
            ui.painter().line_segment(
                [pos2(c.x + 4.2, c.y - 4.2), pos2(c.x + 4.2, c.y + 2.5)],
                stroke,
            );
        }
        "fs" => {
            // Four corner brackets icon `⛶`
            let s = 4.6;
            let l = 2.8;
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let corner = pos2(c.x + sx * s, c.y + sy * s);
                ui.painter()
                    .line_segment([corner, pos2(corner.x - sx * l, corner.y)], stroke);
                ui.painter()
                    .line_segment([corner, pos2(corner.x, corner.y - sy * l)], stroke);
            }
        }
        _ => {
            ui.painter().line_segment(
                [pos2(c.x - 4.0, c.y - 4.0), pos2(c.x + 4.0, c.y + 4.0)],
                stroke,
            );
            ui.painter().line_segment(
                [pos2(c.x + 4.0, c.y - 4.0), pos2(c.x - 4.0, c.y + 4.0)],
                stroke,
            );
        }
    }
    resp
}

fn transport_icon_btn(ui: &mut Ui, kind: &str, enabled: bool, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        vec2(32.0, 28.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let fill = if active {
        ACCENT
    } else if enabled && resp.hovered() {
        Color32::from_rgba_unmultiplied(241, 234, 223, 16)
    } else {
        Color32::from_rgba_unmultiplied(241, 234, 223, 5)
    };
    let border = if active {
        ACCENT
    } else if enabled && resp.hovered() {
        line_bright()
    } else {
        line_color()
    };
    ui.painter().rect(
        rect,
        0.0,
        fill,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );

    let fg = if !enabled {
        FAINT
    } else if active {
        Color32::from_rgb(20, 16, 12)
    } else {
        PAPER
    };
    let c = rect.center();
    match kind {
        "play" => {
            ui.painter().add(egui::Shape::convex_polygon(
                vec![
                    pos2(c.x - 3.5, c.y - 4.5),
                    pos2(c.x + 4.5, c.y),
                    pos2(c.x - 3.5, c.y + 4.5),
                ],
                fg,
                Stroke::NONE,
            ));
        }
        "pause" => {
            ui.painter().rect_filled(
                Rect::from_min_size(pos2(c.x - 4.0, c.y - 4.5), vec2(2.6, 9.0)),
                0.0,
                fg,
            );
            ui.painter().rect_filled(
                Rect::from_min_size(pos2(c.x + 1.4, c.y - 4.5), vec2(2.6, 9.0)),
                0.0,
                fg,
            );
        }
        "prev" => {
            ui.painter().line_segment(
                [pos2(c.x - 4.2, c.y - 4.2), pos2(c.x - 4.2, c.y + 4.2)],
                Stroke::new(1.4, fg),
            );
            ui.painter().add(egui::Shape::convex_polygon(
                vec![
                    pos2(c.x + 4.0, c.y - 4.2),
                    pos2(c.x - 2.0, c.y),
                    pos2(c.x + 4.0, c.y + 4.2),
                ],
                fg,
                Stroke::NONE,
            ));
        }
        _ => {
            ui.painter().line_segment(
                [pos2(c.x + 4.2, c.y - 4.2), pos2(c.x + 4.2, c.y + 4.2)],
                Stroke::new(1.4, fg),
            );
            ui.painter().add(egui::Shape::convex_polygon(
                vec![
                    pos2(c.x - 4.0, c.y - 4.2),
                    pos2(c.x + 2.0, c.y),
                    pos2(c.x - 4.0, c.y + 4.2),
                ],
                fg,
                Stroke::NONE,
            ));
        }
    }
    resp
}

fn transport_text_btn(
    ui: &mut Ui,
    label: &str,
    width: f32,
    enabled: bool,
    active: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        vec2(width, 26.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let fill = if active {
        ACCENT_SOFT
    } else if enabled && resp.hovered() {
        Color32::from_rgba_unmultiplied(241, 234, 223, 15)
    } else {
        Color32::from_rgba_unmultiplied(241, 234, 223, 5)
    };
    let border = if active {
        ACCENT
    } else if enabled && resp.hovered() {
        line_bright()
    } else {
        line_color()
    };
    ui.painter().rect(
        rect,
        0.0,
        fill,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::new(11.0, FontFamily::Proportional),
        if !enabled {
            FAINT
        } else if active {
            ACCENT
        } else {
            PAPER
        },
    );
    resp
}
