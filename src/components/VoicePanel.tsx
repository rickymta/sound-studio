import { useSession } from '@/stores/session';
import { Button } from './controls';
import { Fader } from './Fader';
import { Group, Panel, Tone } from './Panel';
import { Presets } from './Presets';

export function VoicePanel({ className }: { className?: string }) {
  const listening = useSession((s) => s.app!.mode === 'listen');
  const silent = useSession((s) => s.app!.running && !s.app!.voiceOn);
  // The notice about the lost microphone has the same button.
  const explained = useSession(
    (s) => s.app!.notices.includes('micLost') && !s.hidden.includes('micLost'),
  );
  const run = useSession((s) => s.run);

  return (
    <Panel
      title="Giọng"
      channel="voice"
      gain={{ param: 'voiceGain', label: 'Âm lượng giọng' }}
      className={className}
      dimmed={listening}
      aside={
        listening ? (
          <span className="text-muted">Micro tắt khi Nghe nhạc</span>
        ) : (
          silent && (
            <div className="flex items-center gap-2 text-warn">
              Giọng đang tắt
              {!explained && (
                <Button className="text-ink" onClick={() => void run((api) => api.enableVoice())}>
                  Bật lại giọng
                </Button>
              )}
            </div>
          )
        )
      }
    >
      <div className="flex h-full flex-col gap-3">
        <Presets kind="voice" />
        <div className="grid min-h-0 flex-1 grid-cols-2 gap-x-6">
          <div className="flex min-h-0 flex-col gap-2">
            <Group title="Lọc ồn" toggle="gateOn" hint="bớt ồn khi không hát">
              <Fader param="gateAmount" label="Lọc ồn: mức độ" caption="Mức độ" />
            </Group>
            <Group title="Nén" toggle="compOn" hint="giữ giọng đều nhau">
              <Fader param="compAmount" label="Nén: mức độ" caption="Mức độ" />
            </Group>
            <Group title="Âm sắc" className="max-h-72 flex-1">
              <Tone of="Giọng" low="voiceLow" mid="voiceMid" high="voiceHigh" />
            </Group>
          </div>
          <div className="flex flex-col gap-4">
            <Group title="Echo" hint="tiếng nhắc lại">
              <Fader param="echoMix" label="Echo: độ lớn" caption="Độ lớn" />
              <Fader param="echoTimeMs" label="Echo: khoảng cách" caption="Khoảng cách" />
              <Fader param="echoFeedback" label="Echo: lặp" caption="Lặp" />
            </Group>
            <Group title="Vang" hint="như hát trong phòng">
              <Fader param="reverbMix" label="Vang: độ lớn" caption="Độ lớn" />
              <Fader param="reverbSize" label="Vang: cỡ phòng" caption="Cỡ phòng" />
            </Group>
          </div>
        </div>
      </div>
    </Panel>
  );
}
