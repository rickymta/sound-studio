import { emit } from '@tauri-apps/api/event';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';

afterEach(() => {
  clearMocks();
  vi.unstubAllGlobals();
  vi.resetModules();
});

async function loadInTauri() {
  const calls: [string, unknown][] = [];
  mockIPC(
    (cmd, args) => {
      calls.push([cmd, args]);
      return cmd === 'set_param' ? 0.85 : null;
    },
    { shouldMockEvents: true },
  );
  vi.stubGlobal('isTauri', true);
  const { api } = await import('./api');
  return { api, calls };
}

test('each function calls its own command with the agreed arguments', async () => {
  const { api, calls } = await loadInTauri();
  expect(await api.setParam('echoFeedback', 2)).toBe(0.85);
  await api.getState();
  await api.selectMic('m');
  await api.selectOutput('o');
  await api.setAlwaysShared(true);
  await api.setMode('listen');
  await api.startsWithWindows();
  await api.setStartsWithWindows(true);
  await api.start();
  await api.stop();
  await api.enableVoice();
  await api.testOutput('o');
  await api.reclaimDefault();
  await api.applyPreset('p');
  await api.savePreset('Tên', 'music');
  await api.renamePreset('p', 'Tên');
  await api.deletePreset('p');
  await api.openLink('recordings');
  await api.installCable();
  await api.recordStart();
  await api.recordStop();
  expect(calls).toEqual([
    ['set_param', { key: 'echoFeedback', value: 2 }],
    ['get_state', {}],
    ['select_mic', { id: 'm' }],
    ['select_output', { id: 'o' }],
    ['set_always_shared', { on: true }],
    ['set_mode', { mode: 'listen' }],
    ['starts_with_windows', {}],
    ['set_starts_with_windows', { on: true }],
    ['start', {}],
    ['stop', {}],
    ['enable_voice', {}],
    ['test_output', { id: 'o' }],
    ['reclaim_default', {}],
    ['apply_preset', { id: 'p' }],
    ['save_preset', { name: 'Tên', kind: 'music' }],
    ['rename_preset', { id: 'p', name: 'Tên' }],
    ['delete_preset', { id: 'p' }],
    ['open_link', { target: 'recordings' }],
    ['install_cable', {}],
    ['record_start', {}],
    ['record_stop', {}],
  ]);
  expect(api.demo).toBeUndefined();
});

test('events reach the listener until it unsubscribes', async () => {
  const { api } = await loadInTauri();
  const seen = vi.fn();
  const off = api.onMeters(seen);
  await vi.waitFor(async () => {
    await emit('meters', { mic: 0, voice: 0.5, music: 0, master: 0 });
    expect(seen).toHaveBeenCalled();
  });
  expect(seen).toHaveBeenLastCalledWith({ mic: 0, voice: 0.5, music: 0, master: 0 });
  off();
  await new Promise((r) => setTimeout(r));
  seen.mockClear();
  await emit('meters', { mic: 0, voice: 1, music: 0, master: 0 });
  expect(seen).not.toHaveBeenCalled();
});

test('outside Tauri the demo answers', async () => {
  const { api } = await import('./api');
  expect(api.demo).toBeDefined();
  expect((await api.getState()).running).toBe(false);
});
