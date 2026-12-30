import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { Profiler } from 'react';
import { defaultParams } from '@/lib/params';
import type { AppState, Notice } from '@/lib/types';
import { emitMeters, emitState, fakeApi, makeState, setBackend } from '@/test/fakeApi';
import { useSession } from '@/stores/session';
import App from './App';

vi.mock('@/lib/api', async () => ({ api: (await import('@/test/fakeApi')).fakeApi }));

beforeEach(() => {
  vi.clearAllMocks();
  useSession.setState(useSession.getInitialState(), true);
});

async function open(patch: Partial<AppState> = {}) {
  setBackend(patch);
  render(<App />);
  await screen.findByRole('region', { name: 'Nhạc' });
}
const change = (patch: Partial<AppState>) => act(() => emitState(patch));
const button = (name: string | RegExp) => screen.getByRole<HTMLButtonElement>('button', { name });
const slider = (name: string) => screen.getByRole<HTMLInputElement>('slider', { name });
const options = (name: string) =>
  within(screen.getByRole('combobox', { name }))
    .getAllByRole('option')
    .map((o) => o.textContent);

describe('turning sound on and off', () => {
  test('the button says what pressing it does', async () => {
    await open();
    fireEvent.click(button('Bật tiếng'));
    await waitFor(() => expect(fakeApi.start).toHaveBeenCalledOnce());
    change({ running: true, latencyMs: 14 });
    await waitFor(() => expect(button('Tắt tiếng').getAttribute('aria-disabled')).not.toBe('true'));
    fireEvent.click(button('Tắt tiếng'));
    await waitFor(() => expect(fakeApi.stop).toHaveBeenCalledOnce());
  });

  test.each([
    ['no microphone', { micId: null }],
    ['no output', { outputId: null }],
    ['an output that was unplugged', { outputId: 'gone' }],
  ])('%s: disabled, with the reason', async (_, patch) => {
    await open(patch);
    expect(button('Bật tiếng').disabled).toBe(true);
    expect(screen.getByText('Hãy chọn micro và loa')).toBeTruthy();
  });

  test('without VB-CABLE it cannot be turned on', async () => {
    await open({ cableInstalled: false });
    expect(button('Bật tiếng').disabled).toBe(true);
    // Stays when the notice has gone.
    fireEvent.click(button('cài VB-CABLE'));
    await waitFor(() => expect(fakeApi.installCable).toHaveBeenCalledOnce());
    change({ cableInstalled: false, notices: ['cableInstalling'] });
    expect(screen.getByText('Đang cài VB-CABLE…')).toBeTruthy();
    change({ cableInstalled: false, notices: ['cableOff'] });
    expect(screen.getByText('VB-CABLE đang bị tắt')).toBeTruthy();
  });

  test('sound can always be turned off, even when a device is gone', async () => {
    await open({ running: true, micId: 'gone' });
    expect(button('Tắt tiếng').disabled).toBe(false);
  });

  test('shows the estimated delay', async () => {
    await open({ running: true, latencyMs: 14.3 });
    expect(screen.getByText('Trễ ước tính 14 ms')).toBeTruthy();
  });
});

describe('devices', () => {
  test('forbidden devices are not offered and Bluetooth is marked', async () => {
    await open();
    expect(options('Micro')).toEqual(['Chọn micro…', 'Microphone (fifine Microphone)']);
    expect(options('Loa')).toEqual([
      'Chọn loa…',
      'Speakers (High Definition Audio Device)',
      'Headphones (Buds) (trễ cao)',
    ]);
  });

  test('another output can be chosen while singing', async () => {
    await open({ running: true });
    fireEvent.change(screen.getByRole('combobox', { name: 'Loa' }), { target: { value: 'buds' } });
    await waitFor(() => expect(fakeApi.selectOutput).toHaveBeenCalledWith('buds'));
  });

  test('the speaker test uses the chosen output and is only for when sound is off', async () => {
    await open();
    fireEvent.click(button('Thử loa'));
    await waitFor(() => expect(fakeApi.testOutput).toHaveBeenCalledWith('speakers'));
    change({ running: true });
    expect(button('Thử loa').disabled).toBe(true);
  });
});

