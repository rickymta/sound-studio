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
  | 'musicLow'
  | 'musicMid'
  | 'musicHigh'
  | 'duckOn'
  | 'duckSensitivity'
  | 'musicPitch'
  | 'masterGain'
  | 'antiHowlOn';

/** Switches are 0 or 1. */
export type Params = Record<ParamKey, number>;

export type DeviceKind = 'normal' | 'cableInput' | 'cableOutput' | 'fxSound' | 'bluetooth';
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

export interface Preset {
  id: string;
  name: string;
  /** Built-in presets cannot be renamed or deleted. */
  builtin: boolean;
  /** Every voice parameter except `voiceGain`. */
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
  | 'defaultTaken'
  | 'fxsoundRunning'
  | 'musicLost'
  | 'guardLost'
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

export interface AppState {
  running: boolean;
  /** False while running when the microphone was unplugged and not yet turned back on. */
  voiceOn: boolean;
  /** Chosen (or suggested) device. May name a device that is not in `devices` right now. */
  micId: string | null;
  outputId: string | null;
  /** Every device, including the forbidden ones; the interface filters by `kind`. */
  devices: Device[];
  params: Params;
  /** Built-in presets first, in display order. */
  presets: Preset[];
  /** Last preset applied or saved. Unchanged by `set_param`; null once that preset is deleted. */
  presetId: string | null;
  alwaysShared: boolean;
  /** Estimated microphone to speaker delay; null when not running. */
  latencyMs: number | null;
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
}

/** "recordings" opens the last take's folder, or the parent folder when there is none. */
export type LinkTarget = 'cable' | 'sound-settings' | 'recordings';

export type Unsubscribe = () => void;

/** Everything the interface can ask for. Implemented by Tauri and by the demo. */
export interface Api {
  getState(): Promise<AppState>;
  /** Resolves to the value that was stored, after limiting. */
  setParam(key: ParamKey, value: number): Promise<number>;
  selectMic(id: string): Promise<void>;
  selectOutput(id: string): Promise<void>;
  setAlwaysShared(on: boolean): Promise<void>;
  start(): Promise<void>;
  stop(): Promise<void>;
  enableVoice(): Promise<void>;
  testOutput(id: string): Promise<void>;
  reclaimDefault(): Promise<void>;
  applyPreset(id: string): Promise<void>;
  /** Saves the current voice settings and makes the new preset the current one. */
  savePreset(name: string): Promise<Preset>;
  renamePreset(id: string, name: string): Promise<void>;
  deletePreset(id: string): Promise<void>;
  openLink(target: LinkTarget): Promise<void>;
  recordStart(): Promise<void>;
  recordStop(): Promise<RecordResult>;
  onState(listener: (state: AppState) => void): Unsubscribe;
  onMeters(listener: (meters: Meters) => void): Unsubscribe;
  /** Only in the browser demo. */
  demo?: { notices(): Notice[]; toggleNotice(notice: Notice): void };
}
