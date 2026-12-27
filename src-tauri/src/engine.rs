//! Local whisper.cpp worker. Download is restricted to setup, never transcription.
use crate::data::{Segment, TrackResult};
use crate::parts::Part;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

type Result<T> = std::result::Result<T, String>;
type Progress<'a> = &'a dyn Fn(String);

// Sizes and LFS SHA-256 IDs from huggingface.co/api/models/ggerganov/whisper.cpp/tree/main.
fn manifest(name: &str) -> Result<(u64, &'static str)> {
    match name {
        "base" => Ok((
            147951465,
            "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
        )),
        "small" => Ok((
            487601967,
            "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
        )),
        "medium" => Ok((
            1533763059,
            "6c14d5adee5f86394037b4e4e8b59f1673b6cee10e3cf0b11bbdbee79c156208",
        )),
        #[cfg(target_os = "macos")]
        "large-v3" => Ok((
            3095033483,
            "64d182b440b98d5203c4f9bd541544d84c605196c4f7b845dfa11fb23594d1e2",
        )),
        "large-v3-turbo" => Ok((
            1624555275,
            "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69",
        )),
        _ => Err("未対応の文字起こしモデルです。".into()),
    }
}

#[cfg(target_os = "macos")]
pub const GPU: &str = "metal";
#[cfg(not(target_os = "macos"))]
pub const GPU: &str = "cuda";

// The arm64 binary contains both backends, including the Metal kernels.
#[cfg(target_os = "macos")]
fn cli(resources: &Path, _device: &str) -> PathBuf {
    resources.join("mac/whisper-cli")
}

#[cfg(not(target_os = "macos"))]
fn cli(resources: &Path, device: &str) -> PathBuf {
    resources
        .join(if device == "cuda" { "gpu" } else { "cpu" })
        .join("whisper-cli.exe")
}

// Keep Dev settings independent while reusing the same verified GGML weights.
// Only remap the standard Dev location. Never redirect an isolated test profile
// to another profile, even if it mirrors the standard directory names.
fn models_dir(root: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    if root.ends_with("Library/Application Support/Local Meeting Notes (Dev)")
        && matches!(root.join(".lmn-test").try_exists(), Ok(false))
    {
        return root
            .with_file_name("Local Meeting Notes")
            .join("rust-models");
    }
    root.join("rust-models")
}

pub fn ready(resources: &Path, root: &Path, model: &str, device: &str) -> bool {
    let Ok((size, _)) = manifest(model) else {
        return false;
    };
    matches!(device, "auto" | GPU | "cpu")
        && cli(resources, device).is_file()
        && models_dir(root)
            .join(format!("ggml-{model}.bin"))
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() == size)
}

// Keep WAV, JSON and partial downloads private to one invocation. All filenames
// passed to the Windows CLI are relative ASCII paths, even on Japanese profiles.
fn scratch_dir(models: &Path) -> Result<tempfile::TempDir> {
    tempfile::tempdir_in(models).map_err(|e| format!("作業フォルダーを作成できません。{e}"))
}

fn verify_stream(
    mut input: impl Read,
    mut output: impl Write,
    size: u64,
    expected: &str,
    progress: Progress<'_>,
) -> Result<()> {
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 256 * 1024];
    let mut bytes = 0u64;
    loop {
        let n = input
            .read(&mut buffer)
            .map_err(|e| format!("モデルを読み込めません。{e}"))?;
        if n == 0 {
            break;
        }
        let previous = bytes * 100 / size;
        bytes += n as u64;
        if bytes > size {
            return Err("モデルのサイズが一致しません。".into());
        }
        output
            .write_all(&buffer[..n])
            .map_err(|e| format!("モデルを保存できません。空き容量を確認してください。{e}"))?;
        hash.update(&buffer[..n]);
        let percent = bytes * 100 / size;
        if percent != previous {
            progress(format!("モデルをダウンロード中 {percent}%"));
        }
    }
    if bytes != size || format!("{:x}", hash.finalize()) != expected {
        return Err("モデルのサイズまたはSHA-256が一致しません。再試行してください。".into());
    }
    Ok(())
}