describe('faders', () => {
  test('dragging updates the screen at once and sends the last value', async () => {
    await open();
    for (const value of ['1', '2', '3']) {
      fireEvent.change(slider('Âm lượng giọng'), { target: { value } });
    }
    expect(slider('Âm lượng giọng').value).toBe('3');
    await waitFor(() => expect(fakeApi.setParam).toHaveBeenLastCalledWith('voiceGain', 3));
    expect(fakeApi.setParam).toHaveBeenCalledOnce();
  });

  test('double click goes back to the default', async () => {
    await open({ params: { ...defaultParams(), echoTimeMs: 600 } });
    fireEvent.doubleClick(slider('Echo: khoảng cách'));
    expect(slider('Echo: khoảng cách').value).toBe('250');
  });

  test('faders are native sliders, so arrow keys work, with a readable value', async () => {
    await open();
    const s = slider('Giọng: trầm');
    expect([s.type, s.min, s.max, s.step]).toEqual(['range', '-12', '12', '0.5']);
    fireEvent.change(s, { target: { value: '2.5' } });
    expect(s.getAttribute('aria-valuetext')).toBe('+2,5');
  });

  test('switches send 0 or 1', async () => {
    await open();
    const gate = screen.getByRole('switch', { name: 'Lọc ồn' });
    expect(gate.getAttribute('aria-checked')).toBe('true');
    fireEvent.click(gate);
    await waitFor(() => expect(fakeApi.setParam).toHaveBeenCalledWith('gateOn', 0));
  });

  test('the key moves in whole steps and stops at the end', async () => {
    await open({ params: { ...defaultParams(), musicPitch: 5 } });
    fireEvent.click(button('Nâng tông'));
    await waitFor(() => expect(fakeApi.setParam).toHaveBeenCalledWith('musicPitch', 6));
    expect(button('Nâng tông').disabled).toBe(true);
    expect(button('Hạ tông').disabled).toBe(false);
  });
});

