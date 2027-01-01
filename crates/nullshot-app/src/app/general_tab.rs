use super::*;

impl NullShotApp {
    pub(super) fn render_general_tab(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let l = self.lang;
        ui.label(
            egui::RichText::new(tr(l, "通用与权限", "General & Permissions"))
                .size(17.0)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(format!(
                "NullShot v{} · {}",
                CURRENT_VERSION,
                tr(
                    l,
                    "轻量原生 · 完全离线运行",
                    "Lightweight Native · 100% Offline"
                )
            ))
            .size(11.5)
            .color(p.text_secondary),
        );
        ui.add_space(12.0);

        let has_perm = self.platform.check_screen_permission();
        let short_dir = display_short_path(&self.save_dir);
        let default_dl = default_downloads_dir();
        let is_custom_dir = self.save_dir != default_dl;

        egui::ScrollArea::vertical()
            .id_salt("general_body")
            .auto_shrink([false, false])
            .max_height((ui.available_height() - 24.0).max(160.0))
            .show(ui, |ui| {
                // 1. Global Customizable Shortcuts
                let sec_w = ui.available_width().max(200.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(sec_w, 24.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        let is_default = self.hotkeys == HotkeyConfig::default();
                        if !is_default
                            && mac_button(ui, tr(l, "恢复默认", "Reset Defaults"), MacBtnStyle::Ghost, p).clicked()
                        {
                            self.recording_hotkey = None;
                            self.hotkeys = HotkeyConfig::default();
                            let errs = self.tray_hotkeys.apply_hotkeys(&self.hotkeys);
                            self.persist_config();
                            self.last_message = if errs.is_empty() {
                                tr(l, "已恢复默认全局快捷键", "Global shortcuts reset to defaults").into()
                            } else {
                                errs.join(tr(l, "；", "; "))
                            };
                        }
                        let lw = ui.available_width().max(80.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(lw, 24.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.label(
                                    egui::RichText::new(tr(l, "全局快捷键", "Global Shortcuts"))
                                        .size(11.5)
                                        .strong()
                                        .color(p.text_secondary),
                                );
                            },
                        );
                    },
                );
                ui.add_space(4.0);
                inset_group(ui, p, |ui| {
                    for (idx, slot) in HotkeySlot::ALL.iter().copied().enumerate() {
                        if idx > 0 {
                            inset_divider(ui, p);
                        }
                        let is_recording = self.recording_hotkey == Some(slot);
                        let bound = self.hotkeys.get(slot).is_some();
                        let label = if is_recording {
                            tr(l, "请按下快捷键…", "Press keys…").to_string()
                        } else {
                            self.hotkeys.label(slot)
                        };
                        setting_row(ui, slot.title_l(l), Some(slot.subtitle_l(l)), p, |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if bound && !is_recording {
                                let (clr_r, clr_resp) =
                                    ui.allocate_exact_size(Vec2::new(22.0, 22.0), Sense::click());
                                if clr_resp.hovered() {
                                    ui.painter().rect_filled(clr_r, 5.0, p.row_hover);
                                }
                                ui.painter().text(
                                    clr_r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "×",
                                    FontId::proportional(13.0),
                                    if clr_resp.hovered() {
                                        p.text_primary
                                    } else {
                                        p.text_muted
                                    },
                                );
                                if clr_resp
                                    .on_hover_text(tr(l, "清除此快捷键", "Clear shortcut"))
                                    .clicked()
                                {
                                    self.hotkeys.set(slot, None);
                                    let errs = self.tray_hotkeys.apply_hotkeys(&self.hotkeys);
                                    self.persist_config();
                                    self.last_message = if errs.is_empty() {
                                        match l {
                                            Lang::Zh => format!("已清除「{}」的全局快捷键", slot.title()),
                                            Lang::En => format!("Cleared shortcut for \"{}\"", slot.title()),
                                        }
                                    } else {
                                        errs.join(tr(l, "；", "; "))
                                    };
                                }
                            }

                            let pill_w = if is_recording { 104.0 } else { 88.0 };
                            let (r, resp) =
                                ui.allocate_exact_size(Vec2::new(pill_w, 25.0), Sense::click());
                            let bg = if is_recording {
                                p.accent
                            } else if resp.hovered() {
                                p.row_hover
                            } else {
                                p.track_bg
                            };
                            let border_col = if is_recording { p.accent } else { p.border };
                            ui.painter().rect_filled(r, CornerRadius::same(6), bg);
                            ui.painter().rect_stroke(
                                r,
                                CornerRadius::same(6),
                                Stroke::new(0.9, border_col),
                                egui::StrokeKind::Inside,
                            );
                            let txt_col = if is_recording {
                                Color32::WHITE
                            } else if bound {
                                p.text_primary
                            } else {
                                p.text_muted
                            };
                            ui.painter().text(
                                r.center(),
                                egui::Align2::CENTER_CENTER,
                                &label,
                                if is_recording || !bound {
                                    FontId::proportional(11.5)
                                } else {
                                    FontId::monospace(12.0)
                                },
                                txt_col,
                            );
                            let tip = if is_recording {
                                tr(
                                    l,
                                    "按下组合键即可生效 · Esc 取消 · Backspace 清除",
                                    "Press key combo · Esc to cancel · Backspace to clear",
                                )
                            } else {
                                tr(
                                    l,
                                    "点击自定义快捷键（支持 ⌘/⌃/⌥ 组合键或 F1–F12）",
                                    "Click to customize (⌘/⌃/⌥ combos or F1–F12)",
                                )
                            };
                            if resp.on_hover_text(tip).clicked() {
                                if is_recording {
                                    self.cancel_hotkey_recording();
                                    self.last_message = tr(l, "已取消修改快捷键", "Shortcut editing cancelled").into();
                                } else {
                                    self.begin_hotkey_recording(slot);
                                }
                            }
                        });
                    }
                });

                ui.add_space(12.0);
                section_header(ui, tr(l, "常规与导出", "General & Export"), p);
                ui.add_space(4.0);

                // 2. Window Lifecycle, Launch at Login, Save & Export Format
                inset_group(ui, p, |ui| {
                    setting_row(
                        ui,
                        tr(l, "开机自动启动", "Launch at Login"),
                        Some(if cfg!(target_os = "macos") {
                            tr(
                                l,
                                "登录 macOS 后自动后台就绪（支持系统登录项管理）",
                                "Starts silently in the background when you log in to macOS",
                            )
                        } else {
                            tr(
                                l,
                                "登录 Windows 后自动后台就绪（写入当前用户启动项）",
                                "Starts silently in the background when you sign in to Windows",
                            )
                        }),
                        p,
                        |ui| {
                            let mut on = self.launch_at_login;
                            if mac_toggle(ui, &mut on, p).changed() {
                                match self.platform.set_launch_at_login(on) {
                                    Ok(()) => {
                                        self.launch_at_login = on;
                                        self.last_message = if on {
                                            tr(l, "已开启开机自动启动", "Launch at login enabled").into()
                                        } else {
                                            tr(l, "已关闭开机自动启动", "Launch at login disabled").into()
                                        };
                                    }
                                    Err(e) => {
                                        self.last_message = format!(
                                            "{}: {e}",
                                            tr(l, "设置开机自启失败", "Failed to update launch at login")
                                        );
                                    }
                                }
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        if cfg!(target_os = "macos") {
                            tr(l, "启动时静默常驻菜单栏", "Start Minimized to Menu Bar")
                        } else {
                            tr(l, "启动时静默常驻系统托盘", "Start Minimized to System Tray")
                        },
                        Some(if cfg!(target_os = "macos") {
                            tr(
                                l,
                                "开启后启动不弹主窗口、不占程序坞，随时按快捷键截图",
                                "Starts without opening the Hub window or Dock icon",
                            )
                        } else {
                            tr(
                                l,
                                "开启后启动不弹主窗口、不占任务栏，随时按快捷键截图",
                                "Starts minimized in the system tray ready for hotkeys",
                            )
                        }),
                        p,
                        |ui| {
                            if mac_toggle(ui, &mut self.start_minimized, p).changed() {
                                self.persist_config();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "关闭主窗口 (×) 时", "When Closing Hub Window (×)"),
                        Some(if cfg!(target_os = "macos") {
                            tr(
                                l,
                                "收起到菜单栏时自动从程序坞和 ⌘+Tab 隐藏，不再占位",
                                "Hiding to menu bar removes the app from Dock and ⌘+Tab",
                            )
                        } else {
                            tr(
                                l,
                                "收起到系统托盘时自动从任务栏隐藏，不再占位",
                                "Hiding to system tray removes the app from the taskbar",
                            )
                        }),
                        p,
                        |ui| {
                            if segmented_control(
                                ui,
                                &mut self.close_to_tray,
                                &[
                                    (
                                        if cfg!(target_os = "macos") {
                                            tr(l, "收起到菜单栏", "Hide to Menu Bar")
                                        } else {
                                            tr(l, "收起到托盘", "Hide to Tray")
                                        },
                                        true,
                                    ),
                                    (tr(l, "直接退出", "Quit App"), false),
                                ],
                                p,
                                false,
                            ) {
                                self.persist_config();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(ui, tr(l, "默认保存位置", "Default Save Folder"), Some(&short_dir), p, |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if is_custom_dir
                            && mac_button(ui, tr(l, "默认", "Default"), MacBtnStyle::Ghost, p)
                                .on_hover_text(tr(l, "恢复为 ~/Downloads", "Reset to ~/Downloads"))
                                .clicked()
                        {
                            self.save_dir = default_dl.clone();
                            self.persist_config();
                            self.last_message = tr(
                                l,
                                "已恢复默认保存位置为 ~/Downloads",
                                "Save folder reset to ~/Downloads",
                            )
                            .into();
                        }
                        if mac_button(ui, tr(l, "打开", "Open"), MacBtnStyle::Secondary, p).clicked() {
                            open_folder_in_file_manager(&self.save_dir);
                        }
                        if mac_button(ui, tr(l, "选择文件夹…", "Choose…"), MacBtnStyle::Secondary, p).clicked() {
                            if let Some(folder) = rfd::FileDialog::new()
                                .set_title(tr(l, "选择 NullShot 默认保存文件夹", "Choose Default Save Folder"))
                                .set_directory(&self.save_dir)
                                .pick_folder()
                            {
                                self.save_dir = folder;
                                self.persist_config();
                                self.last_message = format!(
                                    "{} {}",
                                    tr(l, "默认保存位置已更新为", "Save folder set to"),
                                    display_short_path(&self.save_dir)
                                );
                            }
                        }
                    });
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "截图导出格式", "Screenshot Format"),
                        Some(tr(
                            l,
                            "导出自动清除图片隐私信息；JPEG 体积更小",
                            "Strips hidden image metadata on export; JPEG creates smaller files",
                        )),
                        p,
                        |ui| {
                            if segmented_control(
                                ui,
                                &mut self.export_format,
                                &[
                                    (tr(l, "PNG 无损", "PNG Lossless"), ImageExportFormat::Png),
                                    (tr(l, "JPEG 轻量化", "JPEG Compact"), ImageExportFormat::Jpeg),
                                ],
                                p,
                                false,
                            ) {
                                self.persist_config();
                            }
                        },
                    );
                    if self.export_format == ImageExportFormat::Jpeg {
                        inset_divider(ui, p);
                        setting_row(ui, tr(l, "JPEG 压缩质量", "JPEG Quality"), None, p, |ui| {
                            let mut q = self.jpeg_quality as i32;
                            let old = q;
                            mac_slider(ui, &mut q, 60, 100, "%", p);
                            if q != old {
                                self.jpeg_quality = q.clamp(60, 100) as u8;
                                self.persist_config();
                            }
                        });
                    }
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "OCR 复制后行为", "After Copying OCR Text"),
                        Some(tr(
                            l,
                            "点击 OCR「复制全部」或快捷提字后的默认动作",
                            "Action after copying extracted OCR text",
                        )),
                        p,
                        |ui| {
                            if segmented_control(
                                ui,
                                &mut self.ocr_copy_action,
                                &[
                                    (tr(l, "保持打开", "Keep Open"), OcrCopyAction::KeepOpen),
                                    (tr(l, "关闭文本窗", "Close Card"), OcrCopyAction::CloseOcrPanel),
                                    (tr(l, "退出截图", "Exit Capture"), OcrCopyAction::ExitCapture),
                                ],
                                p,
                                false,
                            ) {
                                self.persist_config();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "文件命名模板", "Filename Template"),
                        Some(tr(l, "支持变量 {date} {time} {ts}", "Variables: {date} {time} {ts}")),
                        p,
                        |ui| {
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut self.filename_template)
                                        .desired_width(180.0),
                                )
                                .changed()
                            {
                                self.persist_config();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "界面语言", "Language"),
                        Some(tr(
                            l,
                            "支持即时切换简体中文与英文（含菜单栏）",
                            "Switch between Chinese and English live (including menu bar)",
                        )),
                        p,
                        |ui| {
                            let mut pref = self.language_pref;
                            if segmented_control(
                                ui,
                                &mut pref,
                                &[
                                    (tr(l, "跟随系统", "System"), LanguagePreference::System),
                                    ("中文", LanguagePreference::Zh),
                                    ("English", LanguagePreference::En),
                                ],
                                p,
                                false,
                            ) {
                                self.language_pref = pref;
                                self.lang = resolve_lang(pref);
                                set_lang(self.lang);
                                self.platform.set_ui_language(self.lang == Lang::En);
                                self.tray_hotkeys.apply_language(self.lang);
                                self.last_message = tr(
                                    self.lang,
                                    "已切换界面语言为简体中文",
                                    "Language switched to English",
                                )
                                .into();
                                self.persist_config();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "版本与更新", "Version & Updates"),
                        Some(&match &self.update_state {
                            UpdateCheckState::Idle => format!(
                                "{} v{}",
                                tr(l, "当前版本", "Current version"),
                                CURRENT_VERSION
                            ),
                            UpdateCheckState::Checking => {
                                tr(l, "正在检查 GitHub Releases 最新版本…", "Checking GitHub Releases…").into()
                            }
                            UpdateCheckState::UpToDate { latest } => format!(
                                "{} ({latest})",
                                tr(l, "已是最新版本", "You are up to date")
                            ),
                            UpdateCheckState::UpdateAvailable { latest, .. } => format!(
                                "{} {latest}",
                                tr(l, "发现新版本", "Update available:")
                            ),
                            UpdateCheckState::Error(err) => err.clone(),
                        }),
                        p,
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            match &self.update_state {
                                UpdateCheckState::UpdateAvailable { url, .. } => {
                                    let url_c = url.clone();
                                    if mac_button(ui, tr(l, "前往下载", "Download"), MacBtnStyle::Primary, p).clicked() {
                                        open_url_in_browser(&url_c);
                                    }
                                }
                                _ => {
                                    let busy = matches!(self.update_state, UpdateCheckState::Checking);
                                    if mac_button_enabled(
                                        ui,
                                        !busy,
                                        tr(l, "检查更新", "Check for Updates"),
                                        MacBtnStyle::Secondary,
                                        p,
                                    )
                                    .clicked()
                                    {
                                        self.update_state = UpdateCheckState::Checking;
                                        self.update_rx = Some(spawn_update_check(ui.ctx().clone()));
                                    }
                                    if mac_button(ui, "GitHub", MacBtnStyle::Ghost, p)
                                        .on_hover_text(RELEASES_PAGE_URL)
                                        .clicked()
                                    {
                                        open_url_in_browser(RELEASES_PAGE_URL);
                                    }
                                }
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(ui, tr(l, "外观主题", "Appearance"), Some(tr(l, "默认自动跟随系统深浅色切换", "Follows the system appearance by default")), p, |ui| {
                        let mut pref = self.appearance_pref;
                        if segmented_control(
                            ui,
                            &mut pref,
                            &[
                                (tr(l, "跟随系统", "System"), AppearancePreference::System),
                                (tr(l, "浅色", "Light"), AppearancePreference::Light),
                                (tr(l, "深色", "Dark"), AppearancePreference::Dark),
                            ],
                            p,
                            false,
                        ) {
                            self.appearance_pref = pref;
                            self.sync_system_appearance(ui.ctx());
                            self.persist_config();
                        }
                    });
                });

                ui.add_space(12.0);
                ui.label(
                    egui::RichText::new(tr(l, "系统权限状态", "System Permissions"))
                        .size(11.5)
                        .strong()
                        .color(p.text_secondary),
                );
                ui.add_space(4.0);
                let has_ax = self.platform.check_accessibility_permission();
                let has_mic = self.platform.check_microphone_permission();
                let has_cam = self.platform.check_camera_permission();
                let granted_bg = Color32::from_rgba_unmultiplied(40, 184, 88, 22);
                inset_group(ui, p, |ui| {
                    setting_row(
                        ui,
                        tr(l, "屏幕录制权限", "Screen Recording"),
                        Some(tr(l, "截图、滚动拼接与硬件录屏必需", "Required for screenshots, scroll capture, and recording")),
                        p,
                        |ui| {
                            if has_perm {
                                mac_badge(ui, tr(l, "✓ 已授权", "✓ Granted"), p.green, granted_bg);
                            } else if mac_button(ui, tr(l, "去授权", "Grant"), MacBtnStyle::Primary, p).clicked() {
                                self.platform.request_screen_permission();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "辅助功能权限", "Accessibility"),
                        Some(tr(l, "用于滚动截图自动翻页、窗口识别与录屏按键显示", "Used for auto-scrolling, window snapping, and keystroke display")),
                        p,
                        |ui| {
                            if has_ax {
                                mac_badge(ui, tr(l, "✓ 已授权", "✓ Granted"), p.green, granted_bg);
                            } else if mac_button(ui, tr(l, "去授权", "Grant"), MacBtnStyle::Primary, p).clicked() {
                                self.platform.request_accessibility_permission();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "麦克风权限", "Microphone"),
                        Some(tr(l, "录屏时开启语音解说（按需启用）", "Optional, used for voice narration while recording")),
                        p,
                        |ui| {
                            if cfg!(target_os = "windows") {
                                ui.label(tr(l, "录制时检查", "Checked at recording start"));
                            } else if has_mic {
                                mac_badge(ui, tr(l, "✓ 已授权", "✓ Granted"), p.green, granted_bg);
                            } else if mac_button(ui, tr(l, "去授权", "Grant"), MacBtnStyle::Secondary, p).clicked() {
                                self.platform.request_microphone_permission();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "摄像头权限", "Camera"),
                        Some(tr(l, "录屏时开启圆形画中画自拍（按需启用）", "Optional, used for picture-in-picture camera while recording")),
                        p,
                        |ui| {
                            if cfg!(target_os = "windows") {
                                ui.label(tr(l, "暂不支持", "Unavailable"));
                            } else if has_cam {
                                mac_badge(ui, tr(l, "✓ 已授权", "✓ Granted"), p.green, granted_bg);
                            } else if mac_button(ui, tr(l, "去授权", "Grant"), MacBtnStyle::Secondary, p).clicked() {
                                self.platform.request_camera_permission();
                            }
                        },
                    );
                });

                if !self.recent_outputs.is_empty() {
                    ui.add_space(12.0);
                    ui.label(egui::RichText::new(tr(l, "最近操作", "Recent Activity")).size(11.5).color(p.text_muted));
                    ui.add_space(4.0);
                    inset_group(ui, p, |ui| {
                        for (i, item) in self.recent_outputs.iter().enumerate() {
                            if i > 0 {
                                inset_divider(ui, p);
                            }
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new(item).size(11.5).color(p.text_secondary));
                            ui.add_space(6.0);
                        }
                    });
                }

                ui.add_space(8.0);
            });
    }
}
