import { useEffect, useRef, useState } from "react";
import { AlertCircle, AudioLines, CheckCircle2, FolderOpen, LockKeyhole, Settings2, X } from "lucide-react";
import icon from "../native/macos/AppIcon-preview.png";
import { api, type Settings, type Status } from "./api";
import Recorder from "./Recorder";
import UpdateSettings from "./UpdateSettings";
import { Browse, MissingAudio, Preferences, PromptDialog, Result, Working } from "./Workspace";

type Page = "record" | "saved" | "settings";
type Confirm = Omit<Parameters<typeof PromptDialog>[0], "cancel">;

export default function App() {
  const [status, update] = useState<Status>();
  const [connectionError, lost] = useState("");
  const [error, fail] = useState("");
  const [notice, tell] = useState("");
  const [page, setPage] = useState<Page>("record");
  const [pending, setPending] = useState(false);
  const [confirm, ask] = useState<Confirm>();
  const [auto, setAuto] = useState(true);
  const [path, change] = useState("");
  const [sources, setSources] = useState({mic: "", system: ""});
  const [draft, edit] = useState<Settings>();
  const [updateDraft, editUpdate] = useState<boolean>();
  const [prompt, editPrompt] = useState<string>();
  const working = useRef(false);
  const preparing = useRef(false);
  const revision = useRef(0);
  const [reconnect, retry] = useState(0);

  // Reject stale polls that started before the latest command.
  async function sync() {
    const id = ++revision.current;
    try {
      const current = await api.status();
      if (id === revision.current) {
        if (preparing.current && current.phase === "idle") {
          preparing.current = false;
          if (current.ready && !current.error) {
            edit(undefined); editUpdate(undefined); setPage("record"); tell("セットアップが完了しました。");
          }
        }
        update(current);
        lost("");
      }
      return current;
    } catch (err) {
      if (id === revision.current) lost(String(err));
    }
  }

  // A previous transcript can be long. Poll only while the native state may
  // change independently of a command (including during transcription).
  const waitingForUser = status?.phase === "confirming" || (status?.phase === "idle" && !!status.meeting);
  useEffect(() => {
    // Results stop polling, but a background download may still complete.
    function refreshUpdate() {
      if (!working.current) void sync();
    }
    window.addEventListener("lmn-update", refreshUpdate);
    return () => window.removeEventListener("lmn-update", refreshUpdate);
  }, []);
  useEffect(() => {
    if (waitingForUser && !connectionError) return;
    let done = false;
    let timer: number;
    async function poll() {
      if (done) return;
      const s = working.current ? undefined : await sync();
      if (!done) timer = window.setTimeout(poll, s?.monitoring || s?.phase === "recording" ? 100 : 420);
    }
    void poll();
    return () => { done = true; window.clearTimeout(timer); };
  }, [waitingForUser, !!connectionError]);

  async function run(command: () => Promise<unknown>) {
    if (working.current) return;
    ++revision.current;
    working.current = true;
    setPending(true);
    fail(""); tell("");
    try {
      await command();
    } catch (err) {
      fail(String(err));
    } finally {
      await sync();
      working.current = false;
      setPending(false);
    }
  }

  const s = status;
  useEffect(() => {
    if (s) document.title = s.stable ? "Local Meeting Notes" : "Local Meeting Notes (Dev)";
  }, [s?.stable]);
  const busy = !!s && s.phase !== "idle";
  const recording = s?.phase === "recording";
  const confirming = s?.phase === "confirming";
  const meeting = s?.meeting;
  const dirty = (prompt !== undefined && prompt !== meeting?.prompt) ||
    (s?.stable && updateDraft !== undefined && updateDraft !== s.autoUpdate) ||
    !!(draft && s && (Object.keys(draft) as (keyof Settings)[]).some(k => draft[k] !== s.settings[k]));
  const monitor = s?.ready && !busy && !meeting && page === "record";

  useEffect(() => {
    if (!s || busy || !s.ready) return;
    let stale = false;
    // Rust handles suspend/resume while minimized. Only react to navigation,
    // device selection or a new session, never to each level sample.
    const request = monitor ? api.monitor(sources.mic, sources.system) : api.unmonitor();
    request.catch(err => { if (!stale) fail(String(err)); });
    return () => { stale = true; };
  }, [monitor, busy, s?.ready, sources, reconnect]);

  useEffect(() => {
    if (!notice) return;
    const id = window.setTimeout(() => tell(""), 3400);
    return () => window.clearTimeout(id);
  }, [notice]);

  function guard(action: () => void) {
    if (dirty) ask({
      title: "変更を破棄しますか？",
      text: "保存していない変更があります。編集を続ける場合は「戻る」を選んでください。",
      action: "変更を破棄",
      accept: action,
    });
    else action();
  }

  useEffect(() => {
    function close() {
      if (confirming && !pending) {
        ask({title: "文字起こしを中止して終了しますか？",
          text: "録音ファイルと保存済みの結果はそのまま残ります。",
          action: "中止して終了", accept: () => void run(async () => {
            await api.resolveMissing(false);
            await api.close();
          })});
      } else if (busy || pending) {
        ask({title: recording ? "録音中です" : "処理中です",
          text: recording ? "録音を停止して保存してから終了してください。最小化すると録音を続けられます。" : "処理が終わってから終了してください。最小化しても処理は続きます。",
          action: "最小化", accept: () => void api.minimize().catch(err => fail(String(err)))});
      } else guard(() => void run(api.close));
    }
    window.addEventListener("lmn-close", close);
    return () => window.removeEventListener("lmn-close", close);
  }, [busy, pending, dirty, recording, confirming]);

  function go(target: Page) {
    if (busy || pending) return;
    guard(() => void run(async () => {
      if (meeting || s?.error) await api.clear();
      if (meeting) change(meeting.folder);
      editPrompt(undefined); edit(undefined); editUpdate(undefined);
      setPage(target);
    }));
  }

  function apply(settings: Settings) {
    if (!s) return;
    const autoUpdate = s.stable ? updateDraft ?? s.autoUpdate : undefined;
    void run(async () => {
      const retest = !s.ready || settings.model !== s.settings.model ||
        settings.transcribe_device !== s.settings.transcribe_device;
      if (retest) {
        await api.setup(settings, autoUpdate);
        preparing.current = true;
        return;
      }
      await api.save(settings, autoUpdate);
      tell("設定を保存しました。");
      edit(undefined); editUpdate(undefined); setPage("record");
    });
  }

  function transcribe() {
    if (!meeting) return;
    const accept = () => void run(async () => {
      await api.transcribe(meeting.folder);
      editPrompt(undefined);
    });
    if (meeting.prompt || meeting.transcript) {
      ask({title:"もう一度文字起こししますか？", text:"音声はそのまま残ります。前回の文字起こしとプロンプトをバックアップし、新しい結果を保存します。", action:"再度文字起こし", accept});
    } else accept();
  }

  const prefs = draft ?? s?.settings;
  const current = prompt ?? meeting?.prompt ?? "";
  const config = s && (!s.ready || page === "settings");
  const message = connectionError || error || s?.error;
  const locked = pending || busy || !!connectionError;
  return <div className="app">
    <header>
      <div className="brand">
        <img src={icon} alt="" width="35" height="35" />Local Meeting Notes
        {s && <small title={`バージョン ${s.version}`}>{s.stable ? "STABLE" : "DEV"}</small>}
      </div>
      {s?.ready && <nav aria-label="メインメニュー">
        {page === "record" && !meeting ?
          <button className="quiet" onClick={() => go("saved")} disabled={locked}><FolderOpen size={17} />保存済み音声</button> :
          <button className="quiet" onClick={() => go("record")} disabled={locked}><AudioLines size={17} />録音画面</button>}
        <button className="quiet" aria-label="設定" title="設定" onClick={() => go("settings")} disabled={locked || config}>
          <Settings2 size={18} />
        </button>
      </nav>}
    </header>
    <main>
      {message && <div role="alert" className="alert">
        <AlertCircle size={18} /><span>{message}</span>
        {!connectionError && !(meeting && s?.error) && <button className="quiet" aria-label="エラーを閉じる"
          disabled={pending || !!s?.error && busy}
          onClick={() => {fail(""); if (s?.error) void run(api.clear);}}><X size={16} /></button>}
      </div>}
      {!s ? <p role="status">{connectionError ? "接続を再試行しています…" : "起動しています…"}</p> :
       confirming ? <MissingAudio warnings={s.warnings} pending={pending || !!connectionError}
          resolve={proceed => void run(() => api.resolveMissing(proceed))} /> :
       busy && !recording ? <Working status={s} /> :
       config && prefs && !recording ? <Preferences status={s} prefs={prefs} edit={edit} pending={locked}
          pick={() => void run(async () => { const selected = await api.pick(); if (selected) edit({...prefs,output_root:selected}); })}
          submit={() => apply(prefs)} cancel={() => go("record")}>
          {s.stable && s.ready && <UpdateSettings status={s} pending={locked}
            enabled={updateDraft ?? s.autoUpdate} edit={editUpdate}
            request={action => void run(() => api.update(action))}
            restart={() => guard(() => void run(api.restart))} />}
       </Preferences> :
       meeting && !recording ? <Result meeting={meeting} key={meeting.folder} pending={locked}
          reveal={() => void run(() => api.reveal(meeting.folder))} prompt={current} edit={editPrompt}
          save={copy => void run(async () => {
            await api.savePrompt(meeting.folder, current);
            editPrompt(undefined);
            if (copy) {
              try { await api.copy(current); }
              catch (err) { throw new Error("保存しましたがコピーできませんでした。" + err); }
            }
            tell(copy ? "保存してコピーしました。" : "保存しました。");
          })}
          copy={text => void run(async () => {await api.copy(text); tell("コピーしました。");})}
          transcribe={transcribe} next={() => go("record")} /> :
       page === "saved" && !recording ? <Browse path={path} change={change} pending={locked}
          pick={() => void run(async () => { const selected = await api.pick(); if (selected) change(selected); })}
          open={() => void run(() => api.open(path.trim()))} /> :
       <Recorder status={s} pending={pending} auto={auto} setAuto={setAuto} {...sources}
          select={(kind, value) => {fail(""); setSources(prev => ({...prev,[kind]:value}));}}
          refresh={() => void run(async () => { await api.refresh(); retry(n => n + 1); })}
          toggle={() => void run(async () => {
            if (recording) return api.stop();
            try { await api.record(sources.mic, sources.system, auto); }
            catch (err) { retry(n => n + 1); throw err; }
          })} />}
    </main>
    <footer>
      {s?.stable && s.updateState === "ready" && s.updateScheduled && s.updateVersion
        ? <span className="update-ready" role="status"><CheckCircle2 size={14} />終了時に v{s.updateVersion.replace(/^v/, "")} に更新します</span>
        : <span><LockKeyhole size={13} />音声はこのPC内で処理・保存</span>}
      {s?.ready && <span title={s.settings.output_root}>{s.device.toUpperCase()}
        <button className="quiet" disabled={pending} onClick={() => void run(() => api.reveal(s.settings.output_root))}>
          <FolderOpen size={14} />保存先を開く
        </button>
      </span>}
    </footer>
    {notice && <div className="toast" role="status"><CheckCircle2 size={16} />{notice}</div>}
    {confirm && <PromptDialog {...confirm} cancel={() => ask(undefined)} accept={() => { ask(undefined); confirm.accept(); }} />}
  </div>;
}