describe('notices', () => {
  const all: [Notice, RegExp, string?, (() => unknown)?][] = [
    [
      'cableMissing',
      /VB-CABLE.*VB-Audio.*www\.vb-cable\.com.*donationware.*giấy phép.*vb-cable\\readme\.txt/,
      'Cài VB-CABLE',
      () => fakeApi.installCable.mock.calls,
    ],
    ['cableInstalling', /Yes/],
    ['cableRestart', /khởi động lại máy/],
    ['cableOff', /đang bị tắt/, 'Mở cài đặt âm thanh', () => fakeApi.openLink.mock.calls],
    ['cableUnneeded', /không cần VB-CABLE nữa/],
    ['defaultTaken', /giành/, 'Chuyển lại', () => fakeApi.reclaimDefault.mock.calls],
    ['fxsoundRunning', /FxSound/],
    ['deckstudioMic', /DeckStudio/],
    ['noMusic', /nhạc/],
    ['bluetooth', /Bluetooth/],
    ['sharedFallback', /trễ hơn/],
    ['micLost', /[Mm]icro/, 'Bật lại giọng', () => fakeApi.enableVoice.mock.calls],
    ['outputLost', /[Ll]oa/],
    ['howlDucked', /hú/],
    ['policyFailed', /Windows/, 'Mở cài đặt âm thanh', () => fakeApi.openLink.mock.calls],
    ['diskFull', /đầy/],
    ['recordError', /thu/],
  ];
  const links: Partial<Record<Notice, string>> = {
    cableOff: 'sound-settings',
    policyFailed: 'sound-settings',
  };

  test.each(all)('%s has a sentence and the right button', async (notice, text, action, calls) => {
    await open({ running: true, notices: [notice] });
    const row = within(screen.getByRole('list', { name: 'Thông báo' })).getByRole('listitem');
    expect(row.textContent).toMatch(text);
    const actions = within(row)
      .getAllByRole('button')
      .map((b) => b.textContent || b.getAttribute('aria-label'));
    expect(actions).toEqual(action ? [action, 'Ẩn thông báo'] : ['Ẩn thông báo']);
    if (!action) return;
    fireEvent.click(within(row).getByRole('button', { name: action }));
    await waitFor(() => expect(calls!()).toEqual([links[notice] ? [links[notice]] : []]));
  });

  test('all are stacked, the most serious on top', async () => {
    await open({ notices: ['bluetooth', 'fxsoundRunning', 'howlDucked', 'outputLost'] });
    const rows = screen.getAllByRole('listitem').map((row) => row.textContent);
    expect(rows).toHaveLength(4);
    expect(rows[0]).toMatch(/[Ll]oa/);
  });

  describe('by themselves', () => {
    beforeEach(() => void vi.useFakeTimers({ shouldAdvanceTime: true }));
    afterEach(() => void vi.useRealTimers());
    const wait = (ms: number) => act(() => vi.advanceTimersByTime(ms));
    const toast = () => screen.queryByText(/Chưa nghe thấy nhạc/);

    test('they go away after a while, and come back when it happens again', async () => {
      await open({ notices: ['noMusic'] });
      wait(5_000);
      // Another state from the back end does not start the time again.
      change({ notices: ['noMusic'], running: true });
      expect(toast()).toBeTruthy();
      wait(2_500);
      expect(toast()).toBeNull();
      change({ notices: ['noMusic'] });
      expect(toast()).toBeNull();
      change({ notices: [] });
      change({ notices: ['noMusic'] });
      expect(toast()).toBeTruthy();
    });

    test('they stay under the pointer and while the window is hidden', async () => {
      await open({ notices: ['noMusic'] });
      const row = screen.getByRole('listitem');
      fireEvent.pointerEnter(row);
      wait(20_000);
      expect(toast()).toBeTruthy();
      const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(true);
      act(() => void document.dispatchEvent(new Event('visibilitychange')));
      fireEvent.pointerLeave(row);
      wait(20_000);
      expect(toast()).toBeTruthy();
      hidden.mockRestore();
      act(() => void document.dispatchEvent(new Event('visibilitychange')));
      wait(7_500);
      expect(toast()).toBeNull();
    });
  });

  test('a failed command is shown and can be put away', async () => {
    fakeApi.start.mockRejectedValueOnce('Không mở được micro.');
    await open();
    fireEvent.click(button('Bật tiếng'));
    expect(await screen.findByText('Không mở được micro.')).toBeTruthy();
    fireEvent.click(button('Ẩn thông báo'));
    expect(screen.queryByText('Không mở được micro.')).toBeNull();
  });

  test('voice that is off without a notice can still be turned back on', async () => {
    await open({ running: true, voiceOn: false });
    fireEvent.click(button('Bật lại giọng'));
    await waitFor(() => expect(fakeApi.enableVoice).toHaveBeenCalled());
  });
});

