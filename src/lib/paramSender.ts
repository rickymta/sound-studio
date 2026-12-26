import type { ParamKey } from './types';

/** The volume of the output is kept by Windows, but it moves like the other controls, and so do
 * the levels of the microphones for the room, each with the id of its device. */
export type ControlKey = ParamKey | 'outputVolume' | `ambient:${string}`;

interface Options {
  send(key: ControlKey, value: number): Promise<number>;
  /** The back end stored `value` and nothing newer is waiting for this control. */
  onStored(key: ControlKey, value: number): void;
  onError(error: unknown): void;
}

/**
 * Sends control moves at most once per frame, one at a time per control, so that a slow answer can
 * never let an older value land after a newer one. The last value is always sent.
 */
export function createParamSender({ send, onStored, onError }: Options) {
  const waiting = new Map<ControlKey, number>();
  const inFlight = new Map<ControlKey, { value: number; done: Promise<void> }>();
  let frame = 0;

  const schedule = () => {
    frame ||= requestAnimationFrame(pump);
  };

  async function deliver(key: ControlKey, value: number) {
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
    push(key: ControlKey, value: number) {
      waiting.set(key, value);
      schedule();
    },
    /** Values the back end has not confirmed yet. */
    unsettled(): Partial<Record<ControlKey, number>> {
      const values: Partial<Record<ControlKey, number>> = {};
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
