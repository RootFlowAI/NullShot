use super::*;

impl CaptureOverlayState {
    /// Opens an instant selection overlay (freezes pre-focus backdrop for Standard/QuickOcr so
    /// dropdown menus never close; stays 100% live transparent for Record/ScrollCapture).
    #[allow(clippy::too_many_arguments)]
    pub fn new_live_selector(
        session_seq: u64,
        display: DisplayInfo,
        all_displays: Vec<DisplayInfo>,
        windows: Vec<WindowInfo>,
        intent: CaptureIntent,
        frozen_backdrop: Option<RgbaImage>,
        display_backdrops: HashMap<u32, RgbaImage>,
        default_redact: RedactionUiSettings,
        default_watermark: WatermarkSettings,
        custom_watermark_presets: Vec<CustomWatermarkPreset>,
        default_beautify: BeautifySettings,
        mut default_record: RecordSetupSettings,
        save_dir: std::path::PathBuf,
        export_format: ImageExportFormat,
        jpeg_quality: u8,
        filename_template: String,
        ocr_copy_action: OcrCopyAction,
    ) -> Self {
        let record_format_choice = match intent {
            CaptureIntent::Record(fmt) => {
                default_record.format = fmt;
                fmt
            }
            _ => default_record.format,
        };
        let mut watermark = default_watermark;
        watermark.visible_enabled = watermark.auto_visible_on_capture;
        Self {
            viewport_id: ViewportId::from_hash_of(format!("nullshot_capture_overlay_{session_seq}")),
            display,
            all_displays,
            windows,
            session: None,
            is_standalone_image: false,
            editor_zoom: 0.0,
            editor_pan: Vec2::ZERO,
            standalone_crop: None,
            intent,
            selection: None,
            capture_origin_rect: None,
            hovered_target: None,
            last_snap_win_id: None,
            cached_visual_win_id: None,
            cached_visual_panes: Vec::new(),
            animated_snap_rect: None,
            last_ax_probe: Instant::now() - Duration::from_secs(1),
            last_ax_pos: None,
            cached_ax_rects: Vec::new(),
            ax_rx: None,
            ax_in_flight: false,
            active_tool: ToolKind::Select,
            stroke_color: [239, 68, 68, 255],
            stroke_width: 3.5,
            redact_settings: default_redact,
            pending_text: String::new(),
            pending_text_pos: None,
            editing_text_index: None,
            freehand_pts: Vec::new(),
            live_drag_end: None,
            drag_mode: DragMode::None,
            selection_press: None,
            texture: None,
            redaction_patches: HashMap::new(),
            toolbar_drag_offset: Vec2::ZERO,
            locked_toolbar_base: None,
            capture_gen: 0,
            cached_full_ocr: false,
            speculative_ocr_in_flight: false,
            pending_full_ocr_ui: None,
            cached_fast_blocks: Vec::new(),
            ocr_rx: None,
            busy_status: None,
            show_ocr_panel: false,
            side_card_mode: SideCardMode::Ocr,
            qr_count: 0,
            ocr_text_joined: String::new(),
            ocr_copy_action,
            pending_copied_text_exit: None,
            ocr_panel_drag_offset: Vec2::ZERO,
            ocr_panel_rect: None,
            ocr_copied_at: None,
            barcode_summary: None,
            toast: None,
            record_format_choice,
            record_setup: default_record,
            record_setup_mode: false,
            record_setup_menu: RecordSetupMenu::None,
            available_mics: Vec::new(),
            available_cameras: Vec::new(),
            devices_loaded: false,
            save_dir,
            watermark,
            custom_watermark_presets,
            show_watermark_panel: false,
            wm_panel_drag_offset: Vec2::ZERO,
            wm_preview_tex: None,
            wm_preview_hash: 0,
            wm_logo_pick_rx: None,
            beautify: default_beautify,
            show_beautify_panel: false,
            beautify_preview_tex: None,
            beautify_preview_hash: 0,
            export_format,
            jpeg_quality,
            filename_template,
            selected_annotation: None,
            frozen_backdrop,
            frozen_backdrop_tex: None,
            display_backdrops,
            last_display_poll: Instant::now(),
            loupe_snapshot: None,
            loupe_rx: None,
            loupe_rgb_mode: false,
            window_enhanced: false,
        }
    }

