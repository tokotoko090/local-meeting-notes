//! Recording manifest shared by the recorder, automatic transcription and reopening.
//! Positions are measured in 48 kHz frames, never derived from wall-clock duration.
use crate::data::{read_object, regular_file, write_json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{
    collections::BTreeSet,
    fs,
    io::{BufReader, Seek},
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, String>;
const RATE: u64 = 48_000;
const THREE_HOURS: u64 = 3 * 3600 * RATE;
const META: &str = "metadata.json";

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub path: PathBuf,
    pub start_frame: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub mic: Vec<Part>,
    pub system: Vec<Part>,
    pub warnings: Vec<String>,
}

#[derive(Deserialize, Serialize)]
struct Pair {
    mic: String,
    system: String,
    start_frame: u64,
}

pub fn filename(source: &str, index: usize) -> String {
    if index == 0 {
        format!("{source}.wav")
    } else {
        format!("{source}_{:03}.wav", index + 1)
    }
}

fn metadata(folder: &Path) -> Result<Map<String, Value>> {
    let path = folder.join(META);
    if regular_file(&path)? {
        read_object(&path)
    } else {
        Ok(Map::new())
    }
}

pub fn register(folder: &Path, index: usize, start_frame: u64) -> Result<()> {
    let mut meta = metadata(folder)?;
    if meta.contains_key("audio_end_frame") {
        return Err("終了済みの録音には追記できません。".into());
    }
    let pairs = meta
        .entry("audio_parts")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or("録音区間の一覧が不正です。")?;
    if pairs.len() != index || !valid_start(pairs.last(), start_frame) {
        return Err("録音区間の開始位置が不正です。".into());
    }
    pairs.push(json!(Pair {
        mic: filename("mic", index),
        system: filename("system", index),
        start_frame,
    }));
    write_json(folder, META, &meta)
}

fn valid_start(previous: Option<&Value>, frame: u64) -> bool {
    match previous {
        None => frame == 0,
        Some(pair) => pair["start_frame"]
            .as_u64()
            .is_some_and(|start| start < frame),
    }
}

pub fn finalize(folder: &Path, end_frame: u64) -> Result<()> {
    let mut meta = metadata(folder)?;
    let last = meta
        .get("audio_parts")
        .and_then(Value::as_array)
        .and_then(|pairs| pairs.last())
        .ok_or("録音区間の一覧がありません。")?;
    if !valid_start(Some(last), end_frame) || meta.contains_key("audio_end_frame") {
        return Err("録音区間の終了位置が不正です。".into());
    }
    meta.insert("audio_end_frame".into(), json!(end_frame));
    write_json(folder, META, &meta)
}

// Never open a path from metadata. Only accept names the recorder itself generates.
fn part_index(name: &str) -> Option<usize> {
    let stem = name.strip_suffix(".wav")?;
    match stem.split_once('_') {
        None if matches!(stem, "mic" | "system") => Some(0),
        Some((source @ ("mic" | "system"), digits)) => {
            let n = digits.parse::<usize>().ok()?;
            if n < 2 || (n as u64).checked_mul(THREE_HOURS).is_none() {
                return None;
            }
            (filename(source, n - 1) == name).then_some(n - 1)
        }
        _ => None,
    }
}

fn indices(folder: &Path) -> Result<BTreeSet<usize>> {
    if !folder.is_absolute() || !folder.is_dir() {
        return Err("録音フォルダを指定してください。".into());
    }
    let mut found = BTreeSet::new();
    for entry in fs::read_dir(folder).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if let Some(index) = entry.file_name().to_str().and_then(part_index) {
            if entry.file_type().map_err(|e| e.to_string())?.is_file() {
                found.insert(index);
            }
        }
    }
    Ok(found)
}

pub fn has_audio(folder: &Path) -> Result<bool> {
    Ok(!indices(folder)?.is_empty())
}

fn manifest(folder: &Path) -> Option<(Vec<Pair>, Option<u64>)> {
    let mut meta = metadata(folder).ok()?;
    let pairs: Vec<Pair> = serde_json::from_value(meta.remove("audio_parts")?).ok()?;
    let mut next = 0;
    for (i, pair) in pairs.iter().enumerate() {
        if pair.start_frame != next
            || pair.mic != filename("mic", i)
            || pair.system != filename("system", i)
        {
            return None;
        }
        let step = pairs.get(1).map_or(THREE_HOURS, |p| p.start_frame);
        if step == 0 || step > THREE_HOURS {
            return None;
        }
        next = next.checked_add(step)?;
    }
    let last = pairs.last()?.start_frame;
    let end = meta
        .get("audio_end_frame")
        .and_then(Value::as_u64)
        .filter(|&frame| frame > last && frame <= next);
    Some((pairs, end))
}

