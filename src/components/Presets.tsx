import { Pencil, RotateCcw, Trash2 } from 'lucide-react';
import { useState, type FormEvent } from 'react';
import { differsFrom } from '@/lib/params';
import type { Api, PresetKind } from '@/lib/types';
import { useSession } from '@/stores/session';
import { Button, Select } from './controls';

export function Presets({ kind }: { kind: PresetKind }) {
  const all = useSession((s) => s.app!.presets);
  const presets = all.filter((p) => p.kind === kind);
  const isMusic = kind === 'music';
  const presetId = useSession((s) => (isMusic ? s.app!.musicPresetId : s.app!.presetId));
  /** Tells the two lists apart for screen readers; on screen the panel does that. */
  const what = isMusic ? 'mẫu nhạc' : 'mẫu';
  const current = presets.find((p) => p.id === presetId);
  const changed = useSession((s) => !!current && differsFrom(current.params, s.app!.params));
  const run = useSession((s) => s.run);
  const [open, setOpen] = useState<'save' | 'rename' | 'delete' | null>(null);
  const close = () => setOpen(null);

  const apply = (id: string) => run((api) => api.applyPreset(id), { settle: true });
  const own = presets.filter((p) => !p.builtin);
  const option = (p: { id: string; name: string }) => (
    <option key={p.id} value={p.id}>
      {p.name}
    </option>
  );

  if (open === 'save') {
    return (
      <NameForm
        initial=""
        submit={(name) => run((api) => api.savePreset(name, kind), { settle: true, quiet: true })}
        close={close}
      />
    );
  }
  if (open === 'rename' && current) {
    return (
      <NameForm
        initial={current.name}
        submit={(name) => run((api: Api) => api.renamePreset(current.id, name), { quiet: true })}
        close={close}
      />
    );
  }
  if (open === 'delete' && current) {
    return (
      <div className="flex min-h-8 items-center gap-2">
        <p className="min-w-0 flex-1 truncate">Xoá mẫu “{current.name}”?</p>
        <Button
          className="text-danger"
          onClick={() => void run((api) => api.deletePreset(current.id)).then(close)}
        >
          Xoá
        </Button>
        <Button autoFocus onClick={close}>
          Giữ lại
        </Button>
      </div>
    );
  }

  return (
    <div className="flex min-h-8 items-center gap-2">
      <Select
        label="Mẫu"
        fullLabel={isMusic ? 'Mẫu nhạc' : undefined}
        value={current?.id ?? null}
        placeholder="Chưa chọn mẫu"
        onChoose={apply}
        className="w-52 min-w-24 shrink"
      >
        <optgroup label="Có sẵn">{presets.filter((p) => p.builtin).map(option)}</optgroup>
        {own.length > 0 && <optgroup label="Của bạn">{own.map(option)}</optgroup>}
      </Select>
      {current && !current.builtin && (
        <>
          <Button
            tone="quiet"
            aria-label={`Đổi tên ${what}`}
            title="Đổi tên"
            onClick={() => setOpen('rename')}
          >
            <Pencil size={15} />
          </Button>
          <Button
            tone="quiet"
            aria-label={`Xoá ${what}`}
            title="Xoá"
            onClick={() => setOpen('delete')}
          >
            <Trash2 size={15} />
          </Button>
        </>
      )}
      {changed && (
        <>
          <span className="whitespace-nowrap text-(--tint)">(đã chỉnh)</span>
          <Button
            tone="quiet"
            aria-label={`Về ${what} gốc`}
            title="Về mẫu gốc"
            onClick={() => void apply(current!.id)}
          >
            <RotateCcw size={15} />
          </Button>
        </>
      )}
      <Button className="ml-auto" aria-label={`Lưu ${what}`} onClick={() => setOpen('save')}>
        Lưu mẫu
      </Button>
    </div>
  );
}

interface NameFormProps {
  initial: string;
  /** Resolves to the reason when the name is refused. */
  submit(name: string): Promise<string | null>;
  close(): void;
}

function NameForm({ initial, submit, close }: NameFormProps) {
  const [name, setName] = useState(initial);
  const [problem, setProblem] = useState<string | null>(null);

  async function save(e: FormEvent) {
    e.preventDefault();
    const refused = await submit(name);
    if (refused) setProblem(refused);
    else close();
  }

  return (
    <form
      onSubmit={(e) => void save(e)}
      onKeyDown={(e) => e.key === 'Escape' && close()}
      className="flex min-h-8 items-center gap-2"
    >
      <input
        autoFocus
        aria-label="Tên mẫu"
        aria-invalid={problem !== null}
        placeholder="Tên mẫu"
        maxLength={40}
        value={name}
        onChange={(e) => setName(e.target.value)}
        className="h-8 w-44 min-w-0 rounded-md border border-line bg-groove px-2 select-text"
      />
      <p role="alert" className="min-w-0 flex-1 text-xs text-danger">
        {problem}
      </p>
      <Button type="submit">Lưu</Button>
      <Button onClick={close}>Huỷ</Button>
    </form>
  );
}
