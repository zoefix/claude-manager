import { useEffect, useState } from 'react';
import { usePageSeen } from '@/lib/pageVisibility';

/**
 * The current time, refreshed every interval while `isActive` and anybody can see the page: the
 * clocks of a minimized or hidden window wait, and read the time afresh when it comes back. A
 * window behind another app keeps its clocks going.
 */
export function useNow(isActive: boolean, intervalMs = 1000): number {
  const [now, setNow] = useState(() => Date.now());
  const isTicking = usePageSeen() && isActive;
  useEffect(() => {
    if (!isTicking) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), intervalMs);
    return () => window.clearInterval(timer);
  }, [isTicking, intervalMs]);
  return now;
}
