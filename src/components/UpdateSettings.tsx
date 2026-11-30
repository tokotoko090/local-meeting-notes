import { useEffect, useState } from "react";
import { Download, RefreshCcw, Upload } from "lucide-react";

type UpdateStatus = {
  stage: "idle" | "checking" | "current" | "available" | "downloading" | "ready" | "error";
  version: string;
  latest?: string;
  releaseURL?: string;
  progress?: number;
  enabled: boolean;
  previousFailure?: boolean;
};

declare global {
  interface Window {
    meetingDesktop?: {
      updateStatus: () => Promise<UpdateStatus | null>;
      updateCommand: (action: string, value?: boolean) => Promise<UpdateStatus | null>;
      quit: () => void;
    };
  }
}

export function UpdateSettings({ busy, editing }: { busy: boolean; editing: boolean }) {
  const desktop = window.meetingDesktop;
  const [status, setStatus] = useState<UpdateStatus | null>(null);
  const [commandFailed, setCommandFailed] = useState(false);
  useEffect(() => {
    if (!desktop) return;
    let mounted = true;
    const refresh = async () => {
      try {
        const result = await desktop.updateStatus();
        if (mounted) setStatus(result);
      } catch {
        if (mounted) setCommandFailed(true);
      }
    };
    void refresh();
    const timer = window.setInterval(refresh, 500);
    return () => { mounted = false; window.clearInterval(timer); };
  }, [desktop]);

  if (!status || !desktop) return null;
  const processing = status.stage === "checking" || status.stage === "downloading";
  const messages: Record<UpdateStatus["stage"], string> = {
    idle: "新しいバージョンがあるか確認できます。",
    checking: "更新を確認しています。",
    current: "最新版です。",
    available: `バージョン ${status.latest} が利用できます。`,
    downloading: `バージョン ${status.latest} をダウンロードしています（${status.progress ?? 0}%）。`,
    ready: status.enabled
      ? `バージョン ${status.latest} は、録音・処理・編集が終わった状態でアプリを閉じるとインストールされます。`
      : `バージョン ${status.latest} をインストールできます。`,
    error: "更新を取得できませんでした。時間をおいて確認してください。",
  };
  async function command(action: string, value?: boolean) {
    setCommandFailed(false);
    try { setStatus(await desktop?.updateCommand(action, value) ?? null); }
    catch { setCommandFailed(true); }
  }

  return <section className="settings-section">
    <h3>アップデート</h3>
    <p>現在のバージョン {status.version}</p>
    <label><input type="checkbox" checked={status.enabled} onChange={event => void command("enabled", event.target.checked)} /> 自動アップデート</label>
    <p className="field-hint" role="status">{messages[status.stage]}</p>
    {status.previousFailure && <p className="field-hint">前回の更新に失敗しました。現在のバージョンを使用しています。</p>}
    {commandFailed && <p className="field-hint" role="alert">更新操作を実行できませんでした。</p>}
    {status.releaseURL && <a href={status.releaseURL} target="_blank" rel="noreferrer">リリース情報</a>}
    <div className="button-row">
      <button disabled={processing} onClick={() => void command("check")}><RefreshCcw size={16} />確認</button>
      <button disabled={processing || !["available", "error"].includes(status.stage) || !status.latest} onClick={() => void command("download")}><Download size={16} />ダウンロード</button>
      <button disabled={busy || editing || status.stage !== "ready"} onClick={() => void command("install")}><Upload size={16} />インストールして終了</button>
    </div>
  </section>;
}
