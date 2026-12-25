import type { ParamKey, Params } from './types';

interface Options {
  send(key: ParamKey, value: number): Promise<number>;
  /** The back end stored `value` and nothing newer is waiting for this control. */
  onStored(key: ParamKey, value: number): void;
  onError(error: unknown): void;
}

/**
 * Sends control moves at most once per frame, one at a time per control, so that a slow answer can
 * never let an older value land after a newer one. The last value is always sent.
 */
export function createParamSender({ send, onStored, onError }: Options) {
  const waiting = new Map<ParamKey, number>();
  const inFlight = new Map<ParamKey, { value: number; done: Promise<void> }>();
  let frame = 0;

  const schedule = () => {
    frame ||= requestAnimationFrame(pump);
  };

  async function deliver(key: ParamKey, value: number) {
    try {
      const stored = await send(key, value);
      if (!waiting.has(key)) onStored(key, stored);
    } catch (error) {
      onError(error);
    } finally {
      inFlight.delete(key);
      if (waiting.has(key)) schedule();
    }
  }

  function pump() {
    cancelAnimationFrame(frame);
    frame = 0;
    for (const [key, value] of [...waiting]) {
      if (inFlight.has(key)) continue;
      waiting.delete(key);
      inFlight.set(key, { value, done: Promise.resolve() });
      inFlight.set(key, { value, done: deliver(key, value) });
    }
  }

  return {
    push(key: ParamKey, value: number) {
      waiting.set(key, value);
      schedule();
    },
    /** Values the back end has not confirmed yet. */
    unsettled(): Partial<Params> {
      const values: Partial<Params> = {};
      for (const [key, { value }] of inFlight) values[key] = value;
      for (const [key, value] of waiting) values[key] = value;
      return values;
    },
    /** Sends what is waiting without the frame delay and resolves once everything is stored. */
    async flush() {
      while (waiting.size || inFlight.size) {
        pump();
        await Promise.all([...inFlight.values()].map((f) => f.done));
      }
    },
  };
}
