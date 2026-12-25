import { clampParam, defaultParams, PARAMS } from './params';
import type {
  Api,
  AppState,
  Device,
  DeviceKind,
  Direction,
  Meters,
  Notice,
  Params,
  Preset,
} from './types';

const device = (
  id: string,
  name: string,
  direction: Direction,
  kind: DeviceKind,
  sharedMinMs: number,
  exclusiveMinMs: number,
  isDefault = false,
): Device => ({ id, name, direction, kind, sharedMinMs, exclusiveMinMs, isDefault });

/** The devices measured on this computer, plus one sample Bluetooth headset. */
const DEVICES: Device[] = [
  device('fifine', 'Microphone (fifine Microphone)', 'capture', 'normal', 10, 3),
  device(
    'cable-out',
    'CABLE Output (VB-Audio Virtual Cable)',
    'capture',
    'cableOutput',
    10,
    3,
    true,
  ),
  device('speakers-hd', 'Speakers (High Definition Audio Device)', 'render', 'normal', 2.67, 2.67),
  device('razer-game', 'Speakers (Razer Audio Controller - Game)', 'render', 'normal', 10, 3),
  device(
    'razer-chat',
    'Headset Earphone (Razer Audio Controller - Chat)',
    'render',
    'normal',
    10,
    3,
  ),
  device('bt-sample', 'Tai nghe Bluetooth (thiết bị mẫu)', 'render', 'bluetooth', 10, 10),
  device('cable-in', 'CABLE Input (VB-Audio Virtual Cable)', 'render', 'cableInput', 2.67, 2),
  device('fxsound', 'FxSound Speakers (FxSound Audio Enhancer)', 'render', 'fxSound', 10, 3, true),
];

const PRESET_KEYS = [
  'gateAmount',
  'compAmount',
  'voiceLow',
  'voiceMid',
  'voiceHigh',
  'echoMix',
  'echoTimeMs',
  'echoFeedback',
  'reverbMix',
  'reverbSize',
] as const;

const builtin = (id: string, name: string, ...values: number[]): Preset => ({
  id,
  name,
  builtin: true,
  params: {
    gateOn: 1,
    compOn: 1,
    ...Object.fromEntries(PRESET_KEYS.map((key, i) => [key, values[i]])),
  },
});

const PRESETS: Preset[] = [
  builtin('studio', 'Phòng thu', 0.3, 0.4, 0, 1, 2, 0.05, 250, 0.2, 0.18, 0.3),
  builtin('karaoke', 'Karaoke', 0.3, 0.5, 1, 1, 2, 0.35, 320, 0.45, 0.25, 0.45),
  builtin('ballad', 'Ballad', 0.25, 0.4, 1, 0, 2, 0.15, 420, 0.3, 0.4, 0.75),
  builtin('stage', 'Sân khấu', 0.35, 0.5, 0, 2, 3, 0.22, 380, 0.35, 0.38, 0.9),
];

const toLinear = (db: number) => 10 ** (db / 20);

