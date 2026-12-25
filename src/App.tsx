import { useEffect } from 'react';
import { Button } from '@/components/controls';
import { DemoTools } from '@/components/DemoTools';
import { MasterPanel } from '@/components/MasterPanel';
import { MusicPanel } from '@/components/MusicPanel';
import { Notices } from '@/components/Notices';
import { TopBar } from '@/components/TopBar';
import { VoicePanel } from '@/components/VoicePanel';
import { useSession } from '@/stores/session';

export default function App() {
  const ready = useSession((s) => s.app !== null);
  const failed = useSession((s) => s.failed);
  const connect = useSession((s) => s.connect);
  const refresh = useSession((s) => s.refresh);
  useEffect(() => connect(), [connect]);

  if (!ready) {
    return (
      <main className="flex h-full flex-col items-center justify-center gap-3">
        <p>{failed ? 'Chưa mở được phần âm thanh.' : 'Đang mở…'}</p>
        {failed && <Button onClick={() => void refresh()}>Thử lại</Button>}
      </main>
    );
  }

  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto flex min-h-full max-w-[1500px] flex-col gap-3 px-4 py-3">
        <TopBar />
        <Notices />
        <main className="grid min-h-0 flex-1 grid-cols-[1.55fr_1fr] grid-rows-[1fr_auto] gap-3">
          <VoicePanel className="row-span-2" />
          <MusicPanel />
          <MasterPanel className="min-h-52 [@media(min-height:800px)]:min-h-64" />
        </main>
      </div>
      <DemoTools />
    </div>
  );
}
