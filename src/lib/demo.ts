import { clampParam, defaultParams, LISTENING } from './params';
import type {
  AmbientSource,
  Api,
  AppState,
  Device,
  DeviceKind,
  Direction,
  Meters,
  Mode,
  Notice,
  ParamKey,
  Params,
  Preset,
  PresetKind,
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
    'SoundStudio (không phải micro) (VB-Audio Virtual Cable)',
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
  device('cable-in', 'SoundStudio (VB-Audio Virtual Cable)', 'render', 'cableInput', 2.67, 2),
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
  kind: 'voice',
  builtin: true,
  params: {
    gateOn: 1,
    compOn: 1,
    ...Object.fromEntries(PRESET_KEYS.map((key, i) => [key, values[i]])),
  },
});

const MUSIC_KEYS: ParamKey[] = [
  'musicClarity',
  'musicAmbience',
  'musicWidth',
  'musicBass',
  'musicEq1',
  'musicEq2',
  'musicEq3',
  'musicEq4',
  'musicEq5',
  'musicEq6',
  'musicEq7',
  'musicEq8',
  'musicEq9',
  'musicEq10',
];

const music = (id: string, name: string, ...values: number[]): Preset => ({
  id,
  name,
  kind: 'music',
  builtin: true,
  params: Object.fromEntries(MUSIC_KEYS.map((key, i) => [key, values[i] ?? 0])),
});

const PRESETS: Preset[] = [
  builtin('studio', 'Phòng thu', 0.3, 0.4, 0, 1, 2, 0.05, 250, 0.2, 0.18, 0.3),
  builtin('karaoke', 'Karaoke', 0.3, 0.5, 1, 1, 2, 0.35, 320, 0.45, 0.25, 0.45),
  builtin('ballad', 'Ballad', 0.25, 0.4, 1, 0, 2, 0.15, 420, 0.3, 0.4, 0.75),
  builtin('stage', 'Sân khấu', 0.35, 0.5, 0, 2, 3, 0.22, 380, 0.35, 0.38, 0.9),
  music('natural', 'Tự nhiên', 3, 0, 2, 2),
  music('pop', 'Pop', 4, 1, 4, 3, 1, 2, 1, 0, -1, 0, 1, 2, 2, 1),
  music('bolero', 'Bolero', 3, 3, 3, 1, 0, 1, 2, 1, 0, 1, 1, 0, 1, 0),
  music('bass', 'Trầm mạnh', 2, 0, 3, 7, 3, 3, 2, 0, -1, 0, 0, 1, 1, 0),
  music('speech', 'Lời thoại', 5, 0, 0, 0, -6, -4, -2, 0, 1, 2, 3, 2, 0, -1),
];

const toLinear = (db: number) => 10 ** (db / 20);

