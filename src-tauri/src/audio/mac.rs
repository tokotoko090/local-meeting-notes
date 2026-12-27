//! ScreenCaptureKit supplies both sources on the same host clock. The Swift
//! helper has no output path and never writes files in monitor mode.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::Value;
use std::{
    io::{BufRead, BufReader},
    process::{Command, Stdio},
};

fn helper() -> Result<Command, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let contents = exe
        .parent()
        .and_then(Path::parent)
        .ok_or("アプリが見つかりません。")?;
    Ok(Command::new(contents.join("Resources/vendor/MeetingAudio")))
}

fn microphones() -> Result<Vec<(String, String)>, String> {
    let output = helper()?
        .arg("list-devices")
        .output()
        .map_err(|e| e.to_string())?;
    let value: Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    let mut devices = Vec::new();
    for d in value["devices"]
        .as_array()
        .ok_or("音声入力の一覧を取得できません。")?
    {
        if d["kind"] != "mic" {
            continue;
        }
        let Some((name, id)) = d["name"].as_str().zip(d["id"].as_str()) else {
            continue;
        };
        let mut label = name.to_owned();
        let mut suffix = 2;
        while devices.iter().any(|(n, _)| n == &label) {
            label = format!("{name} ({suffix})");
            suffix += 1;
        }
        devices.push((label, id.to_owned()));
    }
    Ok(devices)
}

pub fn devices() -> Result<Devices, String> {
    Ok(Devices {
        mic: microphones()?.into_iter().map(|(n, _)| n).collect(),
        system: vec!["Macの再生音（全体）".into()],
    })
}

pub(super) fn capture(
    state: &Arc<State>,
    names: [String; 2],
    dir: Option<PathBuf>,
    limit: u64,
    ready: &mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    let mut command = helper()?;
    command.arg("stream");
    if !names[0].is_empty() {
        command.arg(
            microphones()?
                .into_iter()
                .find(|(n, _)| n == &names[0])
                .ok_or("選択したマイクが見つかりません。")?
                .1,
        );
    }
    if dir.is_some() {
        command.arg("--interactive");
    }
    run(command, state, dir, limit, ready)
}

fn run(
    mut command: Command,
    state: &Arc<State>,
    dir: Option<PathBuf>,
    limit: u64,
    ready: &mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Macの録音機能を起動できません。{e}"))?;
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::sync_channel(128);
    let reader = thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut recorder = None;
    let mut stopping = None;
    let mut started = false;
    let mut got_mic = false;
    let mut checkpoint = Instant::now();
    let result = (|| -> Result<(), String> {
        loop {
            if state.stopped.load(Ordering::Acquire) {
                drop(child.stdin.take()); // EOF asks Swift to flush both streams.
                if stopping.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(5) {
                    return Err("Macの録音停止がタイムアウトしました。".into());
                }
            }
            let line = match rx.recv_timeout(Duration::from_millis(25)) {
                Ok(line) => line.map_err(|e| e.to_string())?,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => return Err("Macの録音機能が中断されました。".into()),
            };
            let event: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
            match event["event"].as_str() {
                Some("status") => continue,
                Some("error") if event["code"] == "permission_required" && dir.is_none() => {
                    return Err("permission_required".into())
                }
                Some("error") => {
                    return Err(event["error"]
                        .as_str()
                        .unwrap_or("録音に失敗しました。")
                        .into())
                }
                Some("stream_started") if !started => {
                    started = true;
                    if let Some(folder) = &dir {
                        let config = |channels| StreamConfig {
                            channels,
                            sample_rate: cpal::SampleRate(RATE as u32),
                            buffer_size: cpal::BufferSize::Default,
                        };
                        recorder = Some(Recorder::new(folder, limit, &config(1), &config(2))?);
                    }
                    ready
                        .send(Ok(()))
                        .map_err(|_| "録音開始をキャンセルしました。")?;
                }
                Some("pcm") if started => {
                    let source = match event["source"].as_str() {
                        Some("mic") => 0,
                        Some("system") => 1,
                        _ => return Err("録音元が不正です。".into()),
                    };
                    let frame = event["frame"].as_u64().ok_or("録音時刻が不正です。")?;
                    let bytes = STANDARD
                        .decode(event["data"].as_str().unwrap_or(""))
                        .map_err(|e| e.to_string())?;
                    if bytes.is_empty() || bytes.len() % (2 * (source + 1)) != 0 {
                        return Err("音声データが不完全です。".into());
                    }
                    let samples = bytes
                        .chunks_exact(2)
                        .map(|v| i16::from_le_bytes([v[0], v[1]]));
                    let peak = samples.clone().map(i16::unsigned_abs).max().unwrap_or(0);
                    state.peaks[source].fetch_max(peak, Ordering::Relaxed);
                    got_mic |= source == 0;
                    if let Some(r) = &mut recorder {
                        align(r, source, frame, samples)?;
                        if checkpoint.elapsed() >= Duration::from_secs(1) {
                            r.checkpoint()?;
                            checkpoint = Instant::now();
                        }
                    }
                }
                Some("stream_stopped") if started => {
                    if let Some(r) = &mut recorder {
                        if !got_mic {
                            return Err("マイクの入力がありません。".into());
                        }
                        let end = event["frame"].as_u64().ok_or("終了時刻が不正です。")?;
                        if end > r.end(0).max(r.end(1)) + RATE * 5 {
                            return Err("音声入力が中断されました。".into());
                        }
                        r.pad(0, end);
                        r.pad(1, end);
                    }
                    return Ok(());
                }
                _ => return Err("録音機能から予期しない応答がありました。".into()),
            }
        }
    })();
    drop(rx);
    drop(child.stdin.take());
    if result.is_err() {
        let _ = child.kill();
    }
    let exit = child.wait();
    let _ = reader.join();
    let saved = recorder.map(Recorder::finish).transpose();
    result?;
    saved?;
    if !exit.map_err(|e| e.to_string())?.success() {
        return Err("録音が中断されました。".into());
    }
    Ok(())
}

