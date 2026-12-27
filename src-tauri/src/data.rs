//! Storage shared with existing Windows Dev recordings. A read never migrates a file.
use chrono::{Local, SecondsFormat};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub output_root: String,
    pub model: String,
    pub transcribe_device: String,
    pub prompt_template: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Debug, Serialize)]
pub struct Meeting {
    pub folder: String,
    pub transcript: String,
    pub prompt: String,
    pub has_audio: bool,
}

pub fn default_template() -> String {
    "# 依頼

以下は会議の文字起こしです。mic は自分の発言、system はPCから聞こえた相手側や共有音声です。この文字起こしをもとに、議事録を作成してください。

# 出力形式

## 会議概要
*

## 決定事項
*

## 議論内容
*

## ToDo

| 担当 | 内容 | 期限 |
| -- | -- | -- |

## 保留事項
*

## 次回確認事項
*

## 重要発言
*".to_owned()
}

// Replacing the directory entry avoids following a pre-existing link into a different meeting.
pub(crate) fn regular_file(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(info) if info.is_file() => Ok(true),
        Ok(_) => Err(format!("通常のファイルではありません。{}", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("{} を確認できません。{e}", path.display())),
    }
}

fn read_text(path: &Path) -> Result<String> {
    fs::read_to_string(path).map_err(|e| format!("{} を読み込めません。{e}", path.display()))
}

pub(crate) fn read_object(path: &Path) -> Result<Map<String, Value>> {
    let text = read_text(path)?;
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("{} の内容を読み取れません。{e}", path.display()))
}

fn stage(folder: &Path, bytes: &[u8]) -> Result<NamedTempFile> {
    let mut file = NamedTempFile::new_in(folder)
        .map_err(|e| format!("{} に一時ファイルを作成できません。{e}", folder.display()))?;
    file.write_all(bytes)
        .and_then(|_| file.as_file().sync_all())
        .map_err(|e| format!("{} に書き込めません。{e}", folder.display()))?;
    Ok(file)
}

fn commit(file: NamedTempFile, path: &Path) -> Result<()> {
    file.persist(path)
        .map(|_| ())
        .map_err(|e| format!("{} を保存できません。{e}", path.display()))
}

pub(crate) fn write_json(folder: &Path, name: &str, value: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    commit(stage(folder, &bytes)?, &folder.join(name))
}

fn existing_settings(root: &Path) -> Result<Map<String, Value>> {
    let path = root.join("settings.json");
    if regular_file(&path)? {
        read_object(&path)
    } else {
        Ok(Map::new())
    }
}

#[cfg(target_os = "macos")]
const MODELS: &[&str] = &["base", "small", "medium", "large-v3", "large-v3-turbo"];
#[cfg(target_os = "macos")]
const DEVICES: &[&str] = &["auto", "cpu", "metal"];
#[cfg(not(target_os = "macos"))]
const MODELS: &[&str] = &["base", "small", "medium", "large-v3-turbo"];
#[cfg(not(target_os = "macos"))]
const DEVICES: &[&str] = &["auto", "cpu", "cuda"];

pub fn load(root: &Path) -> Result<Settings> {
    let saved = existing_settings(root)?;
    let field = |k: &str| saved.get(k).and_then(Value::as_str);
    let mut default_output = root.join("output");
    if cfg!(target_os = "macos")
        && root.ends_with("Library/Application Support/Local Meeting Notes")
    {
        if let Some(home) = root.ancestors().nth(3) {
            default_output = home.join("Documents/Local Meeting Notes");
        }
    }
    let output = field("output_root")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|v| root.join(v))
        .unwrap_or(default_output);
    Ok(Settings {
        output_root: output.to_string_lossy().into_owned(),
        model: field("model")
            .filter(|s| MODELS.contains(s))
            .unwrap_or("large-v3-turbo")
            .to_owned(),
        transcribe_device: field("transcribe_device")
            .filter(|s| DEVICES.contains(s))
            .unwrap_or("auto")
            .to_owned(),
        prompt_template: field("prompt_template")
            .filter(|v| !v.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(default_template),
    })
}

