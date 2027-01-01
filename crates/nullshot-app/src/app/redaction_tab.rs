use super::*;

impl NullShotApp {
    pub(super) fn ensure_redaction_preview(&mut self, ctx: &egui::Context) {
        let ppp = ctx.pixels_per_point().clamp(1.0, 3.0);
        let key = (
            self.default_redact.mode,
            self.default_redact.block_size,
            self.default_redact.safe_padding_px,
            self.default_redact.length_jitter_px,
        );
        if self.preview_cache_key == Some(key) && self.preview_tex.is_some() {
            return;
        }
        let (bg, fg) = match self.appearance {
            Appearance::Light => ([235, 236, 240, 255], [28, 28, 30, 255]),
            Appearance::Dark => ([22, 22, 24, 255], [245, 245, 247, 255]),
        };
        let bw = (290.0 * ppp).round() as u32;
        let bh = (38.0 * ppp).round() as u32;
        let base_solid = RgbaImage::from_solid(bw, bh, bg).with_scale(ppp);
        let mut prep = core_engine::CaptureSession::new(base_solid);
        prep.push_annotation(core_engine::Annotation::Text {
            x: 8.0 * ppp,
            y: 11.0 * ppp,
            content: "sk-proj-9K4mX7vQ2nR8".into(),
            color: fg,
            font_size: 13.5 * ppp,
        });
        let mut sample = prep.render_flattened(false);

        let base_x = (6.0 * ppp).round() as i32;
        let base_y = (10.0 * ppp).round() as i32;
        let base_w = (164.0 * ppp).round() as u32;
        let base_h = (18.0 * ppp).round() as u32;
        let pad_px = ((self.default_redact.safe_padding_px as f32 * 0.45) * ppp).round() as i32;
        // Deterministic smooth preview extension proportional to length_jitter_px (real captures use CSPRNG)
        let extra_len = ((self.default_redact.length_jitter_px as f32 * 0.72) * ppp).round() as u32;
        let region = RedactionRegion::with_nonce(
            PhysicalRect::new(base_x, base_y, base_w + extra_len, base_h),
            RedactionOptions {
                mode: self.default_redact.mode,
                block_size: ((self.default_redact.block_size as f32 * 0.65 * ppp).round() as u32).max(6),
                fill_color: match self.appearance {
                    Appearance::Light => [32, 34, 40, 255],
                    Appearance::Dark => [12, 13, 16, 255],
                },
                safe_padding_px: pad_px,
                max_length_jitter_px: 0,
            },
            [7u8; 32],
        );
        core_redact::apply_redaction(&mut sample, &region, false);
        let color_img = ColorImage::from_rgba_unmultiplied(
            [sample.width as usize, sample.height as usize],
            &sample.pixels,
        );
        self.preview_tex = Some(ctx.load_texture(
            "ns_redact_live_sample",
            color_img,
            TextureOptions::NEAREST,
        ));
        self.preview_cache_key = Some(key);
    }

    pub(super) fn render_redaction_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        self.ensure_redaction_preview(ctx);
        let l = self.lang;

        let header_w = ui.available_width().max(240.0);
        ui.allocate_ui_with_layout(
            Vec2::new(header_w, 26.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let title_galley = ui.painter().layout_no_wrap(
                    tr(l, "防 AI 打码", "Anti-AI Redaction").to_string(),
                    FontId::proportional(17.0),
                    p.text_primary,
                );
                let (title_rect, _) = ui.allocate_exact_size(
                    Vec2::new(title_galley.size().x, 26.0),
                    Sense::hover(),
                );
                ui.painter().galley(
                    Pos2::new(
                        title_rect.left(),
                        title_rect.center().y - title_galley.size().y * 0.5,
                    ),
                    title_galley,
                    p.text_primary,
                );
                mac_icon_badge(
                    ui,
                    IconKind::AutoShield,
                    tr(l, "ChaCha20 不可逆引擎", "ChaCha20 Irreversible"),
                    p.green,
                    Color32::from_rgba_unmultiplied(40, 184, 88, 22),
                    Color32::from_rgba_unmultiplied(40, 184, 88, 70),
                );
            },
        );
        ui.add_space(3.0);
        ui.label(
            egui::RichText::new(tr(
                l,
                "不模糊原图，而是用加密随机像素彻底替换原内容，从根源上杜绝 AI 还原与反马赛克破解。",
                "Never blurs original pixels — overwrites with cryptographic random synthesis so AI and de-pixelation cannot recover anything.",
            ))
            .size(11.5)
            .color(p.text_secondary),
        );
        ui.add_space(11.0);

