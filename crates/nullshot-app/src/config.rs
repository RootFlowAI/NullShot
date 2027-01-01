use crate::i18n::LanguagePreference;
use crate::overlay::RedactionUiSettings;
use crate::theme::AppearancePreference;
use crate::tray_hotkeys::HotkeyConfig;
use core_engine::BeautifySettings;
use core_redact::{CustomRedactRule, RedactionMode, RedactionRuleSet, parse_custom_keywords};
use core_watermark::WatermarkSettings;
use platform_api::RecordingFormat;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageExportFormat {
    Png,
    Jpeg,
}

impl Default for ImageExportFormat {
    fn default() -> Self {
        Self::Png
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OcrCopyAction {
    KeepOpen,
    CloseOcrPanel,
    ExitCapture,
}

impl Default for OcrCopyAction {
    fn default() -> Self {
        Self::ExitCapture
    }
}

pub fn default_downloads_dir() -> PathBuf {
    directories::UserDirs::new()
        .and_then(|u| u.download_dir().map(|d| d.to_path_buf()))
        .or_else(|| {
            directories::UserDirs::new().map(|u| u.home_dir().join("Downloads"))
        })
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_file_path() -> Option<PathBuf> {
    directories::ProjectDirs::from("com", "nullshot", "NullShot")
        .map(|p| p.config_dir().join("config.json"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomWatermarkPreset {
    pub id: String,
    pub name: String,
    pub settings: WatermarkSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub save_dir: PathBuf,
    pub appearance_pref: String,
    pub language_pref: String,
    pub redact_mode: RedactionMode,
    pub redact_block_size: u32,
    pub redact_safe_padding_px: i32,
    pub redact_snap_to_ocr: bool,
    pub redact_length_jitter_px: u32,
    pub custom_redact_keywords: String,
    pub redaction_rules: RedactionRuleSet,
    pub redact_auto_chat_identity: bool,
    pub record_format: RecordingFormat,
    pub record_fps: u32,
    #[cfg(target_os = "windows")]
    pub gif_fps: Option<u32>,
    pub record_audio: bool,
    pub record_mic: bool,
    pub record_mic_id: Option<String>,
    pub record_camera: bool,
    pub record_camera_id: Option<String>,
    pub record_camera_pip_scale: f32,
    pub record_show_cursor: bool,
    pub record_show_clicks: bool,
    pub record_show_keystrokes: bool,
    pub record_countdown_secs: u8,
    pub watermark: WatermarkSettings,
    pub custom_watermark_presets: Vec<CustomWatermarkPreset>,
    pub beautify: BeautifySettings,
    pub close_to_tray: bool,
    pub start_minimized: bool,
    pub export_format: ImageExportFormat,
    pub jpeg_quality: u8,
    pub filename_template: String,
    pub max_history_items: usize,
    pub ocr_copy_action: OcrCopyAction,
    pub hotkeys: HotkeyConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        let r = RedactionUiSettings::default();
        Self {
            save_dir: default_downloads_dir(),
            appearance_pref: "system".into(),
            language_pref: "system".into(),
            redact_mode: r.mode,
            redact_block_size: r.block_size,
            redact_safe_padding_px: r.safe_padding_px,
            redact_snap_to_ocr: r.snap_to_ocr,
            redact_length_jitter_px: r.length_jitter_px,
            custom_redact_keywords: String::new(),
            redaction_rules: RedactionRuleSet::default(),
            redact_auto_chat_identity: r.auto_redact_chat_identity,
            record_format: RecordingFormat::Mp4,
            record_fps: 30,
            #[cfg(target_os = "windows")]
            gif_fps: None,
            record_audio: false,
            record_mic: false,
            record_mic_id: None,
            record_camera: false,
            record_camera_id: None,
            record_camera_pip_scale: 0.24,
            record_show_cursor: true,
            record_show_clicks: false,
            record_show_keystrokes: false,
            record_countdown_secs: 0,
            watermark: WatermarkSettings::default(),
            custom_watermark_presets: Vec::new(),
            beautify: BeautifySettings::default(),
            close_to_tray: true,
            start_minimized: false,
            export_format: ImageExportFormat::Png,
            jpeg_quality: 92,
            filename_template: "NullShot_{date}_{time}".into(),
            max_history_items: 50,
            ocr_copy_action: OcrCopyAction::default(),
            hotkeys: HotkeyConfig::default(),
        }
    }
}

/// Expands a user filename template (`{date}`, `{time}`, `{ts}`) and appends extension safely.
pub fn expand_filename(template: &str, ext: &str) -> String {
    let now = chrono::Local::now();
    let base = if template.trim().is_empty() {
        "NullShot_{date}_{time}".to_string()
    } else {
        template.trim().to_string()
    };
    let expanded = base
        .replace("{date}", &now.format("%Y%m%d").to_string())
        .replace("{time}", &now.format("%H%M%S").to_string())
        .replace("{ts}", &now.format("%Y%m%d_%H%M%S").to_string());
    let safe: String = expanded
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    format!("{safe}.{ext}")
}

impl AppConfig {
    pub fn load() -> Self {
        let Some(path) = config_file_path() else {
            return Self::default();
        };
        let Ok(raw) = std::fs::read_to_string(&path) else {
            // First launch: persist the newly generated per-device CSPRNG blind watermark key immediately
            let cfg = Self::default();
            cfg.save();
            return cfg;
        };
        let mut cfg: Self = serde_json::from_str(&raw).unwrap_or_default();
        let mut needs_save = false;
        if cfg.watermark.blind_secret_key.trim().is_empty() {
            cfg.watermark.blind_secret_key = core_watermark::generate_strong_secret_key();
            needs_save = true;
        }
        // Clean legacy verbose footer metadata defaults ("{{window}} · {{date}} {{time}}") to timestamp only
        if matches!(
            cfg.watermark.footer_meta_template.trim(),
            "{{window}} · {{date}} {{time}}" | "{{window}} · {{date}} {{time}} · {{size}}"
        ) {
            cfg.watermark.footer_meta_template = "{{date}} {{time}}".into();
            needs_save = true;
        }
        if !cfg.save_dir.exists() {
            cfg.save_dir = default_downloads_dir();
        }
        // Seamless one-time migration from legacy comma-separated string into structured RedactionRuleSet
        if cfg.redaction_rules.custom_rules.is_empty() && !cfg.custom_redact_keywords.trim().is_empty() {
            for kw in parse_custom_keywords(&cfg.custom_redact_keywords) {
                cfg.redaction_rules.custom_rules.push(CustomRedactRule::keyword(kw));
            }
            needs_save = true;
        }
        cfg.beautify.padding_px = cfg.beautify.padding_px.clamp(1, 64);
        cfg.beautify.corner_radius = cfg.beautify.corner_radius.clamp(0, 16);
        cfg.beautify.shadow_strength = cfg.beautify.shadow_strength.clamp(0.0, 1.0);
        if needs_save {
            cfg.save();
        }
        cfg
    }

    pub fn save(&self) {
        let Some(path) = config_file_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }

    pub fn appearance_enum(&self) -> AppearancePreference {
        match self.appearance_pref.as_str() {
            "light" => AppearancePreference::Light,
            "dark" => AppearancePreference::Dark,
            _ => AppearancePreference::System,
        }
    }

    pub fn set_appearance_enum(&mut self, pref: AppearancePreference) {
        self.appearance_pref = match pref {
            AppearancePreference::System => "system",
            AppearancePreference::Light => "light",
            AppearancePreference::Dark => "dark",
        }
        .into();
    }

    pub fn language_enum(&self) -> LanguagePreference {
        match self.language_pref.as_str() {
            "zh" => LanguagePreference::Zh,
            "en" => LanguagePreference::En,
            _ => LanguagePreference::System,
        }
    }

    pub fn set_language_enum(&mut self, pref: LanguagePreference) {
        self.language_pref = match pref {
            LanguagePreference::System => "system",
            LanguagePreference::Zh => "zh",
            LanguagePreference::En => "en",
        }
        .into();
    }

    pub fn to_redact_settings(&self) -> RedactionUiSettings {
        RedactionUiSettings {
            mode: self.redact_mode,
            block_size: self.redact_block_size,
            safe_padding_px: self.redact_safe_padding_px,
            snap_to_ocr: self.redact_snap_to_ocr,
            length_jitter_px: self.redact_length_jitter_px,
            solid_color: [16, 18, 24, 255],
            rules: self.redaction_rules.clone(),
            auto_redact_chat_identity: self.redact_auto_chat_identity,
        }
    }
}

/// Formats a path cleanly with `~/` prefix when inside the user's home directory.
pub fn display_short_path(path: &std::path::Path) -> String {
    if let Some(home) = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()) {
        if let Ok(rel) = path.strip_prefix(&home) {
            return format!("~/{}", rel.display());
        }
    }
    path.display().to_string()
}

pub fn open_folder_in_file_manager(path: &std::path::Path) {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
}

/// Reveals and selects a newly saved file directly in macOS Finder / Windows Explorer.
pub fn reveal_file_in_file_manager(path: &std::path::Path) {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let mut normalized = PathBuf::new();
        normalized.extend(path.components());
        let _ = std::process::Command::new("explorer.exe")
            .raw_arg("/select,")
            .arg(normalized)
            .spawn();
    }
}
