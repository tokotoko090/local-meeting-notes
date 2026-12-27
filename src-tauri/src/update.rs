//! Stable-only release lookup and hand-off. The caller owns the idle/dirty checks.
use reqwest::{blocking::Client, redirect::Policy, Url};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

type Result<T> = std::result::Result<T, String>;
const API: &str = "https://api.github.com/repos/tokotoko090/local-meeting-notes/releases";
const DOWNLOAD: &str = "https://github.com/tokotoko090/local-meeting-notes/releases/download";
const MANIFEST: &str = "macos-update.json";
const INVALID: &str = "公開された更新ファイルの情報が不正です。";
const MISMATCH: &str = "更新ファイルのサイズまたは SHA-256 が一致しません。";
const CURRENT: &str = env!("CARGO_PKG_VERSION");

pub fn enabled(root: &Path) -> bool {
    fs::read(root.join("updates/preferences.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|value| value["enabled"].as_bool())
        .unwrap_or(true)
}

pub fn previous_failure(root: &Path) -> bool {
    root.join("updates/update-error.txt").is_file()
}

#[cfg(windows)]
fn powershell() -> Command {
    use std::os::windows::process::CommandExt;
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let mut cmd =
        Command::new(Path::new(&system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
    cmd.creation_flags(0x08000000) // CREATE_NO_WINDOW, not DETACHED_PROCESS
        .args(["-NoProfile", "-NonInteractive"]);
    cmd
}

// The worker replaces "queued" with its PID and removes the marker after installation.
pub fn applying(root: &Path) -> bool {
    let marker = root.join("updates/applying");
    let Ok(owner) = fs::read_to_string(&marker) else {
        return false;
    };
    let active = if let Ok(pid) = owner.trim().parse::<u32>() {
        #[cfg(windows)]
        let status = powershell().args(["-Command", &format!(
            "if (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ exit 0 }} else {{ exit 1 }}"
        )]).output();
        #[cfg(not(windows))]
        let status = Command::new("/bin/kill")
            .args(["-0", &pid.to_string()])
            .output();
        pid > 1 && status.is_ok_and(|p| p.status.success())
    } else {
        marker
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < Duration::from_secs(30))
    };
    if !active {
        let _ = fs::remove_file(marker);
    }
    active
}

fn version(s: &str) -> Option<[u64; 3]> {
    let mut parts = s.split('.');
    let mut numbers = [0; 3];
    for n in &mut numbers {
        let part = parts.next()?;
        *n = part.parse().ok()?;
        if n.to_string() != part {
            return None;
        }
    }
    parts.next().is_none().then_some(numbers)
}

struct Asset {
    url: String,
    size: u64,
    digest: String,
}

impl Asset {
    fn parse(item: &Value, release: &str, name: &str) -> Result<Self> {
        let url = format!("{DOWNLOAD}/v{release}/{name}");
        let size = item["size"].as_u64().ok_or(INVALID)?;
        let digest = item["digest"].as_str().unwrap_or_default();
        let limit = if name == MANIFEST { 16 * 1024 } else { 1 << 30 };
        if item["state"] != "uploaded"
            || item["browser_download_url"] != url
            || !(1..=limit).contains(&size)
            || (name != MANIFEST
                && !digest.strip_prefix("sha256:").is_some_and(|hex| {
                    hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                }))
        {
            return Err(INVALID.into());
        }
        Ok(Self {
            url,
            size,
            digest: digest.into(),
        })
    }

    fn verify(&self, path: &Path) -> Result<()> {
        let mut file = File::open(path).map_err(io_error)?;
        if file.metadata().map_err(io_error)?.len() != self.size {
            return Err(MISMATCH.into());
        }
        let mut hash = Sha256::new();
        let n = io::copy(&mut file, &mut hash).map_err(io_error)?;
        if n != self.size || format!("sha256:{:x}", hash.finalize()) != self.digest {
            return Err(MISMATCH.into());
        }
        Ok(())
    }

    fn save(&self, input: impl Read, path: &Path) -> Result<()> {
        let mut tmp = tempfile::Builder::new()
            .suffix(".part")
            .tempfile_in(path.parent().unwrap())
            .map_err(io_error)?;
        if io::copy(&mut input.take(self.size + 1), &mut tmp).map_err(io_error)? != self.size {
            return Err(MISMATCH.into());
        }
        tmp.flush().map_err(io_error)?;
        tmp.as_file().sync_all().map_err(io_error)?;
        self.verify(tmp.path())?;
        tmp.persist(path).map_err(|e| io_error(e.error))?;
        Ok(())
    }
}

struct Candidate {
    release: String,
    name: String,
    binary: Asset,
    #[cfg(target_os = "macos")]
    manifest: Asset,
}

fn select(releases: &[Value], current: &str) -> Result<Option<Candidate>> {
    let installed = version(current).ok_or(INVALID)?;
    let newest = releases
        .iter()
        .filter_map(|r| {
            if r["draft"] != false || r["prerelease"] != false {
                return None;
            }
            let release = r["tag_name"].as_str()?.strip_prefix('v')?;
            let number = version(release)?;
            if number <= installed {
                return None;
            }
            let name = if cfg!(target_os = "macos") {
                format!("LocalMeetingNotes-macos-arm64-{release}.zip")
            } else {
                format!("LocalMeetingNotesSetup-{release}.exe")
            };
            let assets = r["assets"].as_array()?;
            let binary = assets.iter().find(|a| a["name"] == name)?;
            let manifest = assets.iter().find(|a| a["name"] == MANIFEST);
            if cfg!(target_os = "macos") && manifest.is_none() {
                return None;
            }
            Some((number, release, name, binary, manifest))
        })
        .max_by_key(|entry| entry.0);
    // Validate the newest matching release. Never downgrade on a failed integrity check.
    newest
        .map(|(_, release, name, asset, _manifest)| {
            Ok(Candidate {
                release: release.into(),
                binary: Asset::parse(asset, release, &name)?,
                #[cfg(target_os = "macos")]
                manifest: Asset::parse(_manifest.ok_or(INVALID)?, release, MANIFEST)?,
                name,
            })
        })
        .transpose()
}

fn io_error(e: io::Error) -> String {
    format!("更新ファイルを処理できません。{e}")
}

fn allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}

fn get(client: &Client, url: &str, timeout: u64) -> Result<reqwest::blocking::Response> {
    let response = client
        .get(url)
        .timeout(Duration::from_secs(timeout))
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("GitHub に接続できません。{}", e.without_url()))?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(INVALID.into());
    }
    Ok(response)
}