/** A back end that only exists in the browser, for looking at the interface without any device. */
export function createDemo(): Api {
  const stateListeners = new Set<(s: AppState) => void>();
  const meterListeners = new Set<(m: Meters) => void>();
  const byOutput = new Map<string, { volume: number; antiHowlOn: number }>();
  let meterTimer: ReturnType<typeof setInterval> | undefined;
  let nextId = 1;
  let withWindows = false;
  const loudness: Record<Mode, Pick<Params, 'musicGain' | 'musicBoost'>> = {
    listen: LISTENING,
    sing: { musicGain: -8, musicBoost: 0 },
  };

  let state: AppState = {
    running: false,
    mode: 'sing',
    voiceOn: true,
    micId: 'fifine',
    // The Windows default is FxSound, which is not allowed, so nothing is suggested.
    outputId: null,
    outputVolume: null,
    devices: DEVICES,
    params: { ...defaultParams(), ...PRESETS[0]!.params },
    presets: PRESETS,
    presetId: 'studio',
    musicPresetId: 'natural',
    alwaysShared: false,
    ambient: {
      on: false,
      known: false,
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
  };

  const output = () => state.devices.find((d) => d.id === state.outputId);

  function estimate(): number | null {
    const out = output();
    if (!state.running || !out || state.mode === 'listen') return null;
    if (out.kind === 'bluetooth') return 180;
    const shared = state.alwaysShared || out.sharedMinMs <= 5;
    return 9 + 2 * (shared ? out.sharedMinMs : out.exclusiveMinMs);
  }

  function set(patch: Partial<AppState>) {
    state = { ...state, ...patch };
    state = { ...state, latencyMs: estimate() };
    stateListeners.forEach((l) => l(state));
  }
  /** In the demo a phone is always there. */
  function setRoom(on: boolean, change = (s: AmbientSource) => s) {
    const sources = state.ambient.sources.map(change).map((s): AmbientSource => ({
      ...s,
      status: on && s.chosen ? 'live' : 'off',
    }));
    set({ ambient: { ...state.ambient, on, known: on || state.ambient.known, sources } });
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
    const ambient = state.ambient.on ? 0.02 + 0.15 * phrase : 0;
    const master = Math.min(0.89, voice + music + ambient);
    meterListeners.forEach((l) => l({ mic, voice, music, master, ambient }));
  }

  function halt(notices = state.notices) {
    clearInterval(meterTimer);
    finishRecording();
    setRoom(false);
    set({
      running: false,
      voiceOn: state.mode === 'sing',
      notices: notices.filter((n) => n !== 'micLost'),
    });
  }

  function finishRecording() {
    const { startedAt, last } = state.recording;
    if (startedAt === null) return last;
    const result = {
      folder: 'C:\\Users\\ban\\Music\\SoundStudio\\2026-12-25 20-15-00',
      seconds: (Date.now() - startedAt) / 1000,
      dropped: 0,
    };
    set({ recording: { startedAt: null, last: result } });
    return result;
  }

  const wait = (ms = 60) => new Promise<void>((r) => setTimeout(r, ms));
  /** Rejects with a sentence, the way the Rust commands do. */
  const refuse = (sentence: string): Promise<never> => Promise.reject(sentence);

  function nameProblem(name: string, kind: PresetKind, ownId?: string): string | null {
    if (!name.trim()) return 'Hãy đặt tên cho mẫu.';
    const taken = state.presets.some(
      (p) =>
        p.kind === kind && p.id !== ownId && p.name.toLowerCase() === name.trim().toLowerCase(),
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
    async setOutputVolume(outputVolume) {
      state = { ...state, outputVolume };
      return outputVolume;
    },
    async selectMic(micId) {
      await wait();
      set({ micId });
    },
    async selectOutput(outputId) {
      await wait(state.running ? 400 : 60);
      setRoom(false);
      const { antiHowlOn } = state.params;
      if (state.outputId)
        byOutput.set(state.outputId, { volume: state.outputVolume ?? 0, antiHowlOn });
      const own = byOutput.get(outputId) ?? { volume: 0.2, antiHowlOn: 1 };
      const params = { ...state.params, antiHowlOn: own.antiHowlOn };
      set({ outputId, outputVolume: own.volume, params });
      set({ notices: withNotice('bluetooth', output()?.kind === 'bluetooth') });
      set({ notices: withNotice('outputLost', false) });
    },
    async setAlwaysShared(alwaysShared) {
      await wait();
      set({ alwaysShared });
    },
    async setMode(mode) {
      await wait(state.running ? 300 : 60);
      if (mode === state.mode) return;
      setRoom(false);
      const { musicGain, musicBoost } = state.params;
      loudness[state.mode] = { musicGain, musicBoost };
      const params = { ...state.params, ...loudness[mode] };
      set({ mode, params, voiceOn: mode === 'sing' });
    },
    async startsWithWindows() {
      return withWindows;
    },
    async setStartsWithWindows(on) {
      await wait();
      withWindows = on;
    },
    async start() {
      await wait(500);
      if (!output() || (state.mode === 'sing' && !state.micId))
        return refuse('Hãy chọn micro và loa.');
      clearInterval(meterTimer);
      meterTimer = setInterval(sendMeters, 50);
      set({
        running: true,
        voiceOn: state.mode === 'sing',
        notices: withNotice('outputLost', false),
      });
    },
    async stop() {
      await wait(150);
      halt();
    },
    async enableVoice() {
      await wait(200);
      set({ voiceOn: true, notices: withNotice('micLost', false) });
    },
    async setAmbient(on) {
      await wait(150);
      if (on && !state.running) return refuse('Hãy bật tiếng trước.');
      setRoom(on);
    },
    async chooseAmbient(id, chosen) {
      await wait();
      setRoom(state.ambient.on, (s) => (s.id === id ? { ...s, chosen } : s));
    },
    async setAmbientLevel(id, level) {
      setRoom(state.ambient.on, (s) => (s.id === id ? { ...s, level } : s));
      return level;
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
      const current = preset.kind === 'music' ? { musicPresetId: id } : { presetId: id };
      set({ ...current, params: { ...state.params, ...preset.params } });
    },
    async savePreset(name, kind) {
      await wait();
      const problem = nameProblem(name, kind);
      if (problem) return refuse(problem);
      const keys =
        kind === 'music' ? MUSIC_KEYS : (['gateOn', 'compOn', ...PRESET_KEYS] as ParamKey[]);
      const preset: Preset = {
        id: `user-${nextId++}`,
        name: name.trim(),
        kind,
        builtin: false,
        params: Object.fromEntries(keys.map((k) => [k, state.params[k]])),
      };
      const current = kind === 'music' ? { musicPresetId: preset.id } : { presetId: preset.id };
      set({ presets: [...state.presets, preset], ...current });
      return preset;
    },
    async renamePreset(id, name) {
      await wait();
      const kind = state.presets.find((p) => p.id === id)?.kind ?? 'voice';
      const problem = nameProblem(name, kind, id);
      if (problem) return refuse(problem);
      const renamed = state.presets.map((p) => (p.id === id ? { ...p, name: name.trim() } : p));
      set({ presets: renamed });
    },
    async deletePreset(id) {
      await wait();
      const left = (current: string | null) => (current === id ? null : current);
      set({
        presets: state.presets.filter((p) => p.id !== id),
        presetId: left(state.presetId),
        musicPresetId: left(state.musicPresetId),
      });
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
