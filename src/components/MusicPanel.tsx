import { Minus, Plus } from 'lucide-react';
import { dialText, PARAMS } from '@/lib/params';
import { useSession } from '@/stores/session';
import { Button } from './controls';
import { Fader } from './Fader';
import { Group, Panel, Tone } from './Panel';

export function MusicPanel({ className }: { className?: string }) {
  return (
    <Panel
      title="Nhạc"
      channel="music"
      gain="musicGain"
      gainLabel="Âm lượng nhạc"
      className={className}
    >
      <div className="flex h-full flex-col gap-2">
        <Group title="Âm sắc" className="max-h-64 flex-1">
          <Tone of="Nhạc" low="musicLow" mid="musicMid" high="musicHigh" />
        </Group>
        <Group title="Tự nhỏ khi hát" toggle="duckOn">
          <Fader param="duckSensitivity" label="Tự nhỏ khi hát: độ nhạy" caption="Độ nhạy" />
        </Group>
        <KeyChange />
      </div>
    </Panel>
  );
}

function KeyChange() {
  const value = useSession((s) => s.app!.params.musicPitch);
  const setParam = useSession((s) => s.setParam);
  const { min, max } = PARAMS.musicPitch;
  return (
    <div className="flex items-center gap-2">
      <h3 className="font-semibold">Tông</h3>
      <Button
        aria-label="Hạ tông"
        className="w-9 px-0!"
        disabled={value <= min}
        onClick={() => setParam('musicPitch', value - 1)}
      >
        <Minus size={16} />
      </Button>
      <output aria-label="Tông" className="w-7 text-center font-desk text-lg tabular-nums">
        {dialText('musicPitch', value)}
      </output>
      <Button
        aria-label="Nâng tông"
        className="w-9 px-0!"
        disabled={value >= max}
        onClick={() => setParam('musicPitch', value + 1)}
      >
        <Plus size={16} />
      </Button>
      {value !== 0 && (
        <Button tone="quiet" onClick={() => setParam('musicPitch', 0)}>
          Về tông gốc
        </Button>
      )}
    </div>
  );
}
