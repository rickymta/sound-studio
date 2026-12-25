import { FolderOpen } from 'lucide-react';
import { useEffect, useState } from 'react';
import { duration } from '@/lib/duration';
import { useSession } from '@/stores/session';
import { Button } from './controls';

export function Recorder() {
  const running = useSession((s) => s.app!.running);
  const { startedAt, last } = useSession((s) => s.app!.recording);
  const run = useSession((s) => s.run);
  const recording = startedAt !== null;

  return (
    <div className="flex flex-col items-start gap-1.5">
      <Button
        className={`h-9! min-w-32 ${recording ? 'border-danger text-danger' : ''}`}
        disabled={!running && !recording}
        onClick={() => void run((api) => (recording ? api.recordStop() : api.recordStart()))}
      >
        <span
          aria-hidden
          className={`size-2.5 rounded-full bg-danger ${recording ? 'recording-dot' : ''}`}
        />
        {recording ? (
          <span>
            Dừng thu <Elapsed key={startedAt} since={startedAt} />
          </span>
        ) : (
          'Thu âm'
        )}
      </Button>
      {!recording && last && (
        <div className="flex items-center gap-1 text-xs whitespace-nowrap">
          <span>Đã thu {duration(last.seconds)}</span>
          {last.dropped > 0 && <span className="text-warn">, bị thiếu vài chỗ</span>}
          <Button
            tone="quiet"
            className="h-6! text-xs text-ink"
            onClick={() => void run((api) => api.openLink('recordings'))}
          >
            <FolderOpen size={14} aria-hidden />
            Mở thư mục
          </Button>
        </div>
      )}
    </div>
  );
}

function Elapsed({ since }: { since: number }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 250);
    return () => clearInterval(timer);
  }, []);
  return <span className="font-desk tabular-nums">{duration((now - since) / 1000)}</span>;
}
