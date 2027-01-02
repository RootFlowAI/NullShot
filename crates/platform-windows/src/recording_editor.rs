//! Local playback and export of NullShot recordings. Keep each decoder on its worker thread.
use crate::recorder::MediaSession;
use image::{RgbaImage, imageops};
use std::fs::File;
use std::ops::Range;
use std::path::{Path, PathBuf};
use windows::Foundation::TimeSpan;
use windows::Media::Playback::MediaPlayer;
use windows::Storage::StorageFile;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
use windows::core::{GUID, HSTRING};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Original,
    Standard,
    Compact,
}

pub struct Recording {
    pub duration_ms: u64,
    pub size: (u32, u32),
    source: Source,
    path: PathBuf,
}

enum Source {
    Mp4(Video),
    Gif(Animation),
}

impl Recording {
    pub fn open(path: &Path) -> Result<Self> {
        let path = std::path::absolute(path)?;
        let (source, duration_ms, size) = if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"))
        {
            let gif = Animation::open(&path)?;
            let duration = *gif.ends.last().ok_or("Empty GIF")?;
            let size = (gif.frames[0].width as u32, gif.frames[0].height as u32);
            (Source::Gif(gif), duration, size)
        } else {
            let video = Video::open(&path)?;
            let duration = video.duration_ms;
            let size = video.size;
            (Source::Mp4(video), duration, size)
        };
        if duration_ms == 0 {
            return Err("Empty recording".into());
        }
        Ok(Self {
            duration_ms,
            size,
            source,
            path,
        })
    }

    pub fn preview(&mut self, at_ms: u64) -> Result<RgbaImage> {
        let at = at_ms.min(self.duration_ms - 1);
        let frame = match &mut self.source {
            Source::Mp4(video) => video.frame(at)?,
            Source::Gif(gif) => gif.frame(gif.ends.partition_point(|end| *end <= at))?,
        };
        let (w, h) = fit(self.size, (960, 540));
        Ok(if frame.dimensions() == (w, h) {
            frame
        } else {
            imageops::thumbnail(&frame, w, h)
        })
    }

    pub fn audio(&mut self, position: Option<u64>) -> Result<()> {
        let Source::Mp4(video) = &mut self.source else {
            return Ok(());
        };
        if let Some(ms) = position
            && video.has_audio
        {
            if video.player.is_none() {
                let player = MediaPlayer::new()?;
                player.SetAutoPlay(false)?;
                let file =
                    StorageFile::GetFileFromPathAsync(&HSTRING::from(self.path.as_os_str()))?
                        .join()?;
                player.SetFileSource(&file)?;
                video.player = Some(player);
            }
            if let Some(player) = &video.player {
                player.PlaybackSession()?.SetPosition(time(ms))?;
                player.Play()?;
            }
        } else if let Some(player) = &video.player {
            player.Pause()?;
        }
        Ok(())
    }

