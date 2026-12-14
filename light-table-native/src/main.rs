#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod demo;
mod mpv_gl;
mod mpv_sys;
mod settings;
mod source;
mod theme;
mod updater;
mod win_window;

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use app::LightTableApp;
use settings::AppSettings;

const IPC_PORT: u16 = 47291;

fn load_app_icon() -> Option<Arc<egui::IconData>> {
    let bytes = include_bytes!("../assets/icon.ico");
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(Arc::new(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    }))
}

fn try_forward_to_existing_instance(paths: &[PathBuf]) -> bool {
    let addr: SocketAddr = ([127, 0, 0, 1], IPC_PORT).into();
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(160)) else {
        return false;
    };
    // Grant foreground activation permission from this newly-launched process to the existing instance
    win_window::allow_any_foreground();
    let _ = stream.set_write_timeout(Some(Duration::from_millis(300)));
    for p in paths {
        if let Some(s) = p.to_str() {
            let _ = writeln!(stream, "PATH:{s}");
        }
    }
    let _ = writeln!(stream, "SHOW");
    let _ = stream.flush();
    true
}

fn start_ipc_listener(
    tx: mpsc::Sender<Vec<PathBuf>>,
    ctx_slot: Arc<Mutex<Option<egui::Context>>>,
) {
    let addr: SocketAddr = ([127, 0, 0, 1], IPC_PORT).into();
    let Ok(listener) = TcpListener::bind(addr) else {
        return;
    };
    std::thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let _ = conn.set_read_timeout(Some(Duration::from_millis(400)));
            let reader = BufReader::new(conn);
            let mut paths = Vec::new();
            for line in reader.lines().map_while(Result::ok) {
                if let Some(p) = line.strip_prefix("PATH:") {
                    let pb = PathBuf::from(p.trim());
                    if !pb.as_os_str().is_empty() {
                        paths.push(pb);
                    }
                } else if line.trim() == "SHOW" {
                    break;
                }
            }
            let _ = tx.send(paths);
            // Immediately restore & bring the main window to front even if minimized (when eframe::update is paused)
            win_window::bring_main_window_to_front_from_bg();
            if let Ok(guard) = ctx_slot.lock() {
                if let Some(ctx) = guard.as_ref() {
                    ctx.request_repaint();
                }
            }
        }
    });
}

fn main() -> eframe::Result<()> {
    let startup_paths: Vec<PathBuf> = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .collect();

    let cfg = AppSettings::load();
    if cfg.single_instance && try_forward_to_existing_instance(&startup_paths) {
        return Ok(());
    }

    let (ipc_tx, ipc_rx) = mpsc::channel::<Vec<PathBuf>>();
    let ipc_ctx: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
    start_ipc_listener(ipc_tx, Arc::clone(&ipc_ctx));

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("LIGHT TABLE 检片台")
        .with_app_id("studio.lighttable.native")
        .with_inner_size([1240.0, 740.0])
        .with_min_inner_size([880.0, 560.0])
        .with_decorations(false)
        .with_drag_and_drop(true);

    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        centered: true,
        dithering: false,
        ..Default::default()
    };

    eframe::run_native(
        "LIGHT TABLE 检片台",
        options,
        Box::new(move |cc| {
            if let Ok(mut guard) = ipc_ctx.lock() {
                *guard = Some(cc.egui_ctx.clone());
            }
            Ok(Box::new(LightTableApp::new(cc, startup_paths, ipc_rx)))
        }),
    )
}
