/** Search as you type: asks for what was typed a moment after the last key (two letters at least) and drops answers that are no longer wanted. */
import { errorMessage } from '@dashapp/platform-ui';
import { useEffect, useState } from 'react';

export function useFind<T>(typed: string, find: (q: string, signal: AbortSignal) => Promise<T[]>): { found: T[] | null; error: string } {
  const [found, setFound] = useState<T[] | null>(null);
  const [error, setError] = useState('');
  useEffect(() => {
    const q = typed.trim();
    if (q.length < 2) {
      setFound(null);
      setError('');
      return undefined;
    }
    const stop = new AbortController();
    const timer = setTimeout(() => {
      find(q, stop.signal)
        .then((items) => ({ items, message: '' }), (e: unknown) => ({ items: null, message: errorMessage(e) }))
        .then(({ items, message }) => {
          if (stop.signal.aborted) return;
          setFound(items);
          setError(message);
        });
    }, 250);
    return () => { clearTimeout(timer); stop.abort(); };
  }, [typed, find]);
  return { found, error };
}
