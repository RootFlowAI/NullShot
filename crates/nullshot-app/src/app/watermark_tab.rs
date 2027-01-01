use super::*;

impl NullShotApp {
    pub(super) fn ensure_watermark_preview(&mut self, ctx: &egui::Context, logical_w: f32) {
        let ppp = ctx.pixels_per_point().clamp(1.0, 3.0);
        let logical_w = logical_w.round().clamp(260.0, 640.0);
        let logical_h = 138.0f32;
        let mut h = DefaultHasher::new();
        if let Ok(js) = serde_json::to_string(&self.watermark) {
            js.hash(&mut h);
        }
        (self.appearance == Appearance::Dark).hash(&mut h);
        (self.lang == Lang::En).hash(&mut h);
        (logical_w as u32).hash(&mut h);
        ((ppp * 100.0).round() as u32).hash(&mut h);
        let key = h.finish();
        if self.wm_preview_hash == key && self.wm_preview_tex.is_some() {
            return;
        }

        // Render at exact native Retina HiDPI physical resolution (1:1 pixel parity, ZERO blurry upscaling!)
        let w = (logical_w * ppp).round() as u32;
        let h_px = (logical_h * ppp).round() as u32;
        let mut sample = RgbaImage::from_solid(w, h_px, [247, 249, 252, 255]).with_scale(ppp);
        for y in 0..h_px {
            for x in (w / 2)..w {
                sample.set_pixel(x, y, [26, 30, 40, 255]);
            }
        }
        let mut prep = core_engine::CaptureSession::new(sample);
        prep.push_annotation(core_engine::Annotation::Text {
            x: 16.0 * ppp,
            y: 22.0 * ppp,
            content: tr(
                self.lang,
                "Confidential Spec\n合同编号 #2026-NS",
                "Confidential Spec\nDoc ID #2026-NS",
            )
            .into(),
            color: [42, 48, 62, 255],
            font_size: 15.0 * ppp,
        });
        prep.push_annotation(core_engine::Annotation::Text {
            x: (w / 2) as f32 + 16.0 * ppp,
            y: 22.0 * ppp,
            content: "fn redact_zero_info()\n// Rust + Metal GPU".into(),
            color: [216, 224, 240, 255],
            font_size: 14.5 * ppp,
        });
        let base = prep.render_flattened(false);

        let mut preview_cfg = self.watermark.clone();
        // Always preview visible effect in the miniature canvas unless user chose pure stealth preset
        if preview_cfg.active_preset_id != "stealth_blind" {
            preview_cfg.visible_enabled = true;
        }
        preview_cfg.font_size = (preview_cfg.font_size * 0.72).clamp(11.0, 22.0);
        let mut wm_ctx = WatermarkContext::new("Safari", base.width, base.height, ppp);
        wm_ctx.trace_id = "A9F2C1".into();
        let rendered = apply_visible_watermark(&base, &preview_cfg, &wm_ctx, &[]);

        let color_img = ColorImage::from_rgba_unmultiplied(
            [rendered.width as usize, rendered.height as usize],
            &rendered.pixels,
        );
        let tex = ctx.load_texture(
            "ns_watermark_live_preview",
            color_img,
            TextureOptions::LINEAR,
        );
        self.wm_preview_tex = Some((tex, rendered.width, rendered.height));
        self.wm_preview_hash = key;
    }

    pub(super) fn start_forensic_decode(&mut self, ctx: &egui::Context, path: PathBuf) {
        if self.forensic_busy {
            return;
        }
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("image")
            .to_string();
        let key = if self.wm_verify_use_custom_key && !self.wm_verify_custom_key.trim().is_empty() {
            self.wm_verify_custom_key.trim().to_string()
        } else {
            self.watermark.blind_secret_key.clone()
        };
        let ctx_c = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.forensic_rx = Some(rx);
        self.forensic_busy = true;
        self.forensic_last_file = Some(file_name.clone());
        self.forensic_result = None;
        self.last_message = match self.lang {
            Lang::Zh => format!("正在解码暗水印：{file_name}…"),
            Lang::En => format!("Decoding blind watermark: {file_name}…"),
        };

        std::thread::spawn(move || {
            let t0 = Instant::now();
            let result = extract_blind_watermark_from_file(&path, &key);
            let elapsed_ms = t0.elapsed().as_millis();
            let _ = tx.send(ForensicDecodeMsg {
                file_name,
                result,
                elapsed_ms,
            });
            ctx_c.request_repaint();
        });
    }

