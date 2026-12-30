/**
 * JSON exchanged with the Rust side, camelCase. The Rust structs are written to match this file.
 *
 * Contract for commands:
 * - A command that fails rejects with a plain Vietnamese sentence (a JSON string), shown as is.
 * - "state" is sent on every change except `set_param`, whose answer is the value that was stored.
 * - "meters" is sent about 20 times a second while running, and not at all otherwise.
 */

export type ParamKey =
  | 'voiceGain'
  | 'gateOn'
  | 'gateAmount'
  | 'voiceLow'
  | 'voiceMid'
  | 'voiceHigh'
  | 'compOn'
  | 'compAmount'
  | 'echoMix'
  | 'echoTimeMs'
  | 'echoFeedback'
  | 'reverbMix'
  | 'reverbSize'
  | 'musicGain'
  | 'musicFxOn'
  | 'musicClarity'
  | 'musicAmbience'
  | 'musicWidth'
  | 'musicBass'
  | 'musicBoost'
  | 'musicLevelOn'
  | 'musicEq1'
  | 'musicEq2'
  | 'musicEq3'
  | 'musicEq4'
  | 'musicEq5'
  | 'musicEq6'
  | 'musicEq7'
  | 'musicEq8'
  | 'musicEq9'
  | 'musicEq10'
  | 'duckOn'
  | 'duckSensitivity'
  | 'musicPitch'
  | 'masterGain'
  | 'antiHowlOn'
  | 'ambientDuckOn';

/** Switches are 0 or 1. */
export type Params = Record<ParamKey, number>;

export type DeviceKind =
  'normal' | 'cableInput' | 'cableOutput' | 'ownSpeaker' | 'fxSound' | 'bluetooth';
export type Direction = 'capture' | 'render';

export interface Device {
  id: string;
  /** Full Windows name, for example "Microphone (fifine Microphone)". */
  name: string;
  direction: Direction;
  kind: DeviceKind;
  isDefault: boolean;
  sharedMinMs: number;
  exclusiveMinMs: number;
}

export type PresetKind = 'voice' | 'music';

export interface Preset {
  id: string;
  name: string;
  kind: PresetKind;
  /** Built-in presets cannot be renamed or deleted. */
  builtin: boolean;
  /** The sound of the voice or of the music, but never how loud it is. */
  params: Partial<Params>;
}

export interface Recording {
  /** Unix time in milliseconds when the current take started; null when not recording. */
  startedAt: number | null;
  /** The last finished take since the app was opened. */
  last: RecordResult | null;
}

export interface RecordResult {
  folder: string;
  seconds: number;
  /** Frames that could not be written; 0 for a complete take. */
  dropped: number;
}

export type Notice =
  | 'cableMissing'
  /** Its setup runs, or waits for the user to allow it. */
  | 'cableInstalling'
  /** It was installed from here and wants a restart. */
  | 'cableRestart'
  /** It is installed, but turned off in Windows. */
  | 'cableOff'
  | 'cableUnneeded'
  | 'defaultTaken'
  | 'fxsoundRunning'
  | 'musicLost'
  | 'guardLost'
  /** Listening should have started by itself, but no output appeared in time. */
  | 'listenFailed'
  | 'tooQuiet'
  | 'deckstudioMic'
  | 'noMusic'
  | 'bluetooth'
  | 'sharedFallback'
  /** Stays until `enable_voice` succeeds or sound is turned off. */
  | 'micLost'
  /** Stays until the next `start` or `select_output`. */
  | 'outputLost'
  | 'howlDucked'
  | 'policyFailed'
  | 'diskFull'
  | 'recordError';

/** Listening leaves the microphone closed. */
export type Mode = 'listen' | 'sing';

export type AmbientStatus =
  /** Not chosen, or the room is not to be heard now. */
  | 'off'
  | 'live'
  /** The phone does not send anything yet. */
  | 'waiting'
  | 'unplugged'
  /** It is there but does not open; tried again every second. */
  | 'failed';

