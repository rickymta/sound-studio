import { createParamSender } from './paramSender';
import type { ParamKey } from './types';

/** A back end whose answers the test releases one by one. */
function setup() {
  const sent: [ParamKey, number][] = [];
  const release: ((stored?: number) => void)[] = [];
  const onStored = vi.fn();
  const onError = vi.fn();
  const sender = createParamSender({
    send: (key, value) => {
      sent.push([key, value]);
      return new Promise((resolve) => release.push((stored = value) => resolve(stored)));
    },
    onStored,
    onError,
  });
  return { sent, release, sender, onStored, onError };
}

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

const frame = () => vi.advanceTimersByTimeAsync(17);

test('many moves in one frame send only the last value', async () => {
  const { sent, sender } = setup();
  sender.push('echoMix', 0.1);
  sender.push('echoMix', 0.2);
  sender.push('echoMix', 0.3);
  expect(sent).toEqual([]);
  await frame();
  expect(sent).toEqual([['echoMix', 0.3]]);
});

test('a slow answer never lets an older value arrive last', async () => {
  const { sent, sender, release } = setup();
  sender.push('echoMix', 0.1);
  await frame();
  sender.push('echoMix', 0.2);
  await frame();
  sender.push('echoMix', 0.9);
  await frame();
  expect(sent).toEqual([['echoMix', 0.1]]);
  release[0]!();
  await frame();
  expect(sent).toEqual([
    ['echoMix', 0.1],
    ['echoMix', 0.9],
  ]);
});

test('different controls do not wait for each other', async () => {
  const { sent, sender } = setup();
  sender.push('echoMix', 0.1);
  sender.push('voiceGain', 3);
  await frame();
  expect(sent).toHaveLength(2);
});

test('unsettled lists values the back end has not confirmed', async () => {
  const { sender, release } = setup();
  sender.push('echoMix', 0.1);
  expect(sender.unsettled()).toEqual({ echoMix: 0.1 });
  await frame();
  expect(sender.unsettled()).toEqual({ echoMix: 0.1 });
  release[0]!();
  await frame();
  expect(sender.unsettled()).toEqual({});
});

test('the stored value is reported only when nothing newer is waiting', async () => {
  const { sender, release, onStored } = setup();
  sender.push('echoMix', 0.1);
  await frame();
  sender.push('echoMix', 0.2);
  release[0]!();
  await frame();
  expect(onStored).not.toHaveBeenCalled();
  release[1]!(0.25);
  await frame();
  expect(onStored).toHaveBeenCalledExactlyOnceWith('echoMix', 0.25);
});

test('flush sends at once and waits for the answer', async () => {
  const { sent, sender, release } = setup();
  sender.push('echoMix', 0.4);
  let done = false;
  void sender.flush().then(() => (done = true));
  expect(sent).toEqual([['echoMix', 0.4]]);
  await vi.advanceTimersByTimeAsync(0);
  expect(done).toBe(false);
  release[0]!();
  await vi.advanceTimersByTimeAsync(0);
  expect(done).toBe(true);
});

test('a failed send is reported and does not block the next one', async () => {
  const onError = vi.fn();
  const send = vi.fn().mockRejectedValueOnce('hỏng').mockResolvedValue(0.2);
  const sender = createParamSender({ send, onStored: vi.fn(), onError });
  sender.push('echoMix', 0.1);
  await frame();
  expect(onError).toHaveBeenCalledWith('hỏng');
  sender.push('echoMix', 0.2);
  await frame();
  expect(send).toHaveBeenCalledTimes(2);
});