/** A back end that only exists in the browser, for looking at the interface without any device. */
export function createDemo(): Api {
  const stateListeners = new Set<(s: AppState) => void>();
  const meterListeners = new Set<(m: Meters) => void>();
  const masterByOutput = new Map<string, Pick<Params, 'masterGain' | 'antiHowlOn'>>();
  let meterTimer: ReturnType<typeof setInterval> | undefined;
  let nextId = 1;

  let state: AppState = {
    running: false,
    voiceOn: true,
    micId: 'fifine',
    // The Windows default is FxSound, which is not allowed, so nothing is suggested.
    outputId: null,
    devices: DEVICES,
    params: { ...defaultParams(), ...PRESETS[0]!.params },
    presets: PRESETS,
    presetId: 'studio',
    alwaysShared: false,
    latencyMs: null,
    cableInstalled: true,
    notices: [],
    recording: { startedAt: null, last: null },
  };

  const output = () => state.devices.find((d) => d.id === state.outputId);

  function estimate(): number | null {
    const out = output();
    if (!state.running || !out) return null;
    if (out.kind === 'bluetooth') return 180;
    const shared = state.alwaysShared || out.sharedMinMs <= 5;
    return 9 + 2 * (shared ? out.sharedMinMs : out.exclusiveMinMs);
  }

  function set(patch: Partial<AppState>) {
    state = { ...state, ...patch };
    state = { ...state, latencyMs: estimate() };
    stateListeners.forEach((l) => l(state));
  }
  const withNotice = (n: Notice, on: boolean) =>
    on ? [...new Set([...state.notices, n])] : state.notices.filter((x) => x !== n);

  function sendMeters() {
    const t = Date.now() / 1000;
    const { params, voiceOn } = state;
    const beat = Math.exp(-6 * ((t * 1.9) % 1));
    const phrase = Math.max(0, Math.sin(t * 0.9)) * (0.6 + 0.4 * Math.sin(t * 7.3));
    const mic = 0.01 + 0.35 * phrase;
    const voice = voiceOn ? Math.min(1, mic * toLinear(params.voiceGain)) : 0;
    const quiet = state.notices.includes('noMusic');
    const music = quiet ? 0 : Math.min(1, (0.12 + 0.3 * beat) * toLinear(params.musicGain));
    const master = Math.min(0.89, (voice + music) * toLinear(params.masterGain));
    meterListeners.forEach((l) => l({ mic, voice, music, master }));
  }

  function halt(notices = state.notices) {
    clearInterval(meterTimer);
    finishRecording();
    set({ running: false, voiceOn: true, notices: notices.filter((n) => n !== 'micLost') });
  }

  function finishRecording() {
    const { startedAt, last } = state.recording;
    if (startedAt === null) return last;
    const result = {
      folder: 'C:\\Users\\ricky\\Music\\KaraokeStudio\\2026-12-25 20-15-00',
      seconds: (Date.now() - startedAt) / 1000,
      dropped: 0,
    };
    set({ recording: { startedAt: null, last: result } });
    return result;
  }

  const wait = (ms = 60) => new Promise<void>((r) => setTimeout(r, ms));
  /** Rejects with a sentence, the way the Rust commands do. */
  const refuse = (sentence: string): Promise<never> => Promise.reject(sentence);

  function nameProblem(name: string, ownId?: string): string | null {
    if (!name.trim()) return 'Hãy đặt tên cho mẫu.';
    const taken = state.presets.some(
      (p) => p.id !== ownId && p.name.toLowerCase() === name.trim().toLowerCase(),
    );
    return taken ? 'Đã có mẫu tên này.' : null;
  }

  return {
    async getState() {
      await wait();
      return state;
    },
    async setParam(key, value) {
      const stored = clampParam(key, value);
      state = { ...state, params: { ...state.params, [key]: stored } };
      return stored;
    },
    async selectMic(micId) {
      await wait();
      set({ micId });
    },
    async selectOutput(outputId) {
      await wait(state.running ? 400 : 60);
      const { masterGain, antiHowlOn } = state.params;
      if (state.outputId) masterByOutput.set(state.outputId, { masterGain, antiHowlOn });
      const remembered = masterByOutput.get(outputId) ?? { masterGain: PARAMS.masterGain.initial, antiHowlOn: 1 };
      set({ outputId, params: { ...state.params, ...remembered } });
      set({ notices: withNotice('bluetooth', output()?.kind === 'bluetooth') });
      set({ notices: withNotice('outputLost', false) });
    },
    async setAlwaysShared(alwaysShared) {
      await wait();
      set({ alwaysShared });
    },
    async start() {
      await wait(500);
      if (!output() || !state.micId) return refuse('Hãy chọn micro và loa.');
      clearInterval(meterTimer);
      meterTimer = setInterval(sendMeters, 50);
      set({ running: true, voiceOn: true, notices: withNotice('outputLost', false) });
    },
    async stop() {
      await wait(150);
      halt();
    },
    async enableVoice() {
      await wait(200);
      set({ voiceOn: true, notices: withNotice('micLost', false) });
    },
    testOutput: () => wait(600),
    async reclaimDefault() {
      await wait();
      set({ notices: withNotice('defaultTaken', false) });
    },
    async applyPreset(id) {
      await wait();
      const preset = state.presets.find((p) => p.id === id);
      if (!preset) return refuse('Không tìm thấy mẫu này.');
      set({ presetId: id, params: { ...state.params, ...preset.params } });
    },
    async savePreset(name) {
      await wait();
      const problem = nameProblem(name);
      if (problem) return refuse(problem);
      const keys = ['gateOn', 'compOn', ...PRESET_KEYS] as const;
      const preset: Preset = {
        id: `user-${nextId++}`,
        name: name.trim(),
        builtin: false,
        params: Object.fromEntries(keys.map((k) => [k, state.params[k]])),
      };
      set({ presets: [...state.presets, preset], presetId: preset.id });
      return preset;
    },
    async renamePreset(id, name) {
      await wait();
      const problem = nameProblem(name, id);
      if (problem) return refuse(problem);
      const renamed = state.presets.map((p) => (p.id === id ? { ...p, name: name.trim() } : p));
      set({ presets: renamed });
    },
    async deletePreset(id) {
      await wait();
      set({ presets: state.presets.filter((p) => p.id !== id), presetId: null });
    },
    async openLink(target) {
      if (target === 'cable') window.open('https://vb-audio.com/Cable/', '_blank', 'noopener');
      else console.info(`demo: open ${target}`);
    },
    async recordStart() {
      await wait();
      if (!state.running) return refuse('Hãy bật tiếng trước khi thu.');
      set({ recording: { ...state.recording, startedAt: Date.now() } });
    },
    async recordStop() {
      await wait();
      return finishRecording() ?? refuse('Chưa thu gì cả.');
    },
    onState(listener) {
      stateListeners.add(listener);
      return () => stateListeners.delete(listener);
    },
    onMeters(listener) {
      meterListeners.add(listener);
      return () => meterListeners.delete(listener);
    },
    demo: {
      notices: () => state.notices,
      toggleNotice(notice) {
        const on = !state.notices.includes(notice);
        const notices = withNotice(notice, on);
        if (notice === 'cableMissing') set({ cableInstalled: !on });
        if (notice === 'micLost' && state.running) set({ voiceOn: !on });
        if (on && (notice === 'diskFull' || notice === 'recordError')) finishRecording();
        if (on && notice === 'outputLost' && state.running) halt(notices);
        else set({ notices });
      },
    },
  };
}
