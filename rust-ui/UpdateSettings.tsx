import { CheckCircle2, Download, LoaderCircle, RefreshCw, RotateCcw } from "lucide-react";
import type { Status, UpdateAction } from "./api";

type Props = {
  status: Status & { stable: true };
  pending: boolean;
  enabled: boolean;
  edit: (enabled: boolean) => void;
  request: (action: UpdateAction) => void;
  restart: () => void;
};

export default function UpdateSettings({ status: s, pending, enabled, edit, request, restart }: Props) {
  const state = s.updateState;
  const version = s.updateVersion && "v" + s.updateVersion.replace(/^v/, "");
  const retry = state === "error";
  return <section className="updates" aria-labelledby="update-title">
    <div className="row">
      <h2 id="update-title">アップデート</h2>
      <p className="hint">現在のバージョン v{s.version.replace(/^v/, "")}</p>
      {state === "checking" ? <p className="row hint" role="status"><LoaderCircle className="spin" size={14} />確認中…</p> :
       state === "available" ? <button onClick={() => request("download")} disabled={pending}>
         <Download size={15} />{version} をダウンロード
       </button> :
       state !== "downloading" && state !== "ready" && <button className="quiet" onClick={() => request("check")} disabled={pending}>
         <RefreshCw size={14} />{retry ? "再試行" : "更新を確認"}
       </button>}
    </div>
    {state === "latest" && <p role="status" className="row hint update-ready">
      <CheckCircle2 size={14} />最新バージョンを使用しています。
    </p>}
    {state === "downloading" && <div className="row hint">
      <span>{version} をダウンロード中</span>
      <progress aria-label="ダウンロードの進捗" value={s.updateProgress} max={100} />
      <span>{s.updateProgress}%</span>
    </div>}
    {state === "ready" && <>
      <p role="status" className="row hint update-ready">
        <CheckCircle2 size={14} />{s.updateScheduled ? `終了時に ${version} に更新します。` : `${version} の更新準備ができました。更新は保留中です。`}
      </p>
      <div className="actions">
        {!s.updateScheduled && <button onClick={() => request("schedule")} disabled={pending}>終了時に更新</button>}
        <button onClick={restart} disabled={pending}><RotateCcw size={15} />今すぐ再起動して更新</button>
      </div>
    </>}
    {retry && <p role="alert" className="warning">{s.updateError || "アップデートに失敗しました。再試行してください。"}</p>}
    <div className="row">
      <label className="switch">
        <input type="checkbox" role="switch" checked={enabled} disabled={pending}
          aria-describedby="update-hint" onChange={e => edit(e.target.checked)} />
        <span className="track" />自動アップデート
      </label>
      <p className="hint" id="update-hint">{enabled !== s.autoUpdate
        ? enabled ? "設定を保存すると、自動更新が有効になります。" : "設定を保存すると、自動更新を停止します。"
        : enabled ? "起動時に最新版をダウンロードし、終了時に更新します。" : "自動更新はオフです。手動で更新できます。"}</p>
    </div>
  </section>;
}
