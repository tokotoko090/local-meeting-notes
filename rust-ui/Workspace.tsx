import { useEffect, useRef, useState } from "react";
import { AlertTriangle, ArrowRight, Check, ChevronDown, Copy, FolderOpen, FolderSearch, LoaderCircle, RotateCcw, Save } from "lucide-react";
import type { Meeting, Settings, Status } from "./api";

export function PromptDialog({ title, text, action, cancel, accept }: {
  title: string; text: string; action: string; cancel: () => void; accept: () => void;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const dialog = ref.current!;
    dialog.showModal();
    return () => dialog.close();
  }, []);
  return <dialog ref={ref} aria-labelledby="confirm" onCancel={e => {e.preventDefault(); cancel();}}>
    <h2 id="confirm">{title}</h2><p>{text}</p>
    <div className="actions"><button autoFocus onClick={cancel}>戻る</button><button className="primary" onClick={accept}>{action}</button></div>
  </dialog>;
}

const sizes: Record<string, string> = { "large-v3-turbo": "1.63 GB", medium: "1.54 GB", small: "488 MB", base: "148 MB" };
const macSizes: Record<string, string> = { ...sizes, "large-v3": "3.10 GB" };

function FolderField({ value, change, pick, disabled, label }: {
  value: string; change: (v: string) => void; pick: () => void; disabled: boolean; label: string;
}) {
  return <div className="folder">
    <label htmlFor="path">{label}</label>
    <div className="row">
      <input id="path" type="text" title={value} value={value} placeholder="フォルダのパスを入力" disabled={disabled}
        onChange={event => change(event.target.value)} />
      <button onClick={pick} disabled={disabled}><FolderOpen size={16} />参照</button>
    </div>
  </div>;
}

export function Preferences({ status, prefs, edit, pending, pick, submit, cancel, children }: {
  children?: React.ReactNode;
  status: Status; prefs: Settings; edit: (p: Settings) => void; pending: boolean;
  pick: () => void; submit: () => void; cancel: () => void;
}) {
  const first = !status.ready;
  const models = status.mac ? macSizes : sizes;
  const retest = first || prefs.model !== status.settings.model || prefs.transcribe_device !== status.settings.transcribe_device;
  return <section className="workspace">
    <h1>{first ? "初回セットアップ" : "設定"}</h1>
    {first && <p>この{status.mac ? "Mac" : "PC"}で音声を文字起こしする準備をします。モデルの取得と動作確認が完了すると、録音を始められます。</p>}
    <div className="console form">
      <div className="pair">
        <label>文字起こしモデル
          <span className="select">
            <select value={prefs.model} disabled={pending} onChange={e => edit({...prefs, model: e.target.value})}>
              {Object.keys(models).map(model => <option key={model} value={model}>{model}</option>)}
            </select>
            <ChevronDown size={15} />
          </span>
        </label>
        <label>処理デバイス
          <span className="select">
            <select value={prefs.transcribe_device} disabled={pending} onChange={e => edit({...prefs, transcribe_device: e.target.value})}>
              <option value="auto">自動（GPU優先）</option>
              {status.mac ? <option value="metal">GPU（Metal）</option> : <option value="cuda">GPU（CUDA）</option>}
              <option value="cpu">CPU</option>
            </select>
            <ChevronDown size={15} />
          </span>
        </label>
      </div>
      {retest && <p className="hint">未取得の場合は約 {models[prefs.model]} をダウンロードし、テスト音声で動作を確認します。</p>}
      {["cuda", "metal"].includes(prefs.transcribe_device) && <p className="hint">GPUが使えない場合にCPUへ切り替えるには、処理デバイスを「自動」にしてください。</p>}
      <FolderField value={prefs.output_root} change={v => edit({...prefs, output_root: v})} pick={pick}
        disabled={pending} label="録音の保存先" />
      {!first && <div className="prompt">
        <div className="row">
          <label htmlFor="template">議事録用プロンプト</label>
          <button className="quiet" onClick={() => edit({...prefs, prompt_template:status.default_template})} disabled={pending}>
            <RotateCcw size={14} />標準に戻す
          </button>
        </div>
        <p className="hint">次回の文字起こしから、作成指示の末尾に文字起こし全文を追加します。</p>
        <textarea id="template" spellCheck={false} disabled={pending} value={prefs.prompt_template}
          onChange={e => edit({...prefs, prompt_template:e.target.value})} />
      </div>}
      {children}
      {(!status.devices.mic.length || !status.devices.system.length) && <p className="warning">
        音声機器が見つかりません。録音する前にマイクと再生デバイスの接続を確認してください。
      </p>}
    </div>
    <div className="actions">
      {!first && <button onClick={cancel} disabled={pending}>キャンセル</button>}
      <button className="primary" onClick={submit} disabled={pending || !prefs.output_root.trim() || !prefs.prompt_template.trim()}>
        {first ? status.error ? "もう一度セットアップ" : "セットアップを開始" : retest ? "動作を確認して保存" : "設定を保存"}
        <ArrowRight size={16} />
      </button>
    </div>
  </section>;
}

