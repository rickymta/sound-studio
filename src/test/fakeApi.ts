import { vi } from 'vitest';
import { defaultParams } from '@/lib/params';
import type { Api, AppState, Device, Meters, Preset } from '@/lib/types';

const device = (d: Partial<Device> & Pick<Device, 'id' | 'name' | 'direction'>): Device => ({
  kind: 'normal',
  isDefault: false,
  sharedMinMs: 10,
  exclusiveMinMs: 3,
  ...d,
});

export const devices: Device[] = [
  device({ id: 'fifine', name: 'Microphone (fifine Microphone)', direction: 'capture' }),
  device({
    id: 'cable-out',
    name: 'CABLE Output (VB-Audio Virtual Cable)',
    direction: 'capture',
    kind: 'cableOutput',
  }),
  device({
    id: 'speakers',
    name: 'Speakers (High Definition Audio Device)',
    direction: 'render',
  }),
  device({ id: 'buds', name: 'Headphones (Buds)', direction: 'render', kind: 'bluetooth' }),
  device({
    id: 'cable-in',
    name: 'CABLE Input (VB-Audio Virtual Cable)',
    direction: 'render',
    kind: 'cableInput',
  }),
  device({
    id: 'fx',
    name: 'FxSound Speakers (FxSound Audio Enhancer)',
    direction: 'render',
    kind: 'fxSound',
  }),
];

export const presets: Preset[] = [
  {
    id: 'studio',
    name: 'Phòng thu',
    builtin: true,
    params: { gateOn: 1, compOn: 1, gateAmount: 0.3, echoMix: 0.05, reverbMix: 0.18 },
  },
  {
    id: 'karaoke',
    name: 'Karaoke',
    builtin: true,
    params: { gateOn: 1, compOn: 1, gateAmount: 0.3, echoMix: 0.35, reverbMix: 0.25 },
  },
  { id: 'mine', name: 'Của tôi', builtin: false, params: { echoMix: 0.5 } },
];

export function makeState(patch: Partial<AppState> = {}): AppState {
  return {
    running: false,
    voiceOn: true,
    micId: 'fifine',
    outputId: 'speakers',
    devices,
    params: { ...defaultParams(), ...presets[0]!.params },
    presets,
    presetId: 'studio',
    alwaysShared: false,
    latencyMs: null,
    cableInstalled: true,
    notices: [],
    recording: { startedAt: null, last: null },
    ...patch,
  };
}

let current = makeState();
const stateListeners = new Set<(s: AppState) => void>();
const meterListeners = new Set<(m: Meters) => void>();

const ok = () => vi.fn(async () => {});

/** Stands in for the back end: records calls and lets a test send events. */
export const fakeApi = {
  getState: vi.fn(async () => current),
  setParam: vi.fn(async (_key: string, value: number) => value),
  selectMic: ok(),
  selectOutput: ok(),
  setAlwaysShared: ok(),
  start: ok(),
  stop: ok(),
  enableVoice: ok(),
  testOutput: ok(),
  reclaimDefault: ok(),
  applyPreset: ok(),
  savePreset: vi.fn(async () => presets[0]!),
  renamePreset: ok(),
  deletePreset: ok(),
  openLink: ok(),
  recordStart: ok(),
  recordStop: vi.fn(async () => ({ folder: 'x', seconds: 1, dropped: 0 })),
  onState: (l: (s: AppState) => void) => {
    stateListeners.add(l);
    return () => stateListeners.delete(l);
  },
  onMeters: (l: (m: Meters) => void) => {
    meterListeners.add(l);
    return () => meterListeners.delete(l);
  },
} satisfies Api;

/** Changes what the back end holds without telling the interface. */
export function setBackend(patch: Partial<AppState>) {
  current = makeState(patch);
  return current;
}

export function emitState(patch: Partial<AppState>) {
  const s = setBackend(patch);
  stateListeners.forEach((l) => l(s));
}

export function emitMeters(m: Partial<Meters>) {
  meterListeners.forEach((l) => l({ mic: 0, voice: 0, music: 0, master: 0, ...m }));
}
