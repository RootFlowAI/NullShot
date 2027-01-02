use super::*;
use platform_windows::recording_editor::{Quality, Recording};
use std::ops::Range;

const THUMBNAILS: usize = 10;

enum Request {
    Preview(u64),
    Audio(Option<u64>),
    Export(PathBuf, Range<u64>, Quality),
    Delete,
}

enum Update {
    Ready(u64, (u32, u32)),
    Thumbnail(usize, ColorImage),
    Frame(Result<ColorImage, String>),
    Exported(Result<PathBuf, String>),
    Deleted(std::io::Result<()>),
    Error(String),
}

fn color_image(image: &image::RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image)
}

fn run_decoder(
    path: PathBuf,
    rx: mpsc::Receiver<Request>,
    send: impl Fn(Update) -> bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut recording = Recording::open(&path)?;
    if !send(Update::Ready(recording.duration_ms, recording.size)) {
        return Ok(());
    }
    let mut thumbnails = 0;
    loop {
        // Fill the filmstrip only when the user isn't scrubbing or exporting.
        let request = if thumbnails < THUMBNAILS {
            match rx.try_recv() {
                Ok(req) => req,
                Err(mpsc::TryRecvError::Disconnected) => break,
                Err(mpsc::TryRecvError::Empty) => {
                    let index = thumbnails;
                    thumbnails += 1;
                    let time = recording.duration_ms * index as u64 / THUMBNAILS as u64;
                    match recording.preview(time) {
                        Ok(frame) => {
                            if index == 0 {
                                send(Update::Frame(Ok(color_image(&frame))));
                            }
                            let small = image::imageops::thumbnail(&frame, 152, 86);
                            send(Update::Thumbnail(index, color_image(&small)));
                        }
                        Err(e) if index == 0 => {
                            send(Update::Frame(Err(e.to_string())));
                        }
                        Err(_) => {} // A missing thumbnail should not disable playback or export.
                    }
                    continue;
                }
            }
        } else {
            let Ok(req) = rx.recv() else {
                break;
            };
            req
        };
        match request {
            Request::Preview(at) => {
                send(Update::Frame(
                    recording
                        .preview(at)
                        .map(|image| color_image(&image))
                        .map_err(|e| e.to_string()),
                ));
            }
            Request::Audio(position) => {
                if let Err(e) = recording.audio(position) {
                    send(Update::Error(e.to_string()));
                }
            }
            Request::Export(output, range, quality) => {
                let result = recording.export(&output, range, quality);
                send(Update::Exported(
                    result.map(|_| output).map_err(|e| e.to_string()),
                ));
            }
            Request::Delete => {
                drop(recording);
                send(Update::Deleted(std::fs::remove_file(path)));
                break;
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Drag {
    Start,
    End,
    Seek,
}

pub(super) struct Editor {
    path: PathBuf,
    tx: mpsc::Sender<Request>,
    rx: mpsc::Receiver<Update>,
    preview: Option<TextureHandle>,
    strip: Vec<(usize, TextureHandle)>,
    duration: u64,
    size: (u32, u32),
    playhead: u64,
    playing: Option<(Instant, u64)>,
    requested: Option<u64>,
    frame_pending: bool,
    trim: Range<u64>,
    drag: Option<Drag>,
    quality: Quality,
    pub(super) busy: bool,
    status: String,
    confirm_delete: bool,
}

fn clock(ms: u64) -> String {
    format!(
        "{:02}:{:02}.{:02}",
        ms / 60000,
        ms / 1000 % 60,
        ms / 10 % 100
    )
}

impl Editor {
    fn new(path: PathBuf, ctx: &egui::Context) -> Self {
        let (tx, requests) = mpsc::channel();
        let (updates, rx) = mpsc::channel();
        let file = path.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let send = |update| {
                let open = updates.send(update).is_ok();
                if open {
                    ctx.request_repaint();
                }
                open
            };
            if let Err(e) = run_decoder(file, requests, &send) {
                send(Update::Error(e.to_string()));
            }
        });
        Self {
            path,
            tx,
            rx,
            preview: None,
            strip: Vec::new(),
            duration: 0,
            size: (0, 0),
            playhead: 0,
            playing: None,
            requested: Some(0),
            frame_pending: true,
            trim: 0..0,
            drag: None,
            quality: Quality::Original,
            busy: false,
            status: String::new(),
            confirm_delete: false,
        }
    }
    pub(super) fn pause(&mut self) {
        if self.playing.take().is_some() {
            let _ = self.tx.send(Request::Audio(None));
        }
    }
    fn toggle_play(&mut self, ctx: &egui::Context) {
        ctx.request_repaint();
        if self.playing.is_some() {
            self.pause();
            return;
        }
        if !self.trim.contains(&self.playhead) {
            self.playhead = self.trim.start;
        }
        self.playing = Some((Instant::now(), self.playhead));
        let _ = self.tx.send(Request::Audio(Some(self.playhead)));
    }
    fn tick(&mut self, ctx: &egui::Context) -> Option<Update> {
        loop {
            match self.rx.try_recv() {
                Ok(Update::Ready(ms, size)) => {
                    self.duration = ms;
                    self.trim = 0..ms;
                    self.size = size;
                }
                Ok(Update::Frame(frame)) => {
                    self.frame_pending = false;
                    match frame {
                        Ok(image) => {
                            if let Some(tex) = &mut self.preview {
                                tex.set(image, TextureOptions::LINEAR)
                            } else {
                                self.preview = Some(ctx.load_texture(
                                    "recording",
                                    image,
                                    TextureOptions::LINEAR,
                                ))
                            }
                        }
                        Err(e) => {
                            self.pause();
                            self.status = e;
                        }
                    }
                }
                Ok(Update::Thumbnail(index, image)) => self.strip.push((
                    index,
                    ctx.load_texture("filmstrip", image, TextureOptions::LINEAR),
                )),
                Ok(update @ (Update::Exported(Ok(_)) | Update::Deleted(_))) => return Some(update),
                Ok(Update::Exported(Err(e))) => {
                    self.busy = false;
                    self.status = format!("{} · {e}", t("导出失败", "Export failed"));
                }
                Ok(Update::Error(e)) => self.status = e,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.busy = false;
                    self.pause();
                    self.duration = 0;
                    if self.status.is_empty() {
                        self.status = t("无法读取录屏", "Cannot read recording").into();
                    }
                    break;
                }
            }
        }
        if let Some((start, offset)) = self.playing {
            self.playhead = (offset + start.elapsed().as_millis() as u64).min(self.trim.end);
            if self.playhead >= self.trim.end {
                self.pause();
            }
            ctx.request_repaint_after(Duration::from_millis(30));
        }
        // The trim end is exclusive. Show the last retained frame at that handle.
        let preview_at = self.playhead.min(self.trim.end.saturating_sub(1));
        if !self.frame_pending && !self.busy && self.requested != Some(preview_at) {
            self.frame_pending = self.tx.send(Request::Preview(preview_at)).is_ok();
            self.requested = Some(preview_at);
        }
        None
    }
    fn is_gif(&self) -> bool {
        self.path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"))
    }
    fn changed(&self) -> bool {
        self.quality != Quality::Original || self.trim != (0..self.duration)
    }
    fn export(&mut self, choose_path: bool) {
        self.pause();
        let ext = if self.is_gif() { "gif" } else { "mp4" };
        let stem = self.path.file_stem().unwrap_or_default().to_string_lossy();
        let stem = stem
            .split_once("_edit_")
            .map_or(stem.as_ref(), |(base, _)| base);
        let name = format!(
            "{stem}_edit_{}.{ext}",
            chrono::Local::now().format("%Y%m%d_%H%M%S_%3f")
        );
        let output = if choose_path {
            let dialog = rfd::FileDialog::new()
                .set_file_name(&name)
                .add_filter(ext, &[ext]);
            let Some(path) = dialog
                .set_directory(
                    self.path
                        .parent()
                        .unwrap_or_else(|| std::path::Path::new(".")),
                )
                .save_file()
            else {
                return;
            };
            path
        } else {
            self.path.with_file_name(name)
        };
        if !choose_path && output.exists() {
            self.status = t("副本已存在，请使用另存为", "Copy exists. Use Save As.").into();
            return;
        }
        self.busy = self
            .tx
            .send(Request::Export(output, self.trim.clone(), self.quality))
            .is_ok();
        self.status = if self.busy {
            t("正在导出副本…", "Exporting copy…")
        } else {
            t(
                "导出失败，请重新打开录屏",
                "Export failed. Reopen the recording.",
            )
        }
        .into();
    }

    fn timeline(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let (bounds, response) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), 50.),
            Sense::click_and_drag(),
        );
        let bar = bounds.shrink2(Vec2::new(8., 3.));
        let duration = self.duration.max(1);
        let x = |ms: u64| bar.left() + bar.width() * ms as f32 / duration as f32;
        let ready = self.duration > 0 && !self.busy;
        if ready && let Some(pt) = response.interact_pointer_pos() {
            if response.drag_started() {
                let at = ui.input(|i| i.pointer.press_origin()).unwrap_or(pt).x;
                let left = (at - x(self.trim.start)).abs();
                let right = (at - x(self.trim.end)).abs();
                self.drag = Some(if left < 12. && left <= right {
                    Drag::Start
                } else if right < 12. {
                    Drag::End
                } else {
                    Drag::Seek
                });
            }
            if response.dragged() || response.clicked() {
                self.pause();
                let at = (((pt.x - bar.left()) / bar.width()).clamp(0., 1.) * duration as f32)
                    .round() as u64;
                let min = duration.min(250);
                self.playhead = match self.drag.unwrap_or(Drag::Seek) {
                    Drag::Start => {
                        self.trim.start = at.min(self.trim.end - min);
                        self.trim.start
                    }
                    Drag::End => {
                        self.trim.end = at.clamp(self.trim.start + min, duration);
                        self.trim.end
                    }
                    Drag::Seek => at.clamp(self.trim.start, self.trim.end),
                };
                ui.ctx().request_repaint();
            }
        }
        if response.drag_stopped() {
            self.drag = None;
        }
        let paint = ui.painter();
        paint.rect_filled(bar, 4, p.track_bg);
        let width = bar.width() / THUMBNAILS as f32;
        for (i, thumbnail) in &self.strip {
            let r = Rect::from_min_size(
                bar.min + Vec2::new(width * *i as f32, 0.),
                Vec2::new(width, bar.height()),
            );
            paint.image(
                thumbnail.id(),
                r,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                Color32::WHITE,
            );
        }
        let start = x(self.trim.start);
        let end = x(self.trim.end);
        let range = |l: f32, r: f32| {
            Rect::from_min_max(Pos2::new(l, bar.top()), Pos2::new(r, bar.bottom()))
        };
        for r in [range(bar.left(), start), range(end, bar.right())] {
            paint.rect_filled(r, 0, Color32::from_black_alpha(155));
        }
        paint.rect_stroke(
            range(start, end),
            3,
            Stroke::new(2., p.accent),
            egui::StrokeKind::Inside,
        );
        for pos in [start, end] {
            paint.rect_filled(range(pos - 6., pos + 6.), 4, p.accent);
            paint.vline(
                pos,
                bar.top() + 14.0..=bar.bottom() - 14.,
                Stroke::new(2., Color32::WHITE),
            );
        }
        let marker = x(self.playhead);
        paint.vline(
            marker,
            bounds.y_range(),
            Stroke::new(3.5, Color32::from_black_alpha(120)),
        );
        paint.vline(marker, bounds.y_range(), Stroke::new(2., Color32::WHITE));
        response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    }
}
impl NullShotApp {
    pub(super) fn open_recording_editor(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.editor = Some(Editor::new(path, ctx));
        self.active_tab = NavTab::History;
        self.show_hub_window(ctx);
    }