fn ensure_model(models: &Path, model: &str, progress: Progress<'_>) -> Result<()> {
    let (size, expected) = manifest(model)?;
    let filename = format!("ggml-{model}.bin");
    let path = models.join(&filename);
    fs::create_dir_all(models).map_err(|e| format!("モデル保存先を作成できません。{e}"))?;
    if path.metadata().is_ok_and(|m| m.len() == size) {
        progress(format!("{model} の整合性を確認しています。"));
        let file = File::open(&path).map_err(|e| e.to_string())?;
        if verify_stream(file, std::io::sink(), size, expected, &|_| {}).is_ok() {
            return Ok(());
        }
    }
    let scratch = scratch_dir(models)?;
    let partial = scratch.path().join("model.part");
    progress(format!(
        "{model} を取得します（約 {} MB）。",
        size.div_ceil(1_000_000)
    ));
    let response = reqwest::blocking::Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(7200))
        .build()
        .map_err(|e| e.to_string())?
        .get(format!(
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{filename}"
        ))
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| {
            format!(
                "モデルを取得できません。接続を確認して再試行してください。{}",
                e.without_url()
            )
        })?;
    let file = File::create(&partial).map_err(|e| e.to_string())?;
    verify_stream(response, &file, size, expected, progress)?;
    file.sync_all().map_err(|e| e.to_string())?;
    drop(file);
    fs::rename(partial, path).map_err(|e| format!("モデルを保存できません。{e}"))
}

pub fn prepare(
    resources: &Path,
    root: &Path,
    model: &str,
    device: &str,
    progress: Progress<'_>,
) -> Result<String> {
    let models = models_dir(root);
    ensure_model(&models, model, progress)?;
    progress("テスト音声で文字起こしを確認しています。".into());
    let (_, used) = run(
        resources,
        &models,
        model,
        device,
        &[Part {
            path: resources.join("test.wav"),
            start_frame: 0,
        }],
        true,
        progress,
    )?;
    Ok(used)
}

pub fn transcribe(
    resources: &Path,
    root: &Path,
    model: &str,
    device: &str,
    parts: &[Part],
    progress: Progress<'_>,
) -> Result<TrackResult> {
    // An interrupted legacy recording can have one zero-byte track and a
    // complete companion WAV. Skip it before touching the inference runtime.
    if parts.is_empty()
        || (parts.len() == 1
            && parts[0]
                .path
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() == 0))
    {
        return Ok(TrackResult::default());
    }
    if !ready(resources, root, model, device) {
        return Err(
            "モデルまたは文字起こしエンジンがありません。セットアップをやり直してください。".into(),
        );
    }
    run(
        resources,
        &models_dir(root),
        model,
        device,
        parts,
        false,
        progress,
    )
    .map(|(segments, runtime)| TrackResult { segments, runtime })
}

#[derive(Deserialize)]
struct Output {
    transcription: Vec<Line>,
}
#[derive(Deserialize)]
struct Line {
    offsets: Offsets,
    text: String,
}
#[derive(Deserialize)]
struct Offsets {
    from: u64,
    to: u64,
}

fn parse_json(json: &[u8], offset: f64) -> Result<Vec<Segment>> {
    let result: Output =
        serde_json::from_slice(json).map_err(|e| format!("文字起こし結果を読み込めません。{e}"))?;
    let mut lines = vec![];
    for line in result.transcription {
        let text = line.text.trim();
        if text.is_empty() {
            continue;
        }
        if line.offsets.to < line.offsets.from {
            return Err("文字起こし結果の時刻が不正です。".into());
        }
        lines.push(Segment {
            start: offset + line.offsets.from as f64 / 1000.0,
            end: offset + line.offsets.to as f64 / 1000.0,
            text: text.to_string(),
        });
    }
    Ok(lines)
}

fn infer(
    resources: &Path,
    scratch: &Path,
    model: &str,
    device: &str,
    offset: f64,
) -> Result<Vec<Segment>> {
    let mut command = Command::new(cli(resources, device));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    command
        .current_dir(scratch)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .args([
            "-m",
            &format!("../ggml-{model}.bin"),
            "-f",
            "input.wav",
            "-l",
            "ja",
            "-oj",
            "-of",
            device,
        ]);
    if device == "cpu" {
        command.arg("-ng");
    }
    let output = command
        .output()
        .map_err(|e| format!("{device} のエンジンを起動できません。{e}"))?;
    if !output.status.success() {
        return Err(format!(
            "{device} の文字起こしに失敗しました（{}）。",
            output.status
        ));
    }
    // whisper.cpp can exit successfully after silently falling back to CPU.
    if device == GPU && !gpu_used(&String::from_utf8_lossy(&output.stderr)) {
        #[cfg(target_os = "macos")]
        return Err(
            "Metalで実行できません。処理デバイスを自動またはCPUに変更してください。".into(),
        );
        #[cfg(not(target_os = "macos"))]
        return Err("CUDAで実行できません。GPUとドライバーを確認してください。".into());
    }
    let result = fs::read(scratch.join(format!("{device}.json")))
        .map_err(|e| format!("文字起こし結果が生成されませんでした。{e}"))?;
    parse_json(&result, offset)
}

