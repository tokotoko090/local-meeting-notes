/// <reference types="vite/client" />

export type BackendEvent = {
  id?: number;
  event: string;
  message?: string;
  output_dir?: string;
  duration_seconds?: number;
  mic_device?: string;
  system_device?: string;
  file?: string;
  model?: string;
  transcribe_device?: string;
  code?: number;
  warning_code?: string;
  detail?: string;
};

export type AudioDevice = {
  id?: string;
  is_default?: boolean;
  index: number;
  name: string;
  channels: number;
  sample_rate: number;
  is_loopback: boolean;
  is_input: boolean;
  kind: "mic" | "system" | "other";
};

export type GpuStatusResult = {
  ok: boolean;
  state?: "cpu" | "available" | "setup_available" | "setup_failed" | "setting_up";
  label?: string;
  message?: string;
  runtime_ready?: boolean;
  runtime_root?: string;
  error?: string;
};

export type SettingsResult = {
  ok: boolean;
  model?: string;
  transcribe_device?: string;
  output_root?: string;
  default_output_root?: string;
  prompt_template?: string;
  default_prompt_template?: string;
  error?: string;
};

export type Capabilities = {
  model_setup?: boolean;
  audio_monitor?: boolean;
  default_transcribe_device?: string;
  ok: boolean;
  platform: string;
  cuda_setup: boolean;
  transcribe_devices: string[];
  models: { id: string; label: string }[];
  default_model: string;
  permissions?: { microphone?: string; system_audio?: string; error?: string };
};

export type AudioLevel = { rms_dbfs: number; peak_dbfs: number; clipping: boolean; active: boolean; updated_at: number };

export type PromptResult = { ok: boolean; text?: string; saved?: boolean; error?: string };
