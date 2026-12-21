// Types mirrored from the Rust side (dmx-core), and small shared helpers.

export interface NetInterface {
  name: string;
  ip: string;
  broadcast: string;
  loopback: boolean;
}

export interface SerialDevice {
  port: string;
  label: string;
  likelyEnttec: boolean;
}

/** A USB interface that is plugged in but has no usable port (Windows driver problem). */
export interface DriverIssue {
  device: string;
  message: string;
}

export type InputSource =
  | { type: "sacn"; universe: number; nic: string | null }
  | { type: "artNet"; portAddress: number }
  | { type: "enttec"; port: string; dmxPort: number };

export interface RateSnapshot {
  frames: number;
  fps: number;
  fpsAvg: number;
  periodMs: number | null;
  periodMinMs: number | null;
  periodMaxMs: number | null;
  jitterMs: number | null;
  lastFrameAgeMs: number | null;
}

export interface HistorySample {
  t: number;
  v: number[];
}

export interface InputSnapshot {
  values: number[];
  slotCount: number;
  active: boolean;
  now: number;
  sources: { id: string; label: string }[];
  selected: string | null;
  rate: RateSnapshot;
  sequenceErrors: number;
  startCode: number;
  alternateStartCodes: number;
  details: { label: string; value: string }[];
  history: HistorySample[];
  watchGeneration: number;
  error: string | null;
}

export type OutputTarget =
  | {
      type: "sacn";
      universe: number;
      nic: string | null;
      destination: string | null;
      priority: number;
      sourceName: string;
      preview: boolean;
    }
  | { type: "artNet"; portAddress: number; nic: string | null; destination: string | null }
  | { type: "enttec"; port: string; dmxPort: number; breakTime: number; mabTime: number }
  | { type: "openDmx"; port: string; breakUs: number; mabUs: number };

export interface OutputConfig {
  target: OutputTarget;
  rateHz: number;
  slots: number;
}

/** Sine waves an output generates itself (`dmx_core::output::Waves`). */
export interface Waves {
  low: number;
  high: number;
  periodS: number;
  /** (address, seconds since its wave started) pairs. */
  channels: [number, number][];
}

/** Shortest and longest sine period, in seconds. */
export const WAVE_PERIOD_RANGE = [0.1, 3600] as const;

export interface EnttecInfo {
  port: string;
  model: string;
  untested: boolean;
  firmware: string;
  serial: string;
  breakTime: number;
  mabTime: number;
  rate: number;
  dmxPorts: number;
}

export interface OutputStatus {
  rate: RateSnapshot;
  destination: string;
  error: string | null;
  conflict: boolean;
  device: EnttecInfo | null;
}

/** Break and mark-after-break times of the Enttec widgets are in units of 10.67 µs. */
export const ENTTEC_TIME_UNIT_US = 10.67;

export function isIpv4(text: string): boolean {
  const parts = text.trim().split(".");
  return parts.length === 4 && parts.every((p) => /^\d{1,3}$/.test(p) && Number(p) <= 255);
}

export function inRange(n: number, min: number, max: number): boolean {
  return Number.isInteger(n) && n >= min && n <= max;
}

/** Splits an Art-Net Port-Address into net / sub-net / universe. */
export function artnetParts(portAddress: number): string {
  return `${(portAddress >> 8) & 0x7f} / ${(portAddress >> 4) & 0xf} / ${portAddress & 0xf}`;
}
