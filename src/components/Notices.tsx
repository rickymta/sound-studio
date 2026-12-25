import { CircleAlert, Info, TriangleAlert, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { bySeriousness, NOTICES } from '@/lib/notices';
import { useSession } from '@/stores/session';
import { Button } from './controls';

const ICONS = { danger: CircleAlert, warn: TriangleAlert, info: Info };
const COLORS = { danger: 'text-danger', warn: 'text-warn', info: 'text-muted' };
/** Milliseconds on screen: longer when there is more to do about it. */
const STAY = { danger: 15_000, warn: 10_000, info: 7_000 };

/** Stacked in a corner above the page, so that nothing below moves when they come and go. */
export function Notices() {
  const active = useSession((s) => s.app!.notices);
  const hidden = useSession((s) => s.hidden);
  const error = useSession((s) => s.error);
  const { hideNotice, clearError, run } = useSession.getState();
  const notices = bySeriousness(active).filter((n) => !hidden.includes(n));

  return (
    <div
      aria-live="polite"
      className="pointer-events-none fixed right-6 bottom-4 z-10 flex max-h-[calc(100%-2rem)] w-88 flex-col"
    >
      {(error || notices.length > 0) && (
        <ul aria-label="Thông báo" className="flex min-h-0 flex-col gap-2 overflow-y-auto">
          {error && <Toast key={error} tone="danger" text={error} hide={clearError} />}
          {notices.map((notice) => {
            const { tone, text, action } = NOTICES[notice];
            return (
              <Toast
                key={notice}
                tone={tone}
                text={text}
                action={action && { label: action.label, press: () => void run(action.run) }}
                hide={() => hideNotice(notice)}
              />
            );
          })}
        </ul>
      )}
    </div>
  );
}

interface ToastProps {
  tone: keyof typeof ICONS;
  text: string;
  action?: { label: string; press(): void };
  hide(): void;
}

function Toast({ tone, text, action, hide }: ToastProps) {
  const Icon = ICONS[tone];
  const [held, setHeld] = useState(false);
  const seen = useWindowSeen();
  const latestHide = useRef(hide);
  useEffect(() => {
    latestHide.current = hide;
  });
  // Nobody can read it while the window is in the tray, so the time starts when it is seen.
  useEffect(() => {
    if (held || !seen) return;
    const timer = setTimeout(() => latestHide.current(), STAY[tone]);
    return () => clearTimeout(timer);
  }, [held, seen, tone]);

  return (
    <li
      onPointerEnter={() => setHeld(true)}
      onPointerLeave={() => setHeld(false)}
      className="pointer-events-auto flex shrink-0 items-start gap-2.5 rounded-lg border border-line bg-raised py-2 pr-1.5 pl-3"
    >
      <Icon size={17} aria-hidden className={`mt-1.5 shrink-0 ${COLORS[tone]}`} />
      <div className="min-w-0 flex-1 py-1">
        <p className="leading-snug">{text}</p>
        {action && (
          <Button className="mt-2" onClick={action.press}>
            {action.label}
          </Button>
        )}
      </div>
      <Button tone="quiet" aria-label="Ẩn thông báo" title="Ẩn" onClick={hide}>
        <X size={16} />
      </Button>
    </li>
  );
}

function useWindowSeen(): boolean {
  const [seen, setSeen] = useState(!document.hidden);
  useEffect(() => {
    const look = () => setSeen(!document.hidden);
    document.addEventListener('visibilitychange', look);
    return () => document.removeEventListener('visibilitychange', look);
  }, []);
  return seen;
}
