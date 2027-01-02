use crate::capture::capture_physical_rect;
use crate::displays::find_monitor_by_id;
use platform_api::{
    LiveRedactionZone, PhysicalRect, PlatformError, PlatformResult, RecordingConfig, RecordingFormat,
    RecordingStatus, RgbaImage,
};
use std::fs::File;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFSinkWriter, MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE,
    MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_PIXEL_ASPECT_RATIO,
    MF_MT_SUBTYPE, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_VERSION, MFCreateAttributes,
    MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL,
    MFMediaType_Video, MFSTARTUP_NOSOCKET, MFStartup, MFVideoFormat_H264, MFVideoFormat_RGB32,
    MFVideoInterlace_Progressive, MFShutdown,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
use windows::core::HSTRING;

pub(crate) struct MediaSession {
    initialized_com: bool,
}

impl MediaSession {
    pub fn start() -> PlatformResult<Self> {
        unsafe {
            let initialized_com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) {
                if initialized_com { CoUninitialize(); }
                return Err(PlatformError::RecordingFailed(format!("MFStartup failed: {e}")));
            }
            Ok(Self { initialized_com })
        }
    }
}

impl Drop for MediaSession {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            if self.initialized_com { CoUninitialize(); }
        }
    }
}

struct ActiveRecorder {
    stop_flag: Arc<AtomicBool>,
    pause_flag: Arc<AtomicBool>,
    frames_written: Arc<AtomicU64>,
    elapsed_ms: Arc<AtomicU64>,
    output_path: PathBuf,
    worker: JoinHandle<PlatformResult<()>>,
}

pub struct WindowsRecorder {
    active: Mutex<Option<ActiveRecorder>>,
}

impl WindowsRecorder {
    pub fn new() -> Self {
        Self {
            active: Mutex::new(None),
        }
    }

    pub fn start(&self, config: RecordingConfig) -> PlatformResult<()> {
        let mut guard = self
            .active
            .lock()
            .map_err(|_| PlatformError::RecordingFailed("Recorder lock poisoned".into()))?;
        if guard.is_some() {
            return Err(PlatformError::RecordingFailed(
                "A recording session is already in progress".into(),
            ));
        }

        let mon = find_monitor_by_id(config.display_id)?;
        let scale = mon.info.scale_factor.max(1.0);
        let mut region = PhysicalRect::new(
            (config.logical_x * scale).round() as i32,
            (config.logical_y * scale).round() as i32,
            (config.logical_width * scale).round() as u32,
            (config.logical_height * scale).round() as u32,
        )
        .clamp_to(mon.phys_width, mon.phys_height);
        // Align H.264 inward so the encoder never sees pixels outside the selection.
        if config.format == RecordingFormat::Mp4 {
            region.width &= !1;
            region.height &= !1;
        }
        let phys_x = mon.phys_left + region.x;
        let phys_y = mon.phys_top + region.y;
        let (phys_w, phys_h) = (region.width, region.height);
        if phys_w < 16 || phys_h < 16 {
            return Err(PlatformError::RecordingFailed(
                "Recording region must be at least 16 × 16 pixels".into(),
            ));
        }

        if let Some(parent) = config.output_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let stop_flag = Arc::new(AtomicBool::new(false));
        let pause_flag = Arc::new(AtomicBool::new(false));
        let frames_written = Arc::new(AtomicU64::new(0));
        let elapsed_ms = Arc::new(AtomicU64::new(0));
        let out_path = config.output_path.clone();

        let stop_c = stop_flag.clone();
        let pause_c = pause_flag.clone();
        let frames_c = frames_written.clone();
        let elapsed_c = elapsed_ms.clone();

        let worker = thread::spawn(move || {
            match config.format {
                RecordingFormat::Mp4 => run_mp4_recorder(
                    config,
                    phys_x,
                    phys_y,
                    phys_w,
                    phys_h,
                    scale,
                    stop_c,
                    pause_c,
                    frames_c,
                    elapsed_c,
                ),
                RecordingFormat::Gif => run_gif_recorder(
                    config,
                    phys_x,
                    phys_y,
                    phys_w,
                    phys_h,
                    scale,
                    stop_c,
                    pause_c,
                    frames_c,
                    elapsed_c,
                ),
            }
        });

        *guard = Some(ActiveRecorder {
            stop_flag,
            pause_flag,
            frames_written,
            elapsed_ms,
            output_path: out_path,
            worker,
        });
        Ok(())
    }

