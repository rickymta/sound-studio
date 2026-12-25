import type { CSSProperties } from 'react';
import { dialText, initialValue, PARAMS, position } from '@/lib/params';
import type { ParamKey } from '@/lib/types';
import { useSession } from '@/stores/session';

interface FaderProps {
  param: ParamKey;
  /** Full name for screen readers, such as "Echo: độ lớn". */
  label: string;
  /** Short name printed next to the fader. */
  caption: string;
  vertical?: boolean;
}

export function Fader({ param, label, caption, vertical = false }: FaderProps) {
  const value = useSession((s) => s.app!.params[param]);
  const setParam = useSession((s) => s.setParam);
  const initial = useSession((s) => initialValue(param, s.app!.mode));
  const { min, max, step, unit } = PARAMS[param];
  const at = position(param, value);
  const origin = unit === 'signed' ? position(param, 0) : 0;
  const text = dialText(param, value);

  const input = (
    <input
      type="range"
      aria-label={label}
      aria-valuetext={text}
      title="Nhấp đúp để về mức ban đầu"
      min={min}
      max={max}
      step={step}
      value={value}
      onChange={(e) => setParam(param, e.target.valueAsNumber)}
      onDoubleClick={() => setParam(param, initial)}
      className={`fader ${vertical ? 'fader-vertical' : ''}`}
      style={{ '--from': Math.min(at, origin), '--to': Math.max(at, origin) } as CSSProperties}
    />
  );
  const number = <span className="font-desk whitespace-nowrap tabular-nums">{text}</span>;

  return vertical ? (
    <div className="flex h-full flex-col items-center gap-1">
      <span className="text-xs whitespace-nowrap text-muted">{caption}</span>
      <div className="relative min-h-14 w-[30px] flex-1">{input}</div>
      {number}
    </div>
  ) : (
    <div>
      <div className="flex justify-between text-[13px] leading-5">
        <span className="text-muted">{caption}</span>
        {number}
      </div>
      {input}
    </div>
  );
}
