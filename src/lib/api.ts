import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { createDemo } from './demo';
import type { Api, AppState, Meters, Unsubscribe } from './types';

function subscribe<T>(event: string, listener: (payload: T) => void): Unsubscribe {
  let active = true;
  const listening = listen<T>(event, (e) => {
    if (active) listener(e.payload);
  });
  return () => {
    active = false;
    void listening.then((off) => off());
  };
}

const tauriApi: Api = {
  getState: () => invoke('get_state'),
  setParam: (key, value) => invoke('set_param', { key, value }),
  setOutputVolume: (value) => invoke('set_output_volume', { value }),
  selectMic: (id) => invoke('select_mic', { id }),
  selectOutput: (id) => invoke('select_output', { id }),
  setAlwaysShared: (on) => invoke('set_always_shared', { on }),
  setMode: (mode) => invoke('set_mode', { mode }),
  startsWithWindows: () => invoke('starts_with_windows'),
  setStartsWithWindows: (on) => invoke('set_starts_with_windows', { on }),
  start: () => invoke('start'),
  stop: () => invoke('stop'),
  enableVoice: () => invoke('enable_voice'),
  setAmbient: (on) => invoke('set_ambient', { on }),
  chooseAmbient: (id, on) => invoke('choose_ambient', { id, on }),
  setAmbientLevel: (id, value) => invoke('set_ambient_level', { id, value }),
  testOutput: (id) => invoke('test_output', { id }),
  reclaimDefault: () => invoke('reclaim_default'),
  applyPreset: (id) => invoke('apply_preset', { id }),
  savePreset: (name, kind) => invoke('save_preset', { name, kind }),
  renamePreset: (id, name) => invoke('rename_preset', { id, name }),
  deletePreset: (id) => invoke('delete_preset', { id }),
  openLink: (target) => invoke('open_link', { target }),
  installCable: () => invoke('install_cable'),
  recordStart: () => invoke('record_start'),
  recordStop: () => invoke('record_stop'),
  onState: (listener) => subscribe<AppState>('state', listener),
  onMeters: (listener) => subscribe<Meters>('meters', listener),
};

/** The only way the interface reaches the back end. In a plain browser the demo answers instead. */
export const api: Api = isTauri() ? tauriApi : createDemo();
