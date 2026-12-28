//! Verify the existing macos-update.json format and hand off installation to
//! a standalone worker. The updater must only invoke launch_update at idle exit.
use std::{
    env, fs,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

fn bundle() -> Result<PathBuf, String> {
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    exe.ancestors()
        .nth(3)
        .filter(|app| app.extension().is_some_and(|ext| ext == "app"))
        .map(Path::to_owned)
        .ok_or_else(|| "Macのアプリバンドルを特定できません。".to_owned())
}

fn helper(app: &Path) -> PathBuf {
    app.join("Contents/Resources/vendor/MeetingUpdate")
}

fn signed_command(
    executable: &Path,
    action: &str,
    manifest: &str,
    version: &str,
    size: u64,
    digest: &str,
) -> Result<Command, String> {
    let key = option_env!("LMN_MAC_UPDATE_PUBLIC_KEY")
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .ok_or("このビルドにはMac更新の公開鍵がありません。")?;
    if manifest.is_empty() || manifest.len() > 16 * 1024 {
        return Err("Macの更新情報のサイズが不正です。".into());
    }
    let mut command = Command::new(executable);
    command
        .args([action, manifest, key, version, &size.to_string(), digest])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Ok(command)
}

/// The digest includes GitHub's "sha256:" prefix.
pub fn verify_manifest(
    manifest: &str,
    version: &str,
    size: u64,
    digest: &str,
) -> Result<(), String> {
    let mut command = signed_command(
        &helper(&bundle()?),
        "--verify",
        manifest,
        version,
        size,
        digest,
    )?;
    if !command.status().map_err(|e| e.to_string())?.success() {
        return Err("Macの更新情報と署名を確認できませんでした。".into());
    }
    Ok(())
}

pub fn launch_update(
    archive: &Path,
    manifest: &str,
    version: &str,
    size: u64,
    digest: &str,
    restart: bool,
) -> Result<(), String> {
    let app = bundle()?;
    let updates = archive
        .parent()
        .filter(|_| archive.is_absolute())
        .ok_or("Macの更新ファイルの保存先が不正です。")?;
    let worker = tempfile::Builder::new()
        .prefix("mac-worker-")
        .tempdir_in(updates)
        .map_err(|e| e.to_string())?;
    let executable = worker.path().join("MeetingUpdate");
    fs::copy(helper(&app), &executable).map_err(|e| e.to_string())?;
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o700))
        .map_err(|e| e.to_string())?;

    // The worker authenticates the manifest again before acknowledging
    // startup, waits for this PID, then hashes a private copy of the ZIP.
    let action = if restart {
        "--apply-and-restart"
    } else {
        "--apply"
    };
    let mut child = signed_command(&executable, action, manifest, version, size, digest)?
        .arg(archive)
        .arg(app)
        .arg(process::id().to_string())
        .arg(
            if option_env!("LMN_MAC_SIGN_IDENTITY").is_some_and(|s| !s.is_empty()) {
                "notarized"
            } else {
                "adhoc"
            },
        )
        .current_dir(updates)
        .process_group(0)
        .spawn()
        .map_err(|e| e.to_string())?;
    let marker = updates.join("applying");
    let owner = child.id().to_string();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            return Err(
                "Macの更新を開始できません。署名とアプリのインストール先をご確認ください。".into(),
            );
        }
        if fs::read_to_string(&marker).as_deref().ok() == Some(owner.as_str()) {
            // The worker removes its own directory when finished.
            let _ = worker.keep();
            return Ok(());
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Macの更新プログラムが応答しませんでした。".into());
        }
        thread::sleep(Duration::from_millis(50));
    }
}