fn align(
    r: &mut Recorder,
    i: usize,
    frame: u64,
    samples: impl Iterator<Item = i16>,
) -> Result<(), String> {
    // Allow a second of delivery skew, without allocating hours of padding
    // across a sleep/wake discontinuity or an invalid host timestamp.
    let latest = r.end(0).max(r.end(1));
    if frame > latest + 5 * RATE || frame > r.end(0) + 5 * RATE {
        return Err("マイクの接続または録音時刻を確認してください。".into());
    }
    let skip = r.end(i).saturating_sub(frame) as usize * (i + 1);
    r.pad(i, frame);
    let chunk: Vec<_> = samples.skip(skip).collect();
    r.pending[i].extend(r.converters[i].convert(&chunk));
    r.drain()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_part_requires_new_approval_after_further_damage() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let app = crate::App::new(root.to_owned(), root.join("resources")).unwrap();
        let folder = crate::data::new_recording(&app.lock().settings).unwrap();
        let cfg = |channels| StreamConfig {
            channels,
            sample_rate: cpal::SampleRate(RATE as u32),
            buffer_size: cpal::BufferSize::Default,
        };
        let mut r = Recorder::new(&folder, RATE, &cfg(1), &cfg(2)).unwrap();
        for i in 0..2 {
            align(&mut r, i, 0, std::iter::repeat_n(1, 144000 * (i + 1))).unwrap();
        }
        r.finish().unwrap();
        std::fs::remove_file(folder.join("system_002.wav")).unwrap();
        app.process(&folder, None).unwrap();
        let original = app.lock().pending.take().unwrap();
        assert_eq!(original.warnings.len(), 1);
        assert!(original.warnings[0].contains("system_002.wav"));
        assert_eq!(original.system[1].start_frame, 2 * RATE);
        std::fs::remove_file(folder.join("mic_003.wav")).unwrap();
        app.process(&folder, Some(original)).unwrap();
        assert_eq!(app.lock().pending.as_ref().unwrap().warnings.len(), 2);
        assert!(!folder.join("transcript.md").exists());
    }

    #[test]
    #[ignore = "Requires compiled MeetingAudio"]
    fn swift_pcm_to_split_wav() {
        let temp = tempfile::tempdir().unwrap();
        let settings = crate::data::load(temp.path()).unwrap();
        let folder = crate::data::new_recording(&settings).unwrap();
        let mut cmd =
            Command::new(Path::new(env!("CARGO_MANIFEST_DIR")).join("../vendor/MeetingAudio"));
        cmd.arg("self-test-stream");
        let state = Arc::new(State::default());
        let (tx, _rx) = mpsc::channel();
        run(cmd, &state, Some(folder.clone()), 12_000, &tx).unwrap();
        for i in 0..2 {
            assert!(state.level(i) > 0.);
            let mut pcm = Vec::new();
            for part in 0..2 {
                let mut wav = hound::WavReader::open(
                    folder.join(parts::filename(["mic", "system"][i], part)),
                )
                .unwrap();
                assert_eq!(wav.spec().channels, i as u16 + 1);
                assert_eq!(wav.duration(), 12000);
                assert_eq!(wav.spec().sample_rate, 48000);
                pcm.extend(wav.samples::<i16>().map(Result::unwrap));
            }
            let first = (1 + 2 * i) * 4800 * (1 + i);
            assert!(pcm[..first].iter().all(|s| *s == 0));
            assert!(pcm[first..].iter().any(|s| *s != 0));
            assert!(pcm[first + 4800 * (i + 1)..].iter().all(|s| *s == 0));
        }
    }
}
