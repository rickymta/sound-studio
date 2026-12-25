import { api } from '@/lib/api';
import { NOTICES } from '@/lib/notices';
import type { Notice } from '@/lib/types';
import { useSession } from '@/stores/session';
import { Button } from './controls';

/** Browser only: switches each notice on and off, to look at it without causing it for real. */
export function DemoTools() {
  const active = useSession((s) => s.app!.notices);
  const demo = api.demo;
  if (!demo) return null;
  return (
    <div className="fixed right-2 bottom-2">
      <Button popoverTarget="demo" className="h-6! text-xs opacity-60 hover:opacity-100">
        Bản thử
      </Button>
      <div
        id="demo"
        popover="auto"
        className="right-2 bottom-10 rounded-lg border border-line bg-raised p-3 text-ink"
      >
        {(Object.keys(NOTICES) as Notice[]).map((notice) => (
          <label key={notice} className="flex items-center gap-2">
            <input
              type="checkbox"
              checked={active.includes(notice)}
              onChange={() => demo.toggleNotice(notice)}
            />
            {notice}
          </label>
        ))}
      </div>
    </div>
  );
}