describe('presets', () => {
  const karaoke = { echoMix: 0.35, reverbMix: 0.25, gateAmount: 0.3 };

  test('choosing one moves the faders; a change by hand is marked', async () => {
    await open();
    fireEvent.change(screen.getByRole('combobox', { name: 'Mẫu' }), {
      target: { value: 'karaoke' },
    });
    await waitFor(() => expect(fakeApi.applyPreset).toHaveBeenCalledWith('karaoke'));
    change({ presetId: 'karaoke', params: { ...defaultParams(), ...karaoke } });
    expect(slider('Echo: độ lớn').value).toBe('0.35');
    expect(slider('Vang: độ lớn').value).toBe('0.25');
    expect(screen.queryByText('(đã chỉnh)')).toBeNull();

    fireEvent.change(slider('Echo: độ lớn'), { target: { value: '0.6' } });
    expect(screen.getByText('(đã chỉnh)')).toBeTruthy();
    fakeApi.applyPreset.mockClear();
    fireEvent.click(button('Về mẫu gốc'));
    await waitFor(() => expect(fakeApi.applyPreset).toHaveBeenCalledWith('karaoke'));
  });

  test('rounding in the back end does not count as a change', async () => {
    await open({ params: { ...defaultParams(), echoMix: 0.05000000074505806, reverbMix: 0.18 } });
    expect(screen.queryByText('(đã chỉnh)')).toBeNull();
  });

  test('voice volume is not part of a preset', async () => {
    await open();
    fireEvent.change(slider('Âm lượng giọng'), { target: { value: '5' } });
    expect(screen.queryByText('(đã chỉnh)')).toBeNull();
  });

  test('saving asks for a name and keeps the form open when it is refused', async () => {
    await open();
    fireEvent.click(button('Lưu mẫu'));
    fireEvent.change(screen.getByRole('textbox', { name: 'Tên mẫu' }), { target: { value: 'A' } });
    fakeApi.savePreset.mockRejectedValueOnce('Đã có mẫu tên này.');
    fireEvent.click(button('Lưu'));
    expect(await screen.findByText('Đã có mẫu tên này.')).toBeTruthy();
    fireEvent.click(button('Lưu'));
    await waitFor(() => expect(screen.queryByRole('textbox')).toBeNull());
    expect(fakeApi.savePreset).toHaveBeenCalledWith('A', 'voice');
  });

  test('only own presets can be renamed or deleted, and deleting asks first', async () => {
    await open();
    expect(screen.queryByRole('button', { name: 'Đổi tên mẫu' })).toBeNull();
    change({ presetId: 'mine' });
    fireEvent.click(button('Đổi tên mẫu'));
    const name = screen.getByRole<HTMLInputElement>('textbox', { name: 'Tên mẫu' });
    expect(name.value).toBe('Của tôi');
    fireEvent.change(name, { target: { value: 'Mới' } });
    fireEvent.click(button('Lưu'));
    await waitFor(() => expect(fakeApi.renamePreset).toHaveBeenCalledWith('mine', 'Mới'));

    fireEvent.click(await screen.findByRole('button', { name: 'Xoá mẫu' }));
    expect(fakeApi.deletePreset).not.toHaveBeenCalled();
    fireEvent.click(button('Xoá'));
    await waitFor(() => expect(fakeApi.deletePreset).toHaveBeenCalledWith('mine'));
  });
});

describe('listening', () => {
  test('needs only an output, and says what it does', async () => {
    await open({ mode: 'listen', micId: null });
    expect(button('Bật tiếng').disabled).toBe(false);
    expect(screen.getByText('Đang tắt, bấm để nghe')).toBeTruthy();
    change({ mode: 'listen', running: true, voiceOn: false });
    expect(screen.getByText('Đang nghe nhạc')).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Bật lại giọng' })).toBeNull();
  });

  test('the master fader is the volume of the output in Windows', async () => {
    await open({ outputVolume: 0.2 });
    const master = () => slider('Âm lượng tổng');
    expect(master().value).toBe('20');
    fireEvent.change(master(), { target: { value: '35' } });
    expect(master().value).toBe('35');
    await waitFor(() => expect(fakeApi.setOutputVolume).toHaveBeenCalledWith(0.35));
    const turn = (deltaY: number) => fireEvent.wheel(master(), { deltaY });
    turn(-100);
    expect(master().value).toBe('37');
    for (let i = 0; i < 5; i++) turn(20);
    expect(master().value).toBe('35');
    for (let i = 0; i < 30; i++) turn(100);
    expect(master().value).toBe('0');
    await waitFor(() => expect(fakeApi.setOutputVolume).toHaveBeenLastCalledWith(0));
    await act(async () => {});
    // The volume keys.
    change({ outputVolume: 0.5 });
    expect(master().value).toBe('50');
    change({ outputVolume: null });
    expect(master().disabled).toBe(true);
  });

  test('double click goes back to the music volume for listening', async () => {
    await open({ mode: 'listen' });
    fireEvent.doubleClick(slider('Âm lượng nhạc'));
    fireEvent.doubleClick(slider('Mạnh mẽ'));
    const values = ['Âm lượng nhạc', 'Mạnh mẽ'].map((n) => slider(n).value);
    expect(values).toEqual(['0', '5']);
  });

  test('the mode can be changed while sound is on', async () => {
    await open({ mode: 'listen', running: true, voiceOn: false });
    const radio = (name: string) => screen.getByRole('radio', { name });
    expect(radio('Nghe nhạc').getAttribute('aria-checked')).toBe('true');
    fireEvent.click(radio('Hát'));
    await waitFor(() => expect(fakeApi.setMode).toHaveBeenCalledWith('sing'));
  });

  test('starting with Windows is read from Windows', async () => {
    fakeApi.startsWithWindows.mockResolvedValue(true);
    await open();
    const option = () => screen.getByRole('switch', { name: 'Mở cùng Windows' });
    await waitFor(() => expect(option().getAttribute('aria-checked')).toBe('true'));
    fakeApi.startsWithWindows.mockResolvedValue(false);
    fireEvent.click(option());
    await waitFor(() => expect(fakeApi.setStartsWithWindows).toHaveBeenCalledWith(false));
    await waitFor(() => expect(option().getAttribute('aria-checked')).toBe('false'));
  });
});

