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

export function Fader({ param, ...names }: FaderProps) {
  const value = useSession((s) => s.app!.params[param]);
  const setParam = useSession((s) => s.setParam);
  const initial = useSession((s) => initialValue(param, s.app!.mode));
  const { min, max, step, unit } = PARAMS[param];
  const at = position(param, value);
  const origin = unit === 'signed' ? position(param, 0) : 0;
  return (
    <Slider
      {...names}
      {...{ min, max, step, value, at, origin }}
      text={dialText(param, value)}
      title="Nhấp đúp để về mức ban đầu"
      onMove={(next) => setParam(param, next)}
      onReset={() => setParam(param, initial)}
    />
  );
}

/** The volume of the output, on the same scale as in Windows. */
export function OutputVolume({ label, caption }: { label: string; caption: string }) {
  const volume = useSession((s) => s.app!.outputVolume);
  const setOutputVolume = useSession((s) => s.setOutputVolume);
  const at = volume ?? 0;
  return (
    <Slider
      {...{ label, caption, at }}
      vertical
      min={0}
      max={100}
      step={1}
      value={Math.round(at * 100)}
      origin={0}
      text={volume === null ? '–' : String(Math.round(at * 100))}
      title="Cùng một mức với âm lượng của loa này trong Windows"
      disabled={volume === null}
      onMove={(next) => setOutputVolume(next / 100)}
    />
  );
}

interface SliderProps extends Omit<FaderProps, 'param'> {
  min: number;
  max: number;
  step: number;
  value: number;
  /** Places on the track, 0..1: where the cap is and where the coloured part starts. */
  at: number;
  origin: number;
  text: string;
  title: string;
  disabled?: boolean;
  onMove(value: number): void;
  onReset?(): void;
}

function Slider(props: SliderProps) {
  const { label, caption, vertical = false, min, max, step, value, at, origin, text } = props;

  const input = (
    <input
      type="range"
      aria-label={label}
      aria-valuetext={text}
      title={props.title}
      disabled={props.disabled}
      min={min}
      max={max}
      step={step}
      value={value}
      onChange={(e) => props.onMove(e.target.valueAsNumber)}
      onDoubleClick={props.onReset}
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
