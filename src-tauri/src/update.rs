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

#[derive(Clone)]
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

    fn save(&self, input: impl Read, path: &Path, progress: impl Fn(u8)) -> Result<()> {
        let mut tmp = tempfile::Builder::new()
            .suffix(".part")
            .tempfile_in(path.parent().unwrap())
            .map_err(io_error)?;
        let mut input = input.take(self.size + 1);
        let mut buffer = [0u8; 64 * 1024];
        let mut written = 0;
        let mut reported = 0;
        loop {
            let n = match input.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(io_error(e)),
            };
            tmp.write_all(&buffer[..n]).map_err(io_error)?;
            written += n as u64;
            // Reserve 100% for successful verification and atomic replacement.
            let percent = (written * 100 / self.size).min(99) as u8;
            if percent > reported {
                progress(percent);
                reported = percent;
            }
        }
        if written != self.size {
            return Err(MISMATCH.into());
        }
        tmp.flush().map_err(io_error)?;
        tmp.as_file().sync_all().map_err(io_error)?;
        self.verify(tmp.path())?;
        tmp.persist(path).map_err(|e| io_error(e.error))?;
        progress(100);
        Ok(())
    }
}

#[derive(Clone)]
pub struct Candidate {
    pub release: String,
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

fn client() -> Result<Client> {
    Client::builder()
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
        .map_err(|e| e.to_string())
}

pub fn check() -> Result<Option<Candidate>> {
    let client = client()?;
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
    Ok(newest)
}

pub fn download(root: &Path, candidate: Candidate, progress: impl Fn(u8)) -> Result<Prepared> {
    let client = client()?;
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
            .save(get(&client, &candidate.binary.url, 600)?, &file, progress)?;
    } else {
        progress(100);
    }
    Ok(Prepared {
        version: candidate.release,
        file,
        binary: candidate.binary,
        #[cfg(target_os = "macos")]
        manifest,
    })
}

pub struct Prepared {
    pub version: String,
    file: PathBuf,
    binary: Asset,
    #[cfg(target_os = "macos")]
    manifest: String,
}

#[cfg(test)]
pub(crate) fn test_prepared(root: &Path) -> Prepared {
    Prepared {
        version: "2.0.0".into(),
        file: root.join("missing"),
        binary: Asset {
            url: String::new(),
            size: 3,
            digest: String::new(),
        },
        #[cfg(target_os = "macos")]
        manifest: String::new(),
    }
}

impl Prepared {
    pub fn launch(&self, restart: bool) -> Result<()> {
        self.binary.verify(&self.file)?;
        #[cfg(windows)]
        {
            let dir = self.file.parent().ok_or(INVALID)?;
            let marker = dir.join("applying");
            File::create_new(&marker)
                .and_then(|mut f| f.write_all(b"queued"))
                .map_err(io_error)?;
            let result = self.windows_worker(dir, restart);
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
                restart,
            )
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        Err("この OS は自動更新に対応していません。".into())
    }

    #[cfg(windows)]
    fn windows_worker(&self, dir: &Path, restart: bool) -> Result<()> {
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
            .args(restart.then_some("-Restart"))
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn digest(data: &[u8]) -> String {
        format!("sha256:{:x}", Sha256::digest(data))
    }

    fn release(v: &str) -> Value {
        let asset = |name: &str| {
            json!({
                "name": name, "state": "uploaded", "size": 3, "digest": digest(b"abc"),
                "browser_download_url": format!("{DOWNLOAD}/v{v}/{name}")
            })
        };
        let name = if cfg!(target_os = "macos") {
            format!("LocalMeetingNotes-macos-arm64-{v}.zip")
        } else {
            format!("LocalMeetingNotesSetup-{v}.exe")
        };
        json!({
            "tag_name": format!("v{v}"), "draft": false, "prerelease": false,
            "assets": [asset(&name), asset(MANIFEST)]
        })
    }

    #[test]
    fn numeric_versions_only_and_no_downgrades() {
        let mut draft = release("2.0.0");
        draft["draft"] = json!(true);
        let mut preview = release("2.1.0");
        preview["prerelease"] = json!(true);
        let releases = [
            draft,
            preview,
            release("1.10.0"),
            release("1.9.9"),
            release("99.0.0-beta"),
        ];
        assert_eq!(
            select(&releases, "1.3.0").unwrap().unwrap().release,
            "1.10.0"
        );
        assert!(select(&releases, "1.10.0").unwrap().is_none());
        assert!(version("1.2.3/../abc").is_none());
    }

    #[test]
    fn reject_invalid_metadata_and_untrusted_hosts() {
        for (key, bad) in [
            ("size", json!(0)),
            ("size", json!(1_073_741_825)),
            ("state", json!("starter")),
            ("digest", Value::Null),
            ("digest", json!("sha256:abc")),
            (
                "browser_download_url",
                json!("https://github.com/someone-else"),
            ),
        ] {
            let mut invalid = release("2.0.0");
            invalid["assets"][0][key] = bad;
            assert!(select(&[release("1.5.0"), invalid], "1.3.0").is_err());
        }
        assert!(allowed(
            &Url::parse("https://release-assets.githubusercontent.com/x").unwrap()
        ));
        for url in [
            "http://github.com/",
            "https://github.com:444/",
            "https://user@github.com/",
            "https://github.com.example.com/",
        ] {
            assert!(!allowed(&Url::parse(url).unwrap()));
        }
    }

    #[test]
    #[cfg(windows)]
    fn download_reuses_only_verified_installers() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("updates");
        fs::create_dir(&dir).unwrap();
        let mut candidate = select(&[release("2.0.0")], "1.3.0").unwrap().unwrap();
        // A cache hit must succeed even when a fresh download cannot start.
        candidate.binary.url.clear();
        let file = dir.join(&candidate.name);
        fs::write(&file, b"abc").unwrap();
        let percent = std::cell::Cell::new(0);
        let prepared = download(temp.path(), candidate.clone(), |p| percent.set(p)).unwrap();
        assert_eq!(prepared.version, "2.0.0");
        assert_eq!(percent.get(), 100);
        fs::write(&file, b"abd").unwrap();
        assert!(download(temp.path(), candidate, |_| panic!("unexpected progress")).is_err());
    }

