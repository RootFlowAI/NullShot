use core_stitch::{ScrollStitcher, StitchConfig, StitchEvent};
use egui::{Color32, CornerRadius, Stroke, Vec2, ViewportBuilder, ViewportId};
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
    stop_flag: Arc<AtomicBool>,
    auto_scroll_flag: Arc<AtomicBool>,
    stats: Arc<Mutex<ScrollHudStats>>,
    result: Arc<Mutex<Option<RgbaImage>>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl ActiveScrollSession {
    pub fn start(
        platform: Arc<dyn PlatformBackend>,
        display_id: u32,
        logical_x: f32,
        logical_y: f32,
        logical_w: f32,
        logical_h: f32,
        auto_scroll: bool,
    ) -> Result<Self, String> {
        let first = platform
            .capture_region(display_id, logical_x, logical_y, logical_w, logical_h)
            .map_err(|e| e.to_string())?;

        let stats = Arc::new(Mutex::new(ScrollHudStats {
            width: first.width,
            total_height: first.height,
            sticky_top: 0,
            sticky_bottom: 0,
            frames_appended: 0,
            last_status: if auto_scroll {
                "自动滚动采集中...".into()
            } else {
                "请向下滚动选区内容...".into()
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

        let worker = thread::spawn(move || {
            let mut stitcher = ScrollStitcher::new(first, StitchConfig::default());
            let mut idle_ticks = 0u32;

            while !stop_c.load(Ordering::Relaxed) {
                if auto_c.load(Ordering::Relaxed) {
                    let cx = logical_x + logical_w * 0.5;
                    let cy = logical_y + logical_h * 0.5;
                    let _ = platform.inject_scroll(cx, cy, -5);
                    thread::sleep(Duration::from_millis(160));
                } else {
                    thread::sleep(Duration::from_millis(90));
                }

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
                                    "+{}px (匹配度 {:.0}%)",
                                    delta_y,
                                    confidence * 100.0
                                );
                            }
                        }
                        StitchEvent::NoMovement => {
                            if auto_c.load(Ordering::Relaxed) {
                                idle_ticks += 1;
                                if idle_ticks >= 6 {
                                    auto_c.store(false, Ordering::Relaxed);
                                    if let Ok(mut s) = stats_c.lock() {
                                        s.last_status = "已到达底部，请点击完成".into();
                                        s.finished_auto = true;
                                    }
                                }
                            }
                        }
                        StitchEvent::ReachedLimit => {
                            if let Ok(mut s) = stats_c.lock() {
                                s.last_status = "已达最大拼接高度".into();
                            }
                            break;
                        }
                        StitchEvent::IgnoredLowConfidence { best_score } => {
                            if let Ok(mut s) = stats_c.lock() {
                                s.last_status = format!("滚动过快，请放慢速度 ({:.0}%)", best_score * 100.0);
                            }
                        }
                    }
                }
            }

            let final_img = stitcher.finish();
            *result_c.lock().unwrap() = Some(final_img);
        });

        Ok(Self {
            viewport_id: ViewportId::from_hash_of("nullshot_scroll_hud"),
            hud_pos: egui::pos2((logical_x + 12.0).max(20.0), (logical_y - 68.0).max(36.0)),
            stop_flag,
            auto_scroll_flag,
            stats,
            result,
            worker: Some(worker),
        })
    }

    pub fn finish_and_take(mut self) -> Option<RgbaImage> {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        self.result.lock().unwrap().take()
    }

    pub fn cancel(mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

pub enum ScrollHudAction {
    Continue,
    Finish,
    Cancel,
}

pub fn show_scroll_hud(ctx: &egui::Context, session: &ActiveScrollSession) -> ScrollHudAction {
    let mut action = ScrollHudAction::Continue;
    let stats = session.stats.lock().unwrap().clone();
    let mut auto_on = session.auto_scroll_flag.load(Ordering::Relaxed);

    let builder = ViewportBuilder::default()
        .with_title("NullShot 滚动截图")
        .with_decorations(false)
        .with_always_on_top()
        .with_transparent(true)
        .with_position(session.hud_pos)
        .with_inner_size(Vec2::new(470.0, 56.0));

    ctx.show_viewport_immediate(session.viewport_id, builder, |ui, _class| {
        ui.ctx().request_repaint_after(Duration::from_millis(120));
        if ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
            action = ScrollHudAction::Cancel;
        }
        let rect = ui.max_rect();
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(14),
            Color32::from_rgba_unmultiplied(18, 22, 30, 242),
        );
        ui.painter().rect_stroke(
            rect.shrink(0.5),
            CornerRadius::same(14),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(96, 165, 250, 150)),
            egui::StrokeKind::Inside,
        );

        ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(12.0, 8.0))), |ui| {
            ui.horizontal_centered(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "长图 {}×{} px  |  已拼接 {} 段",
                            stats.width, stats.total_height, stats.frames_appended
                        ))
                        .color(Color32::WHITE)
                        .strong()
                        .size(12.5),
                    );
                    let sticky_txt = if stats.sticky_top > 0 || stats.sticky_bottom > 0 {
                        format!("{} · 剔除固定栏 T:{} B:{}", stats.last_status, stats.sticky_top, stats.sticky_bottom)
                    } else {
                        stats.last_status.clone()
                    };
                    ui.label(
                        egui::RichText::new(sticky_txt)
                            .color(Color32::from_rgb(148, 163, 184))
                            .size(11.0),
                    );
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new("取消").color(Color32::from_rgb(248, 113, 113)))
                                .fill(Color32::from_rgb(38, 43, 56)),
                        )
                        .clicked()
                    {
                        action = ScrollHudAction::Cancel;
                    }
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new("完成并编辑").color(Color32::WHITE))
                                .fill(Color32::from_rgb(34, 197, 94)),
                        )
                        .clicked()
                    {
                        action = ScrollHudAction::Finish;
                    }
                    let auto_label = if auto_on { "自动滚:开" } else { "自动滚:关" };
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new(auto_label).color(Color32::WHITE))
                                .fill(if auto_on {
                                    Color32::from_rgb(37, 99, 235)
                                } else {
                                    Color32::from_rgb(51, 65, 85)
                                }),
                        )
                        .clicked()
                    {
                        auto_on = !auto_on;
                        session.auto_scroll_flag.store(auto_on, Ordering::Relaxed);
                    }
                });
            });
        });
    });

    action
}
