import { useEffect, useState } from "react";
import { CheckCircle2, Download } from "lucide-react";
import { apiCall } from "../useMeetingApp";

type Setup = {
  ok: boolean;
  model: string;
  state: "missing" | "checking" | "downloading" | "ready" | "error";
  required: number;
  received?: number;
  total?: number;
  error?: string;
};

function size(bytes: number) {
  return bytes < 1e9 ? `${Math.round(bytes / 1e6)} MB` : `${(bytes / 1e9).toFixed(1)} GB`;
}

export function ModelSetup({ model }: { model: string }) {
  const [status, setStatus] = useState<Setup | null>(null);
  const [retry, setRetry] = useState(0);
  const [requesting, setRequesting] = useState(false);
  const [commandError, setCommandError] = useState("");
  const [connectionError, setConnectionError] = useState("");
  useEffect(() => {
    let timer: number;
    let canceled = false;
    async function refresh() {
      const result: Setup = await apiCall(`/api/model-setup?model=${encodeURIComponent(model)}`);
      if (canceled) return;
      if (result.ok) setStatus(result);
      setConnectionError(result.ok ? "" : "モデルの準備状況を取得できません。再確認しています。");
      if (result.state !== "ready") timer = window.setTimeout(refresh, result.state === "downloading" ? 500 : 2000);
    }
    if (model) void refresh();
    return () => { canceled = true; window.clearTimeout(timer); };
  }, [model, retry]);

  const active = status?.model === model ? status : null;
  async function prepare() {
    setRequesting(true);
    setCommandError("");
    const result = await apiCall("/api/model-setup", { model });
    if (!result.ok) setCommandError(result.error || "モデルの準備を開始できませんでした。");
    setRetry(value => value + 1);
    setRequesting(false);
  }

  const busy = requesting || active?.state === "checking" || active?.state === "downloading";
  const progress = active?.received ?? 0;
  const total = active?.total ?? 0;
  const ready = active?.state === "ready";
  const failed = active?.state === "error";
  const showProgress = active?.state === "downloading" && total > 0;
  return <div className="model-setup">
    <div className="model-setup-row">
      <p className="model-status" role="status">
        {ready && <CheckCircle2 size={15} aria-hidden="true" />}
        <span>{connectionError || (!active ? "モデルの準備状況を確認中…" : ready ? "準備完了 · オフラインで使用可能" :
          showProgress ? `取得中 · ${size(progress)} / ${size(total)}` : busy ? "ダウンロードを準備中…" :
          failed ? "モデルの取得に失敗しました" : `初回ダウンロード · 空き容量 約 ${size(active.required)}`)}</span>
      </p>
      {active && !ready && !busy && <button disabled={!!connectionError} onClick={() => void prepare()}><Download size={15} />{failed ? "再試行" : "ダウンロード"}</button>}
    </div>
    {showProgress && <progress aria-label="モデルのダウンロード進捗" value={progress} max={total} />}
    {(commandError || active?.error) && <p className="field-hint model-setup-error" role="alert">{commandError || active?.error}</p>}
  </div>;
}
