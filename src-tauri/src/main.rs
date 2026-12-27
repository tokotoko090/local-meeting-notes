#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod audio;
mod data;
mod engine;
#[cfg(target_os = "macos")]
#[cfg(feature = "stable")]
mod mac_update;
mod parts;
#[cfg(feature = "stable")]
mod update;
use data::Settings;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};
use tauri::{Manager, State};
type Result<T = ()> = std::result::Result<T, String>;
type Shared = Arc<App>;

struct App {
    #[cfg(feature = "stable")]
    update: std::sync::OnceLock<Result<Option<update::Prepared>>>,
    #[cfg(feature = "stable")]
    attempted_update: std::sync::atomic::AtomicBool,
    root: PathBuf,
    resources: PathBuf,
    inner: Mutex<Inner>,
}
#[derive(serde::Serialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Phase {
    Idle,
    Setup,
    Recording,
    Stopping,
    Transcribing,
    Confirming,
}
struct Recording {
    session: audio::Session,
    folder: PathBuf,
    started: Instant,
    mic: String,
    system: String,
    auto: bool,
}
struct Inner {
    settings: Settings,
    device: String,
    phase: Phase,
    progress: String,
    error: String,
    devices: audio::Devices,
    preview: Option<audio::Session>,
    inputs: Option<(String, String)>,
    minimized: bool,
    recording: Option<Recording>,
    meeting: Option<data::Meeting>,
    pending: Option<parts::Plan>,
}
impl Inner {
    fn idle(&self) -> Result {
        if self.phase != Phase::Idle {
            return Err("処理が終わるまでお待ちください。".into());
        }
        Ok(())
    }
    fn available(&self) -> Result {
        self.idle()?;
        if self.device.is_empty() {
            return Err("初回セットアップが必要です。".into());
        }
        Ok(())
    }
    fn pause(&mut self) {
        self.inputs = None;
        self.preview = None;
    }
    fn visibility(&mut self, minimized: bool) {
        if self.minimized == minimized {
            return;
        }
        self.minimized = minimized;
        if minimized {
            self.preview = None
        } else if let Err(e) = self.start_preview() {
            self.error = e
        }
    }
    fn start_preview(&mut self) -> Result {
        if !self.minimized && self.phase == Phase::Idle && self.preview.is_none() {
            if let Some((mic, system)) = &self.inputs {
                match audio::Session::start(mic, system, None) {
                    Ok(session) => self.preview = Some(session),
                    #[cfg(target_os = "macos")]
                    Err(e) if e == "permission_required" => (),
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(())
    }
    fn begin(&mut self, phase: Phase) {
        self.pause();
        self.phase = phase;
        self.error.clear();
        self.progress.clear();
    }
}
fn marker(root: &Path) -> PathBuf {
    root.join("rust-setup-v1.json")
}
fn check_setup(root: &Path, resources: &Path, s: &Settings) -> Option<String> {
    let v: Value = serde_json::from_slice(&fs::read(marker(root)).ok()?).ok()?;
    let mode = v["actual"].as_str()?;
    (v["model"] == s.model
        && v["device"] == s.transcribe_device
        && v["output"] == s.output_root
        && matches!(mode, engine::GPU | "cpu")
        && engine::ready(resources, root, &s.model, mode)
        && data::check_output(s).is_ok())
    .then(|| mode.to_owned())
}
impl App {
    fn new(root: PathBuf, resources: PathBuf) -> Result<Shared> {
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let settings = data::load(&root)?;
        let device = check_setup(&root, &resources, &settings).unwrap_or_default();
        let devices = audio::devices().unwrap_or(audio::Devices {
            mic: vec![],
            system: vec![],
        });
        Ok(Arc::new(Self {
            #[cfg(feature = "stable")]
            update: std::sync::OnceLock::new(),
            #[cfg(feature = "stable")]
            attempted_update: Default::default(),
            root,
            resources,
            inner: Mutex::new(Inner {
                settings,
                device,
                devices,
                phase: Phase::Idle,
                progress: String::new(),
                error: String::new(),
                preview: None,
                inputs: None,
                minimized: false,
                recording: None,
                meeting: None,
                pending: None,
            }),
        }))
    }
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn persist(&self, s: &Settings, actual: &str) -> Result {
        data::save(&self.root, s)?;
        let mut tmp = tempfile::NamedTempFile::new_in(&self.root).map_err(|e| e.to_string())?;
        serde_json::to_writer(
            &mut tmp,
            &json!({"model":s.model,"device":s.transcribe_device,
            "actual":actual,"output":s.output_root}),
        )
        .map_err(|e| e.to_string())?;
        tmp.persist(marker(&self.root)).map_err(|e| e.to_string())?;
        Ok(())
    }
    fn progress(&self, message: String) {
        self.lock().progress = message;
    }
    fn work(self: &Arc<Self>, job: impl FnOnce(&App) -> Result + Send + 'static) {
        let app = self.clone();
        thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&app)))
                .unwrap_or_else(|_| Err("処理が中断されました。保存先を確認してください。".into()));
            let mut s = app.lock();
            if result.is_err() {
                s.pending = None;
            }
            s.phase = if s.pending.is_some() {
                Phase::Confirming
            } else {
                Phase::Idle
            };
            s.progress.clear();
            s.error = result.err().unwrap_or_default();
        });
    }
    fn setup(self: &Arc<Self>, settings: Settings) -> Result {
        {
            let mut s = self.lock();
            s.idle()?;
            s.begin(Phase::Setup);
        }
        self.work(move |app| {
            app.progress("録音の保存先を確認しています".into());
            data::check_output(&settings)?;
            let device = engine::prepare(
                &app.resources,
                &app.root,
                &settings.model,
                &settings.transcribe_device,
                &|p| app.progress(p),
            )?;
            app.persist(&settings, &device)?;
            let mut s = app.lock();
            s.settings = settings;
            s.device = device;
            Ok(())
        });
        Ok(())
    }
    fn process(&self, folder: &Path, approved: Option<parts::Plan>) -> Result {
        self.progress("録音ファイルと時間帯を確認しています".into());
        let plan = parts::scan(folder)?;
        // Recheck after confirmation. New damage must never be silently accepted.
        if !plan.warnings.is_empty() && approved.as_ref() != Some(&plan) {
            self.lock().pending = Some(plan);
            return Ok(());
        }
        let settings = {
            let mut s = self.lock();
            s.phase = Phase::Transcribing;
            s.settings.clone()
        };
        let track = |files: &[parts::Part], label: &str| {
            if files.is_empty() {
                return Ok(data::TrackResult::default());
            }
            self.progress(format!("{label}を文字起こししています"));
            engine::transcribe(
                &self.resources,
                &self.root,
                &settings.model,
                &settings.transcribe_device,
                files,
                &|p| self.progress(format!("{label}　{p}")),
            )
        };
        let mic = track(&plan.mic, "マイク")?;
        let system = track(&plan.system, "PC音声")?;
        if mic.segments.is_empty() && system.segments.is_empty() {
            return Err("発話を検出できませんでした。保存した音声を確認してください。".into());
        }
        if settings.transcribe_device == "auto"
            && [&mic, &system].iter().any(|t| t.runtime.contains("cpu"))
        {
            self.lock().device = "cpu".into();
        }
        if parts::scan(folder)? != plan {
            return Err(
                "処理中に音声ファイルの構成が変わりました。録音を開き直してください。".into(),
            );
        }
        data::write_results(folder, &settings, mic, system, &plan)?;
        let meeting = data::read_meeting(folder)?;
        self.lock().meeting = Some(meeting);
        Ok(())
    }
    fn start(&self, mic: String, system: String, auto: bool) -> Result {
        let mut s = self.lock();
        s.available()?;
        s.pause();
        let folder = data::new_recording(&s.settings)?;
        // Short intervals are only available in a marked, isolated test profile.
        let test_limit = if self.root.join(".lmn-test").is_file()
            && std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--test-profile"))
        {
            std::env::var("LMN_TEST_SPLIT_FRAMES")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .filter(|n| (48000..audio::PART_FRAMES).contains(n))
        } else {
            None
        };
        let started = match test_limit {
            None => audio::Session::start(&mic, &system, Some(&folder)),
            Some(limit) => audio::Session::start_with_limit(&mic, &system, Some(&folder), limit),
        };
        let session = match started {
            Ok(session) => session,
            Err(error) => {
                // Keep partial WAVs, even on startup errors, and never leave an open-ended meeting.
                let _ = data::finish_recording(&folder, 0., &mic, &system);
                return Err(error);
            }
        };
        s.begin(Phase::Recording);
        s.meeting = None;
        s.recording = Some(Recording {
            session,
            started: Instant::now(),
            mic,
            system,
            folder,
            auto,
        });
        Ok(())
    }
    fn finish(self: &Arc<Self>) -> Result {
        let rec = {
            let mut s = self.lock();
            let rec = s.recording.take().ok_or("録音中ではありません。")?;
            s.begin(Phase::Stopping);
            rec
        };
        self.work(move |app| {
            let duration = rec.started.elapsed().as_secs_f64();
            let stopped = rec.session.stop();
            let metadata = data::finish_recording(&rec.folder, duration, &rec.mic, &rec.system);
            let meeting = data::read_meeting(&rec.folder);
            let interrupted = stopped.and(metadata);
            let loaded = meeting.map(|m| app.lock().meeting = Some(m));
            interrupted.map_err(|e| format!("{e}　保存先 {}", rec.folder.display()))?;
            loaded?;
            if rec.auto {
                app.process(&rec.folder, None)?
            }
            Ok(())
        });
        Ok(())
    }
}

