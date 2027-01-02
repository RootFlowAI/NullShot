use crate::i18n::t;
use crate::icons::{IconKind, draw_icon};
use crate::theme::overlay_palette;
use core_stitch::{ScrollStitcher, StitchConfig, StitchEvent};
use egui::{Color32, CornerRadius, Sense, Stroke, StrokeKind, Vec2, ViewportBuilder, ViewportCommand, ViewportId};
use platform_api::{PlatformBackend, RgbaImage};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct ScrollHudStats {
    pub width: u32,
    pub total_height: u32,
    pub sticky_top: u32,
    pub sticky_bottom: u32,
    pub frames_appended: u32,
    pub last_status: String,
    pub finished_auto: bool,
}

pub struct ActiveScrollSession {
    pub viewport_id: ViewportId,
    pub hud_pos: egui::Pos2,
    pub native_mode: bool,
    pub needs_capture_exclusion: bool,
    stop_flag: Arc<AtomicBool>,
    auto_scroll_flag: Arc<AtomicBool>,
    stats: Arc<Mutex<ScrollHudStats>>,
    result: Arc<Mutex<Option<RgbaImage>>>,
    worker: Option<thread::JoinHandle<()>>,
    scroll_worker: Option<thread::JoinHandle<()>>,
}

impl ActiveScrollSession {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        session_seq: u64,
        platform: Arc<dyn PlatformBackend>,
        display_id: u32,
        global_x: f32,
        global_y: f32,
        logical_x: f32,
        logical_y: f32,
        logical_w: f32,
        logical_h: f32,
        auto_scroll: bool,
        on_native_action: Box<dyn Fn(u8) + Send + Sync>,
    ) -> Result<Self, String> {
        let first = platform
            .capture_region(display_id, logical_x, logical_y, logical_w, logical_h)
            .map_err(|e| e.to_string())?;

        let native_mode = platform.show_native_scroll_hud(
            global_x,
            global_y,
            logical_w,
            logical_h,
            auto_scroll,
            on_native_action,
        );

        let stats = Arc::new(Mutex::new(ScrollHudStats {
            width: first.width,
            total_height: first.height,
            sticky_top: 0,
            sticky_bottom: 0,
            frames_appended: 0,
            last_status: if auto_scroll {
                t("自动滚动采集中...", "Auto-scrolling...").into()
            } else {
                t("向下滚动页面即可实时拼接", "Scroll down to stitch in real time").into()
            },
            finished_auto: false,
        }));

        let stop_flag = Arc::new(AtomicBool::new(false));
        let auto_scroll_flag = Arc::new(AtomicBool::new(auto_scroll));
        let result = Arc::new(Mutex::new(None));

        let stop_c = stop_flag.clone();
        let auto_c = auto_scroll_flag.clone();
        let stats_c = stats.clone();
        let result_c = result.clone();

        // Windows clients often require a full wheel detent. Space these out
        // so the stitcher can sample each step. macOS accepts pixel deltas.
        let (delta, interval) = if cfg!(target_os = "windows") { (-40, 130) } else { (-7, 16) };
        let scroll_stop = stop_flag.clone();
        let scroll_auto = auto_scroll_flag.clone();
        let scroll_stats = stats.clone();
        let scroll_plat = platform.clone();
        let scroll_cx = global_x + logical_w * 0.5;
        let scroll_cy = global_y + logical_h * 0.5;
        let scroll_worker = thread::spawn(move || {
            let mut starting = true;
            let mut next_tick = std::time::Instant::now();
            while !scroll_stop.load(Ordering::Relaxed) {
                if scroll_auto.load(Ordering::Acquire) {
                    let step = if cfg!(target_os = "windows") && starting { 0 } else { delta };
                    starting = false;
                    if scroll_plat.inject_scroll(scroll_cx, scroll_cy, step).is_err() {
                        scroll_auto.store(false, Ordering::Relaxed);
                        if let Ok(mut s) = scroll_stats.lock() {
                            s.last_status = t(
                                "无法自动滚动，请手动滚动页面",
                                "Auto-scroll unavailable, scroll manually",
                            )
                            .into();
                        }
                        thread::sleep(Duration::from_millis(80));
                        next_tick = std::time::Instant::now();
                        continue;
                    }
                    next_tick += Duration::from_millis(interval);
                    let now = std::time::Instant::now();
                    if next_tick > now {
                        thread::sleep(next_tick - now);
                    } else {
                        next_tick = now;
                    }
                } else {
                    starting = true;
                    thread::sleep(Duration::from_millis(35));
                    next_tick = std::time::Instant::now();
                }
            }
        });

        let mut hud_pos = egui::pos2(global_x, global_y + logical_h + 10.0);
        if !native_mode && let Some(d) = platform.displays().unwrap_or_default()
            .into_iter().find(|d| d.id == display_id)
        {
            let bottom = d.logical_y + d.logical_height;
            hud_pos.x = hud_pos.x.min(d.logical_x + d.logical_width - 572.0).max(d.logical_x);
            if hud_pos.y + 100.0 > bottom {
                hud_pos.y = (global_y - 62.0).max(d.logical_y + 8.0);
            }
        }
        let needs_capture_exclusion = hud_pos.y < global_y + logical_h && hud_pos.y + 52.0 > global_y;
        let worker = thread::spawn(move || {
            let mut stitcher = ScrollStitcher::new(first, StitchConfig::default());
            let mut idle_ticks = 0u32;

            while !stop_c.load(Ordering::Relaxed) {
                if !auto_c.load(Ordering::Relaxed) {
                    idle_ticks = 0;
                }
                thread::sleep(Duration::from_millis(85));

                if stop_c.load(Ordering::Relaxed) {
                    break;
                }

                if let Ok(frame) = platform.capture_region(display_id, logical_x, logical_y, logical_w, logical_h) {
                    match stitcher.push_frame(&frame) {
                        StitchEvent::Appended {
                            delta_y,
                            total_height,
                            confidence,
                        } => {
                            idle_ticks = 0;
                            let (st, sb) = stitcher.sticky_insets();
                            if let Ok(mut s) = stats_c.lock() {
                                s.total_height = total_height;
                                s.sticky_top = st;
                                s.sticky_bottom = sb;
                                s.frames_appended += 1;
                                s.last_status = format!(
                                    "+{}px · {} {:.0}%",
                                    delta_y,
                                    t("匹配", "Match"),
                                    confidence * 100.0
                                );
                            }
                        }
                        StitchEvent::NoMovement => {
                            if auto_c.load(Ordering::Relaxed) {
                                idle_ticks += 1;
                                if idle_ticks >= 11 {
                                    auto_c.store(false, Ordering::Relaxed);
                                    if let Ok(mut s) = stats_c.lock() {
                                        s.last_status = t(
                                            "已到达底部，可直接复制或编辑",
                                            "Reached bottom — Copy or Edit",
                                        )
                                        .into();
                                        s.finished_auto = true;
                                    }
                                }
                            }
                        }
                        StitchEvent::ReachedLimit => {
                            auto_c.store(false, Ordering::Relaxed);
                            stop_c.store(true, Ordering::Relaxed);
                            if let Ok(mut s) = stats_c.lock() {
                                s.last_status =
                                    t("已达最大拼接高度", "Reached max stitch height").into();
                            }
                            break;
                        }
                        StitchEvent::IgnoredLowConfidence { best_score } => {
                            if auto_c.load(Ordering::Relaxed) {
                                idle_ticks += 1;
                                if idle_ticks >= 11 {
                                    auto_c.store(false, Ordering::Relaxed);
                                }
                            }
                            if let Ok(mut s) = stats_c.lock() {
                                s.last_status = format!(
                                    "{} ({:.0}%)",
                                    t("请略微放慢滚动速度", "Scroll slightly slower"),
                                    best_score * 100.0
                                );
                            }
                        }
                    }
                } else {
                    auto_c.store(false, Ordering::Relaxed);
                    if let Ok(mut s) = stats_c.lock() {
                        s.last_status = t("画面采集失败，已暂停滚动", "Capture failed, scrolling paused").into();
                    }
                }
            }

            let final_img = stitcher.finish();
            *result_c.lock().unwrap() = Some(final_img);
        });

        Ok(Self {
            viewport_id: ViewportId::from_hash_of(format!("nullshot_scroll_hud_{session_seq}")),
            hud_pos,
            native_mode,
            needs_capture_exclusion,
            stop_flag,
            auto_scroll_flag,
            stats,
            result,
            worker: Some(worker),
            scroll_worker: Some(scroll_worker),
        })
    }

    pub fn toggle_auto_scroll(&self, platform: &Arc<dyn PlatformBackend>) -> bool {
        let next = !self.auto_scroll_flag.load(Ordering::Relaxed);
        if next && !platform.check_accessibility_permission() {
            platform.request_accessibility_permission();
            if let Ok(mut s) = self.stats.lock() {
                s.last_status = t(
                    "请先授予辅助功能权限（已弹窗）· 也可手动滚轮",
                    "Grant Accessibility permission to auto-scroll (or scroll manually)",
                )
                .into();
            }
            return false;
        }
        if let Ok(mut s) = self.stats.lock() {
            s.last_status = if next {
                t("自动滚动中 · 鼠标移回此栏即可暂停/完成", "Auto-scrolling · Hover HUD to pause/finish").into()
            } else {
                t("已暂停自动滚动 · 可手动滚轮继续拼接", "Auto-scroll paused · Scroll manually to continue").into()
            };
        }
        if next && self.native_mode {
            // Sync HUD BEFORE enabling worker flag so gScrollNeedInitialWarp is armed first!
            let s = self.stats.lock().unwrap().clone();
            platform.update_native_scroll_hud(s.width, s.total_height, s.frames_appended, &s.last_status, true);
        }
        self.auto_scroll_flag.store(next, Ordering::Release);
        next
    }

    pub fn sync_native_hud(&self, platform: &Arc<dyn PlatformBackend>) {
        if !self.native_mode {
            return;
        }
        let s = self.stats.lock().unwrap().clone();
        let auto_on = self.auto_scroll_flag.load(Ordering::Relaxed);
        let status = if s.sticky_top > 0 || s.sticky_bottom > 0 {
            format!(
                "{} · {} T:{} B:{}",
                s.last_status,
                t("去固定栏", "Sticky"),
                s.sticky_top,
                s.sticky_bottom
            )
        } else {
            s.last_status
        };
        platform.update_native_scroll_hud(
            s.width,
            s.total_height,
            s.frames_appended,
            &status,
            auto_on,
        );
    }

    pub fn finish_and_take(mut self) -> Option<RgbaImage> {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(sw) = self.scroll_worker.take() {
            let _ = sw.join();
        }
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        self.result.lock().unwrap().take()
    }

    pub fn cancel(mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(sw) = self.scroll_worker.take() {
            let _ = sw.join();
        }
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollHudAction {
    Continue,
    FinishCopy,
    FinishEdit,
    FinishSave,
    Cancel,
}

pub fn show_scroll_hud(ctx: &egui::Context, session: &ActiveScrollSession) -> ScrollHudAction {
    let mut action = ScrollHudAction::Continue;
    let stats = session.stats.lock().unwrap().clone();
    let mut auto_on = session.auto_scroll_flag.load(Ordering::Relaxed);

    let hud_size = Vec2::new(560.0, 52.0);
    let builder = ViewportBuilder::default()
        .with_title("NullShot 滚动截图")
        .with_taskbar(false)
        .with_decorations(false)
        .with_resizable(false)
        .with_always_on_top()
        .with_transparent(true)
        .with_position(session.hud_pos)
        .with_inner_size(hud_size)
        .with_min_inner_size(hud_size)
        .with_max_inner_size(hud_size);

    ctx.show_viewport_immediate(session.viewport_id, builder, |ui, _class| {
        ui.ctx().request_repaint_after(Duration::from_millis(120));
        if ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
            action = ScrollHudAction::Cancel;
        } else if ui.ctx().input(|i| i.key_pressed(egui::Key::Enter)) {
            action = ScrollHudAction::FinishCopy;
        } else if ui.ctx().input(|i| i.key_pressed(egui::Key::E)) {
            action = ScrollHudAction::FinishEdit;
        }
        let rect = ui.max_rect();
        if ui.interact(rect, ui.scope_id().with("scroll_hud_drag"), Sense::drag()).drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }

        ui.painter().rect_filled(
            rect,
            CornerRadius::same(14),
            overlay_palette::HUD_GLASS_BG,
        );
        ui.painter().rect_stroke(
            rect.shrink(0.5),
            CornerRadius::same(14),
            Stroke::new(1.0, overlay_palette::HUD_GLASS_BORDER),
            StrokeKind::Inside,
        );

        ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(14.0, 8.0))), |ui| {
            ui.horizontal_centered(|ui| {
                let (ic, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                draw_icon(ui.painter(), ic, IconKind::ScrollCapture, overlay_palette::APPLE_GREEN);

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(
                        egui::RichText::new(format!(
                            "{}×{} px · {} {}",
                            stats.width,
                            stats.total_height,
                            t("已拼", "Stitched"),
                            stats.frames_appended
                        ))
                        .color(overlay_palette::TEXT_LIGHT_PRIMARY)
                        .strong()
                        .size(12.5),
                    );
                    let sticky_txt = if stats.sticky_top > 0 || stats.sticky_bottom > 0 {
                        format!(
                            "{} · {} T:{} B:{}",
                            stats.last_status,
                            t("去固定栏", "Sticky"),
                            stats.sticky_top,
                            stats.sticky_bottom
                        )
                    } else {
                        stats.last_status.clone()
                    };
                    ui.label(
                        egui::RichText::new(sticky_txt)
                            .color(overlay_palette::TEXT_LIGHT_SECONDARY)
                            .size(10.5),
                    );
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    if hud_btn(ui, "×", Color32::from_rgb(46, 46, 52), overlay_palette::APPLE_RED) {
                        action = ScrollHudAction::Cancel;
                    }
                    if hud_btn(ui, t("复制", "Copy"), overlay_palette::APPLE_BLUE, Color32::WHITE) {
                        action = ScrollHudAction::FinishCopy;
                    }
                    if hud_btn(ui, t("保存", "Save"), Color32::from_rgb(46, 46, 52), Color32::WHITE) {
                        action = ScrollHudAction::FinishSave;
                    }
                    if hud_btn(ui, t("编辑", "Edit"), Color32::from_rgb(46, 46, 52), Color32::WHITE) {
                        action = ScrollHudAction::FinishEdit;
                    }
                    let auto_lbl = if auto_on {
                        t("自动滚:开", "Auto: On")
                    } else {
                        t("自动滚:关", "Auto: Off")
                    };
                    if hud_btn(
                        ui,
                        auto_lbl,
                        if auto_on { Color32::from_rgba_unmultiplied(10, 132, 255, 65) } else { Color32::from_rgb(46, 46, 52) },
                        if auto_on { Color32::from_rgb(100, 180, 255) } else { Color32::WHITE },
                    ) && !session.stop_flag.load(Ordering::Relaxed) {
                        auto_on = !auto_on;
                        session.auto_scroll_flag.store(auto_on, Ordering::Relaxed);
                    }
                });
            });
        });
    });

    action
}

fn hud_btn(ui: &mut egui::Ui, text: &str, fill: Color32, fg: Color32) -> bool {
    ui.add(
        egui::Button::new(egui::RichText::new(text).size(11.5).color(fg))
            .fill(fill)
            .corner_radius(CornerRadius::same(7)),
    )
    .clicked()
}
