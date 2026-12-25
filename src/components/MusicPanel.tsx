import { Minus, Plus } from 'lucide-react';
import { dialText, PARAMS } from '@/lib/params';
import type { ParamKey } from '@/lib/types';
import { useSession } from '@/stores/session';
import { Button } from './controls';
import { Fader } from './Fader';
import { Group, Panel } from './Panel';
import { Presets } from './Presets';

const EFFECTS: [ParamKey, string][] = [
  ['musicClarity', 'Trong trẻo'],
  ['musicAmbience', 'Không gian'],
  ['musicWidth', 'Rộng'],
  ['musicBass', 'Trầm sâu'],
  ['musicBoost', 'Mạnh mẽ'],
];

const BANDS: [ParamKey, string][] = [
  ['musicEq1', '31'],
  ['musicEq2', '62'],
  ['musicEq3', '125'],
  ['musicEq4', '250'],
  ['musicEq5', '500'],
  ['musicEq6', '1k'],
  ['musicEq7', '2k'],
  ['musicEq8', '4k'],
  ['musicEq9', '8k'],
  ['musicEq10', '16k'],
];

export function MusicPanel({ className }: { className?: string }) {
  const singing = useSession((s) => s.app!.mode === 'sing');
  return (
    <Panel
      title="Nhạc"
      channel="music"
      gain={{ param: 'musicGain', label: 'Âm lượng nhạc' }}
      className={className}
    >
      <div className="flex h-full flex-col gap-2">
        <Presets kind="music" />
        <Group
          title="Làm đẹp nhạc"
          toggle="musicFxOn"
          hint="tắt để nghe tiếng gốc"
          className="flex-1"
        >
          <div className="flex h-full flex-col gap-2 pt-1">
            <div className="grid min-h-28 flex-1 grid-cols-5">
              {EFFECTS.map(([param, name]) => (
                <Fader key={param} param={param} label={name} caption={name} vertical />
              ))}
            </div>
            <div className="grid min-h-28 flex-1 grid-cols-10">
              {BANDS.map(([param, hz]) => (
                <Fader key={param} param={param} label={`Dải ${hz} Hz`} caption={hz} vertical />
              ))}
            </div>
            <Group title="Tự cân độ to" toggle="musicLevelOn" hint="các bài to như nhau" />
          </div>
        </Group>
        <div className={singing ? '' : 'opacity-45'}>
          <Group title="Tự nhỏ khi hát" toggle="duckOn">
            <Fader param="duckSensitivity" label="Tự nhỏ khi hát: độ nhạy" caption="Độ nhạy" />
          </Group>
        </div>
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