#[tauri::command]
async fn status(app: State<'_, Shared>) -> Result<Value> {
    #[cfg(feature = "stable")]
    let (version, error) = match app.update.get() {
        Some(Ok(Some(p)))
            if !app
                .attempted_update
                .load(std::sync::atomic::Ordering::Relaxed) =>
        {
            (Some(&p.version), None)
        }
        Some(Err(e)) => (None, Some(e)),
        _ => (None, None),
    };
    #[cfg(not(feature = "stable"))]
    let (version, error) = (None::<String>, None::<String>);
    let s = app.lock();
    let levels = s
        .recording
        .as_ref()
        .map(|r| &r.session)
        .or(s.preview.as_ref())
        .map(|a| a.levels())
        .unwrap_or(audio::Levels {
            mic: 0.,
            system: 0.,
            error: None,
        });
    Ok(
        json!({"mac":cfg!(target_os="macos"),"settings":s.settings,"default_template":data::default_template(),
        "stable":cfg!(feature="stable"),"version":env!("CARGO_PKG_VERSION"),
        "updateVersion":version,"updateError":error,
        "ready":!s.device.is_empty(),"device":s.device,"devices":s.devices,
        "phase":s.phase,"progress":s.progress,"error":s.error,"monitoring":s.preview.is_some(),
        "levels":levels,"elapsed":s.recording.as_ref().map(|r|r.started.elapsed().as_secs()).unwrap_or(0),
        "warnings":s.pending.as_ref().map(|p|p.warnings.as_slice()).unwrap_or_default(),
        "meeting":s.meeting}),
    )
}
#[tauri::command]
fn setup_environment(app: State<Shared>, settings: Settings) -> Result {
    app.setup(settings)
}
#[tauri::command]
async fn save_settings(app: State<'_, Shared>, settings: Settings) -> Result {
    let mut s = app.lock();
    s.available()?;
    if s.settings.model != settings.model
        || s.settings.transcribe_device != settings.transcribe_device
    {
        return Err("モデルまたは処理方法を変更したら、もう一度セットアップしてください。".into());
    }
    data::check_output(&settings)?;
    app.persist(&settings, &s.device)?;
    s.settings = settings;
    Ok(())
}
#[tauri::command]
async fn monitor(app: State<'_, Shared>, mic: String, system: String) -> Result {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--test-profile"))
        && std::env::var("LMN_TEST_NO_PREVIEW").as_deref() == Ok("1")
    {
        return Ok(());
    }
    let mut s = app.lock();
    s.available()?;
    let selection = Some((mic, system));
    if s.inputs != selection {
        s.preview = None;
    }
    s.inputs = selection;
    s.start_preview()
}
#[tauri::command]
async fn unmonitor(app: State<'_, Shared>) -> Result {
    app.lock().pause();
    Ok(())
}
#[tauri::command]
async fn refresh(app: State<'_, Shared>) -> Result {
    let mut s = app.lock();
    s.idle()?;
    s.pause();
    s.devices = audio::devices()?;
    Ok(())
}
#[tauri::command]
async fn record(app: State<'_, Shared>, mic: String, system: String, auto: bool) -> Result {
    app.start(mic, system, auto)
}
#[tauri::command]
fn stop(app: State<Shared>) -> Result {
    app.finish()
}
#[tauri::command]
async fn pick_folder() -> Option<String> {
    rfd::AsyncFileDialog::new()
        .pick_folder()
        .await
        .map(|p| p.path().to_string_lossy().into_owned())
}
#[tauri::command]
async fn open_meeting(app: State<'_, Shared>, folder: String) -> Result<Value> {
    let mut s = app.lock();
    s.available()?;
    let meeting = data::read_meeting(Path::new(&folder))?;
    s.error.clear();
    s.meeting = Some(meeting);
    Ok(json!(s.meeting))
}
fn selected(s: &Inner, folder: &str) -> Result {
    s.available()?;
    if !s.meeting.as_ref().is_some_and(|m| m.folder == folder) {
        return Err("対象の録音を開き直してください。".into());
    }
    Ok(())
}
#[tauri::command]
fn transcribe(app: State<Shared>, folder: String) -> Result {
    {
        let mut s = app.lock();
        selected(&s, &folder)?;
        s.begin(Phase::Transcribing);
    }
    app.work(move |a| a.process(Path::new(&folder), None));
    Ok(())
}
#[tauri::command]
fn resolve_missing(app: State<Shared>, proceed: bool) -> Result {
    let (folder, approved) = {
        let mut s = app.lock();
        if s.phase != Phase::Confirming {
            return Err("確認待ちの録音がありません。".into());
        }
        let folder = s
            .meeting
            .as_ref()
            .ok_or("録音を開き直してください。")?
            .folder
            .clone();
        let approved = s
            .pending
            .take()
            .ok_or("音声ファイルを再確認してください。")?;
        if !proceed {
            s.phase = Phase::Idle;
            return Ok(());
        }
        s.begin(Phase::Transcribing);
        (folder, approved)
    };
    app.work(move |a| a.process(Path::new(&folder), Some(approved)));
    Ok(())
}
#[tauri::command]
async fn save_prompt(app: State<'_, Shared>, folder: String, prompt: String) -> Result {
    let mut s = app.lock();
    selected(&s, &folder)?;
    data::save_prompt(Path::new(&folder), &prompt)?;
    if let Some(m) = s.meeting.as_mut() {
        m.prompt = prompt
    }
    Ok(())
}
#[tauri::command]
fn clear_result(app: State<Shared>) -> Result {
    let mut s = app.lock();
    s.idle()?;
    s.meeting = None;
    s.error.clear();
    Ok(())
}
#[tauri::command]
async fn reveal(folder: String) -> Result {
    let path = Path::new(&folder);
    if !path.is_absolute() || !path.is_dir() {
        return Err("フォルダーが見つかりません。".into());
    }
    #[cfg(not(target_os = "macos"))]
    let mut command = std::process::Command::new(
        PathBuf::from(
            std::env::var_os("SystemRoot").ok_or("Windows フォルダーが見つかりません。")?,
        )
        .join("explorer.exe"),
    );
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("/usr/bin/open");
    command
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}
#[tauri::command]
fn copy_text(text: String) -> Result {
    arboard::Clipboard::new()
        .and_then(|mut c| c.set_text(text))
        .map_err(|e| e.to_string())
}
#[tauri::command]
fn minimize(window: tauri::Window) -> Result {
    window.minimize().map_err(|e| e.to_string())
}
#[tauri::command]
async fn exit_app(window: tauri::Window, app: State<'_, Shared>) -> Result {
    let mut s = app.lock();
    s.idle()?;
    #[cfg(feature = "stable")]
    if let Some(Ok(Some(p))) = app.update.get() {
        if !app
            .attempted_update
            .swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            p.launch().map_err(|e| {
                format!("更新を開始できませんでした。もう一度閉じると更新せずに終了します。{e}")
            })?;
        }
    }
    s.pause();
    drop(s);
    window.app_handle().exit(0);
    Ok(())
}