#[cfg(target_os = "macos")]
fn gpu_used(stderr: &str) -> bool {
    // b5907 reports MTL0 on Apple Silicon even when other Metal diagnostics
    // are disabled. Detect actual backend selection, not device discovery.
    stderr
        .lines()
        .any(|line| line.contains("using MTL") && line.contains(" backend"))
        && !stderr.contains("failed to initialize MTL")
}

#[cfg(not(target_os = "macos"))]
fn gpu_used(stderr: &str) -> bool {
    stderr
        .lines()
        .any(|line| line.contains("using CUDA") && line.contains(" backend"))
        && !stderr.contains("failed to initialize CUDA")
}

fn run(
    resources: &Path,
    models: &Path,
    model: &str,
    device: &str,
    parts: &[Part],
    smoke: bool,
    progress: Progress<'_>,
) -> Result<(Vec<Segment>, String)> {
    let mut mode = match device {
        "auto" if !cli(resources, GPU).is_file() => "cpu",
        "auto" | GPU => GPU,
        "cpu" => "cpu",
        _ => return Err("処理デバイスの設定が不正です。".into()),
    };
    let mut result = Vec::new();
    let mut source = Mono::open(parts)?;
    let mut used_gpu = false;
    let mut used_cpu = false;
    loop {
        let scratch = scratch_dir(models)?;
        let Some((offset, audible)) = source.write_chunk(&scratch.path().join("input.wav"))? else {
            break;
        };
        if !audible {
            continue;
        }
        let attempt = |target: &str| {
            progress(format!(
                "{} で文字起こし中（{}秒地点から）",
                target.to_uppercase(),
                offset as u64
            ));
            let lines = infer(resources, scratch.path(), model, target, offset)?;
            if smoke && lines.is_empty() {
                return Err("テスト音声から文字を認識できませんでした。".to_string());
            }
            Ok(lines)
        };
        match attempt(mode) {
            Ok(lines) => {
                used_gpu |= mode == GPU;
                used_cpu |= mode == "cpu";
                result.extend(lines)
            }
            Err(e) if mode == GPU && device == "auto" => {
                progress(format!("{e} CPU に切り替えます。"));
                mode = "cpu";
                result.extend(attempt(mode)?);
                used_cpu = true;
            }
            Err(e) => return Err(e),
        }
    }
    if smoke && result.is_empty() {
        return Err("テスト音声に有効な音がありません。".into());
    }
    let runtime = match (used_gpu, used_cpu) {
        (true, true) => format!("{GPU}+cpu"),
        (true, false) => GPU.to_owned(),
        (false, true) => "cpu".to_owned(),
        _ => String::new(),
    };
    Ok((result, runtime))
}

// Stream downmix and conversion. Represent one source frame as 16,000 ticks;
// one destination frame spans source_rate ticks, also at fractional ratios.
struct Mono<'a> {
    pending: &'a [Part],
    end_frame: u64,
    position: u64,
    samples: Box<dyn Iterator<Item = std::result::Result<f32, hound::Error>>>,
    channels: u16,
    rate: u32,
    held: f32,
    remaining: u32,
}

const TIMELINE_RATE: u64 = 48_000;
const MODEL_RATE: u64 = 16_000;
const FRAME_STEP: u64 = TIMELINE_RATE / MODEL_RATE;

// Three hours is an exact multiple of the normal 15-minute inference cap.
// Move a hard cut away from a WAV boundary to give speech on both sides context.
fn chunk_cap(position: u64, pending: &[Part]) -> u64 {
    let cap = 15 * 60 * MODEL_RATE;
    let edge = position.saturating_add(cap * FRAME_STEP);
    if pending
        .iter()
        .any(|p| p.start_frame.abs_diff(edge) < 15 * TIMELINE_RATE)
    {
        cap - 30 * MODEL_RATE
    } else {
        cap
    }
}