    /// Write to a private sibling first, then publish the complete file in one rename.
    pub fn export(&mut self, output: &Path, range: Range<u64>, quality: Quality) -> Result<()> {
        let output = std::path::absolute(output)?;
        if range.is_empty() || range.end > self.duration_ms {
            return Err("Invalid time range".into());
        }
        if output.exists() && output.canonicalize()? == self.path.canonicalize()? {
            return Err("Choose a different file name".into());
        }
        let suffix = if matches!(self.source, Source::Gif(_)) {
            "gif"
        } else {
            "mp4"
        };
        if !output
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(suffix))
        {
            return Err(format!("Expected .{suffix}").into());
        }
        let temp = output.with_file_name(format!(
            ".nullshot-{}-{}.{suffix}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        File::create_new(&temp)?;
        let result = (|| -> Result<()> {
            if range == (0..self.duration_ms) && quality == Quality::Original {
                std::fs::copy(&self.path, &temp)?;
            } else {
                match &mut self.source {
                    Source::Mp4(video) => video.export(&self.path, &temp, range, quality)?,
                    Source::Gif(gif) => gif.export(&temp, range, quality)?,
                }
            }
            if temp.metadata()?.len() == 0 {
                return Err("Empty output".into());
            }
            std::fs::rename(&temp, &output)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(temp);
        }
        result
    }
}

fn fit((w, h): (u32, u32), (max_w, max_h): (u32, u32)) -> (u32, u32) {
    let ratio = (max_w as f64 / w as f64)
        .min(max_h as f64 / h as f64)
        .min(1.0);
    let scaled = |v: u32| ((v as f64 * ratio).round() as u32).max(1);
    (scaled(w), scaled(h))
}

// NullShot writes full-canvas GIF frames. Index compressed data for random
// access, decoding only the current frame rather than retaining every bitmap.
struct Animation {
    frames: Vec<gif::Frame<'static>>,
    ends: Vec<u64>,
    decoder: gif::streaming_decoder::FrameDecoder,
    palette: Vec<u8>,
}
impl Animation {
    fn open(path: &Path) -> Result<Self> {
        let mut options = gif::DecodeOptions::new();
        options.skip_frame_decoding(true);
        let reader = options.read_info(File::open(path)?)?;
        let size = (reader.width(), reader.height());
        let palette = reader.global_palette().unwrap_or_default().to_vec();
        let mut rgba = gif::DecodeOptions::new();
        rgba.set_color_output(gif::ColorOutput::RGBA);
        let mut decoder = gif::streaming_decoder::FrameDecoder::new(rgba);
        decoder.set_global_palette(palette.clone());
        let mut frames = Vec::new();
        let mut ends = Vec::new();
        let mut elapsed = 0;
        for frame in reader {
            let frame = frame?;
            if (frame.width, frame.height) != size || frame.left != 0 || frame.top != 0 {
                return Err("Expected a full-frame NullShot GIF".into());
            }
            elapsed += u64::from(frame.delay.max(1)) * 10;
            ends.push(elapsed);
            frames.push(frame);
        }
        Ok(Self {
            frames,
            ends,
            decoder,
            palette,
        })
    }
    fn frame(&mut self, index: usize) -> Result<RgbaImage> {
        let mut frame = self.frames[index].clone();
        self.decoder.decode_lzw_encoded_frame(&mut frame)?;
        RgbaImage::from_raw(
            frame.width.into(),
            frame.height.into(),
            frame.buffer.into_owned(),
        )
        .ok_or_else(|| "Invalid GIF frame".into())
    }
    fn export(&mut self, output: &Path, range: Range<u64>, quality: Quality) -> Result<()> {
        let size = (self.frames[0].width.into(), self.frames[0].height.into());
        let (w, h) = match quality {
            Quality::Original => size,
            Quality::Standard => fit(size, (720, 720)),
            Quality::Compact => fit(size, (480, 480)),
        };
        let mut writer =
            gif::Encoder::new(File::create(output)?, w as u16, h as u16, &self.palette)?;
        writer.set_repeat(gif::Repeat::Infinite)?;
        let mut start = 0;
        for index in 0..self.frames.len() {
            if start >= range.end {
                break;
            }
            let end = self.ends[index];
            let overlap = end.min(range.end).saturating_sub(start.max(range.start));
            start = end;
            if overlap == 0 {
                continue;
            }
            let delay = ((overlap + 5) / 10).max(1) as u16;
            if (w, h) == size {
                let mut frame = self.frames[index].clone();
                frame.delay = delay;
                writer.write_lzw_pre_encoded_frame(&frame)?;
            } else {
                let mut image =
                    imageops::resize(&self.frame(index)?, w, h, imageops::FilterType::Triangle);
                let mut frame = gif::Frame::from_rgba_speed(w as u16, h as u16, &mut image, 10);
                frame.delay = delay;
                writer.write_frame(&frame)?;
            }
        }
        writer.into_inner()?.sync_all()?;
        Ok(())
    }
}

fn time(ms: u64) -> TimeSpan {
    TimeSpan {
        Duration: ms as i64 * 10_000,
    }
}

struct Runtime;
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

struct Video {
    reader: IMFSourceReader,
    player: Option<MediaPlayer>,
    has_audio: bool,
    duration_ms: u64,
    size: (u32, u32),
    last: Option<(Range<u64>, IMFSample)>,
    _media: MediaSession,
    _runtime: Runtime,
}

impl Drop for Video {
    fn drop(&mut self) {
        if let Some(player) = &self.player {
            let _ = player.Close();
        }
    }
}

impl Video {
    const STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    fn open(path: &Path) -> Result<Self> {
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        let runtime = Runtime;
        let media = MediaSession::start()?;
        unsafe {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 1)?;
            let attrs = attrs.ok_or("No source attributes")?;
            attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &attrs)?;
            let duration = reader
                .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)?;
            let duration_ms = u64::try_from(&duration)?.div_ceil(10_000);
            let has_audio = reader
                .GetCurrentMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32)
                .is_ok();
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(Self::STREAM, true)?;
            let format = MFCreateMediaType()?;
            format.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            format.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(Self::STREAM, None, &format)?;
            let dimensions = reader
                .GetCurrentMediaType(Self::STREAM)?
                .GetUINT64(&MF_MT_FRAME_SIZE)?;
            let size = ((dimensions >> 32) as u32, dimensions as u32);
            Ok(Self {
                reader,
                player: None,
                has_audio,
                duration_ms,
                size,
                last: None,
                _media: media,
                _runtime: runtime,
            })
        }
    }
    fn frame(&mut self, ms: u64) -> Result<RgbaImage> {
        unsafe {
            if self
                .last
                .as_ref()
                .is_none_or(|(span, _)| ms < span.start || ms > span.end + 750)
            {
                // The AAC track can extend slightly beyond the final video frame.
                let seek = ms.min(self.duration_ms.saturating_sub(250));
                self.reader
                    .SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(time(seek).Duration))?;
                self.last = None;
            }
            while self.last.as_ref().is_none_or(|(span, _)| ms >= span.end) {
                let Some(sample) = read_sample(&self.reader, Self::STREAM)? else {
                    break;
                };
                let stamp = sample.GetSampleTime()?.max(0) as u64;
                let duration = sample.GetSampleDuration().unwrap_or(1).max(1) as u64;
                let span = stamp / 10_000..(stamp + duration).div_ceil(10_000);
                self.last = Some((span, sample));
            }
            let (_, sample) = self.last.as_ref().ok_or("Missing video frame")?;
            self.decode(sample)
        }
    }
    fn decode(&self, sample: &IMFSample) -> Result<RgbaImage> {
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (w, h) = self.size;
            let row = w as usize * 4;
            let mut pixels = vec![0; row * h as usize];
            let mut ptr = std::ptr::null_mut();
            let mut len = 0;
            buffer.Lock(&mut ptr, None, Some(&mut len))?;
            // H.264 may decode to a macroblock-aligned surface, even if the
            // reader advertises the visible width as its default RGB stride.
            let padded = w.next_multiple_of(16) as usize * 4;
            let stride = if len as usize == padded * h.next_multiple_of(16) as usize {
                padded
            } else {
                row
            };
            if (len as usize) < stride * h as usize {
                buffer.Unlock()?;
                return Err("Incomplete RGB32 frame".into());
            }
            let src = std::slice::from_raw_parts(ptr, len as usize);
            for (dst, line) in pixels.chunks_exact_mut(row).zip(src.chunks_exact(stride)) {
                dst.copy_from_slice(&line[..row]);
            }
            buffer.Unlock()?;
            for pixel in pixels.chunks_exact_mut(4) {
                pixel.swap(0, 2);
                pixel[3] = 255;
            }
            RgbaImage::from_raw(w, h, pixels).ok_or_else(|| "Invalid RGB32 frame".into())
        }
    }
    fn export(
        &mut self,
        input: &Path,
        output: &Path,
        range: Range<u64>,
        quality: Quality,
    ) -> Result<()> {
        const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let (bounds, bitrate) = match quality {
            Quality::Original => (self.size, 18_000_000),
            Quality::Standard => ((1280, 720), 2_500_000),
            Quality::Compact => ((854, 480), 750_000),
        };
        let (w, h) = fit(self.size, bounds);
        let (w, h) = ((w & !1).max(16), (h & !1).max(16));
        let start = time(range.start).Duration;
        let end = time(range.end).Duration;
        unsafe {
            let rate = self
                .reader
                .GetCurrentMediaType(Self::STREAM)?
                .GetUINT64(&MF_MT_FRAME_RATE)?;
            let source_fps = ((rate >> 32) as u32 / (rate as u32).max(1)).clamp(1, 60);
            let fps = match quality {
                Quality::Original => source_fps,
                Quality::Standard => source_fps.min(30),
                Quality::Compact => source_fps.min(20),
            };
            let target = (w as u64 * h as u64 * fps as u64 / 14).min(bitrate as u64) as u32;
            let bitrate = match quality {
                Quality::Original => target.max(2_500_000),
                Quality::Standard => target.max(400_000),
                Quality::Compact => target.max(160_000),
            };
            let (writer, stream) = crate::recorder::video_writer(output, w, h, fps, bitrate)?;
            // NullShot MP4s contain H.264 video and optionally AAC. Remux the
            // original AAC packets so recompressing video never degrades audio.
            let audio = if self.has_audio {
                let reader = MFCreateSourceReaderFromURL(&HSTRING::from(input.as_os_str()), None)?;
                reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
                reader.SetStreamSelection(AUDIO, true)?;
                let ty = reader.GetNativeMediaType(AUDIO, 0)?;
                let index = writer.AddStream(&ty)?;
                writer.SetInputMediaType(index, &ty, None)?;
                reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(start))?;
                Some((reader, index))
            } else {
                None
            };
            writer.BeginWriting()?;
            self.last = None;
            self.reader
                .SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(start))?;
            let mut audio_time = start;
            let mut next_frame = start;
            let interval = 10_000_000 / i64::from(fps);
            let mut wrote_frame = false;
            while let Some(sample) = read_sample(&self.reader, Self::STREAM)? {
                let pts = sample.GetSampleTime()?;
                if pts >= end {
                    break;
                }
                let duration = sample.GetSampleDuration().unwrap_or(interval);
                if pts + duration <= start
                    || (fps < source_fps && pts + duration / 2 < next_frame && wrote_frame)
                {
                    continue;
                }
                let begin = pts.max(start);
                let until = (pts + duration.max(interval)).min(end);
                next_frame = begin + interval;
                let frame = self.decode(&sample)?;
                let scaled = if self.size == (w, h) {
                    frame
                } else {
                    imageops::resize(&frame, w, h, imageops::FilterType::Triangle)
                };
                crate::recorder::write_video_frame(
                    &writer,
                    stream,
                    &scaled,
                    begin - start,
                    until - begin,
                )?;
                wrote_frame = true;
                if let Some((reader, index)) = &audio {
                    while audio_time < until {
                        let Some(packet) = read_sample(reader, AUDIO)? else {
                            audio_time = end;
                            break;
                        };
                        let timestamp = packet.GetSampleTime()?;
                        audio_time = timestamp + packet.GetSampleDuration()?;
                        if timestamp < start || timestamp >= end {
                            continue;
                        }
                        packet.SetSampleTime(timestamp - start)?;
                        packet.SetSampleDuration(audio_time.min(end) - timestamp)?;
                        writer.WriteSample(*index, &packet)?;
                    }
                }
            }
            if !wrote_frame {
                return Err("No video frames in range".into());
            }
            writer.Finalize()?;
        }
        Ok(())
    }
}

fn read_sample(reader: &IMFSourceReader, stream: u32) -> Result<Option<IMFSample>> {
    loop {
        let mut sample = None;
        let mut flags = 0;
        unsafe {
            reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
        }
        if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
            return Err("Decoder error".into());
        }
        if sample.is_some() || flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            return Ok(sample);
        }
    }
}
