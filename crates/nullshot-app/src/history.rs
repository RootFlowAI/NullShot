use crate::i18n::t;
use core_engine::export_clean_png;
use platform_api::RgbaImage;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistoryKind {
    Screenshot,
    ScrollCapture,
    RecordingMp4,
    RecordingGif,
}

impl HistoryKind {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Screenshot => t("截图", "Shot"),
            Self::ScrollCapture => t("长图", "Scroll"),
            Self::RecordingMp4 => "MP4",
            Self::RecordingGif => "GIF",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub timestamp: String,
    pub kind: HistoryKind,
    pub width: u32,
    pub height: u32,
    /// Saved file path (or cached image path in app support for clipboard-only screenshots).
    pub file_path: PathBuf,
    /// Small PNG thumbnail path for instant Hub gallery display.
    pub thumb_path: Option<PathBuf>,
    pub summary: String,
}

pub fn history_root_dir() -> PathBuf {
    directories::ProjectDirs::from("com", "nullshot", "NullShot")
        .map(|p| p.data_local_dir().join("history"))
        .unwrap_or_else(|| PathBuf::from(".nullshot_history"))
}

fn history_index_path() -> PathBuf {
    history_root_dir().join("index.json")
}

#[derive(Debug, Default)]
pub struct HistoryStore {
    pub entries: Vec<HistoryEntry>,
}

impl HistoryStore {
    pub fn load() -> Self {
        let path = history_index_path();
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        let mut entries: Vec<HistoryEntry> = serde_json::from_str(&raw).unwrap_or_default();
        entries.retain(|e| e.file_path.exists());
        Self { entries }
    }

    pub fn save(&self) {
        let root = history_root_dir();
        let _ = std::fs::create_dir_all(&root);
        if let Ok(json) = serde_json::to_string_pretty(&self.entries) {
            let _ = std::fs::write(history_index_path(), json);
        }
    }

    /// Persists an RGBA screenshot (either linking an existing saved file or caching a copy) + thumbnail.
    pub fn record_image(
        &mut self,
        kind: HistoryKind,
        image: &RgbaImage,
        saved_file: Option<&Path>,
        summary: String,
        max_items: usize,
    ) {
        let root = history_root_dir();
        let _ = std::fs::create_dir_all(&root);
        let id = format!(
            "{}_{}",
            chrono::Local::now().format("%Y%m%d_%H%M%S_%3f"),
            self.entries.len()
        );
        let timestamp = chrono::Local::now().format("%m-%d %H:%M:%S").to_string();

        let file_path = match saved_file {
            Some(p) if p.exists() => p.to_path_buf(),
            _ => {
                let cached = root.join(format!("{id}.png"));
                if let Ok(bytes) = export_clean_png(image) {
                    let _ = std::fs::write(&cached, bytes);
                }
                cached
            }
        };

        // Write lightweight 320px thumbnail for instant low-RAM gallery rendering
        let thumb_path = root.join(format!("{id}_thumb.png"));
        let thumb_img = make_thumbnail(image, 320);
        let thumb_opt = if let Ok(bytes) = export_clean_png(&thumb_img) {
            if std::fs::write(&thumb_path, bytes).is_ok() {
                Some(thumb_path)
            } else {
                None
            }
        } else {
            None
        };

        self.entries.insert(
            0,
            HistoryEntry {
                id,
                timestamp,
                kind,
                width: image.width,
                height: image.height,
                file_path,
                thumb_path: thumb_opt,
                summary,
            },
        );
        self.prune(max_items);
        self.save();
    }

    pub fn record_video(
        &mut self,
        kind: HistoryKind,
        file_path: PathBuf,
        summary: String,
        max_items: usize,
    ) {
        let id = format!(
            "{}_{}",
            chrono::Local::now().format("%Y%m%d_%H%M%S_%3f"),
            self.entries.len()
        );
        let timestamp = chrono::Local::now().format("%m-%d %H:%M:%S").to_string();
        self.entries.insert(
            0,
            HistoryEntry {
                id,
                timestamp,
                kind,
                width: 0,
                height: 0,
                file_path,
                thumb_path: None,
                summary,
            },
        );
        self.prune(max_items);
        self.save();
    }

    pub fn remove_by_id(&mut self, id: &str) {
        let root = history_root_dir();
        if let Some(pos) = self.entries.iter().position(|e| e.id == id) {
            let removed = self.entries.remove(pos);
            if let Some(tp) = removed.thumb_path {
                let _ = std::fs::remove_file(tp);
            }
            if removed.file_path.starts_with(&root) {
                let _ = std::fs::remove_file(&removed.file_path);
            }
            self.save();
        }
    }

    pub fn clear_all(&mut self) {
        let root = history_root_dir();
        for e in self.entries.drain(..) {
            if let Some(tp) = e.thumb_path {
                let _ = std::fs::remove_file(tp);
            }
            if e.file_path.starts_with(&root) {
                let _ = std::fs::remove_file(&e.file_path);
            }
        }
        self.save();
    }

    fn prune(&mut self, max_items: usize) {
        let cap = max_items.clamp(10, 200);
        let root = history_root_dir();
        while self.entries.len() > cap {
            if let Some(old) = self.entries.pop() {
                if let Some(tp) = old.thumb_path {
                    let _ = std::fs::remove_file(tp);
                }
                if old.file_path.starts_with(&root) {
                    let _ = std::fs::remove_file(&old.file_path);
                }
            }
        }
    }
}

pub fn load_rgba_from_file(path: &Path) -> Result<RgbaImage, String> {
    let img = image::open(path).map_err(|e| e.to_string())?.to_rgba8();
    let (w, h) = img.dimensions();
    let scale = if cfg!(target_os = "macos") { 2.0 } else { 1.0 };
    Ok(RgbaImage::new(w, h, img.into_raw()).with_scale(scale))
}

fn make_thumbnail(src: &RgbaImage, max_side: u32) -> RgbaImage {
    if src.width <= max_side && src.height <= max_side {
        return src.clone();
    }
    let scale = (max_side as f32 / src.width.max(src.height).max(1) as f32).min(1.0);
    let nw = ((src.width as f32) * scale).round().max(1.0) as u32;
    let nh = ((src.height as f32) * scale).round().max(1.0) as u32;
    let mut out = vec![0u8; (nw as usize) * (nh as usize) * 4];
    let sx = src.width as f32 / nw as f32;
    let sy = src.height as f32 / nh as f32;
    for y in 0..nh {
        let sy_i = ((y as f32 + 0.5) * sy).floor().min((src.height - 1) as f32) as u32;
        for x in 0..nw {
            let sx_i = ((x as f32 + 0.5) * sx).floor().min((src.width - 1) as f32) as u32;
            let px = src.get_pixel(sx_i, sy_i);
            let idx = ((y as usize) * (nw as usize) + (x as usize)) * 4;
            out[idx..idx + 4].copy_from_slice(&px);
        }
    }
    RgbaImage::new(nw, nh, out)
}
