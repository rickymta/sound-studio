import { create } from 'zustand';
import { api } from '@/lib/api';
import { clampParam } from '@/lib/params';
import { createParamSender, type ControlKey } from '@/lib/paramSender';
import type { Api, AppState, Notice, ParamKey } from '@/lib/types';

interface RunOptions {
  settle?: boolean;
  quiet?: boolean;
}

interface Session {
  /** Null until the first state has been read. */
  app: AppState | null;
  /** The first state could not be read. */
  failed: boolean;
  /** Sentence of the last command that failed. */
  error: string | null;
  busy: 'start' | 'stop' | null;
  /** Notices put away by the user; each returns when it happens again. */
  hidden: Notice[];
  connect(): () => void;
  refresh(): Promise<void>;
  /**
   * Runs a command, then reads the state again. Resolves to the sentence to show if it failed.
   * `settle` first waits for control moves to be stored, for commands that read or replace them.
   * `quiet` leaves showing the failure to the caller.
   */
  run(command: (api: Api) => Promise<unknown>, options?: RunOptions): Promise<string | null>;
  start(): Promise<void>;
  stop(): Promise<void>;
  setParam(key: ParamKey, value: number): void;
  setOutputVolume(value: number): void;
  setAmbientLevel(id: string, value: number): void;
  hideNotice(notice: Notice): void;
  clearError(): void;
}

/** Commands fail with a Vietnamese sentence; anything else is a fault of the app itself. */
export function sentence(error: unknown): string {
  return typeof error === 'string' && error
    ? error
    : 'Có lỗi, chưa làm được việc vừa rồi. Hãy thử lại.';
}

const AMBIENT = 'ambient:';

export const useSession = create<Session>()((set, get) => {
  /** Counts states received, to recognise a read that is older than an event. */
  let received = 0;

  /** The state with some controls where the user has put them. */
  function moved(app: AppState, values: Partial<Record<ControlKey, number>>): AppState {
    const { outputVolume = app.outputVolume, ...others } = values;
    const params = { ...app.params };
    let { ambient } = app;
    for (const [key, value] of Object.entries(others) as [ControlKey, number][]) {
      if (!key.startsWith(AMBIENT)) {
        params[key as ParamKey] = value;
        continue;
      }
      const id = key.slice(AMBIENT.length);
      const sources = ambient.sources.map((s) => (s.id === id ? { ...s, level: value } : s));
      ambient = { ...ambient, sources };
    }
    return { ...app, outputVolume, params, ambient };
  }
  const store = (key: ControlKey, value: number) =>
    set(({ app }) => ({ app: app && moved(app, { [key]: value }) }));

  const sender = createParamSender({
    send: (key, value) => {
      if (key === 'outputVolume') return api.setOutputVolume(value);
      return key.startsWith(AMBIENT)
        ? api.setAmbientLevel(key.slice(AMBIENT.length), value)
        : api.setParam(key as ParamKey, value);
    },
    onStored: store,
    onError: (error) => {
      set({ error: sentence(error) });
      void get().refresh();
    },
  });

  function receive(app: AppState) {
    received += 1;
    set(({ hidden }) => ({
      app: moved(app, sender.unsettled()),
      failed: false,
      hidden: hidden.filter((n) => app.notices.includes(n)),
    }));
  }

  async function power(action: 'start' | 'stop') {
    if (get().busy) return;
    set({ busy: action });
    await get().run((a) => a[action]());
    set({ busy: null });
  }

  return {
    app: null,
    failed: false,
    error: null,
    busy: null,
    hidden: [],

    connect() {
      const off = api.onState(receive);
      void get().refresh();
      return off;
    },
    async refresh() {
      const before = received;
      try {
        const app = await api.getState();
        if (received === before) receive(app);
      } catch {
        if (!get().app) set({ failed: true });
      }
    },
    async run(command, { settle = false, quiet = false } = {}) {
      set({ error: null });
      let failure: string | null = null;
      try {
        if (settle) await sender.flush();
        await command(api);
      } catch (error) {
        failure = sentence(error);
        if (!quiet) set({ error: failure });
      }
      await get().refresh();
      return failure;
    },
    start: () => power('start'),
    stop: () => power('stop'),
    setParam(key, value) {
      const limited = clampParam(key, value);
      store(key, limited);
      sender.push(key, limited);
    },
    setOutputVolume(value) {
      store('outputVolume', value);
      sender.push('outputVolume', value);
    },
    setAmbientLevel(id, value) {
      store(`ambient:${id}`, value);
      sender.push(`ambient:${id}`, value);
    },
    hideNotice: (notice) => set(({ hidden }) => ({ hidden: [...hidden, notice] })),
    clearError: () => set({ error: null }),
  };
});