fn validate_prompt(text: &str) -> Result<()> {
    if text.trim().is_empty() {
        return Err("プロンプトを空にはできません。内容を入力してください。".into());
    }
    Ok(())
}

fn output_path(settings: &Settings) -> Result<&Path> {
    let output = Path::new(&settings.output_root);
    if !output.is_absolute() {
        return Err("録音の保存先は絶対パスで指定してください。".into());
    }
    Ok(output)
}

pub fn save(root: &Path, settings: &Settings) -> Result<()> {
    validate_prompt(&settings.prompt_template)?;
    output_path(settings)?;
    if !MODELS.contains(&settings.model.as_str())
        || !DEVICES.contains(&settings.transcribe_device.as_str())
    {
        return Err("文字起こし設定の値が不正です。".into());
    }
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    // Preserve unrecognized settings written by another version of the Dev app.
    let mut saved = existing_settings(root)?;
    saved.insert("output_root".into(), json!(settings.output_root));
    saved.insert("model".into(), json!(settings.model));
    saved.insert(
        "transcribe_device".into(),
        json!(settings.transcribe_device),
    );
    saved.insert("prompt_template".into(), json!(settings.prompt_template));
    write_json(root, "settings.json", &saved)
}

pub fn check_output(settings: &Settings) -> Result<()> {
    let output = output_path(settings)?;
    fs::create_dir_all(output).map_err(|e| format!("保存先を作成できません。{e}"))?;
    stage(output, b"Local Meeting Notes")?
        .close()
        .map_err(|e| format!("保存先の書き込みテストを完了できません。{e}"))
}

fn now_iso() -> String {
    Local::now().to_rfc3339_opts(SecondsFormat::Secs, false)
}

pub fn new_recording(settings: &Settings) -> Result<PathBuf> {
    let output = output_path(settings)?;
    fs::create_dir_all(output).map_err(|e| format!("保存先を作成できません。{e}"))?;
    let folder = output.join(Local::now().format("%Y-%m-%d_%H-%M-%S_%6f").to_string());
    // Never reuse a recording directory, even if the wall clock was reset.
    fs::create_dir(&folder).map_err(|e| format!("録音フォルダを作成できません。{e}"))?;
    let metadata = json!({
        "recording_started_at": now_iso(),
        "recording_stopped_at": null,
        "duration_seconds": null,
        "mic_device_name": null,
        "system_device_name": null,
        "whisper_model": settings.model,
        "app_version": env!("CARGO_PKG_VERSION"),
    });
    write_json(&folder, "metadata.json", &metadata)?;
    Ok(folder)
}

pub fn finish_recording(folder: &Path, duration: f64, mic: &str, system: &str) -> Result<()> {
    let path = folder.join("metadata.json");
    if !regular_file(&path)? || !duration.is_finite() || duration < 0.0 {
        return Err("録音情報を更新できません。".into());
    }
    let mut metadata = read_object(&path)?;
    metadata.insert("recording_stopped_at".into(), json!(now_iso()));
    metadata.insert("duration_seconds".into(), json!(duration));
    metadata.insert("mic_device_name".into(), json!(mic));
    metadata.insert("system_device_name".into(), json!(system));
    write_json(folder, "metadata.json", &metadata)
}

fn has_audio(folder: &Path) -> Result<bool> {
    if !folder.is_absolute() || !folder.is_dir() {
        return Err("録音フォルダを指定してください。".into());
    }
    crate::parts::has_audio(folder)
}

pub fn read_meeting(folder: &Path) -> Result<Meeting> {
    let has_audio = has_audio(folder)?;
    let transcript = folder.join("transcript.md");
    let prompt = folder.join("chatgpt_prompt.md");
    let has_transcript = regular_file(&transcript)?;
    let has_prompt = regular_file(&prompt)?;
    if !has_audio && !has_transcript && !has_prompt {
        return Err("選んだフォルダに音声や文字起こしが見つかりません。".into());
    }
    Ok(Meeting {
        folder: folder.to_string_lossy().into_owned(),
        has_audio,
        transcript: if has_transcript {
            read_text(&transcript)?
        } else {
            String::new()
        },
        prompt: if has_prompt {
            read_text(&prompt)?
        } else {
            String::new()
        },
    })
}