    pub(super) fn poll_forensic_decoder(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.forensic_rx else {
            return;
        };
        match rx.try_recv() {
            Ok(msg) => {
                self.forensic_rx = None;
                self.forensic_busy = false;
                self.forensic_last_file = Some(msg.file_name.clone());
                self.forensic_last_ms = msg.elapsed_ms;
                match &msg.result {
                    Ok(Some(res)) => {
                        self.last_message = match self.lang {
                            Lang::Zh => format!(
                                "暗水印验真成功：{}（置信度 {:.0}%）",
                                res.text,
                                res.confidence * 100.0
                            ),
                            Lang::En => format!(
                                "Blind watermark verified: {} ({:.0}% confidence)",
                                res.text,
                                res.confidence * 100.0
                            ),
                        };
                    }
                    Ok(None) => {
                        self.last_message = match self.lang {
                            Lang::Zh => format!("未在 {} 中检测到匹配当前密钥的暗水印", msg.file_name),
                            Lang::En => format!("No matching blind watermark found in {}", msg.file_name),
                        };
                    }
                    Err(e) => {
                        self.last_message = format!("{}: {e}", t("暗水印解码失败", "Blind watermark decode failed"));
                    }
                }
                self.forensic_result = Some(msg.result);
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.forensic_rx = None;
                self.forensic_busy = false;
            }
        }
    }

    pub(super) fn render_watermark_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        let l = self.lang;
        let preview_w = (ui.available_width() - 28.0).clamp(260.0, 640.0);
        self.ensure_watermark_preview(ctx, preview_w);
        let mut changed = false;

        ui.label(
            egui::RichText::new(tr(l, "防盗水印与隐形溯源", "Watermark & Invisible Trace"))
                .size(17.0)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(tr(
                l,
                "明水印更难被 AI 抹除；暗水印肉眼看不见，发微信压缩或裁剪后仍可查源。",
                "Visible watermark resists AI removal; invisible trace survives compression and cropping.",
            ))
            .size(11.5)
            .color(p.text_secondary),
        );
        ui.add_space(10.0);