impl<'a> Mono<'a> {
    fn open(parts: &'a [Part]) -> Result<Self> {
        let (part, pending) = parts.split_first().ok_or("録音がありません。")?;
        let reader =
            hound::WavReader::open(&part.path).map_err(|e| format!("録音を開けません。{e}"))?;
        let spec = reader.spec();
        if spec.channels == 0 || spec.sample_rate == 0 || !(1..=32).contains(&spec.bits_per_sample)
        {
            return Err("録音の形式が不正です。".into());
        }
        let length = u64::from(reader.duration()) * TIMELINE_RATE / u64::from(spec.sample_rate);
        let end_frame = part
            .start_frame
            .checked_add(length)
            .ok_or("録音時刻が不正です。")?;
        if pending
            .first()
            .is_some_and(|next| next.start_frame < end_frame)
        {
            return Err("分割した録音の時間帯が重複しています。".into());
        }
        let scale = 32768.0 / (1_u64 << (spec.bits_per_sample - 1)) as f32;
        let samples: Box<dyn Iterator<Item = _>> = match spec.sample_format {
            hound::SampleFormat::Float => Box::new(
                reader
                    .into_samples::<f32>()
                    .map(|value| value.map(|x| x * 32768.0)),
            ),
            hound::SampleFormat::Int => Box::new(
                reader
                    .into_samples::<i32>()
                    .map(move |value| value.map(|x| x as f32 * scale)),
            ),
        };
        Ok(Self {
            pending,
            end_frame,
            position: part.start_frame,
            samples,
            channels: spec.channels,
            rate: spec.sample_rate,
            held: 0.,
            remaining: 0,
        })
    }

