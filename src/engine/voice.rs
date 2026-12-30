//! Windowed cutscene voice playback through the system output device.
//!
//! Only the windowed `--play --cutscene` path builds a [`VoicePlayer`]; the
//! headless path never touches this module, so a headless run never opens an
//! audio device. When the device cannot be opened the player stays silent and
//! the caller reports why. Playback is presentation only and never enters the
//! simulation or its digest.
//!
//! `lewton` decodes the shipped Ogg Vorbis voice file and `cpal` owns the
//! output stream; both are pure Rust and add no system libraries on Windows.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use cpal::SampleFormat;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

/// The interleaved buffer the audio thread drains.
#[derive(Default)]
struct Playback {
    samples: Vec<f32>,
    cursor: usize,
    playing: bool,
    /// How much is taken from it, and whether it waits.
    softer: f32,
    held: bool,
}

/// A silent-or-audible voice channel for the windowed cutscene.
pub struct VoicePlayer {
    /// The live output stream; dropping it closes the device.
    _stream: Option<cpal::Stream>,
    shared: Arc<Mutex<Playback>>,
    sample_rate: u32,
    channels: usize,
    enabled: bool,
}

impl VoicePlayer {
    /// Open the default output device unless muted.
    ///
    /// Returns the player and, when audio is unavailable, the exact reason.
    /// The caller prints it once and keeps the silent player.
    pub fn new(muted: bool) -> (Self, Option<String>) {
        let shared = Arc::new(Mutex::new(Playback::default()));
        if muted {
            return (
                Self {
                    _stream: None,
                    shared,
                    sample_rate: 0,
                    channels: 0,
                    enabled: false,
                },
                None,
            );
        }
        match open_stream(shared.clone()) {
            Ok((stream, sample_rate, channels)) => (
                Self {
                    _stream: Some(stream),
                    shared,
                    sample_rate,
                    channels,
                    enabled: true,
                },
                None,
            ),
            Err(reason) => (
                Self {
                    _stream: None,
                    shared,
                    sample_rate: 0,
                    channels: 0,
                    enabled: false,
                },
                Some(reason),
            ),
        }
    }

    /// Start `path` from its first sample, replacing the line in flight.
    ///
    /// A decode failure leaves the previous audio stopped and returns the
    /// reason; it never aborts the run.
    pub fn play_line(&mut self, path: &Path) -> Option<String> {
        if !self.enabled {
            return None;
        }
        match decode_line(path, self.sample_rate, self.channels) {
            Ok(samples) => {
                let mut playback = self.lock();
                playback.samples = samples;
                playback.cursor = 0;
                playback.playing = true;
                None
            }
            Err(reason) => {
                self.stop();
                Some(reason)
            }
        }
    }

    /// Start `path` once it is read, without waiting for it. A file that cannot
    /// be read is silent.
    pub fn play_song(&mut self, path: PathBuf) {
        self.stop();
        if !self.enabled {
            return;
        }
        let (shared, rate, channels) = (self.shared.clone(), self.sample_rate, self.channels);
        std::thread::spawn(move || {
            let Ok(samples) = decode_line(&path, rate, channels) else { return };
            let mut playback = shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            (playback.samples, playback.cursor, playback.playing) = (samples, 0, true);
        });
    }

    /// How loud the lines are from now on, and whether they wait.
    pub fn set_level(&self, gain: f32, held: bool) {
        let mut playback = self.lock();
        (playback.softer, playback.held) = (1.0 - gain, held);
    }

