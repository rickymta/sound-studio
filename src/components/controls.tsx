import { useId, useState, type ComponentProps, type ReactNode } from 'react';

type ButtonProps = ComponentProps<'button'> & { tone?: 'plain' | 'quiet' };

export function Button({ tone = 'plain', className = '', ...props }: ButtonProps) {
  const look =
    tone === 'plain'
      ? 'border-line bg-raised px-3 enabled:hover:bg-raised-hover'
      : 'border-transparent px-2 text-muted enabled:hover:bg-raised enabled:hover:text-ink';
  return (
    <button
      type="button"
      className={`inline-flex h-8 shrink-0 items-center justify-center gap-1.5 rounded-md border whitespace-nowrap disabled:opacity-45 ${look} ${className}`}
      {...props}
    />
  );
}

export function Switch(props: {
  label: string;
  on: boolean;
  onChange(on: boolean): void;
  disabled?: boolean;
}) {
  const { label, on, onChange, disabled } = props;
  return (
    <button
      type="button"
      role="switch"
      aria-checked={on}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!on)}
      className={`relative disabled:opacity-45 h-5 w-9 shrink-0 rounded-full border ${on ? 'border-(--tint) bg-(--tint)' : 'border-line bg-groove hover:border-muted'}`}
    >
      <span
        className={`absolute top-0.5 size-3.5 rounded-full ${on ? 'right-0.5 bg-desk' : 'left-0.5 bg-muted'}`}
      />
    </button>
  );
}

interface SelectProps {
  label: string;
  /** For screen readers, where the short label alone could mean something else. */
  fullLabel?: string;
  value: string | null;
  /** Shown while nothing valid is chosen. */
  placeholder: string;
  onChoose(value: string): Promise<unknown>;
  children: ReactNode;
  className?: string;
}

/** Keeps showing the new choice while the back end is still switching to it. */
export function Select(props: SelectProps) {
  const { label, fullLabel, value, placeholder, onChoose, children, className = '' } = props;
  const id = useId();
  const [pending, setPending] = useState<string | null>(null);

  async function choose(next: string) {
    setPending(next);
    await onChoose(next);
    setPending((p) => (p === next ? null : p));
  }

  return (
    <div className={`flex min-w-0 items-center gap-2 ${className}`}>
      <label htmlFor={id} className="shrink-0 text-muted">
        {label}
      </label>
      <select
        id={id}
        aria-label={fullLabel}
        value={pending ?? value ?? ''}
        aria-busy={pending !== null}
        onChange={(e) => void choose(e.target.value)}
        className="h-8 w-full min-w-0 truncate rounded-md border border-line bg-raised px-2 hover:bg-raised-hover"
      >
        <option value="" disabled>
          {placeholder}
        </option>
        {children}
      </select>
    </div>
  );
}
