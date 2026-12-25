import type { CSSProperties, ReactNode } from 'react';
import type { ParamKey } from '@/lib/types';
import { useSession } from '@/stores/session';
import { Switch } from './controls';
import { Fader, OutputVolume } from './Fader';
import { Meter } from './Meter';

interface PanelProps {
  title: string;
  channel: 'voice' | 'music' | 'master';
  /** Left out for the volume of the output itself. */
  gain?: ParamKey;
  gainLabel: string;
  aside?: ReactNode;
  /** Nothing in here has an effect right now. */
  dimmed?: boolean;
  className?: string;
  children: ReactNode;
}

/** One channel of the desk: a tape-coloured name, the level and volume strip, then its controls. */
export function Panel(props: PanelProps) {
  const { title, channel, gain, gainLabel, aside, dimmed, className = '', children } = props;
  return (
    <section
      aria-label={title}
      style={{ '--tint': `var(--color-${channel})` } as CSSProperties}
      className={`flex min-h-0 flex-col rounded-lg border border-line bg-panel ${className}`}
    >
      <header className="flex h-11 shrink-0 items-center gap-3 px-3">
        <h2 className="rounded-sm bg-(--tint) px-2.5 py-0.5 font-desk text-base font-semibold text-desk">
          {title}
        </h2>
        {aside}
      </header>
      <div className={`flex min-h-0 flex-1 gap-4 px-3 pb-3 ${dimmed ? 'opacity-45' : ''}`}>
        <div className="flex shrink-0 gap-1.5 rounded-md bg-groove/50 px-2 py-2">
          {gain ? (
            <Fader param={gain} label={gainLabel} caption="Âm lượng" vertical />
          ) : (
            <OutputVolume label={gainLabel} caption="Âm lượng" />
          )}
          <Meter channel={channel} className="w-2.5" />
        </div>
        <div className="min-w-0 flex-1">{children}</div>
      </div>
    </section>
  );
}

interface GroupProps {
  title: string;
  hint?: string;
  /** Adds an on/off switch; the controls are dimmed while it is off. */
  toggle?: ParamKey;
  className?: string;
  children?: ReactNode;
}

export function Group({ title, hint, toggle, className = '', children }: GroupProps) {
  const on = useSession((s) => (toggle ? s.app!.params[toggle] >= 0.5 : true));
  const setParam = useSession((s) => s.setParam);
  return (
    <div className={`flex min-h-0 flex-col ${className}`}>
      <div className="flex min-h-6 items-center gap-2">
        {toggle && (
          <Switch label={title} on={on} onChange={(next) => setParam(toggle, next ? 1 : 0)} />
        )}
        <h3 className="shrink-0 font-semibold">{title}</h3>
        {hint && <p className="text-xs text-muted">{hint}</p>}
      </div>
      {children && <div className={`min-h-0 flex-1 ${on ? '' : 'opacity-45'}`}>{children}</div>}
    </div>
  );
}

/** Low, middle and high as three short upright faders. */
export function Tone(props: { of: string; low: ParamKey; mid: ParamKey; high: ParamKey }) {
  const { of, low, mid, high } = props;
  return (
    <div className="grid h-full grid-cols-3 pt-1">
      <Fader param={low} label={`${of}: trầm`} caption="Trầm" vertical />
      <Fader param={mid} label={`${of}: trung`} caption="Trung" vertical />
      <Fader param={high} label={`${of}: cao`} caption="Cao" vertical />
    </div>
  );
}