export interface AmbientSource {
  id: string;
  name: string;
  chosen: boolean;
  /** 0..100 */
  level: number;
  status: AmbientStatus;
}

/** Hearing the room through microphones while headphones are on. */
export interface Ambient {
  on: boolean;
  /** The user has said once that they wear headphones. */
  known: boolean;
  /** False when another program has Ctrl+Alt+X. */
  hotkey: boolean;
  sources: AmbientSource[];
}

export interface AppState {
  running: boolean;
  /** Each mode has its own `musicGain` and `musicBoost`. */
  mode: Mode;
  /** False when listening, or when the microphone was unplugged and not yet turned back on. */
  voiceOn: boolean;
  /** Chosen (or suggested) device. May name a device that is not in `devices` right now. */
  micId: string | null;
  outputId: string | null;
  /** The volume Windows has for the output, 0..1; null when it has none. */
  outputVolume: number | null;
  /** Every device, including the forbidden ones; the interface filters by `kind`. */
  devices: Device[];
  params: Params;
  /** Built-in presets first, in display order. */
  presets: Preset[];
  /** Last preset applied or saved. Unchanged by `set_param`; null once that preset is deleted. */
  presetId: string | null;
  musicPresetId: string | null;
  alwaysShared: boolean;
  ambient: Ambient;
  /** Estimated microphone to speaker delay; null when not running. */
  latencyMs: number | null;
  /** There is something to take the music from: the own speaker or VB-CABLE. */
  cableInstalled: boolean;
  notices: Notice[];
  recording: Recording;
}

/** Peaks since the previous event, linear, 0..1. */
export interface Meters {
  /** Microphone before any processing. */
  mic: number;
  voice: number;
  music: number;
  master: number;
  /** What is heard of the room. */
  ambient: number;
}

/** "recordings" opens the last take's folder, or the parent folder when there is none. */
export type LinkTarget = 'sound-settings' | 'recordings';

export type Unsubscribe = () => void;

/** Everything the interface can ask for. Implemented by Tauri and by the demo. */
export interface Api {
  getState(): Promise<AppState>;
  /** Resolves to the value that was stored, after limiting. */
  setParam(key: ParamKey, value: number): Promise<number>;
  /** Resolves to the volume that Windows then has. */
  setOutputVolume(value: number): Promise<number>;
  selectMic(id: string): Promise<void>;
  selectOutput(id: string): Promise<void>;
  setAlwaysShared(on: boolean): Promise<void>;
  /** Also while sound is on. Rejects and changes nothing when the microphone does not open. */
  setMode(mode: Mode): Promise<void>;
  startsWithWindows(): Promise<boolean>;
  setStartsWithWindows(on: boolean): Promise<void>;
  start(): Promise<void>;
  stop(): Promise<void>;
  enableVoice(): Promise<void>;
  /** Only while listening with sound on. Turning it on also sets `known`. */
  setAmbient(on: boolean): Promise<void>;
  chooseAmbient(id: string, on: boolean): Promise<void>;
  /** Resolves to the level that was stored. */
  setAmbientLevel(id: string, value: number): Promise<number>;
  testOutput(id: string): Promise<void>;
  reclaimDefault(): Promise<void>;
  applyPreset(id: string): Promise<void>;
  /** Saves the current settings of the voice or the music and makes the new preset the current one. */
  savePreset(name: string, kind: PresetKind): Promise<Preset>;
  renamePreset(id: string, name: string): Promise<void>;
  deletePreset(id: string): Promise<void>;
  openLink(target: LinkTarget): Promise<void>;
  /** Resolves when VB-CABLE is there, which can take a minute. */
  installCable(): Promise<void>;
  recordStart(): Promise<void>;
  recordStop(): Promise<RecordResult>;
  onState(listener: (state: AppState) => void): Unsubscribe;
  onMeters(listener: (meters: Meters) => void): Unsubscribe;
  /** Only in the browser demo. */
  demo?: { notices(): Notice[]; toggleNotice(notice: Notice): void };
}
