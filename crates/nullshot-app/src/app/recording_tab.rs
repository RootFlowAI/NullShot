use super::*;

impl NullShotApp {
    pub(super) fn render_recording_tab(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let l = self.lang;
        ui.label(
            egui::RichText::new(tr(l, "录屏与滚动截图", "Recording & Scroll Capture"))
                .size(17.0)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(tr(
                l,
                "原生硬件加速录屏，流畅省电；开录前可在画面上提前划定隐私遮挡区。",
                "Hardware-accelerated recording — smooth, low-CPU, with optional live privacy redaction zones.",
            ))
            .size(11.5)
            .color(p.text_secondary),
        );
        ui.add_space(14.0);

        egui::ScrollArea::vertical()
            .id_salt("recording_body")
            .auto_shrink([false, false])
            .max_height((ui.available_height() - 24.0).max(160.0))
            .show(ui, |ui| {
                section_header(ui, tr(l, "视频与音频", "Video & Audio"), p);
                ui.add_space(4.0);
                inset_group(ui, p, |ui| {
                    setting_row(
                        ui,
                        tr(l, "默认输出格式", "Default Format"),
                        Some(tr(l, "MP4 走硬件编码，GIF 适合短动图分享", "Hardware H.264 MP4 or lightweight GIF")),
                        p,
                        |ui| {
                            if segmented_control(
                                ui,
                                &mut self.record_setup.format,
                                &[("MP4 (H.264)", RecordingFormat::Mp4), ("GIF", RecordingFormat::Gif)],
                                p,
                                false,
                            ) {
                                self.persist_config();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    let (fps, options, hint) = match self.record_setup.format {
                        #[cfg(target_os = "windows")]
                        RecordingFormat::Gif => (
                            &mut self.gif_fps,
                            [("10", 10), ("15", 15), ("20 FPS", 20)],
                            Some(tr(l, "GIF 长边最多 1080 像素", "GIF longest side limited to 1080 px")),
                        ),
                        _ => (
                            &mut self.record_fps,
                            [("15", 15), ("30", 30), ("60 FPS", 60)],
                            None,
                        ),
                    };
                    let mut fps_changed = false;
                    setting_row(ui, tr(l, "录制帧率", "Frame Rate"), hint, p, |ui| {
                        fps_changed = segmented_control(ui, fps, &options, p, false);
                    });
                    if fps_changed {
                        self.persist_config();
                    }
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "默认录制系统音频（扬声器）", "Record System Audio"),
                        Some(tr(l, "同步采集桌面应用声音（仅 MP4）", "Captures desktop audio (MP4 only)")),
                        p,
                        |ui| {
                            if mac_toggle(ui, &mut self.record_setup.capture_system_audio, p).changed() {
                                self.persist_config();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "默认录制麦克风", "Record Microphone"),
                        Some(tr(
                            l,
                            "支持在录屏准备面板随时切换具体麦克风设备",
                            "Switch specific microphone input anytime in the pre-record panel",
                        )),
                        p,
                        |ui| {
                            if mac_toggle(ui, &mut self.record_setup.capture_microphone, p).changed() {
                                self.persist_config();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "默认开启摄像头画中画", "Camera Picture-in-Picture"),
                        Some(tr(
                            l,
                            "录制中可在圆形自拍窗上滚轮缩放或拖动位置",
                            "Scroll to resize or drag the circular selfie overlay while recording",
                        )),
                        p,
                        |ui| {
                            if cfg!(target_os = "windows") {
                                ui.label(tr(l, "Windows 暂不支持", "Unavailable on Windows"));
                            } else if mac_toggle(ui, &mut self.record_setup.capture_camera, p).changed() {
                                self.persist_config();
                            }
                        },
                    );
                    if !cfg!(target_os = "windows") && self.record_setup.capture_camera {
                        inset_divider(ui, p);
                        setting_row(ui, tr(l, "摄像头圆窗大小", "Camera Bubble Size"), None, p, |ui| {
                            let mut pct = (self.record_setup.camera_pip_scale * 100.0).round() as i32;
                            let old = pct;
                            mac_slider(ui, &mut pct, 14, 48, "%", p);
                            if pct != old {
                                self.record_setup.camera_pip_scale = pct as f32 / 100.0;
                                self.persist_config();
                            }
                        });
                    }
                });

                ui.add_space(12.0);
                section_header(ui, tr(l, "交互与叠层", "Cursor, Keys & Overlays"), p);
                ui.add_space(4.0);
                inset_group(ui, p, |ui| {
                    setting_row(
                        ui,
                        tr(l, "显示鼠标指针", "Show Mouse Cursor"),
                        None,
                        p,
                        |ui| {
                            if mac_toggle(ui, &mut self.record_setup.show_cursor, p).changed() {
                                self.persist_config();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "点击光圈动画", "Click Ripple Highlight"),
                        Some(tr(l, "点击鼠标时在画面上呈现柔和波纹反馈", "Highlights mouse clicks directly in the recording")),
                        p,
                        |ui| {
                            if mac_toggle(ui, &mut self.record_setup.show_mouse_clicks, p).changed() {
                                self.persist_config();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "显示按键提示", "Show Keystrokes"),
                        Some(tr(l, "按下快捷键时在录屏底部实时显示按键", "Displays pressed shortcuts at the bottom of the recording")),
                        p,
                        |ui| {
                            if cfg!(target_os = "windows") {
                                ui.label(tr(l, "Windows 暂不支持", "Unavailable on Windows"));
                            } else if mac_toggle(ui, &mut self.record_setup.show_keystrokes, p).changed() {
                                self.persist_config();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "录制前倒计时", "Pre-Record Countdown"),
                        Some(tr(
                            l,
                            "点击「开始录制」后等待 3-2-1 再正式开录",
                            "Shows a 3-2-1 countdown before recording begins",
                        )),
                        p,
                        |ui| {
                            if segmented_control(
                                ui,
                                &mut self.record_setup.countdown_secs,
                                &[(tr(l, "关闭", "Off"), 0u8), (tr(l, "3 秒", "3s"), 3), (tr(l, "5 秒", "5s"), 5)],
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
                        tr(l, "录屏时同步加水印", "Add Watermark to Recordings"),
                        Some(tr(
                            l,
                            "录制 MP4 / GIF 时自动加上你设置的可见水印",
                            "Automatically overlays your visible watermark on MP4 / GIF recordings",
                        )),
                        p,
                        |ui| {
                            if mac_toggle(ui, &mut self.watermark.record_watermark_enabled, p).changed() {
                                self.persist_config();
                            }
                        },
                    );
                });
                ui.add_space(10.0);
            });
    }

}