// Validate both the declared sizes and the actual data extent without decoding hours
// of samples. Older WAVs may contain other rates, channel counts and extra RIFF chunks.
fn frames(path: &Path, channels: Option<u16>) -> Result<u64> {
    if !regular_file(path)? {
        return Err("ファイルがありません".into());
    }
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let bytes = file.metadata().map_err(|e| e.to_string())?.len();
    let mut reader = BufReader::new(file);
    let riff_size = hound::read_wave_header(&mut reader).map_err(|_| "WAVヘッダーが不正です")?;
    reader.rewind().map_err(|e| e.to_string())?;
    let wav = hound::WavReader::new(&mut reader).map_err(|_| "WAVの形式が不正です")?;
    let spec = wav.spec();
    if spec.sample_rate == 0 || wav.duration() == 0 || !(1..=32).contains(&spec.bits_per_sample) {
        return Err("有効な音声がありません".into());
    }
    if let Some(expected) = channels {
        if spec.channels != expected
            || spec.sample_rate != RATE as u32
            || spec.bits_per_sample != 16
            || spec.sample_format != hound::SampleFormat::Int
        {
            return Err("分割録音の音声形式が一致しません".into());
        }
    }
    let length = u64::from(wav.duration());
    let data_size = u64::from(wav.len()) * u64::from(spec.bits_per_sample.div_ceil(8));
    let expected = reader.stream_position().map_err(|e| e.to_string())? + data_size;
    if riff_size > bytes || expected > bytes || (channels.is_some() && expected != riff_size) {
        return Err("WAVのサイズが一致しません".into());
    }
    Ok(length)
}

