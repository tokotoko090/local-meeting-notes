import { useEffect, useState } from "react";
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
  useEffect(() => {
    let timer: number;
    let canceled = false;
    async function refresh() {
      const result: Setup = await apiCall(`/api/model-setup?model=${encodeURIComponent(model)}`);
      if (canceled) return;
      if (result.ok) setStatus(result);
      else setCommandError(result.error || "モデルの状態を確認できません。");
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
  return <div className="model-setup">
    <p className="field-hint" role="status">
      {!active ? "モデルの準備状況を確認しています。" : active.state === "ready" ? "取得済みです。オフラインで文字起こしできます。" :
        active.state === "checking" ? "ダウンロードの準備中です。" :
        active.state === "downloading" && active.total ? `ダウンロード中（${size(progress)} / ${size(active.total)}）` :
        `初回の取得には約 ${size(active.required)} の空き容量が必要です。`}
    </p>
    {active?.state === "downloading" && active.total && <progress aria-label="モデルのダウンロード進捗" value={progress} max={active.total} />}
    {active && active.state !== "ready" && <button disabled={busy} onClick={() => void prepare()}>モデルを準備</button>}
    {(commandError || active?.error) && <p className="field-hint" role="alert">{commandError || active?.error}</p>}
  </div>;
}
