//! Shared recorder and Windows capture. A single worker owns both CPAL streams and WAV writers.
//! Audio callbacks only meter and enqueue PCM; the worker can always stop even
//! when WASAPI loopback is completely silent and never calls its callback.
mod convert;
#[cfg(target_os = "macos")]
mod mac;
use crate::parts;
use convert::Converter;
#[cfg(not(target_os = "macos"))]
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
#[cfg(target_os = "macos")]
use cpal::StreamConfig;
#[cfg(not(target_os = "macos"))]
use cpal::{Device, Host, SampleFormat, Stream, StreamConfig};
use hound::{WavSpec, WavWriter};
#[cfg(target_os = "macos")]
use mac::capture;
#[cfg(target_os = "macos")]
pub use mac::devices;
use serde::Serialize;
use std::collections::VecDeque;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicU16, Ordering},
    mpsc, Arc, OnceLock,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Serialize, Default)]
pub struct Devices {
    pub mic: Vec<String>,
    pub system: Vec<String>,
}

#[derive(Serialize, Default)]
pub struct Levels {
    pub mic: f32,
    pub system: f32,
    pub error: Option<String>,
}

#[cfg(any(test, not(target_os = "macos")))]
const LABELS: [&str; 2] = ["マイク", "PC音声"];
const RATE: u64 = 48_000;
pub const PART_FRAMES: u64 = RATE * 3 * 60 * 60;

#[cfg(not(target_os = "macos"))]
fn endpoints(host: &Host, index: usize) -> Result<Vec<(String, Device)>, String> {
    let devices = if index == 0 {
        host.input_devices()
    } else {
        host.output_devices()
    }
    .map_err(|e| format!("{}の一覧を取得できません。{e}", LABELS[index]))?;
    let mut result = Vec::new();
    for device in devices {
        let Ok(name) = device.name() else { continue };
        let mut label = name.clone();
        let mut suffix = 2;
        while result.iter().any(|(n, _)| n == &label) {
            label = format!("{name} ({suffix})");
            suffix += 1;
        }
        result.push((label, device));
    }
    Ok(result)
}

#[cfg(not(target_os = "macos"))]
pub fn devices() -> Result<Devices, String> {
    let host = cpal::default_host();
    let names = |i| -> Result<Vec<String>, String> {
        Ok(endpoints(&host, i)?.into_iter().map(|(n, _)| n).collect())
    };
    Ok(Devices {
        mic: names(0)?,
        system: names(1)?,
    })
}

#[cfg(not(target_os = "macos"))]
fn select(host: &Host, index: usize, name: &str) -> Result<Device, String> {
    let device = if !name.is_empty() {
        endpoints(host, index)?
            .into_iter()
            .find(|(n, _)| n == name)
            .map(|(_, d)| d)
    } else if index == 0 {
        host.default_input_device()
    } else {
        host.default_output_device()
    };
    device.ok_or_else(|| {
        format!(
            "{}が見つかりません。接続と設定を確認してください。",
            LABELS[index]
        )
    })
}

#[derive(Default)]
struct State {
    #[cfg(not(target_os = "macos"))]
    started: OnceLock<Instant>,
    stopped: AtomicBool,
    peaks: [AtomicU16; 2],
    error: OnceLock<String>,
}

impl State {
    fn fail(&self, message: String) {
        let _ = self.error.set(message);
        self.stopped.store(true, Ordering::Release);
    }

    fn level(&self, index: usize) -> f32 {
        let peak = self.peaks[index].swap(0, Ordering::Relaxed);
        // Map -60..0 dBFS to 0..1. A poll with no packets reads zero.
        ((peak as f32 / 32768.0).log10() / 3.0 + 1.0).clamp(0.0, 1.0)
    }
}

pub struct Session {
    state: Arc<State>,
    worker: Option<JoinHandle<()>>,
}

impl Session {
    pub fn start(mic: &str, system: &str, folder: Option<&Path>) -> Result<Self, String> {
        Self::start_with_limit(mic, system, folder, PART_FRAMES)
    }