    pub fn start_background_loupe_snapshot(
        &mut self,
        platform: &Arc<dyn PlatformBackend>,
        ctx: &egui::Context,
    ) {
        if self.is_standalone_image
            || self.frozen_backdrop.is_some()
            || self.loupe_snapshot.is_some()
            || self.loupe_rx.is_some()
        {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.loupe_rx = Some(rx);
        let plat = platform.clone();
        let disp_id = self.display.id;
        let ctx_c = ctx.clone();
        thread::spawn(move || {
            if let Ok(img) = plat.capture_display(disp_id) {
                let _ = tx.send(img);
                ctx_c.request_repaint();
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_stitched_editor(
        session_seq: u64,
        display: DisplayInfo,
        stitched_image: RgbaImage,
        default_redact: RedactionUiSettings,
        default_watermark: WatermarkSettings,
        custom_watermark_presets: Vec<CustomWatermarkPreset>,
        default_beautify: BeautifySettings,
        default_record: RecordSetupSettings,
        save_dir: std::path::PathBuf,
        export_format: ImageExportFormat,
        jpeg_quality: u8,
        filename_template: String,
        ocr_copy_action: OcrCopyAction,
    ) -> Self {
        let mut s = Self::new_live_selector(
            session_seq,
            display.clone(),
            vec![display],
            Vec::new(),
            CaptureIntent::Standard,
            None,
            HashMap::new(),
            default_redact,
            default_watermark,
            custom_watermark_presets,
            default_beautify,
            default_record,
            save_dir,
            export_format,
            jpeg_quality,
            filename_template,
            ocr_copy_action,
        );
        let full_crop = PhysicalRect::new(0, 0, stitched_image.width, stitched_image.height);
        let mut session = CaptureSession::new(stitched_image);
        session.watermark = s.watermark.clone();
        session.beautify = s.beautify.clone();
        s.session = Some(session);
        s.is_standalone_image = true;
        s.standalone_crop = Some(full_crop);
        s.editor_zoom = 0.0;
        s.editor_pan = Vec2::ZERO;
        s.toast = None;
        s
    }

    /// Captures ONLY the exact selected region (`sel` in viewport-local logical points),
    /// compensating for the actual OS window origin (`win_origin`) so coordinates are 0.0px exact
    /// even across notched MacBook Pro displays and multi-monitor setups.
    pub(super) fn capture_selected_region(
        &mut self,
        platform: &Arc<dyn PlatformBackend>,
        sel: Rect,
        win_origin: Pos2,
    ) -> bool {
        if sel.width() < 4.0 || sel.height() < 4.0 {
            return false;
        }
        let disp_x = (win_origin.x - self.display.logical_x) + sel.left();
        let disp_y = (win_origin.y - self.display.logical_y) + sel.top();
        let captured: Result<RgbaImage, String> = if let Some(backdrop) = &self.frozen_backdrop {
            let sx = if self.display.logical_width > 0.0 {
                backdrop.width as f32 / self.display.logical_width
            } else {
                backdrop.scale().max(1.0)
            };
            let sy = if self.display.logical_height > 0.0 {
                backdrop.height as f32 / self.display.logical_height
            } else {
                backdrop.scale().max(1.0)
            };
            let px = (disp_x * sx)
                .round()
                .clamp(0.0, backdrop.width.saturating_sub(1) as f32) as i32;
            let py = (disp_y * sy)
                .round()
                .clamp(0.0, backdrop.height.saturating_sub(1) as f32) as i32;
            let pw = (sel.width() * sx).round().max(1.0) as u32;
            let ph = (sel.height() * sy).round().max(1.0) as u32;
            Ok(backdrop.crop(PhysicalRect::new(px, py, pw, ph)))
        } else {
            platform
                .capture_region(
                    self.display.id,
                    disp_x,
                    disp_y,
                    sel.width(),
                    sel.height(),
                )
                .map_err(|e| e.to_string())
        };
        match captured {
            Ok(img) => {
                let win_label = self
                    .hovered_target
                    .as_ref()
                    .map(|t| t.label.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "NullShot".into());
                let mut session = CaptureSession::new(img);
                session.watermark = self.watermark.clone();
                session.beautify = self.beautify.clone();
                session.watermark_ctx = WatermarkContext::new(
                    win_label,
                    session.base_image.width,
                    session.base_image.height,
                    session.base_image.scale(),
                );
                self.session = Some(session);
                self.capture_origin_rect = Some(sel);
                self.selection = Some(sel);
                self.texture = None;
                self.wm_preview_tex = None;
                self.wm_preview_hash = 0;
                self.redaction_patches.clear();
                self.capture_gen = self.capture_gen.wrapping_add(1);
                self.cached_full_ocr = false;
                self.speculative_ocr_in_flight = false;
                self.pending_full_ocr_ui = None;
                self.cached_fast_blocks.clear();
                self.ocr_rx = None;
                self.busy_status = None;
                self.show_ocr_panel = false;
                self.ocr_text_joined.clear();
                self.ocr_panel_drag_offset = Vec2::ZERO;
                self.ocr_panel_rect = None;
                self.ocr_copied_at = None;
                true
            }
            Err(e) => {
                self.toast = Some(format!("{}: {e}", t("区域抓图失败", "Region capture failed")));
                false
            }
        }
    }

    /// Central safe canvas area in standalone editor mode (clear of macOS notch/menu bar & bottom dock bars).
    pub(super) fn standalone_stage_rect(viewport_rect: Rect) -> Rect {
        Rect::from_min_max(
            Pos2::new(viewport_rect.left() + 18.0, viewport_rect.top() + 46.0),
            Pos2::new(
                (viewport_rect.right() - 28.0).max(viewport_rect.left() + 120.0),
                (viewport_rect.bottom() - 102.0).max(viewport_rect.top() + 180.0),
            ),
        )
    }

    pub(super) fn standalone_natural_size(&self) -> Vec2 {
        let Some(session) = &self.session else {
            return Vec2::new(100.0, 100.0);
        };
        let scale = session.base_image.scale().max(1.0);
        Vec2::new(
            (session.base_image.width as f32 / scale).max(1.0),
            (session.base_image.height as f32 / scale).max(1.0),
        )
    }

    pub(super) fn standalone_fit_all_zoom(&self, stage: Rect) -> f32 {
        let nat = self.standalone_natural_size();
        let avail_w = (stage.width() - 32.0).max(80.0);
        let avail_h = (stage.height() - 24.0).max(80.0);
        (avail_w / nat.x).min(avail_h / nat.y).clamp(0.12, 1.0)
    }

    pub(super) fn standalone_fit_width_zoom(&self, stage: Rect) -> f32 {
        let nat = self.standalone_natural_size();
        let avail_w = (stage.width() * 0.78).max(120.0);
        (avail_w / nat.x).clamp(0.30, 1.0)
    }

    pub(super) fn clamp_standalone_pan(&mut self, viewport_rect: Rect) {
        let stage = Self::standalone_stage_rect(viewport_rect);
        let disp = self.standalone_natural_size() * self.editor_zoom.max(0.1);
        let pad_x = 24.0;
        let pad_y = 18.0;
        if disp.x <= stage.width() - pad_x * 2.0 {
            self.editor_pan.x = 0.0;
        } else {
            let max_x = (disp.x - stage.width()) * 0.5 + pad_x;
            self.editor_pan.x = self.editor_pan.x.clamp(-max_x, max_x);
        }
        if disp.y <= stage.height() - pad_y * 2.0 {
            self.editor_pan.y = 0.0;
        } else {
            let max_y = (disp.y - stage.height()) * 0.5 + pad_y;
            self.editor_pan.y = self.editor_pan.y.clamp(-max_y, max_y);
        }
    }

    pub(super) fn init_standalone_view_if_needed(&mut self, viewport_rect: Rect) {
        if !self.is_standalone_image || self.session.is_none() {
            return;
        }
        let stage = Self::standalone_stage_rect(viewport_rect);
        if self.editor_zoom <= 0.0 {
            let nat = self.standalone_natural_size();
            let fit_all = self.standalone_fit_all_zoom(stage);
            let fit_w = self.standalone_fit_width_zoom(stage);
            // Tall / scrolling screenshots open at crisp readable width, scrolled cleanly to top!
            if nat.y > stage.height() * 1.12 {
                self.editor_zoom = fit_w.max(fit_all).clamp(0.35, 1.0);
                let disp_h = nat.y * self.editor_zoom;
                self.editor_pan = Vec2::new(
                    0.0,
                    (stage.top() + 14.0 + disp_h * 0.5) - stage.center().y,
                );
            } else {
                self.editor_zoom = fit_all;
                self.editor_pan = Vec2::ZERO;
            }
        }
        self.clamp_standalone_pan(viewport_rect);
        self.sync_standalone_selection(viewport_rect);
    }

    pub(super) fn standalone_set_zoom_at(&mut self, new_zoom: f32, anchor: Pos2, viewport_rect: Rect) {
        let stage = Self::standalone_stage_rect(viewport_rect);
        let old_zoom = self.editor_zoom.max(0.1);
        let clamped = new_zoom.clamp(0.12, 4.0);
        if (clamped - old_zoom).abs() < 0.0005 {
            return;
        }
        let ratio = clamped / old_zoom;
        let rel = anchor - stage.center();
        self.editor_pan = rel - (rel - self.editor_pan) * ratio;
        self.editor_zoom = clamped;
        self.clamp_standalone_pan(viewport_rect);
        self.sync_standalone_selection(viewport_rect);
    }

    pub(super) fn sync_standalone_selection(&mut self, viewport_rect: Rect) {
        if !self.is_standalone_image {
            return;
        }
        let Some(img_rect) = self.active_image_rect(viewport_rect) else {
            return;
        };
        let Some(session) = &self.session else {
            return;
        };
        let crop = self
            .standalone_crop
            .unwrap_or_else(|| PhysicalRect::new(0, 0, session.base_image.width, session.base_image.height))
            .clamp_to(session.base_image.width, session.base_image.height);
        self.standalone_crop = Some(crop);
        let p0 = self.img_to_ui(crop.x as f32, crop.y as f32, img_rect);
        let p1 = self.img_to_ui(crop.right() as f32, crop.bottom() as f32, img_rect);
        self.selection = Some(Rect::from_two_pos(p0, p1));
    }

    /// On-screen UI rect of the full locked `session.base_image` (used for 1:1 coordinate mapping).
    pub(super) fn active_image_rect(&self, viewport_rect: Rect) -> Option<Rect> {
        let _session = self.session.as_ref()?;
        if !self.is_standalone_image {
            return self.capture_origin_rect.or(self.selection);
        }
        let stage = Self::standalone_stage_rect(viewport_rect);
        let zoom = if self.editor_zoom > 0.0 {
            self.editor_zoom
        } else {
            self.standalone_fit_all_zoom(stage)
        };
        let disp = self.standalone_natural_size() * zoom;
        Some(Rect::from_center_size(stage.center() + self.editor_pan, disp))
    }

    pub(super) fn current_crop_physical(&self, img_rect: Rect) -> PhysicalRect {
        let Some(session) = &self.session else {
            return PhysicalRect::default();
        };
        if self.is_standalone_image {
            if let Some(crop) = self.standalone_crop {
                return crop.clamp_to(session.base_image.width, session.base_image.height);
            }
        }
        let Some(sel) = self.selection else {
            return PhysicalRect::new(0, 0, session.base_image.width, session.base_image.height);
        };
        let (x0, y0) = self.ui_to_img(sel.min, img_rect);
        let (x1, y1) = self.ui_to_img(sel.max, img_rect);
        let rx = x0.min(x1).round() as i32;
        let ry = y0.min(y1).round() as i32;
        let rw = (x1 - x0).abs().round().max(1.0) as u32;
        let rh = (y1 - y0).abs().round().max(1.0) as u32;
        PhysicalRect::new(rx, ry, rw, rh)
            .clamp_to(session.base_image.width, session.base_image.height)
    }

    pub(super) fn ui_to_img(&self, pos: Pos2, img_rect: Rect) -> (f32, f32) {
        let Some(session) = &self.session else {
            return (0.0, 0.0);
        };
        let u = ((pos.x - img_rect.left()) / img_rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - img_rect.top()) / img_rect.height().max(1.0)).clamp(0.0, 1.0);
        (
            u * session.base_image.width as f32,
            v * session.base_image.height as f32,
        )
    }

    pub(super) fn img_to_ui(&self, x: f32, y: f32, img_rect: Rect) -> Pos2 {
        let Some(session) = &self.session else {
            return img_rect.min;
        };
        let u = x / session.base_image.width.max(1) as f32;
        let v = y / session.base_image.height.max(1) as f32;
        Pos2::new(
            img_rect.left() + u * img_rect.width(),
            img_rect.top() + v * img_rect.height(),
        )
    }

    pub(super) fn update_hover_snap(
        &mut self,
        platform: &Arc<dyn PlatformBackend>,
        vp_ctx: &egui::Context,
        pos: Pos2,
        win_origin: Pos2,
        viewport_rect: Rect,
    ) {
        let global_x = win_origin.x + pos.x;
        let global_y = win_origin.y + pos.y;

        // 1. Collect all OS windows under cursor (topmost first, including popovers/dropdowns/menus!)
        let matching_wins: Vec<&WindowInfo> = self
            .windows
            .iter()
            .filter(|w| {
                global_x >= w.logical_x
                    && global_x <= w.logical_x + w.logical_width
                    && global_y >= w.logical_y
                    && global_y <= w.logical_y + w.logical_height
            })
            .collect();
        let top_win = matching_wins.first().copied();
        let top_win_id = top_win.map(|w| w.id);

        // 2. Non-blocking PID-targeted structural container probe via Accessibility API:
        //    Only semantic major layout containers (web viewport, sidebar, scroll pane, panel, popup)
        //    are returned by native AX — zero noisy icons/text/buttons, ZERO extra keys required!
        if top_win_id != self.last_snap_win_id {
            self.last_snap_win_id = top_win_id;
            self.cached_ax_rects.clear();
            self.last_ax_pos = None;
            self.cached_visual_win_id = None;
            self.cached_visual_panes.clear();
        }

        if let Some(rx) = &self.ax_rx {
            if let Ok(raw_rects) = rx.try_recv() {
                self.ax_in_flight = false;
                self.ax_rx = None;
                self.cached_ax_rects = raw_rects
                    .into_iter()
                    .map(|(x, y, w, h)| {
                        Rect::from_min_size(
                            Pos2::new(x - win_origin.x, y - win_origin.y),
                            Vec2::new(w, h),
                        )
                        .intersect(viewport_rect)
                    })
                    .filter(|r| r.width() >= 150.0 && r.height() >= 80.0)
                    .collect();
            }
        }

        // Probe smoothly when pointer settles or crosses into a different structural zone
        // (avoids flashing random panels mid-sweep, while snapping effortlessly on hover!)
        let cursor_left_current = self
            .hovered_target
            .as_ref()
            .is_none_or(|t| !t.rect.contains(pos));
        let moved_enough = self
            .last_ax_pos
            .is_none_or(|p| p.distance(pos) > if cursor_left_current { 8.0 } else { 28.0 });
        if moved_enough
            && !self.ax_in_flight
            && self.last_ax_probe.elapsed() >= Duration::from_millis(85)
        {
            self.last_ax_probe = Instant::now();
            self.last_ax_pos = Some(pos);
            if let Some(tw) = top_win {
                // Skip AX probing for popups/menus (layer > 0) — snap the whole popup directly!
                if tw.owner_pid > 0 && tw.layer == 0 {
                    self.ax_in_flight = true;
                    let (tx, rx) = mpsc::channel();
                    self.ax_rx = Some(rx);
                    let plat = platform.clone();
                    let ctx_c = vp_ctx.clone();
                    let pid = tw.owner_pid;
                    thread::spawn(move || {
                        let rects = plat.element_hierarchy_at(pid, global_x, global_y);
                        let _ = tx.send(rects);
                        ctx_c.request_repaint();
                    });
                } else {
                    self.cached_ax_rects.clear();
                }
            } else {
                self.cached_ax_rects.clear();
            }
        }

        // 3. Effortless auto-snap stack (ZERO extra operations needed):
        //    - Over popup / dropdown / menu (layer > 0) -> snaps exact Popup/Menu directly
        //    - Near window titlebar (top 38px) or outer edge (16px) -> snaps Whole Window cleanly
        //    - Inside window body over a major structural pane (sidebar / webpage / editor / card)
        //      -> automatically locks onto that clean structural pane, with Whole Window right behind it
        //    - Over desktop -> Full Screen
        let mut candidates: Vec<SnapTarget> = Vec::new();
        let mut push_unique = |rect: Rect, label: String, tol: f32| -> bool {
            if rect.width() < 24.0 || rect.height() < 24.0 {
                return false;
            }
            let dup = candidates.iter().any(|c| {
                (c.rect.min.x - rect.min.x).abs() <= tol
                    && (c.rect.min.y - rect.min.y).abs() <= tol
                    && (c.rect.max.x - rect.max.x).abs() <= tol
                    && (c.rect.max.y - rect.max.y).abs() <= tol
            });
            if !dup {
                candidates.push(SnapTarget { rect, label });
                true
            } else {
                false
            }
        };

        if let Some(tw) = top_win {
            let tw_rect = Rect::from_min_size(
                Pos2::new(tw.logical_x - win_origin.x, tw.logical_y - win_origin.y),
                Vec2::new(tw.logical_width, tw.logical_height),
            )
            .intersect(viewport_rect);
            let tw_name = if !tw.app_name.is_empty() {
                tw.app_name.clone()
            } else {
                tw.title.clone()
            };
            let tw_area = (tw_rect.width() * tw_rect.height()).max(1.0);
            let win_lbl = if tw.layer > 0 && !tw_name.is_empty() {
                format!("{tw_name} · {}", t("弹窗/菜单", "Popup"))
            } else {
                tw_name.clone()
            };

            // Pointing at titlebar or window outer rim naturally selects the Whole Window
            let on_window_chrome = tw.layer > 0
                || (pos.y - tw_rect.top()) <= 38.0
                || (pos.x - tw_rect.left()) <= 16.0
                || (tw_rect.right() - pos.x) <= 16.0
                || (tw_rect.bottom() - pos.y) <= 16.0;

            // Compute visual UI split-panes ONCE per hovered window once a backdrop/loupe snapshot is available
            // (works in Standard Capture AND Scroll Capture / Record once background loupe_snapshot arrives!)
            if tw.layer == 0 && self.cached_visual_win_id != Some(tw.id) {
                if let Some(img) = self.frozen_backdrop.as_ref().or(self.loupe_snapshot.as_ref()) {
                    self.cached_visual_win_id = Some(tw.id);
                    self.cached_visual_panes = detect_visual_panes_in_window(
                        img,
                        &self.display,
                        win_origin,
                        tw_rect,
                    );
                }
            }

            // 1) Prefer edge-to-edge visual split panes (pixel-exact for WeChat, 企业微信, QQ, Slack, VS Code, etc.)
            let mut visual_hits: Vec<Rect> = if tw.layer == 0 {
                self.cached_visual_panes
                    .iter()
                    .map(|r| r.intersect(tw_rect))
                    .filter(|r| {
                        let area = r.width() * r.height();
                        r.width() >= 150.0
                            && r.height() >= 90.0
                            && area >= 18_000.0
                            && area >= tw_area * 0.06
                            && area < tw_area * 0.92
                            && r.contains(pos)
                    })
                    .collect()
            } else {
                Vec::new()
            };

            // 2) Only fall back to Accessibility containers when no visual pane matched (e.g. borderless native views),
            //    and pick the LARGEST clean structural container (< 88% window) so partial sub-items never shrink the box!
            let mut ax_hits: Vec<Rect> = if tw.layer == 0 && visual_hits.is_empty() {
                self.cached_ax_rects
                    .iter()
                    .map(|r| r.intersect(tw_rect))
                    .filter(|r| {
                        let area = r.width() * r.height();
                        r.width() >= 180.0
                            && r.height() >= 120.0
                            && area >= 28_000.0
                            && area >= tw_area * 0.12
                            && area < tw_area * 0.88
                            && r.contains(pos)
                    })
                    .collect()
            } else {
                Vec::new()
            };

            visual_hits.sort_by(|a, b| {
                (a.width() * a.height())
                    .partial_cmp(&(b.width() * b.height()))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            ax_hits.sort_by(|a, b| {
                (b.width() * b.height())
                    .partial_cmp(&(a.width() * a.height()))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });

            let best_pane_opt = visual_hits.first().copied().or_else(|| ax_hits.first().copied());

            if on_window_chrome || best_pane_opt.is_none() {
                push_unique(tw_rect, win_lbl, 16.0);
            } else if let Some(best_pane) = best_pane_opt {
                let lbl = if tw_name.is_empty() {
                    t("区域", "Panel").to_string()
                } else {
                    format!("{tw_name} · {}", t("区域", "Panel"))
                };
                push_unique(best_pane, lbl, 20.0);
                push_unique(tw_rect, win_lbl, 16.0);
            }
        }

        // Underlying OS windows beneath the cursor
        for w in matching_wins.into_iter().skip(1) {
            let r = Rect::from_min_size(
                Pos2::new(w.logical_x - win_origin.x, w.logical_y - win_origin.y),
                Vec2::new(w.logical_width, w.logical_height),
            )
            .intersect(viewport_rect);
            let lbl = if !w.app_name.is_empty() {
                w.app_name.clone()
            } else {
                w.title.clone()
            };
            push_unique(r, lbl, 16.0);
        }

        // Outermost fallback: full active screen (works seamlessly on empty desktop too!)
        push_unique(viewport_rect, t("全屏", "Full Screen").to_string(), 16.0);

        self.hovered_target = candidates.into_iter().next();
    }

    /// Formats OCR blocks (filtered to active crop if resized) into clean top-to-bottom text.
    pub(super) fn format_ocr_text_for_crop(&self, viewport_rect: Rect) -> (String, usize) {
        let Some(session) = &self.session else {
            return (String::new(), 0);
        };
        let crop = self
            .active_image_rect(viewport_rect)
            .map(|r| self.current_crop_physical(r));

        let mut lines: Vec<&OcrTextBlock> = session
            .ocr_blocks
            .iter()
            .filter(|b| {
                if let Some(c) = crop {
                    let cx = b.rect.x + (b.rect.width as i32) / 2;
                    let cy = b.rect.y + (b.rect.height as i32) / 2;
                    cx >= c.x && cx <= c.right() && cy >= c.y && cy <= c.bottom()
                } else {
                    true
                }
            })
            .collect();
        lines.sort_by_key(|b| (b.rect.y / 12, b.rect.x));
        let count = lines.len();
        let joined = lines
            .into_iter()
            .map(|b| b.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        (joined, count)
    }

    /// Quietly runs Apple Vision OCR on the Neural Engine right after selection finishes,
    /// while the user moves their mouse toward the toolbar -> 0 ms instant OCR & Auto-Redact!
    pub(super) fn start_speculative_ocr(
        &mut self,
        platform: &Arc<dyn PlatformBackend>,
        vp_ctx: &egui::Context,
    ) {
        let Some(session) = &self.session else {
            return;
        };
        let px_count = (session.base_image.width as u64) * (session.base_image.height as u64);
        if self.cached_full_ocr || self.ocr_rx.is_some() || px_count == 0 || px_count > 6_000_000 {
            return;
        }
        let img = session.base_image.clone();
        let platform_c = platform.clone();
        let ctx_c = vp_ctx.clone();
        let capture_gen = self.capture_gen;
        let (tx, rx) = mpsc::channel();
        self.ocr_rx = Some(rx);
        self.speculative_ocr_in_flight = true;

        thread::spawn(move || {
            let blocks = platform_c.recognize_text(&img).unwrap_or_default();
            let _ = tx.send(AsyncOcrResult::FullOcr {
                capture_gen,
                blocks,
                speculative: true,
                auto_copy: false,
            });
            ctx_c.request_repaint();
        });
    }

    pub(super) fn trigger_async_full_ocr(
        &mut self,
        platform: &Arc<dyn PlatformBackend>,
        vp_ctx: &egui::Context,
        viewport_rect: Rect,
        auto_copy: bool,
    ) {
        if self.session.is_none() {
            return;
        }
        // 0 ms instant cache hit (including speculative pre-scan that finished while moving mouse!)
        if self.cached_full_ocr {
            let (joined, count) = self.format_ocr_text_for_crop(viewport_rect);
            self.side_card_mode = SideCardMode::Ocr;
            self.ocr_text_joined = joined;
            self.show_ocr_panel = true;
            if auto_copy && !self.ocr_text_joined.is_empty() {
                let _ = platform.copy_text_to_clipboard(&self.ocr_text_joined);
                let msg = match current_lang() {
                    Lang::Zh => format!("OCR 已提取 {count} 行并复制到剪贴板"),
                    Lang::En => format!("Extracted {count} lines & copied to clipboard"),
                };
                match self.ocr_copy_action {
                    OcrCopyAction::ExitCapture => {
                        self.show_ocr_panel = false;
                        self.pending_copied_text_exit = Some(msg);
                    }
                    OcrCopyAction::CloseOcrPanel => {
                        self.show_ocr_panel = false;
                        self.toast = Some(msg);
                    }
                    OcrCopyAction::KeepOpen => {
                        self.toast = Some(msg);
                    }
                }
            } else if self.ocr_text_joined.is_empty() {
                self.toast = Some(t("选区内未识别到文字", "No text detected in selection").into());
            } else {
                self.toast = Some(match current_lang() {
                    Lang::Zh => format!("OCR 已提取 {count} 行文字"),
                    Lang::En => format!("Extracted {count} lines of text"),
                });
            }
            return;
        }
        // If speculative OCR is already running on ANE, attach to it instead of launching a 2nd job!
        if self.speculative_ocr_in_flight && self.ocr_rx.is_some() {
            self.pending_full_ocr_ui = Some(auto_copy);
            self.busy_status = Some(t("正在离线提取文字…", "Extracting text offline…").into());
            self.toast = None;
            return;
        }
        if self.ocr_rx.is_some() {
            return;
        }
        let Some(session) = &self.session else {
            return;
        };
        let img = session.base_image.clone();
        let platform_c = platform.clone();
        let ctx_c = vp_ctx.clone();
        let capture_gen = self.capture_gen;
        let (tx, rx) = mpsc::channel();
        self.ocr_rx = Some(rx);
        self.busy_status = Some(t("正在离线提取文字…", "Extracting text offline…").into());
        self.toast = None;

        thread::spawn(move || {
            let blocks = platform_c.recognize_text(&img).unwrap_or_default();
            let _ = tx.send(AsyncOcrResult::FullOcr {
                capture_gen,
                blocks,
                speculative: false,
                auto_copy,
            });
            ctx_c.request_repaint();
        });
    }

    pub(super) fn trigger_async_auto_redact(
        &mut self,
        platform: &Arc<dyn PlatformBackend>,
        vp_ctx: &egui::Context,
    ) {
        let Some(session) = &self.session else {
            return;
        };
        let pad = self.redact_settings.safe_padding_px;
        let rules = self.redact_settings.rules.clone();
        let detect_chat = self.redact_settings.auto_redact_chat_identity;
        let need_full_ocr = detect_chat || rules.needs_unicode_ocr();

        if self.cached_full_ocr && !session.ocr_blocks.is_empty() {
            let mut hits = detect_sensitive_blocks_with_rules(&session.ocr_blocks, pad, &rules);
            if detect_chat {
                hits.extend(detect_chat_avatars_and_nicknames(
                    &session.base_image,
                    &session.ocr_blocks,
                    pad,
                ));
            }
            self.apply_sensitive_hits(hits, 0);
            return;
        }
        if !need_full_ocr && !self.cached_fast_blocks.is_empty() {
            let hits = detect_sensitive_blocks_with_rules(&self.cached_fast_blocks, pad, &rules);
            self.apply_sensitive_hits(hits, 0);
            return;
        }
        if self.ocr_rx.is_some() && !self.speculative_ocr_in_flight {
            return;
        }

        let img = session.base_image.clone();
        let platform_c = platform.clone();
        let ctx_c = vp_ctx.clone();
        let capture_gen = self.capture_gen;
        let (tx, rx) = mpsc::channel();
        self.ocr_rx = Some(rx);
        self.speculative_ocr_in_flight = false;
        self.busy_status = Some(t("正在智能扫描头像、昵称与敏感信息…", "Scanning avatars, nicknames & sensitive data…").into());
        self.toast = None;

        thread::spawn(move || {
            let t0 = Instant::now();
            let blocks = if need_full_ocr {
                platform_c.recognize_text(&img).unwrap_or_default()
            } else {
                platform_c.recognize_text_fast(&img).unwrap_or_default()
            };
            let mut hits = detect_sensitive_blocks_with_rules(&blocks, pad, &rules);
            if detect_chat {
                hits.extend(detect_chat_avatars_and_nicknames(&img, &blocks, pad));
            }
            let elapsed_ms = t0.elapsed().as_millis();
            let _ = tx.send(AsyncOcrResult::AutoRedact {
                capture_gen,
                blocks,
                full_ocr: need_full_ocr,
                hits,
                elapsed_ms,
            });
            ctx_c.request_repaint();
        });
    }

    pub(super) fn apply_sensitive_hits(&mut self, hits: Vec<SensitiveMatch>, _elapsed_ms: u128) {
        let Some(session) = &mut self.session else {
            return;
        };
        if hits.is_empty() {
            self.toast = Some(t("未检测到头像、昵称或敏感信息", "No avatars, nicknames, or sensitive data detected").into());
            return;
        }
        // Deduplicate heavily overlapping hits (e.g., a phone-number nickname matching both Phone & Nickname)
        let mut deduped: Vec<SensitiveMatch> = Vec::with_capacity(hits.len());
        for hit in hits {
            let dup = deduped.iter().any(|e| {
                let inter = e.rect.intersect(hit.rect);
                let inter_a = inter.width as u64 * inter.height as u64;
                let min_a = (e.rect.width as u64 * e.rect.height as u64)
                    .min(hit.rect.width as u64 * hit.rect.height as u64)
                    .max(1);
                inter_a * 100 >= min_a * 72
            });
            if !dup {
                deduped.push(hit);
            }
        }
        let count = deduped.len();
        let mut by_cat: BTreeMap<&'static str, usize> = BTreeMap::new();
        let is_zh = current_lang() == Lang::Zh;
        for hit in deduped {
            let cat_lbl = if is_zh {
                hit.category.label_zh()
            } else {
                hit.category.label()
            };
            *by_cat.entry(cat_lbl).or_insert(0) += 1;
            let jitter = match hit.category {
                SensitiveCategory::ChatAvatar => 0,
                SensitiveCategory::ChatNickname => self.redact_settings.length_jitter_px.min(16),
                _ => self.redact_settings.length_jitter_px,
            };
            let opts = RedactionOptions {
                mode: self.redact_settings.mode,
                block_size: self.redact_settings.block_size,
                fill_color: self.redact_settings.solid_color,
                safe_padding_px: 0,
                max_length_jitter_px: jitter,
            };
            let final_rect = if hit.category == SensitiveCategory::ChatAvatar {
                hit.rect
            } else {
                expand_over_clipped_ink_pixels(&session.base_image, hit.rect)
            };
            session.push_annotation(Annotation::Redaction(RedactionRegion::new(
                final_rect,
                opts,
            )));
        }
        let breakdown = by_cat
            .into_iter()
            .map(|(k, v)| format!("{v} {k}"))
            .collect::<Vec<_>>()
            .join(" · ");
        self.toast = Some(match current_lang() {
            Lang::Zh => format!("已智能打码 {count} 处（{breakdown}，⌘Z 可撤销）"),
            Lang::En => format!("Redacted {count} items ({breakdown}, ⌘Z to undo)"),
        });
    }

    pub(super) fn poll_async_ocr(
        &mut self,
        platform: &Arc<dyn PlatformBackend>,
        vp_ctx: &egui::Context,
        viewport_rect: Rect,
    ) {
        let Some(rx) = &self.ocr_rx else {
            return;
        };
        match rx.try_recv() {
            Ok(AsyncOcrResult::AutoRedact {
                capture_gen,
                blocks,
                full_ocr,
                hits,
                elapsed_ms,
            }) => {
                self.ocr_rx = None;
                self.speculative_ocr_in_flight = false;
                self.busy_status = None;
                if capture_gen == self.capture_gen {
                    if full_ocr {
                        self.cached_full_ocr = true;
                        if let Some(session) = &mut self.session {
                            session.ocr_blocks = blocks;
                        }
                    } else {
                        self.cached_fast_blocks = blocks;
                    }
                    self.apply_sensitive_hits(hits, elapsed_ms);
                }
            }
            Ok(AsyncOcrResult::FullOcr {
                capture_gen,
                blocks,
                speculative,
                auto_copy,
            }) => {
                self.ocr_rx = None;
                self.speculative_ocr_in_flight = false;
                self.busy_status = None;
                if capture_gen != self.capture_gen {
                    return;
                }
                self.cached_full_ocr = true;
                if let Some(session) = &mut self.session {
                    session.ocr_blocks = blocks;
                }
                let pending_ui = self.pending_full_ocr_ui.take();
                let should_show = !speculative || pending_ui.is_some();
                if should_show {
                    let do_copy = auto_copy || pending_ui == Some(true);
                    let (joined, count) = self.format_ocr_text_for_crop(viewport_rect);
                    self.side_card_mode = SideCardMode::Ocr;
                    self.ocr_text_joined = joined;
                    self.show_ocr_panel = true;
                    if do_copy && !self.ocr_text_joined.is_empty() {
                        let _ = platform.copy_text_to_clipboard(&self.ocr_text_joined);
                        let msg = match current_lang() {
                            Lang::Zh => format!("OCR 已提取 {count} 行并复制到剪贴板"),
                            Lang::En => format!("Extracted {count} lines & copied to clipboard"),
                        };
                        match self.ocr_copy_action {
                            OcrCopyAction::ExitCapture => {
                                self.show_ocr_panel = false;
                                self.pending_copied_text_exit = Some(msg);
                            }
                            OcrCopyAction::CloseOcrPanel => {
                                self.show_ocr_panel = false;
                                self.toast = Some(msg);
                            }
                            OcrCopyAction::KeepOpen => {
                                self.toast = Some(msg);
                            }
                        }
                    } else if self.ocr_text_joined.is_empty() {
                        self.toast = Some(t("选区内未识别到文字", "No text detected in selection").into());
                    } else {
                        self.toast = Some(match current_lang() {
                            Lang::Zh => format!("OCR 已提取 {count} 行文字"),
                            Lang::En => format!("Extracted {count} lines of text"),
                        });
                    }
                }
            }
            Err(mpsc::TryRecvError::Empty) => {
                vp_ctx.request_repaint_after(Duration::from_millis(40));
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.ocr_rx = None;
                self.speculative_ocr_in_flight = false;
                self.busy_status = None;
            }
        }
    }

    pub(super) fn is_redaction_tool(tool: ToolKind) -> bool {
        matches!(
            tool,
            ToolKind::FakeMosaic
                | ToolKind::SmartErase
                | ToolKind::SolidRedact
                | ToolKind::FrostedNoise
                | ToolKind::SemanticMask
        )
    }

    pub(super) fn current_redaction_options(&self) -> RedactionOptions {
        let mode = match self.active_tool {
            ToolKind::FakeMosaic => RedactionMode::FakeMosaic,
            ToolKind::SmartErase => RedactionMode::SmartErase,
            ToolKind::SolidRedact => RedactionMode::SolidBlock,
            ToolKind::FrostedNoise => RedactionMode::FrostedNoise,
            ToolKind::SemanticMask => RedactionMode::SemanticMask,
            _ => self.redact_settings.mode,
        };
        RedactionOptions {
            mode,
            block_size: self.redact_settings.block_size,
            fill_color: self.redact_settings.solid_color,
            safe_padding_px: self.redact_settings.safe_padding_px,
            max_length_jitter_px: self.redact_settings.length_jitter_px,
        }
    }

    pub(super) fn local_ocr_guard(
        &self,
        platform: &Arc<dyn PlatformBackend>,
        phys_rect: PhysicalRect,
    ) -> PhysicalRect {
        let Some(session) = &self.session else {
            return phys_rect;
        };
        let ocr_snapped = if !session.ocr_blocks.is_empty() {
            expand_with_ocr_guard(phys_rect, &session.ocr_blocks, 0)
        } else if !self.cached_fast_blocks.is_empty() {
            expand_with_ocr_guard(phys_rect, &self.cached_fast_blocks, 0)
        } else {
            let roi = phys_rect
                .expanded(28)
                .clamp_to(session.base_image.width, session.base_image.height);
            let sub = session.base_image.crop(roi);
            // Use full bilingual OCR (zh-Hans + en-US) so Chinese text strokes never get skipped!
            if let Ok(mut local_blocks) = platform.recognize_text(&sub) {
                for b in &mut local_blocks {
                    b.rect.x += roi.x;
                    b.rect.y += roi.y;
                }
                expand_with_ocr_guard(phys_rect, &local_blocks, 0)
            } else {
                phys_rect
            }
        };
        // Always finish with pixel-level ink edge guard so ZERO descenders/stroke bottoms/tops can ever peek out!
        expand_over_clipped_ink_pixels(&session.base_image, ocr_snapped)
    }

    pub(super) fn collect_live_redactions(&self) -> Vec<LiveRedactionZone> {
        let Some(session) = &self.session else {
            return Vec::new();
        };
        let mut zones = Vec::new();
        for ann in &session.annotations {
            if let Annotation::Redaction(reg) = ann {
                let rel = reg
                    .rect
                    .expanded(reg.options.safe_padding_px)
                    .clamp_to(session.base_image.width, session.base_image.height);
                if !rel.is_empty() {
                    zones.push(LiveRedactionZone {
                        rect: rel,
                        rgba: reg.options.fill_color,
                        fake_mosaic: matches!(
                            reg.options.mode,
                            RedactionMode::FakeMosaic | RedactionMode::FrostedNoise
                        ),
                    });
                }
            }
        }
        zones
    }
}

#[inline]
fn rgb_at(img: &RgbaImage, x: i32, y: i32) -> [i32; 3] {
    let cx = x.clamp(0, img.width.saturating_sub(1) as i32) as usize;
    let cy = y.clamp(0, img.height.saturating_sub(1) as i32) as usize;
    let idx = (cy * img.width as usize + cx) * 4;
    if idx + 2 < img.pixels.len() {
        [
            img.pixels[idx] as i32,
            img.pixels[idx + 1] as i32,
            img.pixels[idx + 2] as i32,
        ]
    } else {
        [0, 0, 0]
    }
}

#[inline]
fn rgb_dist(a: [i32; 3], b: [i32; 3]) -> i32 {
    (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs()
}

/// Saturation / chroma proxy (max channel - min channel): UI pane surfaces & dividers are neutral (low chroma),
/// whereas selected list rows (WeChat green #07C160, Finder/WeCom blue #007AFF) have high chroma!
#[inline]
fn rgb_chroma(c: [i32; 3]) -> i32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

/// Picks the most representative of 3 evenly-spaced RGB samples (median-of-3 in O(1)).
#[inline]
fn rep_rgb(a: [i32; 3], b: [i32; 3], c: [i32; 3]) -> [i32; 3] {
    let dab = rgb_dist(a, b);
    let dbc = rgb_dist(b, c);
    let dac = rgb_dist(a, c);
    if dab <= dbc && dab <= dac {
        a
    } else if dbc <= dac {
        b
    } else {
        c
    }
}

fn cluster_splits(raw: &[i32], gap: i32) -> Vec<i32> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let start = raw[i];
        let mut end = start;
        i += 1;
        while i < raw.len() && raw[i] - end <= gap {
            end = raw[i];
            i += 1;
        }
        out.push((start + end) / 2);
    }
    out
}

/// Finds edge-to-edge vertical UI panel dividers (1-2px hairlines OR clean flat background color steps)
/// spanning >= 84% of `region` height AND anchored at both top and bottom ends (never triggers on chat bubbles!).
fn find_vertical_splits(img: &RgbaImage, region: PhysicalRect, scale: f32) -> Vec<i32> {
    let margin_x = (42.0 * scale).round() as i32;
    let margin_y = (14.0 * scale).round() as i32;
    if region.width as i32 <= margin_x * 2 + 12 || region.height as i32 <= margin_y * 2 + 32 {
        return Vec::new();
    }
    let y0 = region.y + margin_y;
    let y1 = region.bottom() - margin_y;
    let span_y = (y1 - y0).max(1);
    let samples = 56usize;
    let ys: Vec<i32> = (0..samples)
        .map(|k| y0 + (span_y * k as i32) / (samples as i32 - 1))
        .collect();

    let d_near = (2.0 * scale).round().max(2.0) as i32;
    let d_step = (4.0 * scale).round().max(3.0) as i32;
    let d_flat = (8.0 * scale).round().max(6.0) as i32;
    let mut raw = Vec::new();

    for x in (region.x + margin_x)..=(region.right() - margin_x) {
        let ref_c = rep_rgb(
            rgb_at(img, x, ys[samples / 4]),
            rgb_at(img, x, ys[samples / 2]),
            rgb_at(img, x, ys[(samples * 3) / 4]),
        );
        let mut hairline_hits = 0usize;
        let mut step_hits = 0usize;
        let mut top_hits = 0usize;
        let mut bot_hits = 0usize;
        let ref_neutral = rgb_chroma(ref_c) <= 32;
        for (idx, &y) in ys.iter().enumerate() {
            let c = rgb_at(img, x, y);
            let cl = rgb_at(img, x - d_near, y);
            let cr = rgb_at(img, x + d_near, y);
            let is_hair = ref_neutral
                && rgb_dist(c, ref_c) <= 20
                && rgb_dist(c, cl) >= 9
                && rgb_dist(c, cr) >= 9;
            if is_hair {
                hairline_hits += 1;
            }
            let sl = rgb_at(img, x - d_step, y);
            let sr = rgb_at(img, x + d_step, y);
            let is_step = rgb_chroma(sl) <= 32
                && rgb_chroma(sr) <= 32
                && rgb_dist(sl, sr) >= 15
                && rgb_dist(sl, rgb_at(img, x - d_flat, y)) <= 12
                && rgb_dist(sr, rgb_at(img, x + d_flat, y)) <= 12;
            if is_step {
                step_hits += 1;
            }
            if is_hair || is_step {
                if idx < 6 {
                    top_hits += 1;
                }
                if idx >= samples - 6 {
                    bot_hits += 1;
                }
            }
        }
        // Must span almost the entire edge-to-edge height AND anchor cleanly at both top & bottom ends
        if top_hits >= 3
            && bot_hits >= 3
            && (hairline_hits * 100 >= samples * 84 || step_hits * 100 >= samples * 84)
        {
            raw.push(x);
        }
    }
    cluster_splits(&raw, (6.0 * scale).round().max(4.0) as i32)
}

/// Finds edge-to-edge horizontal UI panel dividers (1-2px hairlines OR clean flat background color steps)
/// spanning >= 86% of `region` width AND anchored at both left and right ends (eliminates wide chat bubbles!).
fn find_horizontal_splits(img: &RgbaImage, region: PhysicalRect, scale: f32) -> Vec<i32> {
    let margin_y = (32.0 * scale).round() as i32;
    let margin_x = (10.0 * scale).round() as i32;
    if region.height as i32 <= margin_y * 2 + 12 || region.width as i32 <= margin_x * 2 + 32 {
        return Vec::new();
    }
    let x0 = region.x + margin_x;
    let x1 = region.right() - margin_x;
    let span_x = (x1 - x0).max(1);
    let samples = 56usize;
    let xs: Vec<i32> = (0..samples)
        .map(|k| x0 + (span_x * k as i32) / (samples as i32 - 1))
        .collect();

    let d_near = (2.0 * scale).round().max(2.0) as i32;
    let d_step = (4.0 * scale).round().max(3.0) as i32;
    let d_flat = (8.0 * scale).round().max(6.0) as i32;
    let mut raw = Vec::new();

    for y in (region.y + margin_y)..=(region.bottom() - margin_y) {
        let ref_c = rep_rgb(
            rgb_at(img, xs[samples / 4], y),
            rgb_at(img, xs[samples / 2], y),
            rgb_at(img, xs[(samples * 3) / 4], y),
        );
        let mut hairline_hits = 0usize;
        let mut step_hits = 0usize;
        let mut left_hits = 0usize;
        let mut right_hits = 0usize;
        let ref_neutral = rgb_chroma(ref_c) <= 32;
        for (idx, &x) in xs.iter().enumerate() {
            let c = rgb_at(img, x, y);
            let cu = rgb_at(img, x, y - d_near);
            let cd = rgb_at(img, x, y + d_near);
            let is_hair = ref_neutral
                && rgb_dist(c, ref_c) <= 20
                && rgb_dist(c, cu) >= 9
                && rgb_dist(c, cd) >= 9;
            if is_hair {
                hairline_hits += 1;
            }
            let su = rgb_at(img, x, y - d_step);
            let sd = rgb_at(img, x, y + d_step);
            let is_step = rgb_chroma(su) <= 32
                && rgb_chroma(sd) <= 32
                && rgb_dist(su, sd) >= 15
                && rgb_dist(su, rgb_at(img, x, y - d_flat)) <= 12
                && rgb_dist(sd, rgb_at(img, x, y + d_flat)) <= 12;
            if is_step {
                step_hits += 1;
            }
            if is_hair || is_step {
                if idx < 6 {
                    left_hits += 1;
                }
                if idx >= samples - 6 {
                    right_hits += 1;
                }
            }
        }
        // Must span edge-to-edge width AND anchor at both left & right edges (bubbles always have avatar/side margins!)
        if left_hits >= 3
            && right_hits >= 3
            && (hairline_hits * 100 >= samples * 86 || step_hits * 100 >= samples * 86)
        {
            raw.push(y);
        }
    }
    cluster_splits(&raw, (6.0 * scale).round().max(4.0) as i32)
}

fn split_rect_vertical(r: PhysicalRect, xs: &[i32]) -> Vec<PhysicalRect> {
    let mut edges = Vec::with_capacity(xs.len() + 2);
    edges.push(r.x);
    edges.extend_from_slice(xs);
    edges.push(r.right());
    edges
        .windows(2)
        .filter_map(|w| {
            let width = w[1] - w[0];
            if width > 8 {
                Some(PhysicalRect::new(w[0], r.y, width as u32, r.height))
            } else {
                None
            }
        })
        .collect()
}

fn split_rect_horizontal(r: PhysicalRect, ys: &[i32]) -> Vec<PhysicalRect> {
    let mut edges = Vec::with_capacity(ys.len() + 2);
    edges.push(r.y);
    edges.extend_from_slice(ys);
    edges.push(r.bottom());
    edges
        .windows(2)
        .filter_map(|w| {
            let height = w[1] - w[0];
            if height > 8 {
                Some(PhysicalRect::new(r.x, w[0], r.width, height as u32))
            } else {
                None
            }
        })
        .collect()
}

/// Detects major UI sub-panes inside `win_rect_logical` directly from the frozen screen pixels
/// (e.g., WeChat chat history pane, chat list, input box, 企业微信 panes, browser viewport, IDE panes).
pub(super) fn detect_visual_panes_in_window(
    img: &RgbaImage,
    display: &DisplayInfo,
    win_origin: Pos2,
    win_rect_logical: Rect,
) -> Vec<Rect> {
    if img.width < 64 || img.height < 64 || display.logical_width <= 1.0 || display.logical_height <= 1.0 {
        return Vec::new();
    }
    let sx = img.width as f32 / display.logical_width;
    let sy = img.height as f32 / display.logical_height;
    let scale = sx.max(1.0);

    let off_x = win_origin.x - display.logical_x;
    let off_y = win_origin.y - display.logical_y;
    let px0 = ((win_rect_logical.left() + off_x) * sx).round() as i32;
    let py0 = ((win_rect_logical.top() + off_y) * sy).round() as i32;
    let px1 = ((win_rect_logical.right() + off_x) * sx).round() as i32;
    let py1 = ((win_rect_logical.bottom() + off_y) * sy).round() as i32;

    let win_phys = PhysicalRect::new(
        px0,
        py0,
        (px1 - px0).max(0) as u32,
        (py1 - py0).max(0) as u32,
    )
    .clamp_to(img.width, img.height);
    if win_phys.width < (240.0 * scale) as u32 || win_phys.height < (160.0 * scale) as u32 {
        return Vec::new();
    }

    let mut phys_panes: Vec<PhysicalRect> = Vec::new();

    // Pass A: Vertical columns first (WeChat / 企业微信 / Slack / Finder / Mail 3-pane layouts)
    let v_splits = find_vertical_splits(img, win_phys, scale);
    if !v_splits.is_empty() {
        for col in split_rect_vertical(win_phys, &v_splits) {
            let h_splits = find_horizontal_splits(img, col, scale);
            if !h_splits.is_empty() {
                phys_panes.extend(split_rect_horizontal(col, &h_splits));
            } else {
                phys_panes.push(col);
            }
        }
    }

    // Pass B: Horizontal bands first (Chrome / Safari / Notion top-bar + below-split layouts)
    let h_splits = find_horizontal_splits(img, win_phys, scale);
    if !h_splits.is_empty() {
        for band in split_rect_horizontal(win_phys, &h_splits) {
            let sub_v = find_vertical_splits(img, band, scale);
            if !sub_v.is_empty() {
                phys_panes.extend(split_rect_vertical(band, &sub_v));
            } else {
                phys_panes.push(band);
            }
        }
    }

    let mut out: Vec<Rect> = Vec::new();
    for p in phys_panes {
        let r = Rect::from_min_max(
            Pos2::new(p.x as f32 / sx - off_x, p.y as f32 / sy - off_y),
            Pos2::new(p.right() as f32 / sx - off_x, p.bottom() as f32 / sy - off_y),
        )
        .intersect(win_rect_logical);
        if r.width() >= 145.0 && r.height() >= 85.0 {
            let dup = out.iter().any(|e| {
                (e.min.x - r.min.x).abs() <= 14.0
                    && (e.min.y - r.min.y).abs() <= 14.0
                    && (e.max.x - r.max.x).abs() <= 14.0
                    && (e.max.y - r.max.y).abs() <= 14.0
            });
            if !dup {
                out.push(r);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill_rect(img: &mut RgbaImage, x0: u32, y0: u32, x1: u32, y1: u32, rgba: [u8; 4]) {
        for y in y0.min(img.height)..y1.min(img.height) {
            for x in x0.min(img.width)..x1.min(img.width) {
                let i = (y as usize * img.width as usize + x as usize) * 4;
                img.pixels[i..i + 4].copy_from_slice(&rgba);
            }
        }
    }

    #[test]
    fn detects_wechat_style_chat_history_pane() {
        // Synthetic 2x Retina WeChat window: 900x780 logical -> 1800x1560 physical
        let disp = DisplayInfo {
            id: 1,
            name: "Main".into(),
            logical_x: 0.0,
            logical_y: 0.0,
            logical_width: 900.0,
            logical_height: 780.0,
            scale_factor: 2.0,
            is_primary: true,
        };
        let mut img = RgbaImage::from_solid(1800, 1560, [245, 245, 245, 255]);
        // Left icon rail (0..116 px): slightly darker gray
        fill_rect(&mut img, 0, 0, 116, 1560, [232, 232, 232, 255]);
        // Chat list (116..616 px): light gray #F7F7F7
        fill_rect(&mut img, 116, 0, 616, 1560, [247, 247, 247, 255]);
        // 2px vertical divider between chat list & chat area at x=616..618 (#E0E0E0)
        fill_rect(&mut img, 616, 0, 618, 1560, [224, 224, 224, 255]);
        // Right chat area (618..1800):
        // Header divider at y=108..110 (logical y=54)
        fill_rect(&mut img, 618, 108, 1800, 110, [224, 224, 224, 255]);
        // Composer divider at y=1168..1170 (logical y=584)
        fill_rect(&mut img, 618, 1168, 1800, 1170, [224, 224, 224, 255]);
        // Add very wide chat bubbles (~82% of column width!) inside message area to prove
        // bubbles NEVER cause fake horizontal splits chopping the chat history pane!
        fill_rect(&mut img, 710, 260, 1710, 440, [255, 255, 255, 255]);
        fill_rect(&mut img, 710, 560, 1710, 740, [149, 236, 105, 255]);
        // Also add green selected row in chat list
        fill_rect(&mut img, 116, 480, 616, 610, [7, 193, 96, 255]);

        let win_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 780.0));
        let panes = detect_visual_panes_in_window(&img, &disp, Pos2::ZERO, win_rect);

        // Must find the exact UNBROKEN WeChat chat message history pane (~308..900, 54..584)
        let has_chat_history = panes.iter().any(|r| {
            (r.left() - 308.0).abs() <= 4.0
                && (r.right() - 900.0).abs() <= 4.0
                && (r.top() - 54.0).abs() <= 4.0
                && (r.bottom() - 584.0).abs() <= 4.0
        });
        assert!(
            has_chat_history,
            "Expected unbroken WeChat chat history pane (308..900, 54..584), got: {panes:?}"
        );
        // Must NOT split the chat history pane into partial sub-slices across wide bubbles!
        let has_broken_slice = panes.iter().any(|r| {
            r.left() >= 300.0 && r.top() > 100.0 && r.bottom() < 550.0
        });
        assert!(
            !has_broken_slice,
            "Wide chat bubbles should NEVER create partial slices inside chat history: {panes:?}"
        );

        // Must also find the chat list pane (~58..308, 0..780)
        let has_chat_list = panes.iter().any(|r| {
            (r.left() - 58.0).abs() <= 4.0
                && (r.right() - 308.0).abs() <= 4.0
                && r.height() >= 700.0
        });
        assert!(
            has_chat_list,
            "Expected WeChat chat list pane (58..308), got: {panes:?}"
        );
    }

    #[test]
    fn flat_window_produces_no_false_panes() {
        let disp = DisplayInfo {
            id: 1,
            name: "Main".into(),
            logical_x: 0.0,
            logical_y: 0.0,
            logical_width: 800.0,
            logical_height: 600.0,
            scale_factor: 2.0,
            is_primary: true,
        };
        let img = RgbaImage::from_solid(1600, 1200, [250, 250, 250, 255]);
        let win_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let panes = detect_visual_panes_in_window(&img, &disp, Pos2::ZERO, win_rect);
        assert!(panes.is_empty(), "Expected no splits on flat window, got: {panes:?}");
    }
}