describe('music effects', () => {
  test('one switch compares with the original sound', async () => {
    await open();
    fireEvent.click(screen.getByRole('switch', { name: 'Làm đẹp nhạc' }));
    await waitFor(() => expect(fakeApi.setParam).toHaveBeenCalledWith('musicFxOn', 0));
    fireEvent.change(slider('Dải 1k Hz'), { target: { value: '4' } });
    await waitFor(() => expect(fakeApi.setParam).toHaveBeenCalledWith('musicEq6', 4));
  });

  test('music has presets of its own', async () => {
    await open();
    expect(options('Mẫu')).toEqual(['Chưa chọn mẫu', 'Phòng thu', 'Karaoke', 'Của tôi']);
    expect(options('Mẫu nhạc')).toEqual(['Chưa chọn mẫu', 'Tự nhiên', 'Trầm mạnh']);
    fireEvent.click(button('Lưu mẫu nhạc'));
    fireEvent.change(screen.getByRole('textbox', { name: 'Tên mẫu' }), { target: { value: 'B' } });
    fireEvent.click(button('Lưu'));
    await waitFor(() => expect(fakeApi.savePreset).toHaveBeenCalledWith('B', 'music'));
  });
});

describe('recording', () => {
  test('only while running, with the elapsed time, then the folder', async () => {
    await open();
    expect(button('Thu âm').disabled).toBe(true);
    change({ running: true });
    fireEvent.click(button('Thu âm'));
    await waitFor(() => expect(fakeApi.recordStart).toHaveBeenCalled());

    change({ running: true, recording: { startedAt: Date.now() - 65_000, last: null } });
    expect(button(/Dừng thu/).textContent).toContain('1:05');
    fireEvent.click(button(/Dừng thu/));
    await waitFor(() => expect(fakeApi.recordStop).toHaveBeenCalled());

    const last = { folder: 'C:\\x', seconds: 65.4, dropped: 0 };
    change({ running: true, recording: { startedAt: null, last } });
    expect(screen.getByText('Đã thu 1:05')).toBeTruthy();
    fireEvent.click(button('Mở thư mục'));
    await waitFor(() => expect(fakeApi.openLink).toHaveBeenCalledWith('recordings'));
  });

  test('the elapsed time keeps counting', async () => {
    await open({ running: true, recording: { startedAt: Date.now() - 1000, last: null } });
    expect(button(/Dừng thu/).textContent).toContain('0:01');
    await waitFor(() => expect(button(/Dừng thu/).textContent).toContain('0:02'), {
      timeout: 2000,
    });
  });

  test('says so when part of the take is missing', async () => {
    const last = { folder: 'C:\\x', seconds: 5, dropped: 480 };
    await open({ recording: { startedAt: null, last } });
    expect(screen.getByText(/bị thiếu/)).toBeTruthy();
  });
});

test('meters move without rendering React again', async () => {
  setBackend({ running: true });
  const commits = vi.fn();
  const { container } = render(
    <Profiler id="app" onRender={commits}>
      <App />
    </Profiler>,
  );
  await screen.findByRole('region', { name: 'Nhạc' });
  const bar = container.querySelector<HTMLElement>('[data-meter="music"]')!;
  const before = commits.mock.calls.length;
  await waitFor(() => {
    emitMeters({ music: 1 });
    expect(Number(bar.style.getPropertyValue('--level'))).toBeGreaterThan(0.5);
  });
  expect(commits.mock.calls.length).toBe(before);
});

