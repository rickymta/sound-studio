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
    name: 'SoundStudio Output (VB-Audio Virtual Cable)',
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
    name: 'SoundStudio (VB-Audio Virtual Cable)',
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
    kind: 'voice',
    builtin: true,
    params: { gateOn: 1, compOn: 1, gateAmount: 0.3, echoMix: 0.05, reverbMix: 0.18 },
  },
  {
    id: 'karaoke',
    name: 'Karaoke',
    kind: 'voice',
    builtin: true,
    params: { gateOn: 1, compOn: 1, gateAmount: 0.3, echoMix: 0.35, reverbMix: 0.25 },
  },
  { id: 'mine', name: 'Của tôi', kind: 'voice', builtin: false, params: { echoMix: 0.5 } },
  { id: 'natural', name: 'Tự nhiên', kind: 'music', builtin: true, params: { musicBass: 2 } },
  { id: 'bass', name: 'Trầm mạnh', kind: 'music', builtin: true, params: { musicBass: 7 } },
];

export function makeState(patch: Partial<AppState> = {}): AppState {
  return {
    running: false,
    mode: 'sing',
    voiceOn: true,
    micId: 'fifine',
    outputId: 'speakers',
    outputVolume: 0.2,
    devices,
    params: { ...defaultParams(), ...presets[0]!.params },
    presets,
    presetId: 'studio',
    musicPresetId: 'natural',
    alwaysShared: false,
    ambient: {
      on: false,
      known: true,
      hotkey: true,
      sources: [
        {
          id: 'fifine',
          name: 'Microphone (fifine Microphone)',
          chosen: true,
          level: 60,
          status: 'off',
        },
        { id: 'phone', name: 'Điện thoại (DeckStudio)', chosen: false, level: 60, status: 'off' },
      ],
    },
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
  setOutputVolume: vi.fn(async (value: number) => value),
  selectMic: ok(),
  selectOutput: ok(),
  setAlwaysShared: ok(),
  setMode: ok(),
  startsWithWindows: vi.fn(async () => false),
  setStartsWithWindows: ok(),
  start: ok(),
  stop: ok(),
  enableVoice: ok(),
  setAmbient: ok(),
  chooseAmbient: ok(),
  setAmbientLevel: vi.fn(async (_id: string, value: number) => value),
  testOutput: ok(),
  reclaimDefault: ok(),
  applyPreset: ok(),
  savePreset: vi.fn(async () => presets[0]!),
  renamePreset: ok(),
  deletePreset: ok(),
  openLink: ok(),
  installCable: ok(),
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
  meterListeners.forEach((l) => l({ mic: 0, voice: 0, music: 0, master: 0, ambient: 0, ...m }));
}
