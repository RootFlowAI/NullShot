use super::*;

impl NullShotApp {
    pub(super) fn render_history_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        let l = self.lang;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new(tr(l, "捕获历史", "Capture History"))
                        .size(17.0)
                        .strong()
                        .color(p.text_primary),
                );
                let count = self.history.entries.len();
                let sub = match l {
                    Lang::Zh => format!("共 {count} 条本地记录 · 重启自动保留，支持重复制、二次标注编辑与一键贴图"),
                    Lang::En => format!("{count} local items · Persisted across restarts; copy, re-edit, pin, or drag out"),
                };
                ui.label(egui::RichText::new(sub).size(11.5).color(p.text_secondary));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !self.history.entries.is_empty()
                    && mac_button(ui, tr(l, "清空历史", "Clear All"), MacBtnStyle::Danger, p).clicked()
                {
                    self.history.clear_all();
                    self.history_thumbs.clear();
                    self.last_message = tr(l, "已清空历史记录", "Capture history cleared").into();
                }
            });
        });
        ui.add_space(12.0);

        if self.history.entries.is_empty() {
            inset_group(ui, p, |ui| {
                ui.add_space(34.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new(tr(l, "暂无捕获历史", "No Capture History Yet"))
                            .size(14.0)
                            .strong()
                            .color(p.text_secondary),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(tr(
                            l,
                            "每次截图、滚动长图或录屏后，都会自动保存在这里方便随时取用",
                            "Every screenshot, scrolling capture, and recording is saved here for instant reuse",
                        ))
                        .size(11.5)
                        .color(p.text_muted),
                    );
                });
                ui.add_space(34.0);
            });
            return;
        }

        let entries = self.history.entries.clone();
        let mut to_copy_img: Option<PathBuf> = None;
        let mut to_copy_file: Option<PathBuf> = None;
        let mut to_edit: Option<PathBuf> = None;
        #[cfg(target_os = "windows")]
        let mut to_edit_recording = None;
        let mut to_pin: Option<PathBuf> = None;
        let mut to_reveal: Option<PathBuf> = None;
        let mut to_delete: Option<String> = None;

        let mut to_drag_out: Option<PathBuf> = None;
        let press = ctx.input(|i| i.events.iter().find_map(|event| match event {
            egui::Event::PointerButton { pos, pressed: true, button: egui::PointerButton::Primary, .. } => Some(*pos),
            _ => None,
        }));
        if press.is_some() {
            self.history_drag = None;
        }

        egui::ScrollArea::vertical()
            .id_salt("history_body")
            .auto_shrink([false, false])
            .max_height((ui.available_height() - 24.0).max(160.0))
            .show(ui, |ui| {
                inset_group(ui, p, |ui| {
                    for (idx, entry) in entries.iter().enumerate() {
                        if idx > 0 {
                            inset_divider(ui, p);
                        }
                        let is_img = matches!(
                            entry.kind,
                            HistoryKind::Screenshot | HistoryKind::ScrollCapture
                        );
                        if is_img && !self.history_thumbs.contains_key(&entry.id) {
                            if let Some(tp) = entry.thumb_path.as_ref().filter(|p| p.exists()) {
                                if let Ok(img) = load_rgba_from_file(tp) {
                                    let ci = ColorImage::from_rgba_unmultiplied(
                                        [img.width as usize, img.height as usize],
                                        &img.pixels,
                                    );
                                    let tex = ctx.load_texture(
                                        format!("hist_thumb_{}", entry.id),
                                        ci,
                                        TextureOptions::LINEAR,
                                    );
                                    self.history_thumbs.insert(entry.id.clone(), tex);
                                }
                            }
                        }

                        ui.add_space(8.0);
                        let row_w = ui.available_width().max(200.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(row_w, 48.0),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                            // 1. Right action cluster laid out FIRST -> mathematically impossible to overlap left metadata!
                            ui.spacing_mut().item_spacing.x = 3.0;
                            if mac_icon_btn(ui, IconKind::Trash, tr(l, "删除记录", "Delete"), true, p).clicked() {
                                to_delete = Some(entry.id.clone());
                            }
                            if mac_icon_btn(
                                ui,
                                IconKind::Folder,
                                if cfg!(target_os = "macos") {
                                    tr(l, "在访达中显示", "Reveal in Finder")
                                } else {
                                    tr(l, "在资源管理器中显示", "Reveal in Explorer")
                                },
                                false,
                                p,
                            )
                            .clicked()
                            {
                                to_reveal = Some(entry.file_path.clone());
                            }
                            if is_img {
                                if mac_icon_btn(ui, IconKind::Pin, tr(l, "置顶贴图", "Pin on Screen"), false, p).clicked() {
                                    to_pin = Some(entry.file_path.clone());
                                }
                                if mac_icon_btn(ui, IconKind::Brush, tr(l, "打开编辑器", "Edit"), false, p).clicked() {
                                    to_edit = Some(entry.file_path.clone());
                                }
                                if mac_icon_btn(ui, IconKind::Copy, tr(l, "复制到剪贴板", "Copy to Clipboard"), false, p).clicked() {
                                    to_copy_img = Some(entry.file_path.clone());
                                }
                            } else {
                                #[cfg(target_os = "windows")]
                                if mac_icon_btn(ui, IconKind::Brush, tr(l, "编辑录屏", "Edit Recording"), false, p).clicked() {
                                    to_edit_recording = Some(entry.file_path.clone());
                                }
                                if mac_icon_btn(ui, IconKind::Copy, tr(l, "复制文件到剪贴板", "Copy File"), false, p).clicked() {
                                    to_copy_file = Some(entry.file_path.clone());
                                }
                            }

                            ui.add_space(10.0);

                            // 2. Left thumbnail + metadata strictly constrained to exact remaining width!
                            let left_w = ui.available_width().max(120.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(left_w, 48.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_width(left_w);
                                    // Crisp aspect-preserving 68x46 rounded thumbnail (drag out to any app!)
                                    let (tr_r, tr_resp) =
                                        ui.allocate_exact_size(Vec2::new(68.0, 46.0), Sense::drag());
                                    // OLE runs a nested message loop on Windows. Keep drops onto
                                    // our own hub in egui and hand off when leaving the window.
                                    if cfg!(target_os = "windows") {
                                        if press.is_some_and(|pos| tr_r.intersect(ui.clip_rect()).contains(pos)) {
                                            self.history_drag = Some((entry.file_path.clone(), tr_r, is_img));
                                        }
                                    } else if tr_resp.drag_started() {
                                        to_drag_out = Some(entry.file_path.clone());
                                    }
                                    let tr_resp = tr_resp.on_hover_text(tr(
                                        self.lang,
                                        "按住缩略图可直接拖进微信 / 飞书 / 浏览器 / 访达",
                                        "Drag thumbnail directly into Slack / Finder / Browser",
                                    ));
                                    ui.painter().rect_filled(tr_r, CornerRadius::same(7), p.track_bg);
                                    if let Some(tex) = self.history_thumbs.get(&entry.id) {
                                        // Preserve natural aspect ratio (top-crop tall scrolling shots instead of squashing!)
                                        let ts = tex.resolution_vec2();
                                        let tex_ar = ts.x / ts.y.max(1.0);
                                        let box_ar = tr_r.width() / tr_r.height().max(1.0);
                                        let uv = if tex_ar < box_ar {
                                            // Tall image -> show crisp top portion at 1:1 width
                                            let v_span = (tex_ar / box_ar).clamp(0.15, 1.0);
                                            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, v_span))
                                        } else {
                                            // Wide image -> center-crop horizontally
                                            let u_span = (box_ar / tex_ar).clamp(0.15, 1.0);
                                            let pad = (1.0 - u_span) * 0.5;
                                            Rect::from_min_max(Pos2::new(pad, 0.0), Pos2::new(1.0 - pad, 1.0))
                                        };
                                        ui.painter().image(tex.id(), tr_r, uv, Color32::WHITE);
                                    } else {
                                        ui.painter().text(
                                            tr_r.center(),
                                            egui::Align2::CENTER_CENTER,
                                            entry.kind.badge(),
                                            FontId::monospace(11.5),
                                            p.text_muted,
                                        );
                                    }
                                    ui.painter().rect_stroke(
                                        tr_r,
                                        CornerRadius::same(7),
                                        Stroke::new(
                                            if tr_resp.hovered() { 1.2 } else { 0.8 },
                                            if tr_resp.hovered() { p.accent } else { p.border },
                                        ),
                                        egui::StrokeKind::Inside,
                                    );

                                    ui.add_space(6.0);
                                    let text_w = ui.available_width().max(60.0);
                                    ui.vertical(|ui| {
                                        ui.set_width(text_w);
                                        ui.spacing_mut().item_spacing.y = 4.0;
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(text_w, 20.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                let (badge_fg, badge_bg) = match entry.kind {
                                                    HistoryKind::Screenshot => (
                                                        p.accent,
                                                        Color32::from_rgba_unmultiplied(0, 122, 255, 22),
                                                    ),
                                                    HistoryKind::ScrollCapture => (
                                                        p.green,
                                                        Color32::from_rgba_unmultiplied(40, 184, 88, 22),
                                                    ),
                                                    HistoryKind::RecordingMp4 => (
                                                        Color32::from_rgb(235, 64, 52),
                                                        Color32::from_rgba_unmultiplied(235, 64, 52, 22),
                                                    ),
                                                    HistoryKind::RecordingGif => (
                                                        Color32::from_rgb(168, 85, 247),
                                                        Color32::from_rgba_unmultiplied(168, 85, 247, 22),
                                                    ),
                                                };
                                                mac_badge(ui, entry.kind.badge(), badge_fg, badge_bg);
                                                let title_str = if entry.width > 0 && entry.height > 0 {
                                                    format!("{} × {} px", entry.width, entry.height)
                                                } else {
                                                    entry.summary.clone()
                                                };
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(title_str)
                                                            .size(12.5)
                                                            .strong()
                                                            .color(p.text_primary),
                                                    )
                                                    .truncate(),
                                                );
                                            },
                                        );
                                        let meta = if entry.width > 0 {
                                            entry.timestamp.clone()
                                        } else {
                                            format!(
                                                "{} · {}",
                                                entry.timestamp,
                                                entry
                                                    .file_path
                                                    .file_name()
                                                    .and_then(|s| s.to_str())
                                                    .unwrap_or("")
                                            )
                                        };
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(meta)
                                                    .size(10.5)
                                                    .color(p.text_muted),
                                            )
                                            .truncate(),
                                        );
                                    });
                                },
                            );
                        });
                        ui.add_space(8.0);
                    }
                });
                ui.add_space(8.0);
            });

        if let Some(p_copy) = to_copy_img {
            match load_rgba_from_file(&p_copy).and_then(|img| {
                export_clean_png(&img).map_err(|e| e.to_string())
            }) {
                Ok(png) => {
                    if self.platform.copy_image_to_clipboard(&png).is_ok() {
                        self.last_message = tr(
                            l,
                            "已从历史记录复制无痕净图到剪贴板",
                            "Copied clean PNG from history to clipboard",
                        )
                        .into();
                    }
                }
                Err(e) => self.last_message = format!("{}: {e}", tr(l, "复制失败", "Copy failed")),
            }
        }
        if let Some(p_file) = to_copy_file {
            match self.platform.copy_file_to_clipboard(&p_file) {
                Ok(()) => self.last_message = tr(l, "已复制录屏文件到剪贴板", "Copied recording file to clipboard").into(),
                Err(e) => self.last_message = format!("{}: {e}", tr(l, "复制失败", "Copy failed")),
            }
        }
        #[cfg(target_os = "windows")]
        if let Some(path) = to_edit_recording {
            self.open_recording_editor(ctx, path);
        }
        if let Some(p_edit) = to_edit {
            match load_rgba_from_file(&p_edit) {
                Ok(img) => self.open_image_in_editor(ctx, img),
                Err(e) => self.last_message = format!("{}: {e}", tr(l, "打开历史图片失败", "Failed to open history image")),
            }
        }
        if let Some(p_pin) = to_pin {
            match load_rgba_from_file(&p_pin) {
                Ok(img) => {
                    let id = self.next_pin_id;
                    self.next_pin_id += 1;
                    self.pins.push(PinWindow::new(id, img, Pos2::new(220.0, 160.0)));
                    self.platform.enhance_overlay_windows();
                    self.last_message = match l {
                        Lang::Zh => format!("已从历史记录贴图 #{id}"),
                        Lang::En => format!("Pinned from history #{id}"),
                    };
                }
                Err(e) => self.last_message = format!("{}: {e}", tr(l, "贴图失败", "Pin failed")),
            }
        }
        if let Some((path, origin, is_img)) = self.history_drag.take() {
            let (pos, down, released, bounds) = ctx.input(|i| (
                i.pointer.interact_pos(), i.pointer.primary_down(), i.pointer.primary_released(), i.content_rect(),
            ));
            let inside = pos.is_some_and(|p| bounds.contains(p));
            if down && inside {
                self.history_drag = Some((path, origin, is_img));
            } else if down {
                ctx.stop_dragging();
                to_drag_out = Some(path);
            } else if is_img && released && inside && pos.is_some_and(|p| !origin.contains(p)) {
                self.active_tab = NavTab::Watermark;
                self.start_forensic_decode(ctx, path);
            }
        }
        if let Some(p_drag) = to_drag_out {
            if self.platform.start_file_drag(&p_drag) {
                self.last_message = tr(
                    self.lang,
                    "正在拖拽文件到目标应用…",
                    "Dragging file to target app…",
                )
                .into();
            }
        }
        if let Some(p_rev) = to_reveal {
            reveal_file_in_file_manager(&p_rev);
        }
        if let Some(id) = to_delete {
            self.history.remove_by_id(&id);
            self.history_thumbs.remove(&id);
            self.last_message = tr(l, "已删除该条历史记录", "History item deleted").into();
        }
    }

}