fn profile(default: PathBuf) -> std::io::Result<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("--test-profile")) {
        return Ok(default);
    }
    let root = PathBuf::from(args.next().unwrap_or_default());
    if !root.is_absolute() || !root.join(".lmn-test").is_file() {
        return Err(std::io::Error::other("テスト用の保存先が不正です。"));
    }
    Ok(root)
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .setup(|app| {
            let stable = cfg!(feature = "stable");
            #[cfg(target_os = "macos")]
            let default = app
                .path()
                .home_dir()?
                .join("Library/Application Support")
                .join(if stable {
                    "Local Meeting Notes"
                } else {
                    "Local Meeting Notes (Dev)"
                });
            #[cfg(not(target_os = "macos"))]
            let default = app.path().local_data_dir()?.join(if stable {
                "LocalMeetingNotes"
            } else {
                "LocalMeetingNotesDev"
            });
            #[cfg(target_os = "macos")]
            {
                // AppKit's default Quit item terminates directly, bypassing
                // the recording/edit guard and the idle update handoff.
                let menu = tauri::menu::Menu::default(app.handle())?;
                if let Some(sub) = menu.items()?.first().and_then(|m| m.as_submenu()) {
                    if let Some(last) = sub.items()?.len().checked_sub(1) {
                        sub.remove_at(last)?;
                    }
                    sub.append(&tauri::menu::MenuItem::with_id(
                        app,
                        "lmn-quit",
                        "Local Meeting Notes を終了",
                        true,
                        Some("Cmd+Q"),
                    )?)?;
                }
                app.set_menu(menu)?;
                app.on_menu_event(|handle, event| {
                    if event.id().as_ref() == "lmn-quit" {
                        if let Some(win) = handle.get_webview_window("main") {
                            let _ = win.unminimize();
                            let _ = win.set_focus();
                            let _ = win.close();
                        }
                    }
                });
            }
            let root = profile(default)?;
            #[cfg(feature = "stable")]
            if update::applying(&root) {
                app.handle().exit(0);
                return Ok(());
            }
            let resources = app.path().resource_dir()?.join("resources");
            let state = App::new(root, resources).map_err(std::io::Error::other)?;
            app.manage(state.clone());
            let win = app.get_webview_window("main").unwrap();
            #[cfg(feature = "stable")]
            if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new("--test-profile"))
                && update::enabled(&state.root)
            {
                let updater = state.clone();
                let view = win.clone();
                thread::spawn(move || {
                    let result = update::prepare(&updater.root).and_then(|candidate| {
                        if candidate.is_none() && update::previous_failure(&updater.root) {
                            return Err(
                                "前回の更新に失敗しました。現在のバージョンで続行します。".into()
                            );
                        }
                        Ok(candidate)
                    });
                    let _ = updater.update.set(result);
                    let _ = view.eval("window.dispatchEvent(new Event('lmn-update'))");
                });
            }
            // WebView timers can be suspended when minimized. Own audio lifetime on the native side.
            thread::spawn(move || loop {
                thread::sleep(Duration::from_millis(200));
                let Ok(minimized) = win.is_minimized() else {
                    break;
                };
                let mut s = state.lock();
                s.visibility(minimized);
                let failed = s
                    .recording
                    .as_ref()
                    .is_some_and(|r| r.session.error().is_some());
                drop(s);
                if failed {
                    let _ = state.finish();
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                if let Some(w) = window.get_webview_window("main") {
                    let _ = w.eval("window.dispatchEvent(new Event('lmn-close'))");
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            status,
            setup_environment,
            save_settings,
            monitor,
            unmonitor,
            refresh,
            record,
            stop,
            pick_folder,
            open_meeting,
            transcribe,
            resolve_missing,
            save_prompt,
            reveal,
            copy_text,
            clear_result,
            minimize,
            exit_app
        ])
        .run(tauri::generate_context!())
        .expect("Local Meeting Notes");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_recording_read_only() {
        let Some(dir) = std::env::var_os("LMN_LEGACY_TEST_DIR") else {
            return;
        };
        let folder = Path::new(&dir);
        let plan = parts::scan(folder).unwrap();
        assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
        assert_eq!((plan.mic.len(), plan.system.len()), (1, 1));
        assert_eq!(
            hound::WavReader::open(&plan.system[0].path)
                .unwrap()
                .spec()
                .channels,
            8
        );
        assert!(data::read_meeting(folder).unwrap().has_audio);
    }

    #[test]
    fn setup_failure_blocks_recording_without_overwriting_the_profile() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let app = App::new(root.to_owned(), root.join("resources")).unwrap();
        let mut settings = app.lock().settings.clone();
        assert!(app.start(String::new(), String::new(), true).is_err());
        let blocked = root.join("not-a-directory");
        fs::write(&blocked, "test").unwrap();
        settings.output_root = blocked.to_string_lossy().into_owned();
        app.setup(settings).unwrap();
        for _ in 0..200 {
            if app.lock().phase == Phase::Idle {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let s = app.lock();
        assert!(s.phase == Phase::Idle && !s.error.is_empty() && s.available().is_err());
        assert!(!marker(root).exists() && !root.join("settings.json").exists());
    }

    #[test]
    fn restart_requires_matching_settings_and_prepared_resources() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let resources = root.join("resources");
        let app = App::new(root.to_owned(), resources.clone()).unwrap();
        let mut settings = app.lock().settings.clone();
        settings.model = "base".into();
        app.persist(&settings, "cpu").unwrap();
        assert!(check_setup(root, &resources, &settings).is_none());
        let binary = resources.join(if cfg!(target_os = "macos") {
            "mac/whisper-cli"
        } else {
            "cpu/whisper-cli.exe"
        });
        fs::create_dir_all(binary.parent().unwrap()).unwrap();
        fs::write(binary, []).unwrap();
        fs::create_dir(root.join("rust-models")).unwrap();
        let model = fs::File::create(root.join("rust-models/ggml-base.bin")).unwrap();
        model.set_len(147951465).unwrap();
        assert_eq!(
            check_setup(root, &resources, &settings).as_deref(),
            Some("cpu")
        );
        settings.transcribe_device = "cuda".into();
        assert!(check_setup(root, &resources, &settings).is_none());
    }

    #[test]
    #[ignore = "Uses the Windows default microphone and PC audio in a temporary directory"]
    fn preview_is_released_and_recording_is_preserved_on_minimize() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::new(dir.path().to_owned(), dir.path().to_owned()).unwrap();
        {
            let mut s = app.lock();
            s.device = "cpu".into();
            s.inputs = Some(Default::default());
            s.start_preview().unwrap();
            assert!(s.preview.is_some());
            s.visibility(true);
            assert!(s.preview.is_none());
            s.visibility(false);
            assert!(s.preview.is_some());
        }
        app.start(String::new(), String::new(), false).unwrap();
        app.lock().visibility(true);
        thread::sleep(Duration::from_millis(1500));
        assert!(app.lock().idle().is_err());
        assert!(app.start(String::new(), String::new(), false).is_err());
        app.lock().visibility(false);
        app.finish().unwrap();
        assert!(app.finish().is_err());
        for _ in 0..200 {
            if app.lock().phase == Phase::Idle {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let s = app.lock();
        assert!(s.error.is_empty(), "{}", s.error);
        let folder = Path::new(&s.meeting.as_ref().unwrap().folder);
        for name in ["mic.wav", "system.wav"] {
            let wav = hound::WavReader::open(folder.join(name)).unwrap();
            assert!(wav.duration() >= wav.spec().sample_rate);
        }
    }
}
