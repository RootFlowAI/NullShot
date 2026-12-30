use crate::WatermarkContext;
use chrono::Local;

/// Expands dynamic variables in watermark templates:
/// - `{{date}}` -> `2026-12-30`
/// - `{{short_date}}` -> `261230`
/// - `{{time}}` -> `20:55`
/// - `{{datetime}}` -> `2026-12-30 20:55`
/// - `{{user}}` -> current OS username
/// - `{{window}}` -> captured window/app name (or `NullShot`)
/// - `{{id}}` -> unique per-capture short trace ID (e.g. `A9F2C1`)
/// - `{{size}}` -> `1728×1117`
pub fn expand_template(tpl: &str, ctx: &WatermarkContext) -> String {
    let now = Local::now();
    let date = now.format("%Y-%m-%d").to_string();
    let short_date = now.format("%y%m%d").to_string();
    let time = now.format("%H:%M").to_string();
    let datetime = now.format("%Y-%m-%d %H:%M").to_string();
    let user = if ctx.username.trim().is_empty() {
        "user"
    } else {
        ctx.username.trim()
    };
    let window = if ctx.window_title.trim().is_empty() {
        "NullShot"
    } else {
        ctx.window_title.trim()
    };
    let trace_id = if ctx.trace_id.trim().is_empty() {
        "000000"
    } else {
        ctx.trace_id.trim()
    };
    let size = format!("{}×{}", ctx.image_width, ctx.image_height);

    tpl.replace("{{datetime}}", &datetime)
        .replace("{{short_date}}", &short_date)
        .replace("{{date}}", &date)
        .replace("{{time}}", &time)
        .replace("{{user}}", user)
        .replace("{{window}}", window)
        .replace("{{id}}", trace_id)
        .replace("{{size}}", &size)
}

pub fn current_os_username() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "user".into())
}

pub fn generate_trace_id() -> String {
    use rand::RngCore;
    let mut bytes = [0u8; 3];
    rand::rng().fill_bytes(&mut bytes);
    format!("{:02X}{:02X}{:02X}", bytes[0], bytes[1], bytes[2])
}
