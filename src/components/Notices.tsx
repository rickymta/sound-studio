import { CircleAlert, Info, TriangleAlert, X } from 'lucide-react';
import { useState, type ReactNode } from 'react';
import { bySeriousness, NOTICES } from '@/lib/notices';
import { useSession } from '@/stores/session';
import { Button } from './controls';

const ICONS = { danger: CircleAlert, warn: TriangleAlert, info: Info };
const COLORS = { danger: 'text-danger', warn: 'text-warn', info: 'text-muted' };
const SHOWN = 2;

export function Notices() {
  const active = useSession((s) => s.app!.notices);
  const hidden = useSession((s) => s.hidden);
  const error = useSession((s) => s.error);
  const { hideNotice, clearError, run } = useSession.getState();
  const [expanded, setExpanded] = useState(false);

  const notices = bySeriousness(active).filter((n) => !hidden.includes(n));
  const shown = expanded ? notices : notices.slice(0, SHOWN);
  const extra = notices.length - SHOWN;

  return (
    <div aria-live="polite" className="shrink-0">
      {(error || shown.length > 0) && (
        <ul
          aria-label="Thông báo"
          className="divide-y divide-line rounded-lg border border-line bg-panel"
        >
          {error && <Row tone="danger" text={error} hide={clearError} />}
          {shown.map((notice, i) => {
            const { tone, text, action } = NOTICES[notice];
            return (
              <Row
                key={notice}
                tone={tone}
                text={text}
                action={action && { label: action.label, press: () => void run(action.run) }}
                hide={() => hideNotice(notice)}
                more={
                  extra > 0 &&
                  i === shown.length - 1 && (
                    <Button tone="quiet" onClick={() => setExpanded(!expanded)}>
                      {expanded ? 'Thu gọn' : `Xem thêm ${extra} thông báo`}
                    </Button>
                  )
                }
              />
            );
          })}
        </ul>
      )}
    </div>
  );
}

interface RowProps {
  tone: keyof typeof ICONS;
  text: string;
  action?: { label: string; press(): void };
  hide(): void;
  /** Opens or closes the rest of the list. */
  more?: ReactNode;
}

function Row({ tone, text, action, hide, more }: RowProps) {
  const Icon = ICONS[tone];
  return (
    <li className="flex min-h-10 items-center gap-2.5 py-1 pr-1.5 pl-3">
      <Icon size={17} aria-hidden className={`shrink-0 ${COLORS[tone]}`} />
      <p className="min-w-0 flex-1 leading-snug">{text}</p>
      {more}
      {action && <Button onClick={action.press}>{action.label}</Button>}
      <Button tone="quiet" aria-label="Ẩn thông báo" title="Ẩn" onClick={hide}>
        <X size={16} />
      </Button>
    </li>
  );
}