    #[test]
    fn bad_download_never_replaces_good_file_and_launch_rechecks_it() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("update");
        let asset = select(&[release("2.0.0")], "1.3.0")
            .unwrap()
            .unwrap()
            .binary;
        let percent = std::cell::Cell::new(0);
        let progress = |p| {
            assert!(p > percent.get() && p <= 100);
            if p == 100 {
                asset.verify(&file).unwrap();
            }
            percent.set(p);
        };
        asset.save(&b"abc"[..], &file, progress).unwrap();
        assert_eq!(percent.get(), 100);
        for bad in [&b"ab"[..], b"abd", b"abcd"] {
            percent.set(0);
            assert!(asset.save(bad, &file, progress).is_err());
            assert!(percent.get() < 100);
            assert_eq!(fs::read(&file).unwrap(), b"abc");
            assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
        }
        fs::write(&file, b"abd").unwrap();
        let update = Prepared {
            binary: asset,
            file,
            version: "2.0.0".into(),
            #[cfg(target_os = "macos")]
            manifest: String::new(),
        };
        assert_eq!(update.launch(false).unwrap_err(), MISMATCH);
        assert_eq!(update.launch(true).unwrap_err(), MISMATCH);
    }

    #[test]
    fn preferences_and_worker_state_survive_restart() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let dir = root.join("updates");
        assert!(enabled(root));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("preferences.json"), br#"{"enabled":false}"#).unwrap();
        assert!(!enabled(root));
        fs::write(dir.join("update-error.txt"), b"failure").unwrap();
        assert!(previous_failure(root));
        let marker = dir.join("applying");
        fs::write(&marker, "queued").unwrap();
        assert!(applying(root));
        fs::write(&marker, std::process::id().to_string()).unwrap();
        assert!(applying(root));
        fs::write(&marker, "2147000000").unwrap();
        assert!(!applying(root));
        assert!(!marker.exists());
    }

    #[cfg(windows)]
    #[test]
    fn windows_worker_rolls_back_a_failed_upgrade() {
        // The copy exits while its update worker continues, like the installed app.
        let me = std::env::current_exe().unwrap();
        if me.file_name() == Some("LocalMeetingNotes.exe".as_ref()) {
            let file = me.parent().unwrap().join("updates/fixture.exe");
            let source =
                PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/whoami.exe");
            fs::copy(source, &file).unwrap(); // exits non-zero for NSIS arguments
            let data = fs::read(&file).unwrap();
            let binary = Asset {
                url: String::new(),
                size: data.len() as u64,
                digest: digest(&data),
            };
            Prepared {
                file,
                binary,
                version: "2.0.0".into(),
            }
            .launch(false)
            .unwrap();
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("日本語 アプリ's");
        let dir = root.join("updates");
        let list = root.join("resources/update-files.txt");
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir(root.join("resources")).unwrap();
        fs::write(&list, "resources\nLocalMeetingNotes.exe\n").unwrap();
        let app = root.join("LocalMeetingNotes.exe");
        fs::copy(me, &app).unwrap();
        assert!(Command::new(&app)
            .args([
                "--exact",
                "update::tests::windows_worker_rolls_back_a_failed_upgrade"
            ])
            .status()
            .unwrap()
            .success());
        for _ in 0..200 {
            if !dir.join("applying").exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(!dir.join("applying").exists());
        let message = fs::read_to_string(dir.join("update-error.txt")).unwrap();
        assert!(
            message.contains("Installer failed with exit code"),
            "{message}"
        );
        assert!(app.exists() && list.exists());
    }
}
