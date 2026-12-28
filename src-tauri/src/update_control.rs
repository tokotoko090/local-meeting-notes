//! Stable update policy. All transitions share the recording/exit lock.
use crate::{
    data,
    update::{self, Candidate, Prepared},
    Result, Shared,
};
use serde_json::{json, Value};
use std::{fs, path::Path, thread};
use tauri::WebviewWindow;

enum State {
    Idle,
    Checking,
    Latest,
    Available(Candidate),
    Downloading(String, u8),
    Ready(Prepared),
    Error(String),
}

pub struct Updates {
    enabled: bool,
    scheduled: bool,
    state: State,
}

impl Updates {
    pub fn new(root: &Path) -> Self {
        Self {
            enabled: update::enabled(root),
            scheduled: false,
            state: State::Idle,
        }
    }

    pub fn save(&mut self, root: &Path, enabled: Option<bool>) -> Result {
        let Some(enabled) = enabled.filter(|v| *v != self.enabled) else {
            return Ok(());
        };
        let dir = root.join("updates");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        data::write_json(&dir, "preferences.json", &json!({"enabled":enabled}))?;
        self.enabled = enabled;
        self.scheduled = enabled && matches!(self.state, State::Ready(_));
        Ok(())
    }

    pub fn status(&self, mut status: Value) -> Value {
        let (state, version, progress, error) = match &self.state {
            State::Idle => ("idle", None, 0, None),
            State::Checking => ("checking", None, 0, None),
            State::Latest => ("latest", None, 0, None),
            State::Available(c) => ("available", Some(&c.release), 0, None),
            State::Downloading(v, n) => ("downloading", Some(v), *n, None),
            State::Ready(p) => ("ready", Some(&p.version), 100, None),
            State::Error(e) => ("error", None, 0, Some(e)),
        };
        status["autoUpdate"] = json!(self.enabled);
        status["updateState"] = json!(state);
        status["updateVersion"] = json!(version);
        status["updateProgress"] = json!(progress);
        status["updateError"] = json!(error);
        status["updateScheduled"] = json!(self.scheduled);
        status
    }

    fn begin(&mut self, action: &str) -> Result<Option<Candidate>> {
        match (action, &self.state) {
            ("check", State::Idle | State::Latest | State::Error(_)) => {
                self.state = State::Checking;
                Ok(None)
            }
            ("download", State::Available(c)) => {
                let candidate = c.clone();
                self.state = State::Downloading(c.release.clone(), 0);
                Ok(Some(candidate))
            }
            ("schedule", State::Ready(_)) => {
                self.scheduled = true;
                Ok(None)
            }
            _ => Err("現在の更新状況ではこの操作はできません。".into()),
        }
    }

    fn ready(&mut self, prepared: Prepared) {
        self.state = State::Ready(prepared);
        self.scheduled = self.enabled;
    }

    pub fn launch(&mut self, restart: bool) -> Result {
        if !restart && !self.scheduled {
            return Ok(());
        }
        let State::Ready(p) = &self.state else {
            return Err("更新の準備ができていません。".into());
        };
        self.scheduled = false;
        if let Err(e) = p.launch(restart) {
            let error = format!("更新を開始できませんでした。{e}");
            self.state = State::Error(error.clone());
            return Err(error);
        }
        self.state = State::Idle;
        Ok(())
    }
}

fn refresh(window: &WebviewWindow) {
    let _ = window.eval("window.dispatchEvent(new Event('lmn-update'))");
}

pub fn start(app: Shared, window: WebviewWindow, action: &str, automatic: bool) -> Result {
    let candidate = {
        let mut s = app.lock();
        if automatic {
            if !s.updates.enabled {
                return Ok(());
            }
        } else {
            s.available()?;
        }
        s.updates.begin(action)?
    };
    if action == "schedule" {
        return Ok(());
    }
    thread::spawn(move || {
        let result = run(&app, &window, candidate, automatic);
        if let Err(e) = result {
            app.lock().updates.state = State::Error(e);
        }
        refresh(&window);
    });
    Ok(())
}

fn run(
    app: &Shared,
    window: &WebviewWindow,
    candidate: Option<Candidate>,
    automatic: bool,
) -> Result {
    let candidate = if let Some(c) = candidate {
        c
    } else {
        let checked = update::check()?;
        let mut s = app.lock();
        let Some(c) = checked else {
            if automatic && update::previous_failure(&app.root) {
                return Err("前回の更新に失敗しました。現在のバージョンで続行します。".into());
            }
            s.updates.state = State::Latest;
            return Ok(());
        };
        if !automatic || !s.updates.enabled {
            s.updates.state = State::Available(c);
            return Ok(());
        }
        s.updates.state = State::Downloading(c.release.clone(), 0);
        c
    };
    refresh(window);
    let prepared = update::download(&app.root, candidate, |progress| {
        if let State::Downloading(_, n) = &mut app.lock().updates.state {
            *n = progress;
        }
    })?;
    app.lock().updates.ready(prepared);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_check_runs_and_failure_is_retryable() {
        let dir = tempfile::tempdir().unwrap();
        let mut u = Updates::new(dir.path());
        assert!(u.launch(true).is_err());
        assert!(u.begin("schedule").is_err());
        u.begin("check").unwrap();
        assert!(u.begin("check").is_err());
        assert!(u.begin("download").is_err());
        u.state = State::Error("offline".into());
        assert_eq!(u.status(json!({}))["updateError"], "offline");
        u.begin("check").unwrap();
        assert_eq!(u.status(json!({}))["updateState"], "checking");
    }

    #[test]
    fn failed_save_keeps_the_previous_update_policy() {
        let dir = tempfile::tempdir().unwrap();
        let mut u = Updates::new(dir.path());
        fs::write(dir.path().join("updates"), b"blocked").unwrap();
        assert!(u.save(dir.path(), Some(false)).is_err());
        assert!(u.enabled);
    }

    #[test]
    fn disabling_before_or_after_download_holds_until_manual_selection() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut u = Updates::new(root);
        u.ready(update::test_prepared(root));
        assert!(u.scheduled);
        u.save(root, Some(false)).unwrap();
        assert!(!Updates::new(root).enabled);
        assert!(!u.scheduled);
        u.launch(false).unwrap();
        assert_eq!(u.status(json!({}))["updateState"], "ready");
        u.save(root, Some(true)).unwrap();
        assert!(u.scheduled);
        let mut u = Updates::new(root);
        u.state = State::Downloading("2.0.0".into(), 33);
        u.save(root, Some(false)).unwrap();
        u.ready(update::test_prepared(root));
        assert!(!u.scheduled);
        u.begin("schedule").unwrap();
        u.save(root, Some(false)).unwrap();
        assert!(u.scheduled && !u.enabled);
        // The missing fixture must fail verification without blocking the next close.
        assert!(u.launch(false).is_err());
        assert!(!u.scheduled);
        u.launch(false).unwrap();
    }
}