    pub fn pause(&self) -> PlatformResult<()> {
        let guard = self
            .active
            .lock()
            .map_err(|_| PlatformError::RecordingFailed("Recorder lock poisoned".into()))?;
        if let Some(rec) = guard.as_ref() {
            rec.pause_flag.store(true, Ordering::SeqCst);
            Ok(())
        } else {
            Err(PlatformError::RecordingFailed("No active recording".into()))
        }
    }

    pub fn resume(&self) -> PlatformResult<()> {
        let guard = self
            .active
            .lock()
            .map_err(|_| PlatformError::RecordingFailed("Recorder lock poisoned".into()))?;
        if let Some(rec) = guard.as_ref() {
            rec.pause_flag.store(false, Ordering::SeqCst);
            Ok(())
        } else {
            Err(PlatformError::RecordingFailed("No active recording".into()))
        }
    }

    pub fn stop(&self) -> PlatformResult<PathBuf> {
        let active = {
            let mut guard = self
                .active
                .lock()
                .map_err(|_| PlatformError::RecordingFailed("Recorder lock poisoned".into()))?;
            guard
                .take()
                .ok_or_else(|| PlatformError::RecordingFailed("No active recording".into()))?
        };
        active.stop_flag.store(true, Ordering::SeqCst);
        active.worker.join().map_err(|_| PlatformError::RecordingFailed("Recorder stopped unexpectedly".into()))??;
        if active.frames_written.load(Ordering::Relaxed) == 0 {
            return Err(PlatformError::RecordingFailed("No frames captured".into()));
        }
        Ok(active.output_path)
    }

    pub fn status(&self) -> RecordingStatus {
        let guard = match self.active.lock() {
            Ok(g) => g,
            Err(_) => {
                return RecordingStatus {
                    is_recording: false,
                    is_paused: false,
                    elapsed_ms: 0,
                    frames_written: 0,
                    output_path: None,
                };
            }
        };
        if let Some(rec) = guard.as_ref() {
            RecordingStatus {
                is_recording: !rec.worker.is_finished(),
                is_paused: rec.pause_flag.load(Ordering::Relaxed),
                elapsed_ms: rec.elapsed_ms.load(Ordering::Relaxed),
                frames_written: rec.frames_written.load(Ordering::Relaxed),
                output_path: Some(rec.output_path.clone()),
            }
        } else {
            RecordingStatus {
                is_recording: false,
                is_paused: false,
                elapsed_ms: 0,
                frames_written: 0,
                output_path: None,
            }
        }
    }
}

fn pack_u64(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | (lo as u64)
}

fn apply_frame_overlays(
    frame: &mut RgbaImage,
    phys_x: i32,
    phys_y: i32,
    redactions: &[LiveRedactionZone],
    watermark: Option<&RgbaImage>,
    show_cursor: bool,
    show_clicks: bool,
) {
    // 1. Live Redaction Zones (zero-info solid block or quantized mosaic burned pre-encode!)
    for z in redactions {
        let r = z.rect.clamp_to(frame.width, frame.height);
        if r.is_empty() {
            continue;
        }
        if z.fake_mosaic {
            let block = 14u32;
            let mut y = r.y as u32;
            while y < r.bottom() as u32 {
                let mut x = r.x as u32;
                while x < r.right() as u32 {
                    let h = ((x as u64).wrapping_mul(0x9e3779b97f4a7c15)
                        ^ (y as u64).wrapping_mul(0xbf58476d1ce4e5b9))
                        >> 56;
                    let shade = (28 + (h as u8 % 52)).clamp(20, 96);
                    let col = [shade, shade + 2, shade + 6, 255];
                    for by in y..(y + block).min(r.bottom() as u32) {
                        for bx in x..(x + block).min(r.right() as u32) {
                            frame.set_pixel(bx, by, col);
                        }
                    }
                    x += block;
                }
                y += block;
            }
        } else {
            for y in r.y as u32..r.bottom() as u32 {
                for x in r.x as u32..r.right() as u32 {
                    frame.set_pixel(x, y, z.rgba);
                }
            }
        }
    }

    // 2. Pre-rendered visible watermark overlay
    if let Some(wm) = watermark {
        let mw = wm.width.min(frame.width);
        let mh = wm.height.min(frame.height);
        for y in 0..mh {
            for x in 0..mw {
                let src = wm.get_pixel(x, y);
                let a = src[3] as u32;
                if a == 0 {
                    continue;
                }
                let dst = frame.get_pixel(x, y);
                let inv = 255 - a;
                let out = [
                    ((src[0] as u32 * a + dst[0] as u32 * inv) / 255) as u8,
                    ((src[1] as u32 * a + dst[1] as u32 * inv) / 255) as u8,
                    ((src[2] as u32 * a + dst[2] as u32 * inv) / 255) as u8,
                    255,
                ];
                frame.set_pixel(x, y, out);
            }
        }
    }

    // 3. Optional cursor + mouse-click highlight ring
    if show_cursor || show_clicks {
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_ok() {
            let cx = pt.x - phys_x;
            let cy = pt.y - phys_y;
            if cx >= 0 && cy >= 0 && cx < frame.width as i32 && cy < frame.height as i32 {
                let pressed = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
                if show_clicks && pressed {
                    draw_circle_ring(frame, cx, cy, 16, 3, [0, 122, 255, 220]);
                }
                if show_cursor {
                    draw_circle_filled(frame, cx, cy, 5, [255, 255, 255, 240]);
                    draw_circle_ring(frame, cx, cy, 6, 2, [20, 22, 28, 240]);
                }
            }
        }
    }
}

