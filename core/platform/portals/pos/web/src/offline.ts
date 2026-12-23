/** What lets the counter keep selling without a connection: the last catalogue it loaded, and the queue of bills that wait. */
import { ApiError, request, useApi } from '@dashapp/platform-ui';
import { useCallback, useEffect, useState } from 'react';
import type { Bill, Catalog, Sale } from './api.ts';
import { enqueue, forget, refused, waiting, type Waiting } from './queue.ts';

const key = (org: string) => `pos.catalog.${org}`;

/** The catalogue from the server, or the one saved on this device when the server cannot be reached. */
export function useCatalog(org: string, url: string) {
  const state = useApi<Catalog>(url);
  useEffect(() => {
    if (state.data) localStorage.setItem(key(org), JSON.stringify(state.data));
  }, [org, state.data]);
  const saved = localStorage.getItem(key(org));
  return { ...state, data: state.data ?? (state.error && saved ? (JSON.parse(saved) as Catalog) : null), offline: !state.data && Boolean(state.error && saved) };
}

/** Whether a failure is the connection and not the server's answer. */
export const isOffline = (error: unknown): boolean => !(error instanceof ApiError);

export type Queue = { waiting: Waiting[]; busy: boolean; sync: () => Promise<Sale[]>; add: (bill: Bill) => Promise<void>; drop: (w: Waiting) => Promise<void> };

/** The bills that wait for a connection. They go in the order they were made, and stop at the first the network cannot carry. */
export function useQueue(org: string, url: string, onSent: (sent: Sale[]) => void): Queue {
  const [rows, setRows] = useState<Waiting[]>([]);
  const [busy, setBusy] = useState(false);
  const load = useCallback(async () => setRows(await waiting(org)), [org]);
  useEffect(() => { void load(); }, [load]);
  const sync = useCallback(async () => {
    setBusy(true);
    const sent: Sale[] = [];
    for (const w of await waiting(org)) {
      if (w.error) continue;
      try {
        sent.push(await request<Sale>(url, { method: 'POST', body: { ...w.bill, offline: true } }));
        await forget(w);
      } catch (e) {
        if (isOffline(e)) break;
        await refused(w, (e as ApiError).message);
      }
    }
    await load();
    setBusy(false);
    onSent(sent);
    return sent;
  }, [org, url, load, onSent]);
  useEffect(() => {
    const again = () => void sync();
    window.addEventListener('online', again);
    return () => window.removeEventListener('online', again);
  }, [sync]);
  const add = useCallback(async (bill: Bill) => { await enqueue(org, bill); await load(); }, [org, load]);
  const drop = useCallback(async (w: Waiting) => { await forget(w); await load(); }, [load]);
  return { waiting: rows, busy, sync, add, drop };
}
