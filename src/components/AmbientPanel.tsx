import { useState } from 'react';
import type { AmbientSource, AmbientStatus } from '@/lib/types';
import { useSession } from '@/stores/session';
import { Button, Switch } from './controls';
import { AmbientLevel } from './Fader';
import { Group, Panel } from './Panel';

const KEYS = 'Ctrl+Alt+X';

/** Hearing the room through microphones, without taking the headphones off. */
export function AmbientPanel({ className }: { className?: string }) {
  const { on, known, hotkey, sources } = useSession((s) => s.app!.ambient);
  const running = useSession((s) => s.app!.running);
  const run = useSession((s) => s.run);
  const [asking, setAsking] = useState(false);

  const turn = (next: boolean) => {
    setAsking(false);
    void run((api) => api.setAmbient(next));
  };
  const press = (next: boolean) => (next && !known ? setAsking(true) : turn(next));

  return (
    <Panel
      title="Xuyên âm"
      channel="ambient"
      className={className}
      aside={
        <div className="flex min-w-0 items-center gap-2.5">
          <Switch label="Nghe xung quanh" on={on} onChange={press} disabled={!running} />
          <span className="truncate text-muted">
            {!running
              ? 'Bật tiếng trước để dùng'
              : on
                ? 'Đang nghe xung quanh'
                : 'Nghe xung quanh mà không tháo tai nghe'}
          </span>
        </div>
      }
    >
      <div className="flex h-full max-w-2xl flex-col gap-4">
        {asking && !on && (
          <div
            role="alertdialog"
            aria-label="Chỉ dùng với tai nghe"
            className="rounded-lg border border-line bg-raised p-3"
          >
            <p>
              Chỉ dùng khi đang đeo tai nghe. Nếu phát ra loa ngoài, micro sẽ thu lại tiếng loa và
              hú rất to.
            </p>
            <div className="mt-2.5 flex gap-2">
              <Button onClick={() => turn(true)}>Đang đeo tai nghe, bật</Button>
              <Button tone="quiet" onClick={() => setAsking(false)}>
                Để sau
              </Button>
            </div>
          </div>
        )}
        <ul aria-label="Micro nghe xung quanh" className="flex flex-col gap-3">
          {sources.map((source) => (
            <Source key={source.id} source={source} />
          ))}
        </ul>
        <Group
          title="Hạ nhạc khi có tiếng"
          toggle="ambientDuckOn"
          hint="nhạc nhỏ lại khi có người nói hay chuông reo"
        />
        <p className="text-xs text-muted">
          {hotkey
            ? `Phím tắt ${KEYS} bật tắt nhanh, kể cả khi app đang ẩn.`
            : `Phím tắt ${KEYS} đang bị một app khác dùng.`}{' '}
          Tiếng xung quanh không vào file thu âm. Đổi loa thì xuyên âm tự tắt.
        </p>
      </div>
    </Panel>
  );
}

const STATUS: Record<AmbientStatus, string | null> = {
  off: null,
  live: 'đang nghe',
  waiting: 'chờ điện thoại: hãy bật micro trong DeckStudio',
  unplugged: 'đang bị rút',
  failed: 'chưa mở được, sẽ thử lại',
};

function Source({ source }: { source: AmbientSource }) {
  const { id, name, chosen, status } = source;
  const run = useSession((s) => s.run);
  return (
    <li>
      <label className="flex min-w-0 items-center gap-2">
        <input
          type="checkbox"
          checked={chosen}
          onChange={(e) => {
            const next = e.target.checked;
            void run((api) => api.chooseAmbient(id, next));
          }}
          className="size-4 shrink-0 accent-(--tint)"
        />
        <span className="truncate font-semibold">{name}</span>
        {STATUS[status] && (
          <span className={`shrink-0 text-xs ${status === 'live' ? 'text-(--tint)' : 'text-warn'}`}>
            {STATUS[status]}
          </span>
        )}
      </label>
      {chosen && (
        <div className="pl-6">
          <AmbientLevel source={source} />
          {id === 'phone' && (
            <p className="mt-1 text-xs text-muted">
              Khi được chọn, điện thoại chỉ nói vào đây. Muốn dùng nó làm micro cho Zoom, hãy bỏ
              chọn.
            </p>
          )}
        </div>
      )}
    </li>
  );
}