        egui::ScrollArea::vertical()
            .id_salt("watermark_body")
            .auto_shrink([false, false])
            .max_height((ui.available_height() - 24.0).max(160.0))
            .show(ui, |ui| {
                // 1. Live dual-tone preview + 6 one-click scenario presets
                inset_group(ui, p, |ui| {
                    ui.add_space(8.0);
                    if let Some((tex, pw, ph)) = &self.wm_preview_tex {
                        let avail_w = ui.available_width().clamp(260.0, 640.0);
                        let aspect = (*ph as f32) / (*pw as f32).max(1.0);
                        let disp_h = (avail_w * aspect).clamp(96.0, 210.0);
                        let resp = ui.add(
                            egui::Image::new((tex.id(), Vec2::new(avail_w, disp_h)))
                                .corner_radius(CornerRadius::same(7)),
                        );
                        ui.painter().rect_stroke(
                            resp.rect,
                            CornerRadius::same(7),
                            Stroke::new(0.8, p.border),
                            egui::StrokeKind::Inside,
                        );
                    }
                    ui.add_space(8.0);
                    inset_divider(ui, p);
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        for preset in builtin_presets() {
                            let active = self.watermark.active_preset_id == preset.id;
                            let name = watermark_preset_name(&preset.id, &preset.name);
                            let desc = watermark_preset_desc(&preset.id, &preset.description);
                            let btn = egui::Button::new(
                                egui::RichText::new(name)
                                    .size(11.5)
                                    .color(if active { Color32::WHITE } else { p.text_primary }),
                            )
                            .fill(if active { p.accent } else { p.track_bg })
                            .corner_radius(CornerRadius::same(6));
                            if ui.add(btn).on_hover_text(desc).clicked() {
                                let keep_auto = self.watermark.auto_visible_on_capture;
                                self.watermark.apply_preset(&preset);
                                // Keep auto-apply strictly under the user's explicit toggle (clicking a preset
                                // should configure the style without forcing every future screenshot to auto-stamp).
                                self.watermark.auto_visible_on_capture = if preset.visible_enabled {
                                    keep_auto
                                } else {
                                    false
                                };
                                changed = true;
                            }
                        }
                    });
                    ui.add_space(8.0);
                    inset_divider(ui, p);
                    ui.add_space(8.0);
                    // Custom user-saved watermark presets (1-click switch in Hub AND capture overlay!)
                    if !self.custom_watermark_presets.is_empty() {
                        let mut remove_idx: Option<usize> = None;
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                            ui.label(
                                egui::RichText::new(tr(l, "我的预设", "My Presets"))
                                    .size(11.0)
                                    .color(p.text_muted),
                            );
                            for (idx, cp) in self.custom_watermark_presets.iter().enumerate() {
                                let active = self.watermark.active_preset_id == cp.id;
                                let btn = egui::Button::new(
                                    egui::RichText::new(&cp.name)
                                        .size(11.5)
                                        .color(if active { Color32::WHITE } else { p.text_primary }),
                                )
                                .fill(if active { p.green } else { p.track_bg })
                                .corner_radius(CornerRadius::same(6));
                                if ui.add(btn).clicked() {
                                    let keep_auto = self.watermark.auto_visible_on_capture;
                                    self.watermark = cp.settings.clone();
                                    self.watermark.active_preset_id = cp.id.clone();
                                    self.watermark.auto_visible_on_capture = keep_auto;
                                    changed = true;
                                }
                                let del_btn = egui::Button::new(
                                    egui::RichText::new("×").size(10.5).color(p.text_muted),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::NONE);
                                if ui
                                    .add(del_btn)
                                    .on_hover_text(tr(l, "删除该自定义预设", "Delete custom preset"))
                                    .clicked()
                                {
                                    remove_idx = Some(idx);
                                }
                            }
                        });
                        if let Some(idx) = remove_idx {
                            self.custom_watermark_presets.remove(idx);
                            changed = true;
                        }
                        ui.add_space(6.0);
                    }
                    let save_row_w = ui.available_width().max(220.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(save_row_w, 26.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            let can_save = !self.new_wm_preset_name.trim().is_empty();
                            if mac_button_enabled(
                                ui,
                                can_save,
                                tr(l, "存为自定义预设", "Save Preset"),
                                MacBtnStyle::Secondary,
                                p,
                            )
                            .clicked()
                            {
                                let name = self.new_wm_preset_name.trim().to_string();
                                let id = format!(
                                    "custom_{}",
                                    chrono::Local::now().timestamp_millis()
                                );
                                let mut snap = self.watermark.clone();
                                snap.active_preset_id = id.clone();
                                self.watermark.active_preset_id = id.clone();
                                self.custom_watermark_presets.push(CustomWatermarkPreset {
                                    id,
                                    name: name.clone(),
                                    settings: snap,
                                });
                                self.new_wm_preset_name.clear();
                                self.last_message = match l {
                                    Lang::Zh => format!("已保存水印预设「{name}」（截图工具栏可一键切换）"),
                                    Lang::En => format!("Saved watermark preset \"{name}\" (available in capture toolbar)"),
                                };
                                changed = true;
                            }
                            ui.add_space(8.0);
                            let input_w = ui.available_width().max(120.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut self.new_wm_preset_name)
                                    .desired_width(input_w)
                                    .hint_text(tr(
                                        l,
                                        "给当前水印起个名字，保存后截图时一键切换…",
                                        "Name current watermark to save as 1-click preset…",
                                    )),
                            );
                        },
                    );
                    ui.add_space(8.0);
                });

                ui.add_space(10.0);

                // 2. Configurable default behaviors (Screenshot Visible / Silent Blind / Recording)
                inset_group(ui, p, |ui| {
                    setting_row(
                        ui,
                        tr(l, "截图默认开启明水印", "Auto-Apply Visible Watermark"),
                        Some(tr(
                            l,
                            "关闭时仅在截图工具栏按需开启；开启后每次截图自动叠加",
                            "When off, enable per-shot from the overlay toolbar; when on, applies to every screenshot",
                        )),
                        p,
                        |ui| {
                            if mac_toggle(ui, &mut self.watermark.auto_visible_on_capture, p).changed() {
                                self.watermark.visible_enabled = self.watermark.auto_visible_on_capture;
                                changed = true;
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "所有截图静默嵌入暗水印", "Silent Blind Watermark on Every Shot"),
                        Some(tr(
                            l,
                            "肉眼不可见，抗微信压缩与任意裁剪，随时可溯源",
                            "Invisible to the eye, survives JPEG re-compression and cropping for forensic tracing",
                        )),
                        p,
                        |ui| {
                            if mac_toggle(ui, &mut self.watermark.blind_enabled, p).changed() {
                                changed = true;
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "录屏时同步加水印", "Add Watermark to Recordings"),
                        Some(tr(
                            l,
                            "录制 MP4 / GIF 时自动加上你设置的可见水印",
                            "Automatically overlays your visible watermark on MP4 / GIF recordings",
                        )),
                        p,
                        |ui| {
                            if mac_toggle(ui, &mut self.watermark.record_watermark_enabled, p).changed() {
                                changed = true;
                            }
                        },
                    );
                });

                ui.add_space(10.0);

                // 3. Visible Watermark Styling & Custom PNG Logo / Image Watermark
                inset_group(ui, p, |ui| {
                    ui.add_space(8.0);
                    if segmented_control(
                        ui,
                        &mut self.watermark.style,
                        &[
                            (tr(l, "全屏平铺", "Tiled"), WatermarkStyle::AntiAiTiled),
                            (tr(l, "PNG 图片", "PNG Image"), WatermarkStyle::ImageWatermark),
                            (tr(l, "角标", "Corner"), WatermarkStyle::CornerStamp),
                            (tr(l, "底部签名栏", "Footer Bar"), WatermarkStyle::FooterFrame),
                            (tr(l, "局部盖印", "Region"), WatermarkStyle::RegionStamp),
                        ],
                        p,
                        true,
                    ) {
                        changed = true;
                    }
                    ui.add_space(8.0);
                    inset_divider(ui, p);

                    if self.watermark.style != WatermarkStyle::ImageWatermark {
                        setting_row(
                            ui,
                            tr(l, "明水印文案模板", "Watermark Text Template"),
                            Some(tr(
                                l,
                                "支持 {{user}} {{date}} {{time}} {{window}} {{id}} {{size}}",
                                "Variables: {{user}} {{date}} {{time}} {{window}} {{id}} {{size}}",
                            )),
                            p,
                            |ui| {
                                if ui
                                    .add(
                                        egui::TextEdit::singleline(&mut self.watermark.text_template)
                                            .desired_width(210.0),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                            },
                        );
                    }

                    match self.watermark.style {
                        WatermarkStyle::ImageWatermark => {
                            let img_desc = self
                                .watermark
                                .logo_path
                                .as_deref()
                                .map(display_short_path)
                                .unwrap_or_else(|| {
                                    tr(
                                        l,
                                        "未选择（请上传透明底 PNG Logo / 签名 / 印章）",
                                        "None selected (choose a transparent PNG logo or stamp)",
                                    )
                                    .into()
                                });
                            setting_row(ui, tr(l, "水印 PNG 图片", "Watermark PNG Image"), Some(&img_desc), p, |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if self.watermark.logo_path.is_some()
                                    && mac_button(ui, tr(l, "清除", "Clear"), MacBtnStyle::Danger, p).clicked()
                                {
                                    self.watermark.logo_path = None;
                                    changed = true;
                                }
                                if mac_button(ui, tr(l, "上传 PNG…", "Upload PNG…"), MacBtnStyle::Secondary, p).clicked() {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .set_title(tr(
                                            l,
                                            "选择 PNG 水印图片（推荐透明背景）",
                                            "Select PNG Watermark Image (transparent background recommended)",
                                        ))
                                        .add_filter(tr(l, "PNG / 图片", "PNG / Image"), &["png", "jpg", "jpeg"])
                                        .pick_file()
                                    {
                                        self.watermark.logo_path = Some(path);
                                        self.watermark.visible_enabled = true;
                                        changed = true;
                                    }
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(
                                ui,
                                tr(l, "图片排布方式", "Image Layout"),
                                Some(tr(
                                    l,
                                    "满屏平铺防盗图；单图模式适合品牌 Logo 或电子印章",
                                    "Tiled fills the frame; Single works great for brand logos or stamps",
                                )),
                                p,
                                |ui| {
                                    if segmented_control(
                                        ui,
                                        &mut self.watermark.image_layout,
                                        &[
                                            (tr(l, "满屏斜向平铺", "Diagonal Tiled"), ImageWatermarkLayout::Tiled),
                                            (tr(l, "单图印章", "Single Stamp"), ImageWatermarkLayout::Single),
                                        ],
                                        p,
                                        false,
                                    ) {
                                        changed = true;
                                    }
                                },
                            );
                            inset_divider(ui, p);
                            setting_row(ui, tr(l, "图片大小", "Image Scale"), None, p, |ui| {
                                let mut sc = (self.watermark.logo_scale * 100.0).round() as i32;
                                let old = sc;
                                mac_slider(ui, &mut sc, 25, 250, "%", p);
                                if sc != old {
                                    self.watermark.logo_scale = sc as f32 / 100.0;
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, tr(l, "透明度", "Opacity"), None, p, |ui| {
                                let mut pct = (self.watermark.opacity * 100.0).round() as i32;
                                let old = pct;
                                mac_slider(ui, &mut pct, 6, 100, "%", p);
                                if pct != old {
                                    self.watermark.opacity = pct as f32 / 100.0;
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, tr(l, "旋转角度", "Rotation"), None, p, |ui| {
                                let mut ang = self.watermark.angle_deg.round() as i32;
                                let old = ang;
                                mac_slider(ui, &mut ang, -60, 60, "°", p);
                                if ang != old {
                                    self.watermark.angle_deg = ang as f32;
                                    changed = true;
                                }
                            });
                            match self.watermark.image_layout {
                                ImageWatermarkLayout::Tiled => {
                                    inset_divider(ui, p);
                                    setting_row(
                                        ui,
                                        tr(l, "平铺间距", "Tile Spacing"),
                                        Some(tr(l, "数值越小越密集", "Lower values produce denser tiling")),
                                        p,
                                        |ui| {
                                            let mut sp = (self.watermark.tile_spacing * 100.0).round() as i32;
                                            let old = sp;
                                            mac_slider(ui, &mut sp, 60, 200, "%", p);
                                            if sp != old {
                                                self.watermark.tile_spacing = sp as f32 / 100.0;
                                                changed = true;
                                            }
                                        },
                                    );
                                    inset_divider(ui, p);
                                    setting_row(
                                        ui,
                                        tr(l, "防 AI 批量消除", "Anti-AI Removal"),
                                        Some(tr(
                                            l,
                                            "每处图标微调角度与深浅，防止被 AI 一键抹除",
                                            "Subtly varies angle and tone per tile to resist AI watermark removal",
                                        )),
                                        p,
                                        |ui| {
                                            if mac_toggle(ui, &mut self.watermark.anti_ai_jitter, p).changed() {
                                                changed = true;
                                            }
                                        },
                                    );
                                }
                                ImageWatermarkLayout::Single => {
                                    inset_divider(ui, p);
                                    setting_row(ui, tr(l, "锚点位置", "Anchor Position"), None, p, |ui| {
                                        if segmented_control(
                                            ui,
                                            &mut self.watermark.anchor,
                                            &[
                                                (tr(l, "左上", "TL"), WatermarkAnchor::TopLeft),
                                                (tr(l, "右上", "TR"), WatermarkAnchor::TopRight),
                                                (tr(l, "左下", "BL"), WatermarkAnchor::BottomLeft),
                                                (tr(l, "右下", "BR"), WatermarkAnchor::BottomRight),
                                                (tr(l, "居中", "Center"), WatermarkAnchor::Center),
                                            ],
                                            p,
                                            false,
                                        ) {
                                            changed = true;
                                        }
                                    });
                                }
                            }
                        }
                        WatermarkStyle::AntiAiTiled | WatermarkStyle::RegionStamp => {
                            inset_divider(ui, p);
                            setting_row(ui, tr(l, "透明度", "Opacity"), None, p, |ui| {
                                let mut pct = (self.watermark.opacity * 100.0).round() as i32;
                                let old = pct;
                                mac_slider(ui, &mut pct, 6, 85, "%", p);
                                if pct != old {
                                    self.watermark.opacity = pct as f32 / 100.0;
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, tr(l, "字号大小", "Font Size"), None, p, |ui| {
                                let mut fs = self.watermark.font_size.round() as i32;
                                let old_fs = fs;
                                mac_slider(ui, &mut fs, 12, 42, " px", p);
                                if fs != old_fs {
                                    self.watermark.font_size = fs as f32;
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, tr(l, "倾斜角度", "Angle"), None, p, |ui| {
                                let mut ang = self.watermark.angle_deg.round() as i32;
                                let old_ang = ang;
                                mac_slider(ui, &mut ang, -55, 55, "°", p);
                                if ang != old_ang {
                                    self.watermark.angle_deg = ang as f32;
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(
                                ui,
                                tr(l, "平铺间距", "Tile Spacing"),
                                Some(tr(l, "数值越小越密集", "Lower values produce denser tiling")),
                                p,
                                |ui| {
                                    let mut sp = (self.watermark.tile_spacing * 100.0).round() as i32;
                                    let old_sp = sp;
                                    mac_slider(ui, &mut sp, 60, 180, "%", p);
                                    if sp != old_sp {
                                        self.watermark.tile_spacing = sp as f32 / 100.0;
                                        changed = true;
                                    }
                                },
                            );
                            inset_divider(ui, p);
                            setting_row(
                                ui,
                                tr(l, "自动适配底图明暗", "Auto Contrast"),
                                Some(tr(
                                    l,
                                    "亮底用深字、暗底用浅字，始终清晰且更难被去除",
                                    "Uses dark text on light areas and light text on dark areas automatically",
                                )),
                                p,
                                |ui| {
                                    if mac_toggle(ui, &mut self.watermark.adaptive_contrast, p).changed() {
                                        changed = true;
                                    }
                                },
                            );
                            inset_divider(ui, p);
                            setting_row(
                                ui,
                                tr(l, "防 AI 批量消除", "Anti-AI Removal"),
                                Some(tr(
                                    l,
                                    "每处文字微调角度与深浅，防止被 AI 一键抹除",
                                    "Subtly varies angle, size, and tone to resist AI watermark removal",
                                )),
                                p,
                                |ui| {
                                    if mac_toggle(ui, &mut self.watermark.anti_ai_jitter, p).changed() {
                                        changed = true;
                                    }
                                },
                            );
                        }
                        WatermarkStyle::CornerStamp => {
                            inset_divider(ui, p);
                            setting_row(ui, tr(l, "角标样式", "Badge Style"), None, p, |ui| {
                                if segmented_control(
                                    ui,
                                    &mut self.watermark.badge_style,
                                    &[
                                        (tr(l, "毛玻璃胶囊", "Frosted Pill"), WatermarkBadgeStyle::FrostedPill),
                                        (tr(l, "极简纯字", "Minimal"), WatermarkBadgeStyle::Minimal),
                                    ],
                                    p,
                                    false,
                                ) {
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, tr(l, "锚点位置", "Anchor Position"), None, p, |ui| {
                                if segmented_control(
                                    ui,
                                    &mut self.watermark.anchor,
                                    &[
                                        (tr(l, "左上", "TL"), WatermarkAnchor::TopLeft),
                                        (tr(l, "右上", "TR"), WatermarkAnchor::TopRight),
                                        (tr(l, "左下", "BL"), WatermarkAnchor::BottomLeft),
                                        (tr(l, "右下", "BR"), WatermarkAnchor::BottomRight),
                                        (tr(l, "居中", "Center"), WatermarkAnchor::Center),
                                    ],
                                    p,
                                    false,
                                ) {
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, tr(l, "不透明度", "Opacity"), None, p, |ui| {
                                let mut pct = (self.watermark.opacity * 100.0).round() as i32;
                                let old = pct;
                                mac_slider(ui, &mut pct, 20, 100, "%", p);
                                if pct != old {
                                    self.watermark.opacity = pct as f32 / 100.0;
                                    changed = true;
                                }
                            });
                        }
                        WatermarkStyle::FooterFrame => {
                            inset_divider(ui, p);
                            setting_row(
                                ui,
                                tr(l, "签名栏配色", "Footer Theme"),
                                Some(tr(l, "在截图外底部延展，零遮挡正文", "Appends cleanly below the image with zero overlap")),
                                p,
                                |ui| {
                                    if segmented_control(
                                        ui,
                                        &mut self.watermark.footer_theme,
                                        &[
                                            (tr(l, "浅色纸感", "Light"), FooterTheme::Light),
                                            (tr(l, "深色暗黑", "Dark"), FooterTheme::Dark),
                                        ],
                                        p,
                                        false,
                                    ) {
                                        changed = true;
                                    }
                                },
                            );
                            inset_divider(ui, p);
                            setting_row(ui, tr(l, "右侧 EXIF 信息", "Right EXIF Metadata"), None, p, |ui| {
                                if ui
                                    .add(
                                        egui::TextEdit::singleline(
                                            &mut self.watermark.footer_meta_template,
                                        )
                                        .desired_width(210.0),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                            });
                        }
                    }

                    // Custom PNG Logo picker (for CornerStamp & FooterFrame)
                    if matches!(
                        self.watermark.style,
                        WatermarkStyle::CornerStamp | WatermarkStyle::FooterFrame
                    ) {
                        inset_divider(ui, p);
                        let logo_desc = self
                            .watermark
                            .logo_path
                            .as_deref()
                            .map(display_short_path)
                            .unwrap_or_else(|| {
                                tr(l, "未选择（支持透明 PNG / JPG）", "None selected (PNG / JPG)").into()
                            });
                        setting_row(ui, tr(l, "自定义 Logo", "Custom Logo"), Some(&logo_desc), p, |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if self.watermark.logo_path.is_some()
                                && mac_button(ui, tr(l, "清除", "Clear"), MacBtnStyle::Danger, p).clicked()
                            {
                                self.watermark.logo_path = None;
                                changed = true;
                            }
                            if mac_button(ui, tr(l, "选择图片…", "Choose…"), MacBtnStyle::Secondary, p).clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .set_title(tr(l, "选择水印 Logo（推荐透明 PNG）", "Select Watermark Logo (transparent PNG recommended)"))
                                    .add_filter(tr(l, "图片", "Image"), &["png", "jpg", "jpeg"])
                                    .pick_file()
                                {
                                    self.watermark.logo_path = Some(path);
                                    changed = true;
                                }
                            }
                        });
                        if self.watermark.logo_path.is_some() {
                            inset_divider(ui, p);
                            setting_row(
                                ui,
                                tr(l, "Logo 图标大小", "Logo Scale"),
                                Some(tr(l, "调整角标或底栏中 PNG 图标的显示比例", "Scale the PNG logo inside corner or footer bar")),
                                p,
                                |ui| {
                                    let mut sc = (self.watermark.logo_scale * 100.0).round() as i32;
                                    let old = sc;
                                    mac_slider(ui, &mut sc, 25, 250, "%", p);
                                    if sc != old {
                                        self.watermark.logo_scale = sc as f32 / 100.0;
                                        changed = true;
                                    }
                                },
                            );
                        }
                    }
                });

                ui.add_space(10.0);

                // 4. Invisible 2D-DCT Blind Watermark Config + Forensic Decoder
                inset_group(ui, p, |ui| {
                    let mut preview_ctx = WatermarkContext::new("NullShot", 1280, 720, 2.0);
                    // Pin deterministic preview trace_id so the subtitle never flickers or re-wraps between frames
                    preview_ctx.trace_id = "A9F2C1".into();
                    let expanded = expand_template(&self.watermark.blind_text_template, &preview_ctx);
                    let byte_sub = match l {
                        Lang::Zh => format!(
                            "预览: {} · {}/{} 字节",
                            expanded,
                            expanded.len(),
                            MAX_BLIND_PAYLOAD_BYTES
                        ),
                        Lang::En => format!(
                            "Preview: {} · {}/{} bytes",
                            expanded,
                            expanded.len(),
                            MAX_BLIND_PAYLOAD_BYTES
                        ),
                    };
                    setting_row(ui, tr(l, "暗水印溯源信息", "Blind Trace Payload"), Some(&byte_sub), p, |ui| {
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut self.watermark.blind_text_template)
                                    .desired_width(210.0),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    });
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "本机专属验真密钥", "Private Verification Key"),
                        Some(tr(
                            l,
                            "每台设备独立随机生成；更换新密钥前请先备份旧密钥，以便查验历史截图",
                            "Unique CSPRNG key per device; back up before rotating to verify older images",
                        )),
                        p,
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if mac_button(
                                ui,
                                tr(l, "重新生成", "Rotate"),
                                MacBtnStyle::Secondary,
                                p,
                            )
                            .on_hover_text(tr(
                                l,
                                "生成新的 96 位高强度随机密钥（旧截图需用旧密钥验真）",
                                "Generate a fresh 96-bit random key (older images require their original key)",
                            ))
                            .clicked()
                            {
                                self.watermark.blind_secret_key =
                                    core_watermark::generate_strong_secret_key();
                                self.wm_key_visible = true;
                                changed = true;
                                self.last_message = tr(
                                    l,
                                    "已生成新的专属随机密钥，建议复制存入密码管理器",
                                    "Generated new private key — consider saving a backup",
                                )
                                .into();
                            }
                            if mac_icon_btn(
                                ui,
                                IconKind::Copy,
                                tr(l, "复制当前密钥", "Copy current key"),
                                false,
                                p,
                            )
                            .clicked()
                            {
                                let _ = self
                                    .platform
                                    .copy_text_to_clipboard(&self.watermark.blind_secret_key);
                                self.last_message = tr(
                                    l,
                                    "已复制验真密钥到剪贴板",
                                    "Copied verification key to clipboard",
                                )
                                .into();
                            }
                            let vis_lbl = if self.wm_key_visible {
                                tr(l, "隐藏", "Hide")
                            } else {
                                tr(l, "显示", "Show")
                            };
                            if mac_button(ui, vis_lbl, MacBtnStyle::Ghost, p).clicked() {
                                self.wm_key_visible = !self.wm_key_visible;
                            }
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut self.watermark.blind_secret_key)
                                        .password(!self.wm_key_visible)
                                        .desired_width(154.0),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        },
                    );
                    if core_watermark::is_weak_or_legacy_secret_key(&self.watermark.blind_secret_key) {
                        ui.add_space(4.0);
                        egui::Frame::new()
                            .fill(Color32::from_rgba_unmultiplied(235, 64, 52, 20))
                            .corner_radius(CornerRadius::same(7))
                            .stroke(Stroke::new(0.8, Color32::from_rgba_unmultiplied(235, 64, 52, 95)))
                            .inner_margin(egui::Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                let w = ui.available_width().max(200.0);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(w, 24.0),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if mac_button(
                                            ui,
                                            tr(l, "一键生成独立强密钥", "Generate Strong Key"),
                                            MacBtnStyle::Danger,
                                            p,
                                        )
                                        .clicked()
                                        {
                                            self.watermark.blind_secret_key =
                                                core_watermark::generate_strong_secret_key();
                                            self.wm_key_visible = true;
                                            changed = true;
                                            self.last_message = tr(
                                                l,
                                                "已替换为本机专属强随机密钥",
                                                "Replaced with unique strong private key",
                                            )
                                            .into();
                                        }
                                        ui.add_space(8.0);
                                        let lw = ui.available_width().max(80.0);
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(lw, 24.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                let warn_txt = if self.watermark.blind_secret_key.trim()
                                                    == core_watermark::LEGACY_DEFAULT_BLIND_KEY
                                                {
                                                    tr(
                                                        l,
                                                        "当前为旧版公开默认密钥，任何人都能解码！请更换为专属随机密钥",
                                                        "Using legacy public default key — anyone can decode! Rotate now",
                                                    )
                                                } else {
                                                    tr(
                                                        l,
                                                        "密钥过短（建议至少 8 位或点击右侧生成随机强密钥）",
                                                        "Key is too short (use 8+ chars or generate a strong random key)",
                                                    )
                                                };
                                                ui.label(
                                                    egui::RichText::new(warn_txt)
                                                        .size(11.0)
                                                        .color(Color32::from_rgb(220, 48, 40)),
                                                );
                                            },
                                        );
                                    },
                                );
                            });
                        ui.add_space(6.0);
                    }
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "隐形水印强度", "Invisible Watermark Strength"),
                        Some(tr(
                            l,
                            "推荐 18，肉眼看不出且发微信压缩后依然能识别",
                            "18 recommended — invisible to the eye and survives messaging compression",
                        )),
                        p,
                        |ui| {
                            let mut st = self.watermark.blind_strength.round() as i32;
                            let old_st = st;
                            mac_slider(ui, &mut st, 12, 30, "", p);
                            if st != old_st {
                                self.watermark.blind_strength = st as f32;
                                changed = true;
                            }
                        },
                    );
                    inset_divider(ui, p);

                    // Forensic Decoder drop/pick action row
                    setting_row(
                        ui,
                        tr(l, "图片验真查源", "Verify Hidden Watermark"),
                        Some(tr(
                            l,
                            "把 PNG / JPG 图片直接拖进窗口，或点右侧选图查源",
                            "Drag & drop any PNG/JPG onto this window, or choose a file to check",
                        )),
                        p,
                        |ui| {
                            let btn_label = if self.forensic_busy {
                                tr(l, "正在查源…", "Checking…")
                            } else {
                                tr(l, "选图查源…", "Verify Image…")
                            };
                            if mac_button_enabled(ui, !self.forensic_busy, btn_label, MacBtnStyle::Primary, p).clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .set_title(tr(l, "选择要提取暗水印的图片", "Select Image to Decode Blind Watermark"))
                                    .add_filter(tr(l, "图片", "Image"), &["png", "jpg", "jpeg"])
                                    .pick_file()
                                {
                                    self.start_forensic_decode(ctx, path);
                                }
                            }
                        },
                    );
                    // Optional temporary verification key (verify older or colleague images without altering own key)
                    setting_row(
                        ui,
                        tr(l, "使用临时密钥验真", "Verify With Alternate Key"),
                        Some(tr(
                            l,
                            "查验历史旧图或同事截图时可临时填入其他密钥，不改动当前写入密钥",
                            "Temporarily decode using a historical or team key without changing your own",
                        )),
                        p,
                        |ui| {
                            if self.wm_verify_use_custom_key {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.wm_verify_custom_key)
                                        .hint_text(tr(l, "输入历史/团队密钥…", "Enter alternate key…"))
                                        .desired_width(168.0),
                                );
                            }
                            mac_toggle(ui, &mut self.wm_verify_use_custom_key, p);
                        },
                    );

                    // Forensic result banner
                    if let Some(res) = &self.forensic_result {
                        ui.add_space(4.0);
                        match res {
                            Ok(Some(found)) => {
                                egui::Frame::new()
                                    .fill(Color32::from_rgba_unmultiplied(16, 185, 129, 22))
                                    .corner_radius(CornerRadius::same(7))
                                    .stroke(Stroke::new(0.8, Color32::from_rgba_unmultiplied(16, 185, 129, 95)))
                                    .inner_margin(egui::Margin::symmetric(10, 7))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.vertical(|ui| {
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "{}: {}",
                                                        tr(l, "溯源命中", "Verified Trace"),
                                                        found.text
                                                    ))
                                                    .size(12.5)
                                                    .strong()
                                                    .color(p.text_primary),
                                                );
                                                let conf_msg = match l {
                                                    Lang::Zh => format!("校验通过 · 置信度 {:.0}%", found.confidence * 100.0),
                                                    Lang::En => format!("Verified · {:.0}% confidence", found.confidence * 100.0),
                                                };
                                                ui.label(
                                                    egui::RichText::new(conf_msg)
                                                        .size(10.5)
                                                        .color(p.text_secondary),
                                                );
                                            });
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if mac_button(ui, tr(l, "复制", "Copy"), MacBtnStyle::Secondary, p).clicked() {
                                                    let _ = self.platform.copy_text_to_clipboard(&found.text);
                                                    self.last_message = tr(
                                                        l,
                                                        "已复制暗水印溯源信息",
                                                        "Copied trace payload to clipboard",
                                                    )
                                                    .into();
                                                }
                                            });
                                        });
                                    });
                            }
                            Ok(None) => {
                                ui.label(
                                    egui::RichText::new(tr(
                                        l,
                                        "未检测到匹配当前密钥的暗水印，请确认密钥是否一致",
                                        "No blind watermark matched the current secret key",
                                    ))
                                    .size(11.5)
                                    .color(p.amber),
                                );
                            }
                            Err(e) => {
                                ui.label(
                                    egui::RichText::new(format!("{}: {e}", tr(l, "解码出错", "Decode error")))
                                        .size(11.5)
                                        .color(Color32::from_rgb(239, 68, 68)),
                                );
                            }
                        }
                        ui.add_space(8.0);
                    }
                });

                ui.add_space(12.0);
            });

        if changed {
            self.persist_config();
        }
    }

}