fn time(frame: u64) -> String {
    let seconds = frame / RATE;
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

impl Plan {
    fn inspect(&mut self, folder: &Path, index: usize, start: u64, end: Option<u64>, legacy: bool) {
        for (name, label, channels, parts) in [
            ("mic", "マイク", 1, &mut self.mic),
            ("system", "PC音声", 2, &mut self.system),
        ] {
            let file = filename(name, index);
            let path = folder.join(&file);
            if legacy
                && (matches!(regular_file(&path), Ok(false))
                    || fs::symlink_metadata(&path).is_ok_and(|f| f.is_file() && f.len() == 0))
            {
                continue;
            }
            let reason = match frames(&path, (!legacy).then_some(channels)) {
                Ok(len) if end.is_some_and(|stop| len != stop - start) => {
                    "録音区間と長さが一致しません".to_string()
                }
                Ok(_) => {
                    parts.push(Part {
                        path,
                        start_frame: start,
                    });
                    continue;
                }
                Err(e) => e,
            };
            self.warnings.push(format!(
                "{label} {}〜{}（{file}）{reason}。",
                time(start),
                end.map(time).unwrap_or_else(|| "終了時刻不明".into())
            ));
        }
    }
}

pub fn scan(folder: &Path) -> Result<Plan> {
    let found = indices(folder)?;
    let mut plan = Plan::default();
    if let Some((pairs, end)) = manifest(folder) {
        if end.is_none() {
            plan.warnings.push(
                "録音の終了位置が未確定です。最後の区間が途中で切れている可能性があります。".into(),
            );
        }
        for (i, pair) in pairs.iter().enumerate() {
            let stop = pairs.get(i + 1).map(|p| p.start_frame).or(end);
            plan.inspect(folder, i, pair.start_frame, stop, false);
        }
        if found.iter().any(|&i| i >= pairs.len()) {
            plan.warnings
                .push("録音情報にない連番ファイルがあり、対象から除外しました。".into());
        }
    } else if found.last().is_some_and(|&i| i > 0) {
        plan.warnings.push(
            "録音区間の情報がないため、ファイル番号から3時間ごとの開始時刻を推定しました。".into(),
        );
        let mut next = 0;
        for &index in &found {
            let start = index as u64 * THREE_HOURS;
            if start > next {
                plan.warnings.push(format!(
                    "マイクとPC音声 {}〜{} のファイルがありません。",
                    time(next),
                    time(start)
                ));
            }
            plan.inspect(folder, index, start, None, false);
            next = start + THREE_HOURS;
        }
    } else {
        plan.inspect(folder, 0, 0, None, true);
    }
    if plan.mic.is_empty() && plan.system.is_empty() {
        return Err(format!(
            "文字起こしできる音声がありません。{}",
            plan.warnings.join("\n")
        ));
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hound::{SampleFormat, WavSpec, WavWriter};

    fn wave(folder: &Path, file: &str, channels: u16, samples: u32) {
        let mut out = WavWriter::create(
            folder.join(file),
            WavSpec {
                channels,
                sample_rate: 48000,
                bits_per_sample: 16,
                sample_format: SampleFormat::Int,
            },
        )
        .unwrap();
        for _ in 0..samples * u32::from(channels) {
            out.write_sample(100i16).unwrap();
        }
        out.finalize().unwrap();
    }

    fn pair(folder: &Path, index: usize, start: u64, samples: u32) {
        register(folder, index, start).unwrap();
        wave(folder, &filename("mic", index), 1, samples);
        wave(folder, &filename("system", index), 2, samples);
    }

    #[test]
    fn finalization_preserves_metadata_and_restart_positions() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path();
        write_json(folder, META, &json!({"existing":"既存"})).unwrap();
        pair(folder, 0, 0, 96);
        pair(folder, 1, 96, 96);
        pair(folder, 2, 192, 59);
        finalize(folder, 251).unwrap();
        let meta = metadata(folder).unwrap();
        assert_eq!(meta["existing"], "既存");
        assert_eq!(meta["audio_parts"][1]["system"], "system_002.wav");
        assert_eq!(meta["audio_end_frame"], 251);
        assert!(register(folder, 3, 251).is_err());
        let plan = scan(folder).unwrap();
        assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
        assert_eq!(plan.mic.len(), 3);
        assert_eq!(plan.system[2].start_frame, 192);
        assert_eq!(scan(folder).unwrap(), plan);
    }

    #[test]
    fn missing_truncated_and_malformed_parts_leave_other_track_and_time_intact() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path();
        for i in 0..3 {
            pair(folder, i, i as u64 * RATE, 48000);
        }
        finalize(folder, 3 * RATE).unwrap();
        fs::remove_file(folder.join("mic_002.wav")).unwrap();
        let plan = scan(folder).unwrap();
        assert_eq!(plan.mic.len(), 2);
        assert_eq!(plan.mic[1].start_frame, 2 * RATE);
        assert_eq!(plan.system.len(), 3);
        assert_eq!(plan.warnings.len(), 1);
        assert!(plan.warnings[0].contains("00:00:01〜00:00:02（mic_002.wav）"));
        let path = folder.join("system.wav");
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(128)
            .unwrap();
        fs::write(folder.join("mic.wav"), b"bad").unwrap();
        wave(folder, "system_003.wav", 2, 47999);
        let changed = scan(folder).unwrap();
        assert_ne!(changed, plan);
        assert_eq!(changed.warnings.len(), 4);
        assert_eq!(changed.system.len(), 1);
        assert_eq!(changed.system[0].start_frame, RATE);
        assert_eq!(changed.mic[0].start_frame, 2 * RATE);
        assert_eq!(scan(folder).unwrap(), changed);
    }

    #[test]
    fn legacy_surround_does_not_require_a_companion_wav_or_valid_metadata() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path();
        wave(folder, "system.wav", 8, 120);
        fs::write(folder.join(META), "{").unwrap();
        let plan = scan(folder).unwrap();
        assert!(plan.warnings.is_empty());
        assert!(plan.mic.is_empty());
        assert_eq!(plan.system[0].start_frame, 0);
        fs::write(folder.join("mic.wav"), []).unwrap();
        assert_eq!(scan(folder).unwrap(), plan);
        assert!(register(folder, 0, 0).is_err());
        assert_eq!(fs::read_to_string(folder.join(META)).unwrap(), "{");
    }

    #[test]
    fn orphan_parts_are_ordered_by_canonical_number_and_gaps_are_not_compressed() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path();
        for name in [
            "mic_02.wav",
            "mic_001.wav",
            "mic_000.wav",
            "mic_0002.wav",
            "mic_9999999999999999999.wav",
            "mic_002.wav.bak",
        ] {
            fs::write(folder.join(name), b"other").unwrap();
        }
        assert!(!has_audio(folder).unwrap());
        wave(folder, "mic_010.wav", 1, 240);
        wave(folder, "mic_002.wav", 1, 240);
        assert!(has_audio(folder).unwrap());
        let plan = scan(folder).unwrap();
        assert_eq!(plan.mic.len(), 2);
        assert_eq!(plan.mic[0].start_frame, THREE_HOURS);
        assert_eq!(plan.mic[1].start_frame, 9 * THREE_HOURS);
        assert!(plan
            .warnings
            .iter()
            .any(|s| s.contains("06:00:00〜27:00:00")));
        assert!(plan.warnings.iter().any(|s| s.contains("推定")));
    }

    #[test]
    fn untrusted_manifest_cannot_redirect_audio_outside_recording() {
        let tmp = tempfile::tempdir().unwrap();
        wave(tmp.path(), "mic.wav", 1, 120);
        let folder = tmp.path().join("recording");
        fs::create_dir(&folder).unwrap();
        write_json(
            &folder,
            META,
            &json!({"audio_parts":[{"start_frame":0,"mic":"../mic.wav","system":"system.wav"}]}),
        )
        .unwrap();
        assert!(scan(&folder).is_err());
    }
}