test('a failed first read offers to try again', async () => {
  fakeApi.getState.mockRejectedValueOnce(new Error('no'));
  render(<App />);
  fireEvent.click(await screen.findByRole('button', { name: 'Thử lại' }));
  expect(await screen.findByRole('region', { name: 'Tổng' })).toBeTruthy();
});

test('with reduced motion the meters step instead of gliding', async () => {
  vi.stubGlobal('matchMedia', () => ({ matches: true }));
  try {
    setBackend({ running: true });
    const { container } = render(<App />);
    await screen.findByRole('region', { name: 'Nhạc' });
    const bar = container.querySelector<HTMLElement>('[data-meter="music"]')!;
    const shown: string[] = [];
    const until = performance.now() + 700;
    while (performance.now() < until) {
      emitMeters({ music: Math.random() * 0.5 + 0.5 });
      await new Promise((r) => setTimeout(r, 15));
      const level = bar.style.getPropertyValue('--level');
      if (level !== shown.at(-1)) shown.push(level);
    }
    expect(shown.length).toBeGreaterThan(1);
    expect(shown.length).toBeLessThanOrEqual(4);
  } finally {
    vi.unstubAllGlobals();
  }
});

describe('hearing the room', () => {
  const room = (patch: Partial<AppState['ambient']> = {}) => ({ ...makeState().ambient, ...patch });
  async function listen(patch: Partial<AppState> = {}) {
    setBackend({ mode: 'listen', running: true, ...patch });
    render(<App />);
    return within(await screen.findByRole('region', { name: 'Xuyên âm' }));
  }
  const toggle = () => screen.getByRole<HTMLButtonElement>('switch', { name: 'Nghe xung quanh' });

  test('it takes the place of the voice, only while listening', async () => {
    await listen();
    expect(screen.queryByRole('region', { name: 'Giọng' })).toBeNull();
    change({ mode: 'sing' });
    expect(screen.queryByRole('region', { name: 'Xuyên âm' })).toBeNull();
  });

  test('the first time it asks for headphones', async () => {
    await listen({ ambient: room({ known: false }) });
    fireEvent.click(toggle());
    expect(screen.getByRole('alertdialog').textContent).toContain('tai nghe');
    expect(fakeApi.setAmbient).not.toHaveBeenCalled();
    fireEvent.click(button('Để sau'));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    fireEvent.click(toggle());
    fireEvent.click(button('Đang đeo tai nghe, bật'));
    await waitFor(() => expect(fakeApi.setAmbient).toHaveBeenCalledWith(true));
  });

  test('later it goes on and off at once, but not without sound', async () => {
    await listen({ ambient: room({ on: true }) });
    fireEvent.click(toggle());
    await waitFor(() => expect(fakeApi.setAmbient).toHaveBeenCalledWith(false));
    change({ mode: 'listen', running: false });
    expect(toggle().disabled).toBe(true);
  });

  test('microphones are chosen, and each chosen one has a level', async () => {
    const panel = await listen();
    fireEvent.click(panel.getByRole('checkbox', { name: /Điện thoại/ }));
    await waitFor(() => expect(fakeApi.chooseAmbient).toHaveBeenCalledWith('phone', true));
    expect(panel.getAllByRole('slider')).toHaveLength(1);
    const level = slider('Mức nghe: Microphone (fifine Microphone)');
    for (const value of ['70', '80']) fireEvent.change(level, { target: { value } });
    expect(level.value).toBe('80');
    await waitFor(() => expect(fakeApi.setAmbientLevel).toHaveBeenLastCalledWith('fifine', 80));
    expect(fakeApi.setParam).not.toHaveBeenCalled();
  });

  test('says what is missing', async () => {
    const sources = room().sources.map((s) => ({ ...s, chosen: true, status: 'waiting' as const }));
    const panel = await listen({ ambient: room({ on: true, hotkey: false, sources }) });
    expect(panel.getAllByText(/bật micro trong DeckStudio/)).toHaveLength(2);
    expect(panel.getByText(/đang bị một app khác dùng/)).toBeTruthy();
  });
});