    /// Stop the line in flight and release its buffer.
    pub fn stop(&mut self) {
        let mut playback = self.lock();
        playback.playing = false;
        playback.cursor = 0;
        playback.samples.clear();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Playback> {
        self.shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Open a 32-bit float output stream at the device's default configuration.
fn open_stream(shared: Arc<Mutex<Playback>>) -> Result<(cpal::Stream, u32, usize), String> {
    open_output(move |data: &mut [f32], _, _| {
        let mut playback = shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for slot in data.iter_mut() {
            *slot = if playback.playing && !playback.held && playback.cursor < playback.samples.len() {
                let value = playback.samples[playback.cursor] * (1.0 - playback.softer);
                playback.cursor += 1;
                value
            } else {
                0.0
            };
        }
    })
}

/// Open the default output with `fill`, which gets the buffer, the channels and
/// the rate.
pub(crate) fn open_output(
    mut fill: impl FnMut(&mut [f32], usize, u32) + Send + 'static,
) -> Result<(cpal::Stream, u32, usize), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no default output device".to_string())?;
    let supported = device
        .default_output_config()
        .map_err(|error| format!("default output config: {error}"))?;
    if supported.sample_format() != SampleFormat::F32 {
        return Err(format!(
            "default output format is {:?}; only f32 is handled",
            supported.sample_format()
        ));
    }
    let sample_rate = supported.sample_rate();
    let channels = usize::from(supported.channels());
    let config: cpal::StreamConfig = supported.into();

    let data_callback = move |data: &mut [f32], _: &cpal::OutputCallbackInfo| fill(data, channels, sample_rate);
    let error_callback = |_error| {};
    let stream = device
        .build_output_stream(config, data_callback, error_callback, None)
        .map_err(|error| format!("build output stream: {error}"))?;
    stream
        .play()
        .map_err(|error| format!("start output stream: {error}"))?;
    Ok((stream, sample_rate, channels))
}

/// Decode one Ogg Vorbis file and resample it to the device geometry.
fn decode_line(path: &Path, dst_rate: u32, dst_channels: usize) -> Result<Vec<f32>, String> {
    let bytes =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let mut reader = lewton::inside_ogg::OggStreamReader::new(Cursor::new(bytes))
        .map_err(|error| format!("cannot decode {}: {error}", path.display()))?;
    let src_rate = reader.ident_hdr.audio_sample_rate;
    let src_channels = usize::from(reader.ident_hdr.audio_channels);
    let mut pcm: Vec<i16> = Vec::new();
    loop {
        match reader.read_dec_packet_itl() {
            Ok(Some(packet)) => pcm.extend_from_slice(&packet),
            Ok(None) => break,
            Err(error) => {
                return Err(format!("cannot decode {}: {error}", path.display()));
            }
        }
    }
    if src_rate == 0 || src_channels == 0 || dst_rate == 0 || dst_channels == 0 {
        return Err(format!("invalid sample geometry for {}", path.display()));
    }
    Ok(resample(
        &pcm,
        src_rate,
        src_channels,
        dst_rate,
        dst_channels,
    ))
}

/// Linear resampling from the source to the device rate and channel count.
fn resample(
    pcm: &[i16],
    src_rate: u32,
    src_channels: usize,
    dst_rate: u32,
    dst_channels: usize,
) -> Vec<f32> {
    let src_frames = pcm.len() / src_channels;
    if src_frames == 0 {
        return Vec::new();
    }
    let ratio = f64::from(dst_rate) / f64::from(src_rate);
    let dst_frames = (src_frames as f64 * ratio).round() as usize;
    let mut out = Vec::with_capacity(dst_frames * dst_channels);
    for frame in 0..dst_frames {
        let source = frame as f64 / ratio;
        let base = source.floor() as usize;
        let fraction = (source - base as f64) as f32;
        let next = (base + 1).min(src_frames - 1);
        for channel in 0..dst_channels {
            let source_channel = if src_channels == 1 {
                0
            } else {
                channel % src_channels
            };
            let first = f32::from(pcm[base * src_channels + source_channel]) / 32768.0;
            let second = f32::from(pcm[next * src_channels + source_channel]) / 32768.0;
            out.push(first + (second - first) * fraction);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::resample;

    #[test]
    fn resampling_keeps_the_channel_count_and_the_duration() {
        // 100 mono frames at 1000 Hz become 200 stereo frames at 2000 Hz.
        let pcm: Vec<i16> = (0..100).map(|value| value * 100).collect();
        let out = resample(&pcm, 1000, 1, 2000, 2);
        assert_eq!(out.len(), 400, "200 frames * 2 channels");
        assert!(out.iter().all(|sample| (-1.0..=1.0).contains(sample)));
    }
}
