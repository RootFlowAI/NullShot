use crate::i18n::t;
use serde::Deserialize;
use std::sync::mpsc;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RELEASES_PAGE_URL: &str = "https://github.com/RootFlowAI/NullShot/releases";
const LATEST_API_URL: &str = "https://api.github.com/repos/RootFlowAI/NullShot/releases/latest";

#[derive(Debug, Clone)]
pub enum UpdateCheckState {
    Idle,
    Checking,
    UpToDate { latest: String },
    UpdateAvailable { latest: String, url: String },
    Error(String),
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    html_url: String,
}

/// Spawns a zero-dependency background check against GitHub Releases (respects macOS system proxy).
pub fn spawn_update_check(ctx: egui::Context) -> mpsc::Receiver<UpdateCheckState> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let state = check_once();
        let _ = tx.send(state);
        ctx.request_repaint();
    });
    rx
}

fn check_once() -> UpdateCheckState {
    let mut curl = std::process::Command::new("curl");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        curl.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let out = curl
        .args([
            "-fsSL",
            "--max-time",
            "8",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: NullShot-App",
            LATEST_API_URL,
        ])
        .output();

    let Ok(output) = out else {
        return UpdateCheckState::Error(
            t("无法连接更新服务", "Unable to reach update server").into(),
        );
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("404") {
            return UpdateCheckState::UpToDate {
                latest: format!("v{CURRENT_VERSION}"),
            };
        }
        return UpdateCheckState::Error(
            t("检查更新失败，请稍后重试", "Update check failed, please retry").into(),
        );
    }

    let Ok(rel) = serde_json::from_slice::<GhRelease>(&output.stdout) else {
        return UpdateCheckState::Error(
            t("更新响应解析失败", "Failed to parse release response").into(),
        );
    };

    if is_newer(&rel.tag_name, CURRENT_VERSION) {
        UpdateCheckState::UpdateAvailable {
            latest: rel.tag_name,
            url: rel.html_url,
        }
    } else {
        UpdateCheckState::UpToDate {
            latest: rel.tag_name,
        }
    }
}

fn parse_semver(s: &str) -> (u32, u32, u32) {
    let clean = s.trim().trim_start_matches('v').trim_start_matches('V');
    let mut parts = clean
        .split(['.', '-'])
        .filter_map(|p| p.parse::<u32>().ok());
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn is_newer(remote: &str, current: &str) -> bool {
    parse_semver(remote) > parse_semver(current)
}

pub fn open_url_in_browser(url: &str) {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", url])
            .spawn();
    }
}