fn draw_circle_filled(img: &mut RgbaImage, cx: i32, cy: i32, r: i32, col: [u8; 4]) {
    let r2 = r * r;
    for dy in -r..=r {
        for dx in -r..=r {
            if dx * dx + dy * dy <= r2 {
                let x = cx + dx;
                let y = cy + dy;
                if x >= 0 && y >= 0 && x < img.width as i32 && y < img.height as i32 {
                    img.set_pixel(x as u32, y as u32, col);
                }
            }
        }
    }
}

fn draw_circle_ring(img: &mut RgbaImage, cx: i32, cy: i32, r: i32, thickness: i32, col: [u8; 4]) {
    let r_out2 = r * r;
    let r_in = (r - thickness).max(0);
    let r_in2 = r_in * r_in;
    for dy in -r..=r {
        for dx in -r..=r {
            let d2 = dx * dx + dy * dy;
            if d2 <= r_out2 && d2 >= r_in2 {
                let x = cx + dx;
                let y = cy + dy;
                if x >= 0 && y >= 0 && x < img.width as i32 && y < img.height as i32 {
                    img.set_pixel(x as u32, y as u32, col);
                }
            }
        }
    }
}

pub(crate) fn video_writer(
    path: &std::path::Path,
    width: u32,
    height: u32,
    fps: u32,
    bitrate: u32,
) -> PlatformResult<(IMFSinkWriter, u32)> {
    unsafe {
        let mut attrs_opt: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs_opt, 1)
            .map_err(|e| PlatformError::RecordingFailed(format!("MFCreateAttributes failed: {e}")))?;
        if let Some(attrs) = attrs_opt.as_ref() {
            let _ = attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1);
        }

        let url = HSTRING::from(path.as_os_str());
        let writer: IMFSinkWriter =
            MFCreateSinkWriterFromURL(&url, None, attrs_opt.as_ref())
                .map_err(|e| PlatformError::RecordingFailed(format!("MFCreateSinkWriterFromURL failed: {e}")))?;

        // Output H.264 stream
        let out_type = MFCreateMediaType()
            .map_err(|e| PlatformError::RecordingFailed(format!("MFCreateMediaType(out) failed: {e}")))?;
        out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(|e| PlatformError::RecordingFailed(e.to_string()))?;
        out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264).map_err(|e| PlatformError::RecordingFailed(e.to_string()))?;
        out_type.SetUINT32(&MF_MT_AVG_BITRATE, bitrate).map_err(|e| PlatformError::RecordingFailed(e.to_string()))?;
        out_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(|e| PlatformError::RecordingFailed(e.to_string()))?;
        out_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(width, height)).map_err(|e| PlatformError::RecordingFailed(e.to_string()))?;
        out_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps, 1)).map_err(|e| PlatformError::RecordingFailed(e.to_string()))?;
        out_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64(1, 1)).map_err(|e| PlatformError::RecordingFailed(e.to_string()))?;

        let stream_index = writer
            .AddStream(&out_type)
            .map_err(|e| PlatformError::RecordingFailed(format!("AddStream(H264) failed: {e}")))?;

        // Input RGB32 (BGRA) stream — top-down stride = width * 4
        let in_type = MFCreateMediaType()
            .map_err(|e| PlatformError::RecordingFailed(format!("MFCreateMediaType(in) failed: {e}")))?;
        in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(|e| PlatformError::RecordingFailed(e.to_string()))?;
        in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).map_err(|e| PlatformError::RecordingFailed(e.to_string()))?;
        in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(|e| PlatformError::RecordingFailed(e.to_string()))?;
        in_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(width, height)).map_err(|e| PlatformError::RecordingFailed(e.to_string()))?;
        in_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps, 1)).map_err(|e| PlatformError::RecordingFailed(e.to_string()))?;
        in_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64(1, 1)).map_err(|e| PlatformError::RecordingFailed(e.to_string()))?;
        in_type.SetUINT32(&MF_MT_DEFAULT_STRIDE, width * 4).map_err(|e| PlatformError::RecordingFailed(e.to_string()))?;

        writer
            .SetInputMediaType(stream_index, &in_type, None)
            .map_err(|e| PlatformError::RecordingFailed(format!("SetInputMediaType failed: {e}")))?;
        Ok((writer, stream_index))
    }
}

