import type { Mode, ParamKey, Params } from './types';

/** How a value is shown: position 0–100, signed tone step, percent, seconds, or 0–10. */
type Unit = 'level' | 'signed' | 'percent' | 'seconds' | 'steps' | 'switch';

interface ParamInfo {
  min: number;
  max: number;
  /** Same as `default` in crates/sound-dsp/src/params.rs; a test compares the two. */
  initial: number;
  step: number;
  unit: Unit;
}

const level = (max: number, initial: number): ParamInfo => ({
  min: -60,
  max,
  initial,
  step: 0.5,
  unit: 'level',
});
const tone: ParamInfo = { min: -12, max: 12, initial: 0, step: 0.5, unit: 'signed' };
/** One of the ten bands; there is no room for half steps. */
const band: ParamInfo = { ...tone, step: 1 };
const effect = (initial: number): ParamInfo => ({
  min: 0,
  max: 10,
  initial,
  step: 0.5,
  unit: 'steps',
});
const toggle = (initial: number): ParamInfo => ({
  min: 0,
  max: 1,
  initial,
  step: 1,
  unit: 'switch',
});
const percent = (initial: number, max = 1): ParamInfo => ({
  min: 0,
  max,
  initial,
  step: 0.01,
  unit: 'percent',
});

export const PARAMS: Record<ParamKey, ParamInfo> = {
  voiceGain: level(12, 6),
  gateOn: toggle(1),
  gateAmount: percent(0.3),
  voiceLow: tone,
  voiceMid: tone,
  voiceHigh: tone,
  compOn: toggle(1),
  compAmount: percent(0.3),
  echoMix: percent(0.05),
  echoTimeMs: { min: 50, max: 800, initial: 250, step: 10, unit: 'seconds' },
  echoFeedback: percent(0.2, 0.85),
  reverbMix: percent(0.2),
  reverbSize: percent(0.35),
  musicGain: level(12, -8),
  musicFxOn: toggle(1),
  musicClarity: effect(3),
  musicAmbience: effect(0),
  musicWidth: effect(2),
  musicBass: effect(2),
  musicBoost: effect(0),
  musicLevelOn: toggle(0),
  musicEq1: band,
  musicEq2: band,
  musicEq3: band,
  musicEq4: band,
  musicEq5: band,
  musicEq6: band,
  musicEq7: band,
  musicEq8: band,
  musicEq9: band,
  musicEq10: band,
  duckOn: toggle(0),
  duckSensitivity: percent(0.5),
  musicPitch: { min: -6, max: 6, initial: 0, step: 1, unit: 'signed' },
  /** Not on screen: what the app adds to be as loud as it should at a given volume. */
  masterGain: level(6, 4.5),
  antiHowlOn: toggle(1),
  ambientDuckOn: toggle(1),
};

/** Where these start when only listening; see `Settings` in src-tauri/src/store.rs. */
export const LISTENING = { musicGain: 0, musicBoost: 5 };

export function initialValue(key: ParamKey, mode: Mode): number {
  const listening: Partial<Params> = mode === 'listen' ? LISTENING : {};
  return listening[key] ?? PARAMS[key].initial;
}

export function defaultParams(): Params {
  return Object.fromEntries(Object.entries(PARAMS).map(([k, p]) => [k, p.initial])) as Params;
}

export function clampParam(key: ParamKey, value: number): number {
  const { min, max } = PARAMS[key];
  return Math.min(max, Math.max(min, value));
}

/** 0..1 position of a value inside its range. */
export function position(key: ParamKey, value: number): number {
  const { min, max } = PARAMS[key];
  return (clampParam(key, value) - min) / (max - min);
}

const decimal = (v: number, digits: number) =>
  v.toLocaleString('vi-VN', { maximumFractionDigits: digits });

export function dialText(key: ParamKey, value: number): string {
  switch (PARAMS[key].unit) {
    case 'level':
      return String(Math.round(position(key, value) * 100));
    case 'signed': {
      const shown = decimal(Math.abs(value), 1);
      return shown === '0' ? '0' : `${value > 0 ? '+' : '−'}${shown}`;
    }
    case 'percent':
      return `${Math.round(value * 100)}%`;
    case 'seconds':
      return `${decimal(value / 1000, 2)} giây`;
    case 'steps':
      return decimal(value, 1);
    case 'switch':
      return value >= 0.5 ? 'bật' : 'tắt';
  }
}

/** Ignores the rounding of 32-bit numbers in the back end. */
export function sameValue(key: ParamKey, a: number, b: number): boolean {
  return Math.abs(position(key, a) - position(key, b)) < 1e-4;
}

export function differsFrom(preset: Partial<Params>, params: Params): boolean {
  return (Object.entries(preset) as [ParamKey, number][]).some(
    ([key, value]) => !sameValue(key, value, params[key]),
  );
}

const FLOOR_DB = -60;

/** Bar length 0..1 for a linear peak, so that quiet sounds are still visible. */
export function barLevel(peak: number): number {
  const db = 20 * Math.log10(Math.max(peak, 1e-9));
  return Math.min(1, Math.max(0, 1 - db / FLOOR_DB));
}
