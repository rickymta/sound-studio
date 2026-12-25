import { useEffect, useState, type ReactNode } from 'react';
import { api } from '@/lib/api';
import { useSession } from '@/stores/session';
import { Switch } from './controls';
import { OutputVolume } from './Fader';
import { Panel } from './Panel';

export function MasterPanel({ className }: { className?: string }) {
  const antiHowl = useSession((s) => s.app!.params.antiHowlOn >= 0.5);
  const setParam = useSession((s) => s.setParam);
  const alwaysShared = useSession((s) => s.app!.alwaysShared);
  const run = useSession((s) => s.run);
  return (
    <Panel
      title="Tổng"
      channel="master"
      aside={<OutputVolume label="Âm lượng tổng" />}
      className={className}
    >
      <div className="grid h-full grid-cols-2 content-center gap-x-4 gap-y-2.5">
        <Option
          label="Chống hú"
          on={antiHowl}
          onChange={(on) => setParam('antiHowlOn', on ? 1 : 0)}
        >
          Để micro xa, không hướng vào loa
        </Option>
        <Option
          label="Luôn dùng chung loa"
          on={alwaysShared}
          onChange={(on) => void run((a) => a.setAlwaysShared(on))}
        >
          App khác cũng dùng được khi hát; trễ hơn
        </Option>
        <StartWithWindows />
      </div>
    </Panel>
  );
}

/** Kept by Windows, which can also change it, so it is read each time the window comes up. */
function StartWithWindows() {
  const [on, setOn] = useState(false);
  const run = useSession((s) => s.run);
  const read = () => void api.startsWithWindows().then(setOn, () => {});
  useEffect(() => {
    read();
    window.addEventListener('focus', read);
    return () => window.removeEventListener('focus', read);
  }, []);
  return (
    <Option
      label="Mở cùng Windows"
      on={on}
      onChange={(next) => void run((a) => a.setStartsWithWindows(next)).then(read)}
    >
      Chạy ẩn sau khi đăng nhập
    </Option>
  );
}

interface OptionProps {
  label: string;
  on: boolean;
  onChange(on: boolean): void;
  children: ReactNode;
}

function Option({ label, on, onChange, children }: OptionProps) {
  return (
    <div>
      <div className="flex items-center gap-2">
        <Switch label={label} on={on} onChange={onChange} />
        <h3 className="font-semibold">{label}</h3>
      </div>
      <p className="mt-0.5 pl-11 text-xs text-muted">{children}</p>
    </div>
  );
}
