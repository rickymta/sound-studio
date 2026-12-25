import { createDemo } from './demo';
import type { AppState, Meters } from './types';

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

const settle = async <T>(p: Promise<T>) => {
  const [r] = await Promise.all([p, vi.advanceTimersByTimeAsync(2000)]);
  return r;
};

test('opens silent, with this computer’s microphone and no FxSound as output', async () => {
  const s = await settle(createDemo().getState());
  expect(s.running).toBe(false);
  expect(s.devices.find((d) => d.id === s.micId)?.name).toContain('fifine');
  expect(s.outputId).toBeNull();
  expect(s.presets.filter((p) => p.kind === 'voice').map((p) => p.name)).toEqual([
    'Phòng thu',
    'Karaoke',
    'Ballad',
    'Sân khấu',
  ]);
});

test('meters move only while running', async () => {
  const api = createDemo();
  const seen: Meters[] = [];
  api.onMeters((m) => seen.push(m));
  await vi.advanceTimersByTimeAsync(500);
  expect(seen).toHaveLength(0);
  await settle(api.selectOutput('speakers-hd'));
  await settle(api.start());
  await vi.advanceTimersByTimeAsync(1000);
  expect(new Set(seen.map((m) => m.music)).size).toBeGreaterThan(5);
  await settle(api.stop());
  const count = seen.length;
  await vi.advanceTimersByTimeAsync(1000);
  expect(seen).toHaveLength(count);
});

test('each output remembers its own master level', async () => {
  const api = createDemo();
  await settle(api.selectOutput('speakers-hd'));
  await settle(api.setParam('masterGain', -15));
  await settle(api.selectOutput('razer-game'));
  expect((await settle(api.getState())).params.masterGain).toBe(-6);
  await settle(api.selectOutput('speakers-hd'));
  expect((await settle(api.getState())).params.masterGain).toBe(-15);
});

test('a taken or empty preset name is refused in Vietnamese', async () => {
  const api = createDemo();
  const refused = async (name: string) => {
    const p = api.savePreset(name, 'voice').catch((e: unknown) => e);
    return settle(p);
  };
  expect(await refused(' ')).toBe('Hãy đặt tên cho mẫu.');
  expect(await refused('karaoke')).toBe('Đã có mẫu tên này.');
  const saved = await settle(api.savePreset('Của tôi', 'voice'));
  expect((await settle(api.getState())).presetId).toBe(saved.id);
});

test('switching a notice on and answering it clears it', async () => {
  const api = createDemo();
  let last: AppState | undefined;
  api.onState((s) => (last = s));
  await settle(api.selectOutput('speakers-hd'));
  await settle(api.start());
  api.demo!.toggleNotice('micLost');
  expect(last).toMatchObject({ voiceOn: false, notices: ['micLost'] });
  await settle(api.enableVoice());
  expect(last).toMatchObject({ voiceOn: true, notices: [] });
});

test('turning sound off ends the recording and keeps its result', async () => {
  const api = createDemo();
  await settle(api.selectOutput('speakers-hd'));
  await settle(api.start());
  await settle(api.recordStart());
  await vi.advanceTimersByTimeAsync(5000);
  await settle(api.stop());
  const { recording } = await settle(api.getState());
  expect(recording.startedAt).toBeNull();
  expect(recording.last?.seconds).toBeGreaterThan(4);
});

test('listening needs no microphone and has its own music volume', async () => {
  const api = createDemo();
  await settle(api.selectOutput('speakers-hd'));
  await settle(api.setMode('listen'));
  await settle(api.start());
  const s = await settle(api.getState());
  expect(s).toMatchObject({ running: true, voiceOn: false, latencyMs: null });
  expect(s.params).toMatchObject({ musicGain: 0, musicBoost: 5, masterGain: 0 });
  await settle(api.setMode('sing'));
  expect((await settle(api.getState())).params.musicGain).toBe(-8);
});

test('the demo has the presets of the Rust source', async () => {
  const { default: rust } = await import('../../src-tauri/src/store.rs?raw');
  const s = await settle(createDemo().getState());
  const music = s.presets.filter((p) => p.kind === 'music');
  expect(music).toHaveLength(5);
  const flat = rust.replace(/\[0\.0; 10\]/, `[${Array(10).fill('0.0').join(', ')}]`);
  for (const p of music) {
    const found = new RegExp(`music\\(\\s*"${p.id}",\\s*"([^"]+)",([^)]*)\\)`).exec(flat)!;
    expect(found[1]).toBe(p.name);
    expect(found[2]!.match(/-?[\d.]+/g)!.map(Number)).toEqual(Object.values(p.params));
  }
});
