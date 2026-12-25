import { useSession } from '@/stores/session';
import { Switch } from './controls';
import { Group, Panel } from './Panel';

export function MasterPanel({ className }: { className?: string }) {
  const alwaysShared = useSession((s) => s.app!.alwaysShared);
  const run = useSession((s) => s.run);
  return (
    <Panel
      title="Tổng"
      channel="master"
      gain="masterGain"
      gainLabel="Âm lượng tổng"
      className={className}
    >
      <div className="flex h-full flex-col justify-center gap-3">
        <div>
          <Group title="Chống hú" toggle="antiHowlOn" />
          <p className="mt-0.5 pl-11 text-xs text-muted">Để micro xa, không hướng vào loa</p>
        </div>
        <div>
          <div className="flex items-center gap-2">
            <Switch
              label="Luôn dùng chung loa"
              on={alwaysShared}
              onChange={(on) => void run((api) => api.setAlwaysShared(on))}
            />
            <h3 className="font-semibold">Luôn dùng chung loa</h3>
          </div>
          <p className="mt-0.5 pl-11 text-xs text-muted">App khác cũng dùng được; trễ hơn</p>
        </div>
      </div>
    </Panel>
  );
}