    fn next_sample(&mut self) -> Result<Option<i16>> {
        let mut needed = self.rate;
        let mut sum = 0.;
        'frame: while needed > 0 {
            if self.remaining == 0 {
                self.held = 0.;
                for ch in 0..self.channels {
                    match self.samples.next() {
                        Some(Ok(x)) => self.held += x,
                        Some(Err(e)) => return Err(format!("録音の読み込みに失敗しました。{e}")),
                        None if ch == 0
                            && self
                                .pending
                                .first()
                                .is_some_and(|p| p.start_frame == self.end_frame) =>
                        {
                            // Keep a partial resampling window across the physical WAV cut.
                            let next = Self::open(self.pending)?;
                            if next.rate != self.rate {
                                return Err("分割した録音のサンプルレートが一致しません。".into());
                            }
                            self.samples = next.samples;
                            self.channels = next.channels;
                            self.end_frame = next.end_frame;
                            self.pending = next.pending;
                            continue 'frame;
                        }
                        None if ch == 0 && needed == self.rate => return Ok(None),
                        None if ch == 0 => {
                            return Ok(Some((sum / (self.rate - needed) as f32).round() as i16))
                        }
                        None => return Err("録音データが途中で終了しました。".into()),
                    }
                }
                self.held /= self.channels as f32;
                self.remaining = 16_000;
            }
            let n = needed.min(self.remaining);
            sum += self.held * n as f32;
            needed -= n;
            self.remaining -= n;
        }
        Ok(Some((sum / self.rate as f32).round() as i16))
    }

    fn write_chunk(&mut self, file: &Path) -> Result<Option<(f64, bool)>> {
        // A missing interval must never be compressed out of the timeline or
        // bridged by one inference. Start the next chunk at its recorded offset.
        let first = loop {
            if let Some(sample) = self.next_sample()? {
                break sample;
            }
            if self.pending.is_empty() {
                return Ok(None);
            }
            *self = Self::open(self.pending)?;
        };
        let offset = self.position as f64 / TIMELINE_RATE as f64;
        let cap = chunk_cap(self.position, self.pending);
        let mut writer = hound::WavWriter::create(
            file,
            hound::WavSpec {
                channels: 1,
                sample_rate: 16_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .map_err(|e| e.to_string())?;
        let mut count = 0;
        let mut audible = false;
        let mut quiet = 0;
        // Bound whisper.cpp's PCM memory; prefer a speech break near the end.
        let mut sample = first;
        loop {
            audible |= sample != 0;
            quiet = if sample.unsigned_abs() < 32 {
                quiet + 1
            } else {
                0
            };
            writer.write_sample(sample).map_err(|e| e.to_string())?;
            count += 1;
            if count == cap || (count >= 14 * 60 * MODEL_RATE && quiet >= 8_000) {
                break;
            }
            let Some(next) = self.next_sample()? else {
                break;
            };
            sample = next;
        }
        writer.finalize().map_err(|e| e.to_string())?;
        self.position = self
            .position
            .checked_add(count * FRAME_STEP)
            .ok_or("録音時刻が不正です。")?;
        Ok(Some((offset, audible)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn only_standard_mac_profiles_share_weights() {
        let tmp = tempfile::tempdir().unwrap();
        let support = tmp.path().join("Library/Application Support");
        let stable = support.join("Local Meeting Notes");
        let dev = support.join("Local Meeting Notes (Dev)");
        fs::create_dir_all(&dev).unwrap();
        let cache = stable.join("rust-models");
        assert_eq!(models_dir(&stable), cache);
        assert_eq!(models_dir(&dev), cache);
        let other = tmp.path().join("Local Meeting Notes (Dev)");
        assert_eq!(models_dir(&other), other.join("rust-models"));
        File::create(dev.join(".lmn-test")).unwrap();
        assert_eq!(models_dir(&dev), dev.join("rust-models"));
        assert!(!stable.exists());
    }

    #[test]
    fn empty_legacy_track_does_not_require_a_model() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("system.wav");
        File::create(&wav).unwrap();
        let parts = [Part {
            path: wav,
            start_frame: 0,
        }];
        let lines = transcribe(dir.path(), dir.path(), "base", "auto", &parts, &|_| {}).unwrap();
        assert!(lines.segments.is_empty());
    }

    #[test]
    fn incomplete_wrong_or_oversize_models_are_rejected() {
        let sha = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let check = |bytes: &[u8]| verify_stream(bytes, std::io::sink(), 3, sha, &|_| {});
        assert!(check(b"abc").is_ok());
        for bad in [b"ab".as_slice(), b"abd", b"abcd"] {
            assert!(check(bad).is_err());
        }
        assert!(manifest("../base").is_err());
    }

    #[test]
    fn json_uses_milliseconds_and_a_chunk_offset() {
        let json = r#"{"transcription":[{"offsets":{"from":500,"to":1250},"text":" 会議 "}]}"#;
        let lines = parse_json(json.as_bytes(), 900.).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!((lines[0].start, lines[0].end), (900.5, 901.25));
        assert_eq!(lines[0].text, "会議");
        assert!(parse_json(b"{}", 0.).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn cpu_fallback_does_not_report_metal_success() {
        assert!(gpu_used("whisper_backend_init_gpu: using MTL0 backend"));
        assert!(!gpu_used("ggml_metal_device_init: found device MTL0"));
        assert!(!gpu_used(
            "using MTL0 backend\nfailed to initialize MTL0 backend"
        ));
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "Requires Apple Silicon, prepared whisper-cli and LMN_TEST_BASE_MODEL"]
    fn mac_setup_recognizes_japanese_on_metal_and_cpu() {
        let Some(model) = std::env::var_os("LMN_TEST_BASE_MODEL") else {
            return;
        };
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("会議 テスト");
        let models = root.join("rust-models");
        fs::create_dir_all(&models).unwrap();
        let target = models.join("ggml-base.bin");
        fs::copy(model, &target).unwrap();
        let (size, hash) = manifest("base").unwrap();
        // Fail locally instead of downloading a different test model.
        verify_stream(
            File::open(&target).unwrap(),
            std::io::sink(),
            size,
            hash,
            &|_| {},
        )
        .unwrap();
        let resources = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
        for device in ["cpu", "metal", "auto"] {
            let runtime = prepare(&resources, &root, "base", device, &|_| {}).unwrap();
            assert_eq!(runtime, if device == "cpu" { "cpu" } else { "metal" });
        }
        assert_eq!(fs::read_dir(models).unwrap().count(), 1);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn cpu_fallback_does_not_report_cuda_success() {
        assert!(gpu_used("whisper_backend_init_gpu: using CUDA0 backend"));
        assert!(!gpu_used("whisper_backend_init_gpu: no GPU found"));
        assert!(!gpu_used(
            "using CUDA0 backend\nfailed to initialize CUDA0 backend"
        ));
    }

    fn part(root: &Path, start_frame: u64, samples: &[i16]) -> Part {
        let path = root.join(format!("音声_{start_frame}.wav"));
        let mut writer = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for &sample in samples {
            writer.write_sample(sample).unwrap();
        }
        writer.finalize().unwrap();
        Part { path, start_frame }
    }

    fn samples(path: &Path) -> Vec<i16> {
        hound::WavReader::open(path)
            .unwrap()
            .into_samples::<i16>()
            .map(|v| v.unwrap())
            .collect()
    }

    #[test]
    fn consecutive_parts_share_one_chunk_and_resampling_window() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let out = root.join("chunk.wav");
        let parts = [
            part(root, 0, &[100, 100, 100, 200]),
            part(root, 4, &[300, 400, 500, 500]),
            part(root, 8, &[500, 600, 600, 600]),
        ];
        let mut source = Mono::open(&parts).unwrap();
        assert_eq!(source.write_chunk(&out).unwrap(), Some((0., true)));
        assert_eq!(samples(&out), [100, 300, 500, 600]);
        assert_eq!(source.write_chunk(&out).unwrap(), None);
    }

    #[test]
    fn missing_middle_and_initial_parts_keep_absolute_offsets() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let out = root.join("chunk.wav");
        let hour = 3600 * TIMELINE_RATE;
        let parts = [
            part(root, 3 * hour, &[250; 4]),
            part(root, 9 * hour, &[900; 3]),
            part(root, 9 * hour + 3, &[901; 3]),
        ];
        let mut source = Mono::open(&parts).unwrap();
        assert_eq!(source.write_chunk(&out).unwrap(), Some((10800., true)));
        assert_eq!(samples(&out), [250, 250]);
        let (offset, audible) = source.write_chunk(&out).unwrap().unwrap();
        assert!(audible);
        assert_eq!(samples(&out), [900, 901]);
        let json = br#"{"transcription":[{"offsets":{"from":100,"to":320},"text":"test"}]}"#;
        assert_eq!(parse_json(json, offset).unwrap()[0].start, 32400.1);
        assert_eq!(source.write_chunk(&out).unwrap(), None);
    }

    #[test]
    fn inference_cut_does_not_coincide_with_three_hour_rollover() {
        let boundary = 3 * 3600 * TIMELINE_RATE;
        let parts = [Part {
            path: PathBuf::new(),
            start_frame: boundary,
        }];
        let mut position = 0;
        for _ in 0..12 {
            position += chunk_cap(position, &parts) * FRAME_STEP;
        }
        assert_eq!(position, boundary - 30 * TIMELINE_RATE);
        assert!(position + chunk_cap(position, &parts) * FRAME_STEP > boundary);
    }

    #[test]
    fn overlapping_audio_is_not_transcribed_twice() {
        let dir = tempfile::tempdir().unwrap();
        let parts = [part(dir.path(), 0, &[1; 10]), part(dir.path(), 9, &[2; 10])];
        assert!(Mono::open(&parts).is_err());
    }

    #[test]
    fn stereo_wav_downmix_preserves_duration_and_silence() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("話者.wav");
        let dest = temp.path().join("input.wav");
        for (rate, left) in [(44_100, 2_000i16), (48_000, 0i16), (8_000, -400i16)] {
            let mut w = hound::WavWriter::create(
                &file,
                hound::WavSpec {
                    channels: 2,
                    sample_rate: rate,
                    bits_per_sample: 16,
                    sample_format: hound::SampleFormat::Int,
                },
            )
            .unwrap();
            for _ in 0..rate {
                w.write_sample(left).unwrap();
                w.write_sample(0i16).unwrap();
            }
            w.finalize().unwrap();
            let parts = [Part {
                path: file.clone(),
                start_frame: 0,
            }];
            let mut mono = Mono::open(&parts).unwrap();
            assert_eq!(mono.write_chunk(&dest).unwrap(), Some((0., left != 0)));
            assert!(mono.next_sample().unwrap().is_none());
            let mut read = hound::WavReader::open(&dest).unwrap();
            assert_eq!(read.duration(), 16_000);
            assert_eq!(read.spec().channels, 1);
            assert!(read.samples::<i16>().all(|v| v.unwrap() == left / 2));
        }
    }
}
