import { useEffect, useRef } from 'react';
import { api } from '@/lib/api';
import { barLevel } from '@/lib/params';
import type { Meters } from '@/lib/types';
import { useSession } from '@/stores/session';

/** No event for this long means the level is unknown, so the bar falls to zero. */
const STALE_MS = 300;
/** Share of the scale the bar falls per second. */
const FALL_PER_SECOND = 1.4;

/** Draws straight to the page on each frame; React renders it only once. */
export function Meter({ channel, className = '' }: { channel: keyof Meters; className?: string }) {
  const bar = useRef<HTMLDivElement>(null);
  const running = useSession((s) => s.app!.running);

  useEffect(() => {
    if (!running) return;
    const el = bar.current!;
    const calm = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
    let target = 0;
    let heard = 0;
    let shown = 0;
    let drawn = performance.now();
    let frame = requestAnimationFrame(draw);

    function draw() {
      const now = performance.now();
      frame = requestAnimationFrame(draw);
      // With reduced motion the bar steps a few times a second instead of gliding.
      if (calm && now - drawn < 250) return;
      const goal = now - heard < STALE_MS ? target : 0;
      const fallen = calm ? 0 : shown - (FALL_PER_SECOND * (now - drawn)) / 1000;
      shown = Math.max(goal, fallen);
      drawn = now;
      el.style.setProperty('--level', shown.toFixed(3));
    }

    const off = api.onMeters((m) => {
      target = barLevel(m[channel]);
      heard = performance.now();
    });
    return () => {
      off();
      cancelAnimationFrame(frame);
      el.style.setProperty('--level', '0');
    };
  }, [channel, running]);

  return <div ref={bar} data-meter={channel} aria-hidden className={`meter ${className}`} />;
}
