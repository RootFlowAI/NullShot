use platform_api::RecordingConfig;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient,
    IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, WAVE_FORMAT_PCM,
    eCapture, eConsole, eRender,
};
use windows::Win32::Media::MediaFoundation::{
    IMFSinkWriter, MFAudioFormat_AAC, MFAudioFormat_PCM, MFCreateMediaType, MFCreateMemoryBuffer,
    MFCreateSample, MFMediaType_Audio, MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
    MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
    MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::{HSTRING, Result};

const RATE: u32 = 48_000;
const CHANNELS: u32 = 2;
const FRAME_BYTES: u32 = CHANNELS * 2;

struct Input {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    pending: std::collections::VecDeque<i16>,
}

impl Input {
    fn open(devices: &IMMDeviceEnumerator, loopback: bool, id: Option<&str>) -> Result<Self> {
        unsafe {
            let device = match id {
                Some(id) => devices.GetDevice(&HSTRING::from(id))?,
                None => devices.GetDefaultAudioEndpoint(if loopback { eRender } else { eCapture }, eConsole)?,
            };
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM as u16,
                nChannels: CHANNELS as u16,
                nSamplesPerSec: RATE,
                nAvgBytesPerSec: RATE * FRAME_BYTES,
                nBlockAlign: FRAME_BYTES as u16,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            let mut flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            if loopback {
                flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
            }
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 5_000_000, 0, &format, None)?;
            let capture = client.GetService()?;
            Ok(Self { client, capture, pending: Default::default() })
        }
    }

    fn drain(&mut self) -> Result<()> {
        let samples = &mut self.pending;
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let mut data = std::ptr::null_mut();
                let mut frames = 0;
                let mut flags = 0;
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let len = frames as usize * CHANNELS as usize;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    samples.resize(samples.len() + len, 0);
                } else {
                    samples.extend(std::slice::from_raw_parts(data.cast::<i16>(), len));
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        unsafe { let _ = self.client.Stop(); }
    }
}

pub(crate) struct AudioTrack {
    inputs: Vec<Input>,
    stream: u32,
    frames: u64,
    mix: Vec<i16>,
}

impl AudioTrack {
    pub fn create(config: &RecordingConfig, writer: &IMFSinkWriter) -> Result<Option<Self>> {
        if !config.capture_system_audio && !config.capture_microphone {
            return Ok(None);
        }
        unsafe {
            let devices = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let mut inputs = Vec::new();
            if config.capture_system_audio {
                inputs.push(Input::open(&devices, true, None)?);
            }
            if config.capture_microphone {
                inputs.push(Input::open(&devices, false, config.microphone_device_id.as_deref())?);
            }
            let aac = MFCreateMediaType()?;
            let pcm = MFCreateMediaType()?;
            for ty in [&aac, &pcm] {
                ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                ty.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, CHANNELS)?;
                ty.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
                ty.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            }
            aac.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
            aac.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 20_000)?;
            pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, FRAME_BYTES)?;
            pcm.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * FRAME_BYTES)?;
            let stream = writer.AddStream(&aac)?;
            writer.SetInputMediaType(stream, &pcm, None)?;
            Ok(Some(Self { inputs, stream, frames: 0, mix: Vec::new() }))
        }
    }

    pub fn set_paused(&mut self, paused: bool) -> Result<()> {
        for input in &mut self.inputs {
            unsafe {
                if paused {
                    input.client.Stop()?;
                    input.client.Reset()?;
                    input.pending.clear();
                } else {
                    input.client.Start()?;
                }
            }
        }
        Ok(())
    }

    // Loopback provides no packets when the desktop is quiet. Fill those gaps
    // with silence on the video timeline, excluding paused time from both tracks.
    pub fn write_until(&mut self, writer: &IMFSinkWriter, end_hns: i64) -> Result<()> {
        let target = end_hns as u64 * RATE as u64 / 10_000_000;
        let frames = target.saturating_sub(self.frames);
        if frames == 0 { return Ok(()); }
        self.mix.clear();
        self.mix.resize(frames as usize * CHANNELS as usize, 0);
        for input in &mut self.inputs {
            input.drain()?;
            // WASAPI packets straddle video frames. Carry excess PCM forward
            // instead of discarding the start of each packet at frame boundaries.
            let available = self.mix.len().min(input.pending.len());
            for (out, sample) in self.mix.iter_mut().zip(input.pending.drain(..available)) {
                *out = out.saturating_add(sample);
            }
        }
        unsafe {
            let len = (frames * FRAME_BYTES as u64) as u32;
            let buffer = MFCreateMemoryBuffer(len)?;
            let mut ptr = std::ptr::null_mut();
            buffer.Lock(&mut ptr, None, None)?;
            std::ptr::copy_nonoverlapping(self.mix.as_ptr().cast::<u8>(), ptr, len as usize);
            buffer.Unlock()?;
            buffer.SetCurrentLength(len)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            let start = (self.frames * 10_000_000 / RATE as u64) as i64;
            sample.SetSampleTime(start)?;
            sample.SetSampleDuration((target * 10_000_000 / RATE as u64) as i64 - start)?;
            writer.WriteSample(self.stream, &sample)?;
        }
        self.frames = target;
        Ok(())
    }
}