pub fn prepare(root: &Path) -> Result<Option<Prepared>> {
    let client = Client::builder()
        .user_agent(format!("LocalMeetingNotes/{CURRENT}"))
        .https_only(true)
        .connect_timeout(Duration::from_secs(15))
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() >= 5
                || !allowed(attempt.url())
                || !attempt.previous().iter().all(allowed)
            {
                attempt.error("Unexpected release redirect")
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|e| e.to_string())?;
    let mut newest: Option<Candidate> = None;
    for page in 1..=10 {
        let response = get(&client, &format!("{API}?per_page=100&page={page}"), 15)?;
        let more = response
            .headers()
            .get("link")
            .and_then(|h| h.to_str().ok())
            .is_some_and(|links| links.contains("rel=\"next\""));
        let releases: Vec<Value> =
            serde_json::from_reader(response.take(8 * 1024 * 1024)).map_err(|_| INVALID)?;
        let current = newest.as_ref().map_or(CURRENT, |c| &c.release);
        if let Some(candidate) = select(&releases, current)? {
            newest = Some(candidate);
        }
        if !more {
            break;
        }
        if page == 10 {
            return Err(INVALID.into());
        }
    }
    let Some(candidate) = newest else {
        return Ok(None);
    };
    #[cfg(target_os = "macos")]
    let manifest = {
        let info = &candidate.manifest;
        let mut body = String::new();
        if get(&client, &info.url, 15)?
            .take(info.size + 1)
            .read_to_string(&mut body)
            .map_err(io_error)? as u64
            != info.size
        {
            return Err(MISMATCH.into());
        }
        crate::mac_update::verify_manifest(
            &body,
            &candidate.release,
            candidate.binary.size,
            &candidate.binary.digest,
        )?;
        body
    };
    let directory = root.join("updates");
    fs::create_dir_all(&directory).map_err(io_error)?;
    let file = directory.join(candidate.name);
    if candidate.binary.verify(&file).is_err() {
        candidate
            .binary
            .save(get(&client, &candidate.binary.url, 600)?, &file)?;
    }
    Ok(Some(Prepared {
        version: candidate.release,
        file,
        binary: candidate.binary,
        #[cfg(target_os = "macos")]
        manifest,
    }))
}

pub struct Prepared {
    pub version: String,
    file: PathBuf,
    binary: Asset,
    #[cfg(target_os = "macos")]
    manifest: String,
}

impl Prepared {
    pub fn launch(&self) -> Result<()> {
        self.binary.verify(&self.file)?;
        #[cfg(windows)]
        {
            let dir = self.file.parent().ok_or(INVALID)?;
            let marker = dir.join("applying");
            File::create_new(&marker)
                .and_then(|mut f| f.write_all(b"queued"))
                .map_err(io_error)?;
            let result = self.windows_worker(dir);
            if result.is_err() {
                let _ = fs::remove_file(marker);
            }
            result
        }
        #[cfg(target_os = "macos")]
        {
            crate::mac_update::verify_manifest(
                &self.manifest,
                &self.version,
                self.binary.size,
                &self.binary.digest,
            )?;
            crate::mac_update::launch_update(
                &self.file,
                &self.manifest,
                &self.version,
                self.binary.size,
                &self.binary.digest,
            )
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        Err("この OS は自動更新に対応していません。".into())
    }

    #[cfg(windows)]
    fn windows_worker(&self, dir: &Path) -> Result<()> {
        let exe = std::env::current_exe().map_err(io_error)?;
        let install = exe.parent().ok_or(INVALID)?;
        if exe.file_name() != Some("LocalMeetingNotes.exe".as_ref())
            || !install.join("resources/update-files.txt").is_file()
        {
            return Err("インストール済みのアプリから更新してください。".into());
        }
        let helper = dir.join("apply-update.ps1");
        fs::write(&helper, include_bytes!("../../installer/apply-update.ps1")).map_err(io_error)?;
        // Pass paths as literal argv entries, never interpolate them into a script.
        // The Rust app owns both UI and recording, so the two legacy PIDs are the same.
        let pid = std::process::id().to_string();
        let mut worker = powershell()
            .current_dir(dir)
            .args(["-ExecutionPolicy", "Bypass", "-File"])
            .arg(helper)
            .arg(&self.file)
            .arg(&self.binary.digest[7..])
            .arg(self.binary.size.to_string())
            .arg(install)
            .args([&pid, &pid])
            .stderr(File::create(dir.join("update-worker.log")).map_err(io_error)?)
            .spawn()
            .map_err(io_error)?;
        let expected = worker.id().to_string();
        for _ in 0..100 {
            if worker.try_wait().map_err(io_error)?.is_some() {
                break;
            }
            if fs::read_to_string(dir.join("applying")).is_ok_and(|s| s.trim() == expected) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = worker.kill();
        let _ = worker.wait();
        Err(
            "更新プログラムが起動しませんでした。updates/update-worker.log を確認してください。"
                .into(),
        )
    }
}
