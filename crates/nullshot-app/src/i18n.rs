use std::sync::OnceLock;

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

/// Concise bilingual selector helper: `tr(lang, "中文", "English")`.
#[inline]
pub fn tr<'a>(lang: Lang, zh: &'a str, en: &'a str) -> &'a str {
    match lang {
        Lang::Zh => zh,
        Lang::En => en,
    }
}
