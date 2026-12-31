use core_engine::BeautifyBackground;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguagePreference {
    System,
    Zh,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Zh,
    En,
}

static CURRENT_LANG: AtomicU8 = AtomicU8::new(0); // 0 = Zh, 1 = En

pub fn set_lang(lang: Lang) {
    CURRENT_LANG.store(
        match lang {
            Lang::Zh => 0,
            Lang::En => 1,
        },
        Ordering::Relaxed,
    );
}

#[inline]
pub fn current_lang() -> Lang {
    if CURRENT_LANG.load(Ordering::Relaxed) == 1 {
        Lang::En
    } else {
        Lang::Zh
    }
}

fn detect_system_lang() -> Lang {
    static SYS_LANG: OnceLock<Lang> = OnceLock::new();
    *SYS_LANG.get_or_init(|| {
        if let Ok(v) = std::env::var("LANG") {
            let l = v.to_lowercase();
            if l.starts_with("zh") {
                return Lang::Zh;
            }
            if l.starts_with("en") {
                return Lang::En;
            }
        }
        #[cfg(target_os = "macos")]
        {
            if let Ok(out) = std::process::Command::new("defaults")
                .args(["read", "-g", "AppleLanguages"])
                .output()
            {
                let s = String::from_utf8_lossy(&out.stdout).to_lowercase();
                if let Some(first) = s.lines().find(|l| l.contains('"')) {
                    if first.contains("zh") {
                        return Lang::Zh;
                    }
                    return Lang::En;
                }
            }
        }
        #[cfg(target_os = "windows")]
        {
            return if platform_windows::detect_windows_ui_lang() == "en" {
                Lang::En
            } else {
                Lang::Zh
            };
        }
        #[allow(unreachable_code)]
        Lang::Zh
    })
}

pub fn resolve_lang(pref: LanguagePreference) -> Lang {
    match pref {
        LanguagePreference::System => detect_system_lang(),
        LanguagePreference::Zh => Lang::Zh,
        LanguagePreference::En => Lang::En,
    }
}

/// Explicit bilingual selector helper.
#[inline]
pub fn tr<'a>(lang: Lang, zh: &'a str, en: &'a str) -> &'a str {
    match lang {
        Lang::Zh => zh,
        Lang::En => en,
    }
}

/// Lock-free global bilingual selector using the currently active UI language.
#[inline]
pub fn t<'a>(zh: &'a str, en: &'a str) -> &'a str {
    tr(current_lang(), zh, en)
}

pub fn beautify_bg_label(bg: BeautifyBackground) -> &'static str {
    match bg {
        BeautifyBackground::OceanBlue => t("极光蓝紫", "Sonoma"),
        BeautifyBackground::SunsetGlow => t("加州落日", "Sunset"),
        BeautifyBackground::EmeraldMint => t("翡翠晨雾", "Emerald"),
        BeautifyBackground::LavenderMist => t("糖果霓虹", "Pastel"),
        BeautifyBackground::PureWhite => t("柔光画廊", "Gallery"),
        BeautifyBackground::CarbonDark => t("暗夜曜石", "Obsidian"),
    }
}

pub fn watermark_preset_name<'a>(id: &str, zh_fallback: &'a str) -> &'a str {
    if current_lang() == Lang::Zh {
        return zh_fallback;
    }
    match id {
        "id_card_guard" => "ID Card Guard",
        "internal_leak_guard" => "Internal Anti-Leak",
        "editorial_footer" => "Editorial Footer",
        "corner_brand" => "Corner Badge / Logo",
        "image_png_stamp" => "PNG Image",
        "stealth_blind" => "Stealth Blind",
        _ => zh_fallback,
    }
}

pub fn watermark_preset_desc<'a>(id: &str, zh_fallback: &'a str) -> &'a str {
    if current_lang() == Lang::Zh {
        return zh_fallback;
    }
    match id {
        "id_card_guard" => "Dense anti-AI tiled watermark + invisible trace for sensitive documents",
        "internal_leak_guard" => "Adaptive contrast tiled watermark + keyed 2D-DCT forensic trace",
        "editorial_footer" => "Clean bottom EXIF metadata bar outside screenshot content",
        "corner_brand" => "Frosted glass corner badge with optional transparent PNG logo",
        "image_png_stamp" => "Upload a transparent PNG logo or stamp for tiled or single overlay",
        "stealth_blind" => "Zero visible mark; silently embeds keyed 2D-DCT blind watermark",
        _ => zh_fallback,
    }
}
