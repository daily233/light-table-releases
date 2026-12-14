//! Lightweight zero-dependency settings persistence (`%APPDATA%\LIGHT TABLE\settings.ini`).

use std::fs;
use std::path::PathBuf;

const MAX_RECENT: usize = 10;

#[derive(Clone, Debug)]
pub struct SavedAlbum {
    pub name: String,
    pub paths: Vec<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct AppSettings {
    pub volume: f32,
    pub muted: bool,
    pub play_mode: String,
    pub timecode_mode: String,
    pub show_info_hud: bool,
    pub single_instance: bool,
    pub screenshot_to_clipboard: bool,
    pub compact_timeline: bool,
    pub recent_paths: Vec<PathBuf>,
    pub albums: Vec<SavedAlbum>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            volume: 80.0,
            muted: false,
            play_mode: "LoopOne".into(),
            timecode_mode: "Smpte".into(),
            show_info_hud: false,
            single_instance: true,
            screenshot_to_clipboard: false,
            compact_timeline: false,
            recent_paths: Vec::new(),
            albums: Vec::new(),
        }
    }
}

impl AppSettings {
    fn config_path() -> Option<PathBuf> {
        #[cfg(target_os = "windows")]
        {
            std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .map(|p| p.join("LIGHT TABLE").join("settings.ini"))
        }
        #[cfg(not(target_os = "windows"))]
        {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|p| p.join(".config").join("light-table").join("settings.ini"))
        }
    }

    pub fn load() -> Self {
        let mut s = Self::default();
        let Some(path) = Self::config_path() else {
            return s;
        };
        let Ok(text) = fs::read_to_string(&path) else {
            return s;
        };
        let mut cur_album: Option<SavedAlbum> = None;
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line == "album_end" {
                if let Some(a) = cur_album.take() {
                    if !a.name.is_empty() && !a.paths.is_empty() {
                        s.albums.push(a);
                    }
                }
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim();
            match key {
                "volume" => {
                    if let Ok(n) = val.parse::<f32>() {
                        s.volume = n.clamp(0.0, 200.0);
                    }
                }
                "muted" => {
                    s.muted = val == "1" || val.eq_ignore_ascii_case("true");
                }
                "play_mode" => {
                    if matches!(val, "LoopOne" | "Sequential" | "LoopAll") {
                        s.play_mode = val.to_string();
                    }
                }
                "timecode_mode" => {
                    if matches!(val, "Smpte" | "Clock" | "Frames") {
                        s.timecode_mode = val.to_string();
                    }
                }
                "show_info_hud" => {
                    s.show_info_hud = val == "1" || val.eq_ignore_ascii_case("true");
                }
                "single_instance" => {
                    s.single_instance = val == "1" || val.eq_ignore_ascii_case("true");
                }
                "screenshot_to_clipboard" => {
                    s.screenshot_to_clipboard = val == "1" || val.eq_ignore_ascii_case("true");
                }
                "compact_timeline" => {
                    s.compact_timeline = val == "1" || val.eq_ignore_ascii_case("true");
                }
                "recent" => {
                    if !val.is_empty() && s.recent_paths.len() < MAX_RECENT {
                        let p = PathBuf::from(val);
                        if !s.recent_paths.contains(&p) {
                            s.recent_paths.push(p);
                        }
                    }
                }
                "album_begin" => {
                    if !val.is_empty() {
                        cur_album = Some(SavedAlbum {
                            name: val.to_string(),
                            paths: Vec::new(),
                        });
                    }
                }
                "album_item" => {
                    if let Some(ref mut a) = cur_album {
                        if !val.is_empty() {
                            a.paths.push(PathBuf::from(val));
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(a) = cur_album.take() {
            if !a.name.is_empty() && !a.paths.is_empty() {
                s.albums.push(a);
            }
        }
        s
    }

    pub fn push_recent(&mut self, path: PathBuf) {
        self.recent_paths.retain(|p| p != &path);
        self.recent_paths.insert(0, path);
        self.recent_paths.truncate(MAX_RECENT);
    }

    pub fn save_album(&mut self, name: String, paths: Vec<PathBuf>) {
        if name.trim().is_empty() || paths.is_empty() {
            return;
        }
        let clean_name = name.trim().replace(['\r', '\n'], "");
        self.albums.retain(|a| a.name != clean_name);
        self.albums.insert(
            0,
            SavedAlbum {
                name: clean_name,
                paths,
            },
        );
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut out = String::with_capacity(1024);
        out.push_str("# LIGHT TABLE settings\n");
        out.push_str(&format!("volume={:.1}\n", self.volume.clamp(0.0, 200.0)));
        out.push_str(&format!("muted={}\n", if self.muted { 1 } else { 0 }));
        out.push_str(&format!("play_mode={}\n", self.play_mode));
        out.push_str(&format!("timecode_mode={}\n", self.timecode_mode));
        out.push_str(&format!(
            "show_info_hud={}\n",
            if self.show_info_hud { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "single_instance={}\n",
            if self.single_instance { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "screenshot_to_clipboard={}\n",
            if self.screenshot_to_clipboard { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "compact_timeline={}\n",
            if self.compact_timeline { 1 } else { 0 }
        ));
        for p in self.recent_paths.iter().take(MAX_RECENT) {
            if let Some(s) = p.to_str() {
                if !s.contains('\n') && !s.contains('\r') {
                    out.push_str(&format!("recent={s}\n"));
                }
            }
        }
        for album in &self.albums {
            out.push_str(&format!("album_begin={}\n", album.name));
            for p in &album.paths {
                if let Some(s) = p.to_str() {
                    if !s.contains('\n') && !s.contains('\r') {
                        out.push_str(&format!("album_item={s}\n"));
                    }
                }
            }
            out.push_str("album_end\n");
        }
        let _ = fs::write(&path, out);
    }
}