pub fn save_prompt(folder: &Path, prompt: &str) -> Result<()> {
    validate_prompt(prompt)?;
    let path = folder.join("chatgpt_prompt.md");
    if !folder.is_absolute() || !regular_file(&path)? {
        return Err("この録音フォルダに編集できるchatgpt_prompt.mdがありません。".into());
    }
    commit(stage(folder, prompt.as_bytes())?, &path)
}

fn source_names(parts: &[crate::parts::Part]) -> Vec<String> {
    parts
        .iter()
        .filter_map(|p| p.path.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .collect()
}

fn transcript(mic: &[Segment], system: &[Segment], plan: &crate::parts::Plan) -> String {
    let mut segments: Vec<_> = mic
        .iter()
        .map(|s| ("mic", s))
        .chain(system.iter().map(|s| ("system", s)))
        .filter(|(_, s)| !s.text.trim().is_empty())
        .collect();
    segments.sort_by(|a, b| a.1.start.total_cmp(&b.1.start));
    let mut text = String::from("# 文字起こし\n\n");
    if !plan.warnings.is_empty() {
        text.push_str("## 音声の欠損（部分的な文字起こし）\n\n");
        for warning in &plan.warnings {
            text.push_str(&format!("* {warning}\n"));
        }
        text.push_str("\n## 発言記録\n\n");
    }
    for (source, segment) in segments {
        let sec = segment.start as u64;
        text.push_str(&format!(
            "* [{:02}:{:02}] [{source}] {}\n",
            sec / 60,
            sec % 60,
            segment.text.trim()
        ));
    }
    text.push_str("\n## 元ファイル\n\n");
    for name in source_names(&plan.mic)
        .into_iter()
        .chain(source_names(&plan.system))
    {
        text.push_str(&format!("* {name}\n"));
    }
    text.push_str("* mic_transcript.json\n* system_transcript.json\n\n## メモ\n\n* [mic] は自分のマイク音声\n* [system] はPC出力音声\n");
    text
}

#[derive(Default)]
pub struct TrackResult {
    pub segments: Vec<Segment>,
    pub runtime: String,
}

fn track_json(
    source: &str,
    track: &TrackResult,
    parts: &[crate::parts::Part],
    warnings: &[String],
) -> Result<Vec<u8>> {
    let files = source_names(parts);
    serde_json::to_vec_pretty(&json!({
        "source_file": files.first().map_or(source,String::as_str),
        "source_files": files,
        "start_frames_48000":parts.iter().map(|p|p.start_frame).collect::<Vec<_>>(),
        "warnings":warnings,
        "language": "ja",
        "language_probability": null,
        "runtime_device": if track.runtime.is_empty() { "none" } else { &track.runtime },
        "compute_type": "unknown",
        "segments": track.segments,
    }))
    .map_err(|e| e.to_string())
}

pub fn write_results(
    folder: &Path,
    settings: &Settings,
    mic: TrackResult,
    system: TrackResult,
    plan: &crate::parts::Plan,
) -> Result<()> {
    if !has_audio(folder)? {
        return Err("録音フォルダに音声ファイルがありません。".into());
    }
    validate_prompt(&settings.prompt_template)?;
    let transcript = transcript(&mic.segments, &system.segments, plan);
    let prompt = format!(
        "{}\n\n## 文字起こし全文\n\n{transcript}\n",
        settings.prompt_template
    );
    let results = [
        (
            "mic_transcript.json",
            track_json("mic.wav", &mic, &plan.mic, &plan.warnings)?,
        ),
        (
            "system_transcript.json",
            track_json("system.wav", &system, &plan.system, &plan.warnings)?,
        ),
        ("transcript.md", transcript.into_bytes()),
        ("chatgpt_prompt.md", prompt.into_bytes()),
    ];
    // Finish writing all temporary files before replacing any prior results.
    let mut staged = Vec::new();
    let mut originals = Vec::new();
    for (name, bytes) in results {
        let path = folder.join(name);
        if regular_file(&path)? {
            originals.push(name);
        }
        staged.push((path, stage(folder, &bytes)?));
    }
    let mut backup = None;
    if !originals.is_empty() {
        let dir = folder.join(
            Local::now()
                .format("backup_%Y-%m-%d_%H-%M-%S_%6f")
                .to_string(),
        );
        fs::create_dir(&dir).map_err(|e| format!("バックアップ先を作成できません。{e}"))?;
        for name in originals {
            fs::copy(folder.join(name), dir.join(name))
                .map_err(|e| format!("既存の {name} をバックアップできません。{e}"))?;
        }
        backup = Some(dir);
    }
    for (path, file) in staged {
        commit(file, &path).map_err(|e| match &backup {
            Some(dir) => format!("{e} 元のファイルは {} に保存しています。", dir.display()),
            None => e,
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn legacy(folder: &Path) -> crate::parts::Plan {
        let track = |name: &str| {
            let path = folder.join(name);
            path.is_file()
                .then_some(crate::parts::Part {
                    path,
                    start_frame: 0,
                })
                .into_iter()
                .collect()
        };
        crate::parts::Plan {
            mic: track("mic.wav"),
            system: track("system.wav"),
            warnings: vec![],
        }
    }

    #[test]
    fn legacy_settings_are_read_without_changes_and_unknown_fields_survive_edits() {
        let root = tempfile::tempdir().unwrap();
        let settings_path = root.path().join("settings.json");
        let defaults = load(root.path()).unwrap();
        assert_eq!(Path::new(&defaults.output_root), root.path().join("output"));
        assert_eq!(defaults.model, "large-v3-turbo");
        assert!(!settings_path.exists());
        let old = r#"{"model":"medium","transcribe_device":"cuda","prompt_template":"要約 🌸","output_root":"会議 音声","custom":42}"#;
        fs::write(&settings_path, old).unwrap();
        let mut s = load(root.path()).unwrap();
        assert_eq!(fs::read_to_string(&settings_path).unwrap(), old);
        assert_eq!(s.model, "medium");
        assert_eq!(
            s.transcribe_device,
            if cfg!(target_os = "macos") {
                "auto"
            } else {
                "cuda"
            }
        );
        assert_eq!(s.prompt_template, "要約 🌸");
        let output = root.path().join("会議 音声");
        assert_eq!(Path::new(&s.output_root), output);
        check_output(&s).unwrap();
        assert_eq!(fs::read_dir(output).unwrap().count(), 0);
        s.transcribe_device = "auto".into();
        save(root.path(), &s).unwrap();
        assert_eq!(read_object(&settings_path).unwrap()["custom"], 42);
        assert_eq!(load(root.path()).unwrap().output_root, s.output_root);
        s.prompt_template = " ".into();
        assert!(save(root.path(), &s).is_err());
        assert_eq!(load(root.path()).unwrap().prompt_template, "要約 🌸");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_profile_keeps_legacy_model_and_documents_without_rewriting_mlx() {
        let home = tempfile::tempdir().unwrap();
        let root = home
            .path()
            .join("Library/Application Support/Local Meeting Notes");
        fs::create_dir_all(&root).unwrap();
        let old = r#"{"model":"large-v3","transcribe_device":"mlx"}"#;
        fs::write(root.join("settings.json"), old).unwrap();
        let s = load(&root).unwrap();
        assert_eq!(s.model, "large-v3");
        assert_eq!(s.transcribe_device, "auto");
        assert_eq!(
            Path::new(&s.output_root),
            home.path().join("Documents/Local Meeting Notes")
        );
        assert_eq!(fs::read_to_string(root.join("settings.json")).unwrap(), old);
    }

    #[test]
    fn malformed_settings_are_never_overwritten() {
        let root = tempfile::tempdir().unwrap();
        let s = load(root.path()).unwrap();
        let path = root.path().join("settings.json");
        fs::write(&path, "{").unwrap();
        assert!(load(root.path()).is_err());
        assert!(save(root.path(), &s).is_err());
        assert_eq!(read_text(&path).unwrap(), "{");
    }

    #[test]
    fn recording_metadata_survives_stop_and_one_track_is_enough() {
        let root = tempfile::tempdir().unwrap();
        let s = load(root.path()).unwrap();
        let folder = new_recording(&s).unwrap();
        let path = folder.join("metadata.json");
        let initial = read_object(&path).unwrap();
        assert!(initial["recording_stopped_at"].is_null());
        fs::write(folder.join("system.wav"), b"audio").unwrap();
        finish_recording(&folder, 65.25, "マイク", "再生").unwrap();
        let metadata = read_object(&path).unwrap();
        assert_eq!(
            metadata["recording_started_at"],
            initial["recording_started_at"]
        );
        assert!(metadata["recording_stopped_at"].is_string());
        assert_eq!(metadata["duration_seconds"], 65.25);
        assert_eq!(metadata["mic_device_name"], "マイク");
        let meeting = read_meeting(&folder).unwrap();
        assert!(meeting.has_audio);
        assert!(meeting.prompt.is_empty());
        assert!(save_prompt(&folder, "まだ作成されていない").is_err());
        write_results(
            &folder,
            &s,
            TrackResult::default(),
            cpu(vec![segment(1.0, "おはよう")]),
            &legacy(&folder),
        )
        .unwrap();
        assert_eq!(
            read_object(&folder.join("system_transcript.json")).unwrap()["runtime_device"],
            "cpu"
        );
        assert_eq!(
            read_object(&folder.join("mic_transcript.json")).unwrap()["segments"],
            json!([])
        );
        assert_eq!(fs::read(folder.join("system.wav")).unwrap(), b"audio");
    }

    fn cpu(segments: Vec<Segment>) -> TrackResult {
        TrackResult {
            segments,
            runtime: "cpu".into(),
        }
    }
    fn segment(start: f64, text: &str) -> Segment {
        Segment {
            start,
            end: start + 1.0,
            text: text.into(),
        }
    }

    #[test]
    fn transcript_is_chronological_and_reprocessing_backs_up_manual_edits() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        fs::write(folder.join("mic.wav"), b"mic").unwrap();
        fs::write(folder.join("system.wav"), b"system").unwrap();
        let mut s = load(folder).unwrap();
        s.prompt_template = "共通設定".into();
        let mic = vec![segment(3601.8, " 最後 "), segment(2.1, "二番目")];
        let system = vec![segment(1.5, "最初"), segment(2.1, "三番目")];
        write_results(folder, &s, cpu(mic), cpu(system), &legacy(folder)).unwrap();
        let meeting = read_meeting(folder).unwrap();
        assert!(meeting.transcript.starts_with("# 文字起こし\n\n* [00:01] [system] 最初\n* [00:02] [mic] 二番目\n* [00:02] [system] 三番目\n* [60:01] [mic] 最後\n"));
        assert_eq!(
            meeting.prompt,
            format!("共通設定\n\n## 文字起こし全文\n\n{}\n", meeting.transcript)
        );
        save_prompt(folder, "手動編集 🎙️").unwrap();
        assert!(save_prompt(folder, " \n ").is_err());
        write_results(
            folder,
            &s,
            cpu(vec![segment(0.0, "更新後")]),
            TrackResult::default(),
            &legacy(folder),
        )
        .unwrap();
        let backup = fs::read_dir(folder)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.is_dir())
            .unwrap();
        assert_eq!(
            read_text(&backup.join("chatgpt_prompt.md")).unwrap(),
            "手動編集 🎙️"
        );
        assert_eq!(
            read_text(&backup.join("transcript.md")).unwrap(),
            meeting.transcript
        );
        assert!(read_meeting(folder).unwrap().prompt.contains("更新後"));
    }

    #[test]
    fn invalid_output_target_does_not_replace_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let s = load(folder).unwrap();
        fs::write(folder.join("mic.wav"), b"audio").unwrap();
        fs::write(folder.join("transcript.md"), "前回").unwrap();
        fs::create_dir(folder.join("chatgpt_prompt.md")).unwrap();
        assert!(write_results(
            folder,
            &s,
            TrackResult::default(),
            TrackResult::default(),
            &legacy(folder)
        )
        .is_err());
        assert_eq!(read_text(&folder.join("transcript.md")).unwrap(), "前回");
        assert!(!folder.join("mic_transcript.json").exists());
    }
}
