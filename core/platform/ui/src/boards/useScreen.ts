import { useCallback, useEffect, useState } from 'react';

/** Keeps the screen on while the component is there; browsers let go when the tab is hidden, so it asks again. */
export function useWakeLock(): void {
  useEffect(() => {
    let lock: WakeLockSentinel | null = null;
    let over = false;
    const ask = async () => {
      if (!('wakeLock' in navigator) || document.visibilityState === 'hidden') return;
      try {
        lock = await navigator.wakeLock.request('screen');
        if (over) await lock.release();
      } catch {
        // The battery is low, or the browser does not let this page: the screen goes off as usual.
      }
    };
    const again = () => void ask();
    again();
    document.addEventListener('visibilitychange', again);
    return () => {
      over = true;
      document.removeEventListener('visibilitychange', again);
      void lock?.release();
    };
  }, []);
}

/** The browser's full screen: whether it is on, and a switch; null where a browser has none (iPhones). */
export function useFullscreen(): { on: boolean; toggle: () => void } | null {
  const [on, setOn] = useState(document.fullscreenElement != null);
  useEffect(() => {
    const changed = () => setOn(document.fullscreenElement != null);
    document.addEventListener('fullscreenchange', changed);
    return () => document.removeEventListener('fullscreenchange', changed);
  }, []);
  const toggle = useCallback(() => {
    const done = document.fullscreenElement ? document.exitFullscreen() : document.documentElement.requestFullscreen();
    done.catch(() => {}); // Refused: the page stays as it is.
  }, []);
  return document.fullscreenEnabled ? { on, toggle } : null;
}
