/** A small IndexedDB for tests: one object store of rows with a `key`, and switches that make opening or every request fail. */
import { vi } from 'vitest';

export type FakeIdb = { rows: Map<string, Record<string, unknown>>; fail: { on: boolean; open: boolean } };

export function installIdb(): FakeIdb {
  const rows = new Map<string, Record<string, unknown>>();
  const fail = { on: false, open: false };
  const request = <T,>(work: () => T) => {
    const r: { result?: T; error: Error | null; onsuccess: null | (() => void); onerror: null | (() => void) } = { error: null, onsuccess: null, onerror: null };
    setTimeout(() => {
      if (fail.on) { r.error = new Error('The disk is full.'); r.onerror?.(); return; }
      r.result = work();
      r.onsuccess?.();
    }, 0);
    return r;
  };
  const store = {
    put: (row: Record<string, unknown>) => request(() => { rows.set(String(row.key), row); return row.key; }),
    getAll: () => request(() => [...rows.values()]),
    delete: (key: string) => request(() => { rows.delete(key); }),
  };
  const db = { createObjectStore: vi.fn(), transaction: () => ({ objectStore: () => store }) };
  vi.stubGlobal('indexedDB', {
    open: () => {
      const r: { result: typeof db; error: Error | null; onupgradeneeded: null | (() => void); onsuccess: null | (() => void); onerror: null | (() => void) } = { result: db, error: null, onupgradeneeded: null, onsuccess: null, onerror: null };
      setTimeout(() => {
        if (fail.open) { r.error = new Error('Storage is blocked.'); r.onerror?.(); return; }
        r.onupgradeneeded?.();
        r.onsuccess?.();
      }, 0);
      return r;
    },
  });
  return { rows, fail };
}