export function MissingAudio({ warnings, pending, resolve }: {
  warnings: string[]; pending: boolean; resolve: (proceed: boolean) => void;
}) {
  return <section className="workspace" aria-labelledby="missing-title">
    <h1 id="missing-title" className="row"><AlertTriangle size={24} aria-hidden="true" />一部の音声を読み込めません</h1>
    <p>次の区間の音声が見つからないか、ファイルが破損しています。</p>
    <ul className="warning missing-list" tabIndex={0} aria-label="読み込めない音声と時間帯">
      {warnings.map((item, index) => <li key={index}>{item}</li>)}
    </ul>
    <p>続行すると、読み込める音声だけを文字起こしします。発言の時刻はそのままに、欠けた区間を結果に記載します。</p>
    <p className="hint">中止すると、保存済みの結果は変わりません。ファイルを復元した後で再度実行できます。</p>
    <div className="actions">
      <button autoFocus disabled={pending} onClick={() => resolve(false)}>中止</button>
      <button className="primary" disabled={pending} onClick={() => resolve(true)}>残った音声で続行<ArrowRight size={16} /></button>
    </div>
  </section>;
}

export function Working({ status: s }: {status: Status}) {
  const percent = s.progress.match(/(\d{1,3})%/);
  return <section className="workspace working" role="status">
    <LoaderCircle size={32} className="spin" />
    <h1>{s.phase === "setup" ? "環境を準備しています" : s.phase === "stopping" ? "録音を保存しています" : "文字起こし中"}</h1>
    <p>{s.progress}</p>
    {percent && <progress value={Number(percent[1])} max={100} aria-label="進捗" />}
  </section>;
}

export function Browse({ path, change, pick, pending, open }: {
  path: string; change:(path: string) => void; pick: () => void; pending:boolean; open: () => void;
}) {
  return <section className="workspace">
    <h1>保存済み音声</h1>
    <p>このアプリで保存した録音フォルダを開くと、文字起こしやプロンプトの編集ができます。</p>
    <div className="console form">
      <FolderField value={path} change={change} pick={pick} disabled={pending} label="録音フォルダ" />
      <p className="hint">分割されたWAVは同じ録音フォルダにまとめてください。録音全体を一度に文字起こしできます。</p>
    </div>
    <div className="actions">
      <button className="primary" disabled={pending || !path.trim()} onClick={open}><FolderSearch size={16} />録音を開く</button>
    </div>
  </section>;
}

export function Result({ meeting, reveal, prompt, edit, save, copy, pending, transcribe, next }: {
  meeting: Meeting; reveal: () => void; prompt: string; edit: (v: string) => void;
  save: (copy: boolean) => void; copy: (text: string) => void; pending: boolean; transcribe: () => void; next: () => void;
}) {
  const [view, show] = useState(meeting.prompt ? "prompt" : "transcript");
  const dirty = prompt !== meeting.prompt;
  const hasText = !!(meeting.prompt || meeting.transcript);
  const showPrompt = view === "prompt" && !!meeting.prompt;
  return <section className="workspace result">
    <h1>{hasText ? "文字起こしとプロンプト" : "保存済みの録音"}</h1>
    <button className="quiet location" title={meeting.folder} onClick={reveal} disabled={pending}>
      <FolderOpen size={16} /><span>{meeting.folder}</span>
    </button>
    {hasText ? <div className="console form">
      <div className="row tabs">
        {meeting.prompt && <button aria-pressed={showPrompt} onClick={() => show("prompt")}>プロンプト{dirty && " • 未保存"}</button>}
        {meeting.transcript && <button aria-pressed={!showPrompt} onClick={() => show("transcript")}>文字起こし</button>}
      </div>
      {showPrompt ? <textarea aria-label="この録音のプロンプト" value={prompt} disabled={pending} spellCheck={false}
        onChange={event => edit(event.target.value)} /> :
        <textarea readOnly aria-label="文字起こし" value={meeting.transcript} />}
      <div className="actions">
        {showPrompt && dirty && <button disabled={pending || !prompt.trim()} onClick={() => save(false)}><Save size={16} />保存</button>}
        <button className="primary" disabled={pending || (showPrompt && !prompt.trim())}
          onClick={() => showPrompt && dirty ? save(true) : copy(showPrompt ? prompt : meeting.transcript)}>
          <Copy size={16} />{showPrompt ? dirty ? "保存してコピー" : "プロンプトをコピー" : "文字起こしをコピー"}
        </button>
      </div>
    </div> : <p><Check size={16} /> 録音フォルダを開きました。ここから文字起こしを開始できます。</p>}
    <div className="actions">
      {meeting.has_audio && <button onClick={transcribe} disabled={pending || dirty}>
        {hasText ? "再度文字起こし" : "文字起こしを開始"}
      </button>}
      <button onClick={next} disabled={pending}>次の録音へ<ArrowRight size={15} /></button>
    </div>
  </section>;
}