    pub(super) fn tick_recording_editor(&mut self, ctx: &egui::Context) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        match editor.tick(ctx) {
            Some(Update::Exported(Ok(output))) => {
                let kind = if editor.is_gif() {
                    HistoryKind::RecordingGif
                } else {
                    HistoryKind::RecordingMp4
                };
                let summary = format!(
                    "{} · {}",
                    t("录屏副本", "Edited recording"),
                    clock(editor.trim.end - editor.trim.start)
                );
                self.history
                    .record_video(kind, output.clone(), summary, self.max_history_items);
                *editor = Editor::new(output.clone(), ctx);
                editor.status = t("已保存副本，原片已保留", "Copy saved. Original kept.").into();
                self.push_history(format!("{} · {}", t("已保存", "Saved"), output.display()));
            }
            Some(Update::Deleted(Ok(()))) => {
                self.history.entries.retain(|e| e.file_path != editor.path);
                self.history.save();
                self.last_message = t("录屏已删除", "Recording deleted").into();
                self.editor = None;
            }
            Some(Update::Deleted(Err(e))) => {
                *editor = Editor::new(editor.path.clone(), ctx);
                editor.status = format!("{} · {e}", t("删除失败", "Delete failed"));
            }
            _ => {}
        }
    }

    pub(super) fn render_recording_editor(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let ctx = ui.ctx().clone();
        let Some(mut editor) = self.editor.take() else {
            return;
        };
        let ready = editor.duration > 0 && !editor.busy;
        let mut close = false;
        let mut delete = false;
        if !editor.busy && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            if editor.confirm_delete {
                editor.confirm_delete = false;
            } else {
                close = true;
            }
        }
        if ready && !editor.confirm_delete && ui.input(|i| i.key_pressed(egui::Key::Space)) {
            editor.toggle_play(&ctx);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.content_bg).inner_margin(16))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if mac_button_enabled(
                        ui,
                        !editor.busy,
                        t("返回历史", "History"),
                        MacBtnStyle::Secondary,
                        p,
                    )
                    .clicked()
                    {
                        close = true;
                    }
                    ui.add_space(4.);
                    ui.label(
                        egui::RichText::new(t("录屏编辑", "Edit Recording"))
                            .size(16.)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if mac_icon_btn(
                            ui,
                            IconKind::Folder,
                            t("打开所在文件夹", "Show in Explorer"),
                            false,
                            p,
                        )
                        .clicked()
                        {
                            editor.pause();
                            reveal_file_in_file_manager(&editor.path);
                        }
                        let name = editor
                            .path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy();
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(name.as_ref())
                                    .color(p.text_secondary)
                                    .size(12.),
                            )
                            .truncate(),
                        )
                        .on_hover_text(editor.path.display().to_string());
                    });
                });
                ui.add_space(10.);
                let (stage, click) = ui.allocate_exact_size(
                    Vec2::new(
                        ui.available_width(),
                        (ui.available_height() - 181.).max(100.),
                    ),
                    Sense::click(),
                );
                ui.painter()
                    .rect_filled(stage, 8, Color32::from_rgb(21, 23, 28));
                if let Some(tex) = &editor.preview {
                    let size = tex.resolution_vec2();
                    let scale = ((stage.width() - 8.) / size.x).min((stage.height() - 8.) / size.y);
                    let dest = Rect::from_center_size(stage.center(), size * scale);
                    ui.painter().image(
                        tex.id(),
                        dest,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                        Color32::WHITE,
                    );
                } else {
                    ui.painter().text(
                        stage.center(),
                        egui::Align2::CENTER_CENTER,
                        if editor.status.is_empty() {
                            t("正在载入…", "Loading…")
                        } else {
                            t("无法预览", "Preview unavailable")
                        },
                        FontId::proportional(14.),
                        Color32::LIGHT_GRAY,
                    );
                }
                if ready && click.clicked() {
                    editor.toggle_play(&ctx);
                }
                ui.add_space(6.);
                ui.horizontal(|ui| {
                    let label = if editor.playing.is_some() {
                        t("暂停", "Pause")
                    } else {
                        t("播放", "Play")
                    };
                    if mac_button_enabled(ui, ready, label, MacBtnStyle::Secondary, p).clicked() {
                        editor.toggle_play(&ctx);
                    }
                    ui.monospace(format!(
                        "{} / {}",
                        clock(editor.playhead),
                        clock(editor.duration)
                    ));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if mac_button_enabled(
                            ui,
                            ready && editor.changed(),
                            t("重置", "Reset"),
                            MacBtnStyle::Ghost,
                            p,
                        )
                        .clicked()
                        {
                            editor.pause();
                            editor.trim = 0..editor.duration;
                            editor.quality = Quality::Original;
                            editor.playhead = 0;
                            editor.status.clear();
                            ctx.request_repaint();
                        }
                        ui.label(
                            egui::RichText::new(format!(
                                "{} × {}  ·  {}",
                                editor.size.0,
                                editor.size.1,
                                clock(editor.trim.end - editor.trim.start)
                            ))
                            .size(12.)
                            .color(p.text_secondary),
                        );
                    });
                });
                editor.timeline(ui, p);
                ui.horizontal(|ui| {
                    ui.monospace(clock(editor.trim.start));
                    let label = if editor.status.is_empty() {
                        t(
                            "拖动蓝色手柄选择保留片段",
                            "Drag the blue handles to select a clip",
                        )
                    } else {
                        &editor.status
                    };
                    let w = (ui.available_width() - 74.).max(80.);
                    ui.allocate_ui_with_layout(
                        Vec2::new(w, 18.),
                        egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                        |ui| {
                            ui.set_width(w);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(label)
                                        .size(11.5)
                                        .color(p.text_secondary),
                                )
                                .truncate(),
                            )
                            .on_hover_text(label);
                        },
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.monospace(clock(editor.trim.end));
                    });
                });
                ui.add_space(5.);
                ui.separator();
                ui.add_space(5.);
                ui.horizontal(|ui| {
                    if editor.confirm_delete {
                        ui.label(t(
                            "确定删除这份录屏文件？",
                            "Delete this recording from disk?",
                        ));
                        if mac_button(ui, t("取消", "Cancel"), MacBtnStyle::Secondary, p).clicked()
                        {
                            editor.confirm_delete = false;
                        }
                        if mac_button(ui, t("删除文件", "Delete File"), MacBtnStyle::Danger, p)
                            .clicked()
                        {
                            delete = true;
                        }
                    } else if editor.busy {
                        ui.spinner();
                        ui.label(t("正在处理录屏，请稍候…", "Processing recording…"));
                    } else {
                        let mut options = vec![(t("原尺寸", "Original"), Quality::Original)];
                        if editor.is_gif() {
                            let longest = editor.size.0.max(editor.size.1);
                            if longest > 720 {
                                options.push(("720px", Quality::Standard));
                            }
                            if longest > 480 {
                                options.push(("480px", Quality::Compact));
                            }
                        } else {
                            options.push(("720p", Quality::Standard));
                            options.push((t("轻量", "Compact"), Quality::Compact));
                        }
                        let action = if options.len() > 1 {
                            segmented_control(ui, &mut editor.quality, &options, p, false);
                            t("裁剪 / 压缩", "Trim / Compress")
                        } else {
                            t("裁剪", "Trim")
                        };
                        if mac_button_enabled(
                            ui,
                            ready && editor.changed(),
                            action,
                            MacBtnStyle::Secondary,
                            p,
                        )
                        .on_hover_text(t("生成编辑后的副本", "Create an edited copy"))
                        .clicked()
                        {
                            editor.export(false);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if mac_button_enabled(
                                ui,
                                ready,
                                t("另存为…", "Save As…"),
                                MacBtnStyle::Primary,
                                p,
                            )
                            .clicked()
                            {
                                editor.export(true);
                            }
                            if mac_button_enabled(
                                ui,
                                !editor.changed(),
                                t("复制文件", "Copy File"),
                                MacBtnStyle::Secondary,
                                p,
                            )
                            .on_hover_text(t(
                                "有修改时请先导出副本",
                                "Export pending edits before copying",
                            ))
                            .clicked()
                            {
                                editor.status =
                                    match self.platform.copy_file_to_clipboard(&editor.path) {
                                        Ok(()) => t("文件已复制", "File copied").into(),
                                        Err(e) => e.to_string(),
                                    };
                            }
                            if ready
                                && mac_icon_btn(
                                    ui,
                                    IconKind::Trash,
                                    t("删除录屏", "Delete recording"),
                                    true,
                                    p,
                                )
                                .clicked()
                            {
                                editor.pause();
                                editor.confirm_delete = true;
                            }
                        });
                    }
                });
            });
        if delete {
            editor.confirm_delete = false;
            editor.busy = editor.tx.send(Request::Delete).is_ok();
            if !editor.busy {
                editor.status = t("删除失败", "Delete failed").into();
            }
        }
        if !close || editor.busy {
            self.editor = Some(editor);
        }
        if close || delete {
            ctx.request_repaint();
        }
    }
}
