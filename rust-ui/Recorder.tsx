import { ChevronDown, FileText, Mic, MonitorSpeaker, RefreshCw, Square } from "lucide-react";
import type { Status } from "./api";

type Props = {
  status: Status;
  mic: string;
  system: string;
  select: (kind: "mic" | "system", value: string) => void;
  refresh: () => void;
  pending: boolean;
  toggle: () => void;
  auto: boolean;
  setAuto: (auto: boolean) => void;
};

function Timer({ elapsed }: { elapsed: number }) {
  const time = [Math.floor(elapsed / 3600), Math.floor(elapsed / 60) % 60, Math.floor(elapsed) % 60]
    .map(n => String(n).padStart(2, "0"));
  return <div className="timer" role="timer" aria-label={time.join(":")}>
    <span>{time[0]}</span><i>:</i><span>{time[1]}</span><i>:</i><span>{time[2]}</span>
  </div>;
}

function Source({ kind, status, select, value, locked }: {
  kind: "mic" | "system"; status: Status; select: Props["select"]; value: string; locked: boolean;
}) {
  const label = kind === "mic" ? "マイク" : "PC音声";
  const Icon = kind === "mic" ? Mic : MonitorSpeaker;
  const options = status.devices[kind];
  const systemMix = status.mac && kind === "system" && options.length === 1;
  const defaultLabel = status.mac ? "Macの既定のデバイス" : "Windowsの既定のデバイス";
  const missing = !options.length || (value && !options.includes(value));
  const level = status.levels[kind];
  // The capture worker already maps −60…0 dBFS to 0…1.
  const volume = Math.max(0, Math.min(100, level * 100));
  const display = volume === 0 ? "−∞" : Math.round(level * 60 - 60);
  return <div className="source">
    <div className="row">
      <Icon size={17} aria-hidden="true" />
      <label htmlFor={kind}>{label}</label>
      <output aria-live="off" aria-label={label + "の音量"}>{display} dB</output>
    </div>
    <div className="meter" aria-hidden="true"><div style={{ clipPath: `inset(0 ${100-volume}% 0 0)` }} /></div>
    <div className="select">
      <select id={kind} title={systemMix ? options[0] : value || defaultLabel} value={value} disabled={locked || systemMix}
        onChange={event => select(kind, event.target.value)}>
        <option value="">{systemMix ? options[0] : options.length ? "システムの既定" : "デバイス未接続"}</option>
        {missing && value && <option value={value}>未接続・{value}</option>}
        {!systemMix && options.map((name, i) => <option value={name} key={i}>{name}</option>)}
      </select>
      {!systemMix && <ChevronDown size={14} />}
    </div>
  </div>;
}

export default function Recorder(p: Props) {
  const { status: s, pending, auto } = p;
  const recording = s.phase === "recording";
  const missing = !s.devices.mic.length || !s.devices.system.length;
  const notice = s.levels.error || (missing && !recording && "マイクと再生デバイスを接続して、音声入力を再読み込みしてください。");
  return <section className={recording ? "recorder active" : "recorder"} aria-label="録音">
    <div className="stage">
      <p className="state" role="status"><i />{recording ? "録音中" : "録音待機中"}</p>
      <Timer elapsed={recording ? s.elapsed : 0} />
      <button className="primary capture" onClick={p.toggle} disabled={pending}>
        {recording ? <Square size={17} fill="currentColor" /> : <span className="disc" />}
        {pending ? "処理中…" : recording ? "録音を停止" : "録音を開始"}
      </button>
      <p className="hint">{recording ? "最小化しても録音は続きます。音声は3時間ごとに分割して保存します。" : "録音前に参加者の同意を確認してください。"}</p>
      {s.mac && !recording && !s.monitoring && !missing && <p className="hint">
        「録音を開始」を押し、Macの案内に沿ってマイクの使用と画面共有を許可してください。映像は保存しません。
      </p>}
    </div>
    <div className="console">
      <div className="inputs">
        <Source kind="mic" status={s} value={p.mic} select={p.select} locked={recording || pending} />
        <Source kind="system" status={s} value={p.system} select={p.select} locked={recording || pending} />
      </div>
      {notice && <p className="warning" role="status">{notice}</p>}
      <div className="row options">
        <label className="switch">
          <input type="checkbox" role="switch" checked={auto} disabled={recording || pending}
            onChange={event => p.setAuto(event.target.checked)} />
          <span className="track" />録音後に文字起こし
        </label>
        {auto && <span className="model"><FileText size={14} />{s.settings.model}</span>}
        {!recording && <button className="quiet refresh" onClick={p.refresh} disabled={pending}
          title="音声入力を再読み込み" aria-label="音声入力を再読み込み"><RefreshCw size={15} /></button>}
      </div>
    </div>
  </section>;
}