    pub fn start_with_limit(
        mic: &str,
        system: &str,
        folder: Option<&Path>,
        limit: u64,
    ) -> Result<Self, String> {
        if limit == 0 || limit > PART_FRAMES {
            return Err("録音の分割間隔が不正です。".into());
        }
        let state = Arc::new(State::default());
        let worker_state = state.clone();
        let (ready_tx, ready_rx) = mpsc::channel();
        let names = [mic.to_owned(), system.to_owned()];
        let dir = folder.map(Path::to_owned);
        let interactive = cfg!(target_os = "macos") && dir.is_some();
        let worker = thread::Builder::new()
            .name("audio-capture".to_owned())
            .spawn(move || {
                if let Err(e) = capture(&worker_state, names, dir, limit, &ready_tx) {
                    worker_state.fail(e.clone());
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        match ready_rx.recv_timeout(Duration::from_secs(if interactive { 120 } else { 12 })) {
            Ok(Ok(())) => Ok(Self {
                state,
                worker: Some(worker),
            }),
            Ok(Err(e)) => Err(e),
            Err(_) => {
                // A wedged driver must not block the application mutex permanently.
                state.stopped.store(true, Ordering::Release);
                Err("音声デバイスを開始できません。接続を確認して再試行してください。".to_owned())
            }
        }
    }

    pub fn error(&self) -> Option<String> {
        self.state.error.get().cloned().or_else(|| {
            self.worker
                .as_ref()
                .filter(|w| w.is_finished())
                .map(|_| "音声入力が終了しました。".to_owned())
        })
    }

    pub fn levels(&self) -> Levels {
        let error = self.error();
        Levels {
            mic: self.state.level(0),
            system: self.state.level(1),
            error,
        }
    }

    pub fn stop(mut self) -> Result<(), String> {
        self.finish();
        self.state.error.get().cloned().map_or(Ok(()), Err)
    }

    fn finish(&mut self) {
        self.state.stopped.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            if worker.join().is_err() {
                self.state
                    .fail("録音処理が中断されました。保存先を確認してください。".to_owned());
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.finish();
    }
}

#[cfg(any(test, not(target_os = "macos")))]
struct Packet {
    index: usize,
    time: Duration,
    samples: Vec<i16>,
}

#[cfg(any(test, not(target_os = "macos")))]
fn receive(
    state: &State,
    index: usize,
    tx: Option<&mpsc::SyncSender<Packet>>,
    time: Duration,
    samples: impl ExactSizeIterator<Item = i16>,
) {
    let mut peak = 0;
    let mut pcm = tx.map(|_| Vec::with_capacity(samples.len()));
    for sample in samples {
        peak = peak.max(sample.unsigned_abs());
        if let Some(buffer) = &mut pcm {
            buffer.push(sample);
        }
    }
    state.peaks[index].fetch_max(peak, Ordering::Relaxed);
    if let (Some(sender), Some(samples)) = (tx, pcm) {
        if sender
            .try_send(Packet {
                index,
                time,
                samples,
            })
            .is_err()
        {
            state.fail(format!(
                "{}の保存が追いつかないため録音を停止しました。",
                LABELS[index]
            ));
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn open(
    device: Device,
    index: usize,
    state: Arc<State>,
    tx: Option<mpsc::SyncSender<Packet>>,
) -> Result<(Stream, StreamConfig), String> {
    let label = LABELS[index];
    let format = if index == 0 {
        device.default_input_config()
    } else {
        device.default_output_config()
    }
    .map_err(|e| format!("{label}の形式を確認できません。{e}"))?;
    let config = format.config();
    let error_state = state.clone();
    // CPAL's WASAPI backend requests AUDCLNT_STREAMFLAGS_LOOPBACK for input
    // captured from an output endpoint. Never play audio through that endpoint.
    let stream = device
        .build_input_stream_raw(
            &config,
            format.sample_format(),
            move |data, info| {
                let Some(started) = state.started.get() else {
                    return;
                };
                if state.stopped.load(Ordering::Acquire) {
                    return;
                }
                let ts = info.timestamp();
                let age = ts.callback.duration_since(&ts.capture).unwrap_or_default();
                let time = started.elapsed().saturating_sub(age);
                macro_rules! pcm {
                    ($ty:ty, $convert:expr) => {
                        receive(
                            &state,
                            index,
                            tx.as_ref(),
                            time,
                            data.as_slice::<$ty>()
                                .unwrap()
                                .iter()
                                .copied()
                                .map($convert),
                        )
                    };
                }
                match data.sample_format() {
                    SampleFormat::F32 => pcm!(f32, |s| (s * 32768.0) as i16),
                    SampleFormat::I16 => pcm!(i16, |s| s),
                    SampleFormat::U8 => pcm!(u8, |s| ((s as i16) - 128) << 8),
                    SampleFormat::I32 => pcm!(i32, |s| (s >> 16) as i16),
                    SampleFormat::I64 => pcm!(i64, |s| (s >> 48) as i16),
                    other => state.fail(format!("{label}の音声形式に対応していません。{other:?}")),
                }
            },
            move |e| error_state.fail(format!("{label}が切断されました。{e}")),
            None,
        )
        .map_err(|e| format!("{label}を開けません。権限と接続を確認してください。{e}"))?;
    Ok((stream, config))
}

struct Track {
    wav: WavWriter<BufWriter<File>>,
}

// Allow space for either the standard or the extensible WAV header.
const MAX_SAMPLES: u64 = (u32::MAX as u64 - 128) / 2;

#[cfg(any(test, not(target_os = "macos")))]
fn missing_frames(time: Duration, rate: u64, written: u64, tolerance_ms: u64) -> u64 {
    // Calculate the position from the original timestamp, not the sum of
    // rounded packet lengths. Fractional frames must not drift over hours.
    let target = (time.as_nanos() * rate as u128 + 500_000_000) / 1_000_000_000;
    let missing = (target.min(u64::MAX as u128) as u64).saturating_sub(written);
    if missing > rate * tolerance_ms / 1000 {
        missing
    } else {
        0
    }
}

impl Track {
    fn create(file: &Path, channels: u16) -> Result<Self, String> {
        let spec = WavSpec {
            channels,
            sample_rate: RATE as u32,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let out =
            File::create_new(file).map_err(|e| format!("録音ファイルを作成できません。{e}"))?;
        let wav = WavWriter::new(BufWriter::new(out), spec).map_err(|e| e.to_string())?;
        Ok(Self { wav })
    }

    fn write(&mut self, samples: impl ExactSizeIterator<Item = i16>) -> Result<(), String> {
        // Stop before the RIFF chunk length wraps and invalidates the entire recording.
        if samples.len() as u64 > MAX_SAMPLES.saturating_sub(self.wav.len() as u64) {
            return Err("WAVの上限（4 GB）に達したため録音を停止しました。".to_owned());
        }
        for sample in samples {
            self.wav
                .write_sample(sample)
                .map_err(|e| format!("録音の書き込みに失敗しました。{e}"))?;
        }
        Ok(())
    }

    fn finalize(self) -> Result<(), String> {
        self.wav
            .finalize()
            .map_err(|e| format!("録音を確定できません。{e}"))
    }
}

// Both sources advance on a single frame cursor. A split changes only the
// writers, never the streams, converter history, or pending audio.
struct Recorder {
    folder: PathBuf,
    limit: u64,
    written: u64,
    tracks: Option<[Track; 2]>,
    pending: [VecDeque<i16>; 2],
    converters: [Converter; 2],
}

impl Recorder {
    fn new(
        folder: &Path,
        limit: u64,
        mic: &StreamConfig,
        system: &StreamConfig,
    ) -> Result<Self, String> {
        let mut recorder = Self {
            folder: folder.to_owned(),
            limit,
            written: 0,
            tracks: None,
            pending: Default::default(),
            converters: [
                Converter::new(mic.sample_rate.0, mic.channels, false)?,
                Converter::new(system.sample_rate.0, system.channels, true)?,
            ],
        };
        // Fail early on inaccessible paths. Further pairs open lazily on the
        // first frame beyond a boundary, so an exact stop creates no extra WAV.
        recorder.open_pair()?;
        Ok(recorder)
    }

    fn open_pair(&mut self) -> Result<(), String> {
        let index = (self.written / self.limit) as usize;
        let mic = Track::create(&self.folder.join(parts::filename("mic", index)), 1)?;
        let system = Track::create(&self.folder.join(parts::filename("system", index)), 2)?;
        parts::register(&self.folder, index, self.written)?;
        self.tracks = Some([mic, system]);
        Ok(())
    }

    fn close_pair(&mut self) -> Result<(), String> {
        if let Some([mic, system]) = self.tracks.take() {
            mic.finalize().and(system.finalize())?;
        }
        Ok(())
    }

    fn drain(&mut self) -> Result<(), String> {
        loop {
            let frames = self.pending[0].len().min(self.pending[1].len() / 2);
            if frames == 0 {
                return Ok(());
            }
            if self.tracks.is_none() {
                self.open_pair()?;
            }
            let left = self.limit - self.written % self.limit;
            let count = frames.min(left as usize);
            let tracks = self.tracks.as_mut().unwrap();
            tracks[0].write(self.pending[0].drain(..count))?;
            tracks[1].write(self.pending[1].drain(..count * 2))?;
            self.written += count as u64;
            if count as u64 == left {
                self.close_pair()?;
            }
        }
    }

    fn end(&self, source: usize) -> u64 {
        self.written + (self.pending[source].len() / (source + 1)) as u64
    }
    fn pad(&mut self, source: usize, target: u64) {
        let gap = target.saturating_sub(self.end(source));
        self.pending[source].extend(std::iter::repeat_n(0, gap as usize * (source + 1)));
    }

    #[cfg(any(test, not(target_os = "macos")))]
    fn save(&mut self, packet: Packet) -> Result<(), String> {
        let i = packet.index;
        if i == 1 {
            // WASAPI loopback can go idle for many minutes. Anchor gaps to
            // captured mic frames, avoiding synthetic hours after system sleep.
            let end = self.end(1);
            let gap = missing_frames(packet.time, RATE, end, 30);
            if gap > 0 {
                self.pending[1].extend(self.converters[1].finish());
                let target = (end + gap).min(self.end(0) + RATE / 4);
                self.pad(1, target);
            }
        }
        self.pending[i].extend(self.converters[i].convert(&packet.samples));
        self.drain()
    }

    fn checkpoint(&mut self) -> Result<(), String> {
        // Retain a second for out-of-order arrivals and converter lookahead.
        let safe = self.end(0).saturating_sub(RATE);
        if safe > self.end(1) {
            self.pending[1].extend(self.converters[1].finish());
            self.pad(1, safe);
        }
        self.drain()?;
        if let Some(tracks) = &mut self.tracks {
            for track in tracks {
                track
                    .wav
                    .flush()
                    .map_err(|e| format!("録音を保存できません。{e}"))?;
            }
        }
        Ok(())
    }

    fn finish(mut self) -> Result<(), String> {
        for i in 0..2 {
            self.pending[i].extend(self.converters[i].finish());
        }
        let mic = self.end(0);
        let end = mic.max(self.end(1));
        self.pad(0, end);
        self.pad(1, end);
        self.drain()?;
        self.close_pair()?;
        parts::finalize(&self.folder, self.written)?;
        if mic == 0 {
            return Err(
                "マイクから音声データを取得できませんでした。PC音声の保存先を確認してください。"
                    .into(),
            );
        }
        Ok(())
    }
}

#[cfg(not(target_os = "macos"))]
fn capture(
    state: &Arc<State>,
    names: [String; 2],
    dir: Option<PathBuf>,
    limit: u64,
    ready: &mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    let host = cpal::default_host();
    let (tx, rx) = mpsc::sync_channel(512);
    let mut streams = Vec::new();
    for (index, name) in names.iter().enumerate() {
        let device = select(&host, index, name)?;
        streams.push(open(
            device,
            index,
            state.clone(),
            dir.as_ref().map(|_| tx.clone()),
        )?);
    }
    if state.stopped.load(Ordering::Acquire) {
        return Ok(());
    }
    let mut recorder = dir
        .as_deref()
        .map(|d| Recorder::new(d, limit, &streams[0].1, &streams[1].1))
        .transpose()?;
    let started = Instant::now();
    let _ = state.started.set(started);
    for (index, (stream, _)) in streams.iter().enumerate() {
        stream
            .play()
            .map_err(|e| format!("{}を開始できません。{e}", LABELS[index]))?;
    }
    if ready.send(Ok(())).is_err() {
        return Ok(());
    }
    let mut checkpoint = Instant::now();
    while !state.stopped.load(Ordering::Acquire) {
        if let (Some(r), Ok(packet)) = (&mut recorder, rx.recv_timeout(Duration::from_millis(20))) {
            r.save(packet)?;
            if r.end(1) > r.end(0) + RATE * 5 {
                state.fail(
                    "マイクから音声データを取得できなくなりました。接続を確認してください。".into(),
                );
            }
        }
        if checkpoint.elapsed() >= Duration::from_secs(1) {
            if let Some(r) = &mut recorder {
                r.checkpoint()?;
            }
            checkpoint = Instant::now();
        }
    }
    drop(streams);
    drop(tx);
    if let Some(mut r) = recorder {
        for packet in rx.try_iter() {
            r.save(packet)?;
        }
        r.finish()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpal::{BufferSize, SampleRate};

    fn stereo() -> StreamConfig {
        StreamConfig {
            channels: 2,
            sample_rate: SampleRate(48000),
            buffer_size: BufferSize::Default,
        }
    }

    fn mono() -> StreamConfig {
        StreamConfig {
            channels: 1,
            ..stereo()
        }
    }

    #[test]
    #[ignore = "Requires prepared whisper.cpp resources and LMN_TEST_BASE_MODEL"]
    fn automatic_transcription_matches_reopened_split_recording() {
        let Some(model) = std::env::var_os("LMN_TEST_BASE_MODEL") else {
            return;
        };
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let resources = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
        let models = root.join("rust-models");
        std::fs::create_dir(&models).unwrap();
        std::fs::copy(model, models.join("ggml-base.bin")).unwrap();
        let app = crate::App::new(root.to_owned(), resources.clone()).unwrap();
        let mut settings = app.lock().settings.clone();
        settings.model = "base".into();
        settings.transcribe_device = "cpu".into();
        app.persist(&settings, "cpu").unwrap();
        let folder = crate::data::new_recording(&settings).unwrap();
        let mut wav = hound::WavReader::open(resources.join("test.wav")).unwrap();
        let samples: Vec<_> = wav.samples::<i16>().map(Result::unwrap).collect();
        let input = StreamConfig {
            sample_rate: SampleRate(16000),
            ..mono()
        };
        let mut recorder = Recorder::new(&folder, RATE, &input, &input).unwrap();
        for index in 0..2 {
            recorder
                .save(Packet {
                    index,
                    time: Duration::ZERO,
                    samples: samples.clone(),
                })
                .unwrap();
        }
        recorder.finish().unwrap();
        {
            let mut state = app.lock();
            state.settings = settings;
            state.device = "cpu".into();
            state.phase = crate::Phase::Recording;
            state.recording = Some(crate::Recording {
                session: Session {
                    state: Arc::default(),
                    worker: None,
                },
                folder: folder.clone(),
                started: Instant::now() - Duration::from_secs_f64(samples.len() as f64 / 16000.),
                mic: "test".into(),
                system: "test".into(),
                auto: true,
            });
        }
        app.finish().unwrap();
        let deadline = Instant::now() + Duration::from_secs(120);
        while app.lock().phase != crate::Phase::Idle {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(100));
        }
        let original = {
            let state = app.lock();
            assert!(state.error.is_empty(), "{}", state.error);
            state.meeting.as_ref().unwrap().transcript.clone()
        };
        for source in ["mic", "system"] {
            assert!(original.contains(&format!("[{source}]")));
            assert!(original.contains(&format!("{source}_006.wav")));
        }
        let restarted = crate::App::new(root.to_owned(), resources).unwrap();
        restarted.process(&folder, None).unwrap();
        assert_eq!(
            restarted.lock().meeting.as_ref().unwrap().transcript,
            original
        );
    }

    #[test]
    fn monitor_peaks_reset_on_silent_poll_and_cover_i16_min() {
        let state = State::default();
        receive(&state, 0, None, Duration::ZERO, [i16::MIN, 0].into_iter());
        receive(&state, 0, None, Duration::ZERO, [0].into_iter());
        receive(&state, 1, None, Duration::ZERO, [3277].into_iter());
        assert_eq!(state.level(0), 1.0);
        assert!((state.level(1) - 2.0 / 3.0).abs() < 0.001);
        assert_eq!(state.level(0), 0.0);
        assert_eq!(state.level(1), 0.0);
    }

    #[test]
    fn slow_disk_signals_failure_instead_of_silently_dropping_packets() {
        let state = State::default();
        let (tx, rx) = mpsc::sync_channel(1);
        for i in 1..3 {
            receive(&state, 1, Some(&tx), Duration::ZERO, [i].into_iter());
        }
        assert!(state.stopped.load(Ordering::Acquire));
        assert!(state.error.get().is_some());
        assert_eq!(rx.recv().unwrap().samples, vec![1]);
    }

    #[test]
    fn intermittent_loopback_keeps_stereo_frame_positions_and_valid_headers() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("system.wav");
        let mut recorder = Recorder::new(tmp.path(), PART_FRAMES, &mono(), &stereo()).unwrap();
        recorder
            .save(Packet {
                index: 0,
                time: Duration::ZERO,
                samples: vec![5; 9600],
            })
            .unwrap();
        recorder
            .save(Packet {
                index: 1,
                time: Duration::from_millis(100),
                samples: vec![123, -321],
            })
            .unwrap();
        recorder.finish().unwrap();
        let mut reader = hound::WavReader::open(&path).unwrap();
        assert_eq!(reader.duration(), 9600);
        let samples = reader
            .samples::<i16>()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert!(samples[..9600].iter().all(|&s| s == 0));
        assert_eq!(&samples[9600..9602], &[123, -321]);
        assert!(samples[9602..].iter().all(|&s| s == 0));
        assert!(Track::create(&path, 2).is_err());
        assert_eq!(hound::WavReader::open(&path).unwrap().duration(), 9600);
    }

    #[test]
    fn silent_render_endpoint_needs_no_callback_for_valid_wav() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("system.wav");
        let mut recorder = Recorder::new(tmp.path(), RATE, &mono(), &stereo()).unwrap();
        recorder
            .save(Packet {
                index: 0,
                time: Duration::ZERO,
                samples: vec![5; 48000],
            })
            .unwrap();
        recorder.finish().unwrap();
        assert!(!tmp.path().join(parts::filename("mic", 1)).exists());
        assert!(!tmp.path().join(parts::filename("system", 1)).exists());
        let mut reader = hound::WavReader::open(path).unwrap();
        assert_eq!(reader.duration(), 48000);
        assert!(reader.samples::<i16>().all(|s| s.unwrap() == 0));
    }

    #[test]
    fn one_packet_can_span_many_boundaries_including_an_exact_stop() {
        for count in [20_i16, 21, 22] {
            let tmp = tempfile::tempdir().unwrap();
            let mut recorder = Recorder::new(tmp.path(), 7, &mono(), &stereo()).unwrap();
            let mic: Vec<_> = (1..=count).collect();
            let system: Vec<_> = mic.iter().flat_map(|&v| [v, -v]).collect();
            recorder
                .save(Packet {
                    index: 1,
                    time: Duration::ZERO,
                    samples: system.clone(),
                })
                .unwrap();
            recorder
                .save(Packet {
                    index: 0,
                    time: Duration::ZERO,
                    samples: mic.clone(),
                })
                .unwrap();
            recorder.finish().unwrap();
            for (source, channels, expected) in [("mic", 1, mic), ("system", 2, system)] {
                let mut actual = Vec::<i16>::new();
                for index in 0..(count as usize).div_ceil(7) {
                    let mut reader =
                        hound::WavReader::open(tmp.path().join(parts::filename(source, index)))
                            .unwrap();
                    assert_eq!(reader.spec().channels, channels);
                    assert_eq!(reader.spec().sample_rate, 48000);
                    assert_eq!(reader.duration(), (count as u32 - 7 * index as u32).min(7));
                    actual.extend(reader.samples::<i16>().map(Result::unwrap));
                }
                assert_eq!(actual, expected);
                assert!(!tmp
                    .path()
                    .join(parts::filename(source, (count as usize).div_ceil(7)))
                    .exists());
            }
        }
    }

    #[test]
    fn multi_channel_input_resamples_before_splitting_and_does_not_discard_rear_audio() {
        let tmp = tempfile::tempdir().unwrap();
        let mic = StreamConfig {
            sample_rate: SampleRate(44100),
            ..stereo()
        };
        let system = StreamConfig {
            channels: 8,
            ..stereo()
        };
        let mut recorder = Recorder::new(tmp.path(), 12000, &mic, &system).unwrap();
        let rear = [0, 0, 0, 0, 0, 0, 10000, -5000];
        for i in 0..100 {
            let time = Duration::from_millis(i * 10);
            recorder
                .save(Packet {
                    index: 0,
                    time,
                    samples: vec![700; 882],
                })
                .unwrap();
            recorder
                .save(Packet {
                    index: 1,
                    time,
                    samples: rear.repeat(480),
                })
                .unwrap();
        }
        recorder.finish().unwrap();
        for index in 0..4 {
            for (source, channels) in [("mic", 1), ("system", 2)] {
                let mut reader =
                    hound::WavReader::open(tmp.path().join(parts::filename(source, index)))
                        .unwrap();
                assert_eq!(reader.duration(), 12000);
                assert_eq!(reader.spec().channels, channels);
                assert_eq!(reader.spec().sample_rate, 48000);
                assert!(reader.samples::<i16>().any(|s| s.unwrap() != 0));
            }
        }
        assert!(!tmp.path().join(parts::filename("system", 4)).exists());
    }

    #[test]
    #[ignore = "Writes and cleans up 3.11 GB of synthetic PCM to exercise the real 3-hour boundary"]
    fn three_hour_pcm_boundary_preserves_adjacent_samples() {
        let tmp = tempfile::tempdir().unwrap();
        let mut recorder = Recorder::new(tmp.path(), PART_FRAMES, &mono(), &stereo()).unwrap();
        // Fill one second at a time to avoid holding hours of PCM in memory.
        for _ in 0..(3 * 3600 - 1) {
            recorder.pending[0].resize(RATE as usize, 0);
            recorder.pending[1].resize(RATE as usize * 2, 0);
            recorder.drain().unwrap();
        }
        recorder.pending[0].resize(RATE as usize - 1, 0);
        recorder.pending[1].resize((RATE as usize - 1) * 2, 0);
        recorder.drain().unwrap();
        assert_eq!(recorder.written, PART_FRAMES - 1);
        recorder
            .save(Packet {
                index: 0,
                time: Duration::ZERO,
                samples: vec![1, 2],
            })
            .unwrap();
        recorder
            .save(Packet {
                index: 1,
                time: Duration::ZERO,
                samples: vec![3, 4, 5, 6],
            })
            .unwrap();
        recorder.finish().unwrap();
        let plan = parts::scan(tmp.path()).unwrap();
        assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
        for chunks in [plan.mic, plan.system] {
            assert_eq!(chunks.len(), 2);
            assert_eq!(chunks[1].start_frame, PART_FRAMES);
        }
        for (source, last, first) in [
            ("mic", vec![1i16], vec![2i16]),
            ("system", vec![3, 4], vec![5, 6]),
        ] {
            let mut a =
                hound::WavReader::open(tmp.path().join(parts::filename(source, 0))).unwrap();
            let mut b =
                hound::WavReader::open(tmp.path().join(parts::filename(source, 1))).unwrap();
            assert_eq!(a.duration(), PART_FRAMES as u32);
            assert_eq!(b.duration(), 1);
            a.seek(PART_FRAMES as u32 - 1).unwrap();
            assert_eq!(
                a.samples::<i16>().map(Result::unwrap).collect::<Vec<_>>(),
                last
            );
            assert_eq!(
                b.samples::<i16>().map(Result::unwrap).collect::<Vec<_>>(),
                first
            );
        }
    }

    #[test]
    fn two_and_a_half_hours_of_mixed_rate_silence_and_output_stay_aligned() {
        // Simulate a 44.1 kHz mic and 48 kHz loopback with an output packet
        // every 17 seconds. Count gaps instead of writing 1.7 GB to disk.
        let mut frames = 0;
        for second in 1..=9000_u64 {
            let mic_frames = second * 44_100;
            let mic_time = Duration::from_secs_f64(mic_frames as f64 / 44_100.0);
            frames += missing_frames(mic_time - Duration::from_secs(1), 48_000, frames, 0);
            if second % 17 == 0 {
                let packet_start = mic_time - Duration::from_millis(10);
                frames += missing_frames(packet_start, 48_000, frames, 30);
                assert_eq!(frames, second * 48_000 - 480);
                frames += 480;
            }
        }
        frames += missing_frames(Duration::from_secs(9000), 48_000, frames, 0);
        assert_eq!(frames, 432_000_000);
        assert_eq!(
            missing_frames(Duration::from_secs(8999), 48_000, frames, 0),
            0
        );
    }

    #[test]
    fn oversized_silence_is_rejected_before_writing_and_wav_remains_readable() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("system.wav");
        let mut track = Track::create(&path, 2).unwrap();
        track.write([7, -9].into_iter()).unwrap();
        // Seven hours of stereo PCM16 at 48 kHz would exceed RIFF's u32 size.
        let error = track
            .write(std::iter::repeat_n(0, 7 * 3600 * 48000 * 2))
            .unwrap_err();
        assert!(error.contains("4 GB"));
        assert_eq!(track.wav.duration(), 1);
        track.wav.finalize().unwrap();
        assert!(path.metadata().unwrap().len() < 128);
        let mut reader = hound::WavReader::open(path).unwrap();
        assert_eq!(
            reader
                .samples::<i16>()
                .collect::<Result<Vec<_>, _>>()
                .unwrap(),
            [7, -9]
        );
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "Uses the real default microphone and playback endpoint for 2 seconds"]
    fn wasapi_monitor_record_stop() {
        let dst = tempfile::tempdir().unwrap();
        let inputs = devices().unwrap();
        assert!(!inputs.mic.is_empty() && !inputs.system.is_empty());
        let monitor = Session::start("", "", None).unwrap();
        thread::sleep(Duration::from_millis(250));
        assert_eq!(monitor.levels().error, None);
        monitor.stop().unwrap();
        let record = Session::start("", "", Some(dst.path())).unwrap();
        thread::sleep(Duration::from_secs(2));
        let stop = Instant::now();
        record.stop().unwrap();
        assert!(stop.elapsed() < Duration::from_secs(3));
        for name in ["mic.wav", "system.wav"] {
            let reader = hound::WavReader::open(dst.path().join(name)).unwrap();
            assert_eq!(reader.spec().bits_per_sample, 16);
            assert_eq!(reader.spec().sample_rate, 48000);
            assert_eq!(
                reader.spec().channels,
                if name == "mic.wav" { 1 } else { 2 }
            );
            let seconds = reader.duration() as f64 / reader.spec().sample_rate as f64;
            assert!((1.5..2.5).contains(&seconds), "{name}: {seconds} s");
        }
    }
}
