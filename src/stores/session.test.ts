import { emitState, fakeApi, setBackend } from '@/test/fakeApi';
import { useSession } from './session';

vi.mock('@/lib/api', async () => ({ api: (await import('@/test/fakeApi')).fakeApi }));

let close: () => void;
beforeEach(async () => {
  vi.useFakeTimers();
  vi.clearAllMocks();
  setBackend({});
  useSession.setState(useSession.getInitialState(), true);
  close = useSession.getState().connect();
  await vi.advanceTimersByTimeAsync(0);
});
afterEach(() => {
  close();
  vi.useRealTimers();
});

const store = () => useSession.getState();
const frame = () => vi.advanceTimersByTimeAsync(17);

test('an event that arrives while a control is moving does not pull it back', async () => {
  store().setParam('voiceGain', 6);
  emitState({ running: true });
  expect(store().app?.running).toBe(true);
  expect(store().app?.params.voiceGain).toBe(6);
  await frame();
  expect(fakeApi.setParam).toHaveBeenCalledExactlyOnceWith('voiceGain', 6);
});

test('a state read that is older than an event is ignored', async () => {
  let answer!: (s: ReturnType<typeof setBackend>) => void;
  const old = setBackend({ running: false });
  fakeApi.getState.mockReturnValueOnce(new Promise((r) => (answer = r)));
  const reading = store().refresh();
  emitState({ running: true });
  answer(old);
  await reading;
  expect(store().app?.running).toBe(true);
});

test('a preset is applied only after a pending move has been stored', async () => {
  store().setParam('echoMix', 0.7);
  await store().run((api) => api.applyPreset('karaoke'), { settle: true });
  const order = (f: { mock: { invocationCallOrder: number[] } }) => f.mock.invocationCallOrder[0]!;
  expect(order(fakeApi.setParam)).toBeLessThan(order(fakeApi.applyPreset));
});

test('turning sound off never waits for a control', async () => {
  fakeApi.setParam.mockReturnValueOnce(new Promise(() => {}));
  store().setParam('echoMix', 0.7);
  await frame();
  void store().stop();
  await vi.advanceTimersByTimeAsync(0);
  expect(fakeApi.stop).toHaveBeenCalled();
});

test('a failed command shows its sentence and reads the state again', async () => {
  fakeApi.start.mockRejectedValueOnce('Micro đang được app khác dùng.');
  fakeApi.getState.mockClear();
  await store().start();
  expect(store().error).toBe('Micro đang được app khác dùng.');
  expect(store().busy).toBeNull();
  expect(fakeApi.getState).toHaveBeenCalled();
});

test('an unknown failure still gives a Vietnamese sentence', async () => {
  fakeApi.start.mockRejectedValueOnce(new Error('ipc'));
  await store().start();
  expect(store().error).toBe('Có lỗi, chưa làm được việc vừa rồi. Hãy thử lại.');
});

test('a second press while starting does nothing', async () => {
  let finish!: () => void;
  fakeApi.start.mockReturnValueOnce(new Promise((r) => (finish = r)));
  void store().start();
  void store().start();
  expect(store().busy).toBe('start');
  finish();
  await vi.advanceTimersByTimeAsync(0);
  expect(fakeApi.start).toHaveBeenCalledOnce();
  expect(store().busy).toBeNull();
});

test('a hidden notice comes back when it happens again', () => {
  emitState({ notices: ['howlDucked'] });
  store().hideNotice('howlDucked');
  emitState({ notices: ['howlDucked'] });
  expect(store().hidden).toEqual(['howlDucked']);
  emitState({ notices: [] });
  emitState({ notices: ['howlDucked'] });
  expect(store().hidden).toEqual([]);
});

test('a failure to read the first state is reported', async () => {
  close();
  useSession.setState(useSession.getInitialState(), true);
  fakeApi.getState.mockRejectedValueOnce(new Error('no'));
  close = store().connect();
  await vi.advanceTimersByTimeAsync(0);
  expect(store().failed).toBe(true);
});