pub(crate) fn write_video_frame(
    writer: &IMFSinkWriter,
    stream_index: u32,
    pixels: &[u8],
    pts_hns: i64,
    frame_dur_hns: i64,
) -> windows::core::Result<()> {
    unsafe {
        let byte_len = pixels.len() as u32;
        let buffer = MFCreateMemoryBuffer(byte_len)?;
        let mut dst_ptr = std::ptr::null_mut();
        buffer.Lock(&mut dst_ptr, None, None)?;
        let dst = std::slice::from_raw_parts_mut(dst_ptr, byte_len as usize);
        for (d, s) in dst.chunks_exact_mut(4).zip(pixels.chunks_exact(4)) {
            d.copy_from_slice(&[s[2], s[1], s[0], 255]);
        }
        buffer.Unlock()?;
        buffer.SetCurrentLength(byte_len)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime(pts_hns)?;
        sample.SetSampleDuration(frame_dur_hns)?;
        writer.WriteSample(stream_index, &sample)?;
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn run_mp4_recorder(
    config: RecordingConfig,
    phys_x: i32,
    phys_y: i32,
    width: u32,
    height: u32,
    scale: f32,
    stop_flag: Arc<AtomicBool>,
    pause_flag: Arc<AtomicBool>,
    frames_written: Arc<AtomicU64>,
    elapsed_ms: Arc<AtomicU64>,
) -> PlatformResult<()> {
    unsafe {
        let _media = MediaSession::start()?;

        let fps = config.fps.clamp(10, 60);
        let bitrate = ((width as u64 * height as u64 * fps as u64) / 14).clamp(2_500_000, 18_000_000) as u32;
        let (writer, stream_index) = video_writer(&config.output_path, width, height, fps, bitrate)?;
        let audio_error = |e: windows::core::Error| PlatformError::RecordingFailed(format!("Audio: {e}"));
        let mut audio = crate::audio::AudioTrack::create(&config, &writer).map_err(audio_error)?;
        writer
            .BeginWriting()
            .map_err(|e| PlatformError::RecordingFailed(format!("BeginWriting failed: {e}")))?;

        let frame_dur_hns: i64 = 10_000_000 / fps as i64;
        let frame_interval = Duration::from_secs_f64(1.0 / fps as f64);
        let mut pts_hns: i64 = 0;
        let mut previous_tick = None;
        let mut next_tick = Instant::now();
        let mut paused = true;

        while !stop_flag.load(Ordering::Relaxed) {
            let pause_requested = pause_flag.load(Ordering::Relaxed);
            if paused != pause_requested {
                paused = pause_requested;
                if paused && previous_tick.is_some() {
                    pts_hns += frame_dur_hns;
                }
                previous_tick = None;
                if let Some(track) = &mut audio {
                    track.set_paused(paused).map_err(audio_error)?;
                }
            }
            if paused {
                thread::sleep(Duration::from_millis(25));
                next_tick = Instant::now();
                continue;
            }

            let tick = Instant::now();
            if let Some(previous) = previous_tick {
                let elapsed = tick.duration_since(previous);
                pts_hns += (elapsed.as_nanos() / 100) as i64;
            }
            previous_tick = Some(tick);
            let mut frame = capture_physical_rect(phys_x, phys_y, width, height, scale)?;
            apply_frame_overlays(
                &mut frame,
                phys_x,
                phys_y,
                &config.live_redactions,
                config.watermark_overlay.as_ref(),
                config.show_cursor,
                config.show_mouse_clicks,
            );

            let failed = |e: windows::core::Error| PlatformError::RecordingFailed(e.to_string());
            write_video_frame(&writer, stream_index, &frame.pixels, pts_hns, frame_dur_hns)
                .map_err(failed)?;
            if let Some(track) = &mut audio {
                track.write_until(&writer, pts_hns).map_err(audio_error)?;
            }
            frames_written.fetch_add(1, Ordering::Relaxed);
            elapsed_ms.store(((pts_hns + frame_dur_hns) / 10_000) as u64, Ordering::Relaxed);

            next_tick += frame_interval;
            let now = Instant::now();
            if next_tick > now {
                thread::sleep(next_tick - now);
            } else {
                next_tick = now;
            }
        }

        if let Some(mut track) = audio {
            let end = if paused { pts_hns } else { pts_hns + frame_dur_hns };
            track.write_until(&writer, end).map_err(audio_error)?;
        }
        writer.Finalize().map_err(|e| PlatformError::RecordingFailed(format!("Finalize failed: {e}")))?;
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn run_gif_recorder(
    config: RecordingConfig,
    phys_x: i32,
    phys_y: i32,
    width: u32,
    height: u32,
    scale: f32,
    stop_flag: Arc<AtomicBool>,
    pause_flag: Arc<AtomicBool>,
    frames_written: Arc<AtomicU64>,
    elapsed_ms: Arc<AtomicU64>,
) -> PlatformResult<()> {
    let fps = config.fps.clamp(8, 20);
    let max_dim = 1080.0f32;
    let ratio = if width.max(height) as f32 > max_dim {
        max_dim / width.max(height) as f32
    } else {
        1.0
    };
    let out_w = ((width as f32 * ratio).round() as u16).max(16);
    let out_h = ((height as f32 * ratio).round() as u16).max(16);

    let file = File::create(&config.output_path)?;
    let mut encoder = gif::Encoder::new(file, out_w, out_h, &[])
        .map_err(|e| PlatformError::RecordingFailed(format!("GIF encoder init failed: {e}")))?;
    encoder
        .set_repeat(gif::Repeat::Infinite)
        .map_err(|e| PlatformError::RecordingFailed(format!("GIF repeat failed: {e}")))?;

    let frame_interval = Duration::from_secs_f64(1.0 / fps as f64);
    let mut total_cs = 0;
    let mut count = 0u64;
    let mut next_tick = Instant::now();

    while !stop_flag.load(Ordering::Relaxed) {
        if pause_flag.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(25));
            next_tick = Instant::now();
            continue;
        }

        let mut frame = capture_physical_rect(phys_x, phys_y, width, height, scale)?;
        apply_frame_overlays(
            &mut frame,
            phys_x,
            phys_y,
            &config.live_redactions,
            config.watermark_overlay.as_ref(),
            config.show_cursor,
            config.show_mouse_clicks,
        );

        let mut buf = if out_w as u32 == width && out_h as u32 == height {
            frame.pixels
        } else {
            let mut resized = vec![0u8; (out_w as usize) * (out_h as usize) * 4];
            for y in 0..out_h as u32 {
                let sy = ((y as f32 / ratio) as u32).min(height - 1);
                for x in 0..out_w as u32 {
                    let sx = ((x as f32 / ratio) as u32).min(width - 1);
                    let p = frame.get_pixel(sx, sy);
                    let di = ((y as usize) * (out_w as usize) + (x as usize)) * 4;
                    resized[di..di + 4].copy_from_slice(&p);
                }
            }
            resized
        };

        let mut gf = gif::Frame::from_rgba_speed(out_w, out_h, &mut buf, 10);
        count += 1;
        let next_cs = (count * 100 + fps as u64 / 2) / fps as u64;
        gf.delay = (next_cs - total_cs) as u16;
        encoder.write_frame(&gf).map_err(|e| PlatformError::RecordingFailed(e.to_string()))?;
        total_cs = next_cs;
        frames_written.store(count, Ordering::Relaxed);
        elapsed_ms.store(total_cs * 10, Ordering::Relaxed);

        next_tick += frame_interval;
        let now = Instant::now();
        if next_tick > now {
            thread::sleep(next_tick - now);
        } else {
            next_tick = now;
        }
    }

    encoder.into_inner()?;
    Ok(())
}