        let mut redact_changed = false;
        egui::ScrollArea::vertical()
            .id_salt("redaction_body")
            .auto_shrink([false, false])
            .max_height((ui.available_height() - 24.0).max(160.0))
            .show(ui, |ui| {
        // Live Before / After comparison preview card
        inset_group(ui, p, |ui| {
            ui.add_space(10.0);
            egui::Frame::new()
                .fill(p.track_bg)
                .corner_radius(CornerRadius::same(8))
                .stroke(Stroke::new(0.75, p.border))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    let row_w = ui.available_width().max(260.0);
                    // Row 1: Before (original secret text with selection frame)
                    ui.allocate_ui_with_layout(
                        Vec2::new(row_w, 30.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.allocate_ui_with_layout(
                                Vec2::new(56.0, 22.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    mac_badge(ui, tr(l, "打码前", "Before"), p.text_secondary, p.row_hover);
                                },
                            );
                            ui.label(
                                egui::RichText::new("API_KEY =")
                                    .monospace()
                                    .size(12.5)
                                    .color(p.text_secondary),
                            );
                            ui.add_space(6.0);
                            egui::Frame::new()
                                .fill(Color32::from_rgba_unmultiplied(0, 122, 255, 16))
                                .corner_radius(CornerRadius::same(4))
                                .stroke(Stroke::new(0.8, Color32::from_rgba_unmultiplied(0, 122, 255, 120)))
                                .inner_margin(egui::Margin::symmetric(6, 2))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new("sk-proj-9K4mX7vQ2nR8")
                                            .monospace()
                                            .size(12.5)
                                            .color(p.text_primary),
                                    );
                                });
                        },
                    );

                    ui.add_space(4.0);
                    inset_divider(ui, p);
                    ui.add_space(4.0);

                    // Row 2: After (live pixel-accurate redacted result aligned underneath!)
                    ui.allocate_ui_with_layout(
                        Vec2::new(row_w, 38.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.allocate_ui_with_layout(
                                Vec2::new(56.0, 22.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    mac_badge(
                                        ui,
                                        tr(l, "打码后", "After"),
                                        p.green,
                                        Color32::from_rgba_unmultiplied(40, 184, 88, 22),
                                    );
                                },
                            );
                            ui.label(
                                egui::RichText::new("API_KEY =")
                                    .monospace()
                                    .size(12.5)
                                    .color(p.text_secondary),
                            );
                            ui.add_space(2.0);
                            if let Some(tex) = &self.preview_tex {
                                ui.add(
                                    egui::Image::new((tex.id(), Vec2::new(290.0, 38.0)))
                                        .corner_radius(CornerRadius::same(4)),
                                );
                            }
                        },
                    );
                });
            ui.add_space(10.0);
            inset_divider(ui, p);
            ui.add_space(9.0);
            if segmented_control(
                ui,
                &mut self.default_redact.mode,
                &[
                    (tr(l, "马赛克", "Mosaic"), RedactionMode::FakeMosaic),
                    (tr(l, "背景擦除", "Erase"), RedactionMode::SmartErase),
                    (tr(l, "磨砂", "Frosted"), RedactionMode::FrostedNoise),
                    (tr(l, "斜纹遮挡", "Striped"), RedactionMode::SemanticMask),
                    (tr(l, "纯色块", "Solid"), RedactionMode::SolidBlock),
                ],
                p,
                true,
            ) {
                self.persist_config();
            }
            ui.add_space(9.0);
        });

        ui.add_space(10.0);

        // 3-pillar anti-AI algorithm guarantee strip
        let pillars: [(&str, &str, Color32); 3] = [
            (
                tr(l, "零原图采样", "Zero Pixel Read"),
                tr(
                    l,
                    "绝不读取框内像素，仅取外部配色由 ChaCha20 从零生成",
                    "Never reads inside the box; rebuilt via ChaCha20",
                ),
                p.green,
            ),
            (
                tr(l, "数学级不可逆", "One-Way Destroy"),
                tr(
                    l,
                    "原像素彻底销毁无残留，AI 超分与反马赛克均无法还原",
                    "Original data is gone — immune to AI & Depix",
                ),
                p.accent,
            ),
            (
                tr(l, "防侧信道推测", "Leak & EXIF Guard"),
                tr(
                    l,
                    "防露边、防猜字数，导出时自动抹除 EXIF 隐私信息",
                    "Guards edges & length; strips EXIF on export",
                ),
                p.accent,
            ),
        ];
        let avail_w = ui.available_width();
        let col_gap = 8.0;
        let col_w = ((avail_w - col_gap * 2.0) / 3.0).max(140.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = col_gap;
            for (title, desc, dot_color) in pillars {
                egui::Frame::new()
                    .fill(p.group_bg)
                    .corner_radius(CornerRadius::same(9))
                    .stroke(Stroke::new(0.75, p.border))
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        let inner_w = (col_w - 20.0).max(100.0);
                        ui.set_min_size(Vec2::new(inner_w, 50.0));
                        ui.set_max_width(inner_w);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            let (hdr_rect, _) =
                                ui.allocate_exact_size(Vec2::new(inner_w, 16.0), Sense::hover());
                            ui.painter().circle_filled(
                                Pos2::new(hdr_rect.left() + 3.5, hdr_rect.center().y),
                                3.0,
                                dot_color,
                            );
                            let t_galley = ui.painter().layout_no_wrap(
                                title.to_string(),
                                FontId::proportional(11.5),
                                p.text_primary,
                            );
                            ui.painter().galley(
                                Pos2::new(
                                    hdr_rect.left() + 11.5,
                                    hdr_rect.center().y - t_galley.size().y * 0.5,
                                ),
                                t_galley,
                                p.text_primary,
                            );
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(desc)
                                        .size(10.5)
                                        .color(p.text_secondary),
                                )
                                .wrap(),
                            );
                        });
                    });
            }
        });

        ui.add_space(10.0);

        // Clean Apple inset-grouped settings rows (1 setting per row!)
        inset_group(ui, p, |ui| {
            setting_row(
                ui,
                tr(l, "一键打码隐藏聊天头像与昵称", "Auto-Hide Chat Avatars & Nicknames"),
                Some(tr(
                    l,
                    "点击一键打码时自动识别微信/企微/QQ/飞书等聊天头像与昵称并不可逆打码",
                    "Automatically masks avatars & nicknames in WeChat, Slack, QQ, etc. on Auto-Redact",
                )),
                p,
                |ui| {
                    if mac_toggle(ui, &mut self.default_redact.auto_redact_chat_identity, p).changed() {
                        redact_changed = true;
                    }
                },
            );
            inset_divider(ui, p);
            setting_row(
                ui,
                tr(l, "自动贴合文字边缘", "Snap to Text Edges"),
                Some(tr(
                    l,
                    "自动补全被框住一半的笔画，避免上下露字",
                    "Expands slightly to cover full text height so letter edges never peek out",
                )),
                p,
                |ui| {
                    if mac_toggle(ui, &mut self.default_redact.snap_to_ocr, p).changed() {
                        redact_changed = true;
                    }
                },
            );
            inset_divider(ui, p);
            setting_row(
                ui,
                tr(l, "遮挡外扩范围", "Extra Edge Margin"),
                Some(tr(l, "比框选区域稍微多遮一圈，防止露边", "Covers a few extra pixels around your selection")),
                p,
                |ui| {
                    let old = self.default_redact.safe_padding_px;
                    mac_slider(ui, &mut self.default_redact.safe_padding_px, 0, 32, " px", p);
                    if self.default_redact.safe_padding_px != old {
                        redact_changed = true;
                    }
                },
            );
            inset_divider(ui, p);
            setting_row(
                ui,
                tr(l, "隐藏文字长度", "Hide Text Length"),
                Some(tr(
                    l,
                    "随机拉长遮挡条，防止别人根据长度猜出字数",
                    "Randomly extends the bar so nobody can guess character count",
                )),
                p,
                |ui| {
                    let mut jitter = self.default_redact.length_jitter_px as i32;
                    let old = jitter;
                    mac_slider(ui, &mut jitter, 0, 120, " px", p);
                    if jitter != old {
                        self.default_redact.length_jitter_px = jitter.max(0) as u32;
                        redact_changed = true;
                    }
                },
            );
            inset_divider(ui, p);
            setting_row(ui, tr(l, "马赛克块大小", "Mosaic Block Size"), None, p, |ui| {
                let mut block = self.default_redact.block_size as i32;
                let old = block;
                mac_slider(ui, &mut block, 6, 64, " px", p);
                if block != old {
                    self.default_redact.block_size = block.max(6) as u32;
                    redact_changed = true;
                }
            });
            inset_divider(ui, p);
            let rule_summary = match l {
                Lang::Zh => format!(
                    "已启用 {} 条自定义规则 · {} 条白名单 · {}/9 项内置检测",
                    self.default_redact.rules.enabled_custom_count(),
                    self.default_redact.rules.enabled_whitelist_count(),
                    self.default_redact.rules.builtins.enabled_count()
                        + usize::from(self.default_redact.auto_redact_chat_identity),
                ),
                Lang::En => format!(
                    "{} custom rules · {} whitelist · {}/9 built-in active",
                    self.default_redact.rules.enabled_custom_count(),
                    self.default_redact.rules.enabled_whitelist_count(),
                    self.default_redact.rules.builtins.enabled_count()
                        + usize::from(self.default_redact.auto_redact_chat_identity),
                ),
            };
            setting_row(
                ui,
                tr(l, "自定义脱敏词库与规则", "Redaction Rules & Dictionary"),
                Some(&rule_summary),
                p,
                |ui| {
                    if mac_button(
                        ui,
                        tr(l, "打开词库管理 →", "Manage Rules →"),
                        MacBtnStyle::Secondary,
                        p,
                    )
                    .clicked()
                    {
                        self.active_tab = NavTab::Rules;
                    }
                },
            );
        });
        ui.add_space(10.0);
        });
        if redact_changed {
            self.persist_config();
        }
    }

}
