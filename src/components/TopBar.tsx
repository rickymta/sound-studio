import { Power } from 'lucide-react';
import type { AppState, Device, Mode } from '@/lib/types';
import { useSession } from '@/stores/session';
import { Button, Select } from './controls';
import { Help } from './Help';
import { Recorder } from './Recorder';

const isMic = (d: Device) => d.direction === 'capture' && d.kind !== 'cableOutput';
const isOutput = (d: Device) =>
  d.direction === 'render' && (d.kind === 'normal' || d.kind === 'bluetooth');

/** The chosen device, only if it is plugged in and allowed. */
const chosen = (devices: Device[], id: string | null) =>
  devices.find((d) => d.id === id)?.id ?? null;

export function TopBar() {
  const app = useSession((s) => s.app!);
  const run = useSession((s) => s.run);
  const mics = app.devices.filter(isMic);
  const outputs = app.devices.filter(isOutput);
  const micId = chosen(mics, app.micId);
  const outputId = chosen(outputs, app.outputId);

  return (
    <header className="flex shrink-0 items-start gap-5">
      <PowerButton
        app={app}
        ready={outputId !== null && (app.mode === 'listen' || micId !== null)}
      />
      <ModeChoice mode={app.mode} />
      <div className="grid max-w-xl min-w-0 flex-1 gap-2">
        <Select
          label="Micro"
          value={micId}
          placeholder="Chọn micro…"
          onChoose={(id) => run((api) => api.selectMic(id))}
          className="[&>label]:w-10"
        >
          {mics.map((d) => (
            <option key={d.id} value={d.id}>
              {d.name}
            </option>
          ))}
        </Select>
        <div className="flex min-w-0 gap-2">
          <Select
            label="Loa"
            value={outputId}
            placeholder="Chọn loa…"
            onChoose={(id) => run((api) => api.selectOutput(id), { settle: true })}
            className="flex-1 [&>label]:w-10"
          >
            {outputs.map((d) => (
              <option key={d.id} value={d.id}>
                {d.kind === 'bluetooth' ? `${d.name} (trễ cao)` : d.name}
              </option>
            ))}
          </Select>
          <Button
            title="Phát một tiếng ngắn ra loa đã chọn"
            disabled={outputId === null || app.running}
            onClick={() => void run((api) => api.testOutput(outputId!))}
          >
            Thử loa
          </Button>
        </div>
      </div>
      <Recorder />
      <div className="ml-auto">
        <Help />
      </div>
    </header>
  );
}

const MODES: [Mode, string, string][] = [
  ['listen', 'Nghe nhạc', 'Làm đẹp tiếng của máy; micro chỉ mở khi bật Xuyên âm'],
  ['sing', 'Hát', 'Thêm giọng từ micro'],
];

function ModeChoice({ mode }: { mode: Mode }) {
  const run = useSession((s) => s.run);
  return (
    <div role="radiogroup" aria-label="Chế độ" className="grid shrink-0 gap-2">
      {MODES.map(([id, name, title]) => (
        <button
          key={id}
          type="button"
          role="radio"
          aria-checked={mode === id}
          title={title}
          onClick={() => void run((api) => api.setMode(id), { settle: true })}
          className={`h-8 rounded-md border px-3 font-semibold ${
            mode === id
              ? 'border-lit text-lit'
              : 'border-line bg-raised text-muted hover:bg-raised-hover hover:text-ink'
          }`}
        >
          {name}
        </button>
      ))}
    </div>
  );
}

function PowerButton({ app, ready }: { app: AppState; ready: boolean }) {
  const { running, cableInstalled, latencyMs } = app;
  const listening = app.mode === 'listen';
  const busy = useSession((s) => s.busy);
  const { start, stop, run } = useSession.getState();

  const installCable = (
    <>
      Cần{' '}
      <button
        type="button"
        className="text-ink underline"
        onClick={() => void run((api) => api.installCable())}
      >
        cài VB-CABLE
      </button>{' '}
      trước
    </>
  );
  const status = busy
    ? busy === 'start'
      ? 'Đang bật…'
      : 'Đang tắt…'
    : running
      ? latencyMs === null
        ? listening
          ? 'Đang nghe nhạc'
          : 'Đang bật'
        : `Trễ ước tính ${Math.round(latencyMs)} ms`
      : !cableInstalled
        ? app.notices.includes('cableInstalling')
          ? 'Đang cài VB-CABLE…'
          : app.notices.includes('cableOff')
            ? 'VB-CABLE đang bị tắt'
            : installCable
        : !ready
          ? listening
            ? 'Hãy chọn loa'
            : 'Hãy chọn micro và loa'
          : `Đang tắt, bấm để ${listening ? 'nghe' : 'hát'}`;

  return (
    <div className="flex w-48 shrink-0 flex-col gap-1">
      <button
        type="button"
        disabled={!running && !(ready && cableInstalled)}
        aria-disabled={busy !== null}
        aria-describedby="power-status"
        onClick={() => void (running ? stop() : start())}
        className={`flex h-13 items-center justify-center gap-2.5 rounded-lg border-2 font-desk text-xl font-semibold disabled:border-line disabled:text-muted ${
          running
            ? 'border-lit bg-lit text-lit-ink shadow-[0_0_22px_-4px_var(--color-lit)] hover:bg-[#b3ecc1]'
            : 'border-muted bg-raised enabled:hover:bg-raised-hover'
        }`}
      >
        <Power size={22} strokeWidth={2.5} aria-hidden />
        {running ? 'Tắt tiếng' : 'Bật tiếng'}
      </button>
      <p id="power-status" role="status" className="text-center text-xs text-muted">
        {status}
      </p>
    </div>
  );
}
