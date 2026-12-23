/** Bills made without a connection wait here, in the browser's IndexedDB, with the id the counter gave each, and are sent
 * once the connection is back. The server makes one bill for one id, so a bill sent twice is still one bill. */
import type { Bill } from './api.ts';

export type Waiting = { key: string; org: string; bill: Bill; queuedAt: string; error?: string };

const NAME = 'dashapp-pos';
const STORE = 'bills';

const wrap = <T,>(request: IDBRequest<T>): Promise<T> => new Promise((resolve, reject) => {
  request.onsuccess = () => resolve(request.result);
  request.onerror = () => reject(request.error);
});

function open(): Promise<IDBDatabase> {
  const request = indexedDB.open(NAME, 1);
  request.onupgradeneeded = () => void request.result.createObjectStore(STORE, { keyPath: 'key' });
  return wrap(request);
}

async function store(mode: IDBTransactionMode): Promise<IDBObjectStore> {
  return (await open()).transaction(STORE, mode).objectStore(STORE);
}

export async function enqueue(org: string, bill: Bill): Promise<void> {
  const row: Waiting = { key: `${org}/${bill.clientId}`, org, bill, queuedAt: new Date().toISOString() };
  await wrap((await store('readwrite')).put(row));
}

export async function waiting(org: string): Promise<Waiting[]> {
  const all = await wrap<Waiting[]>((await store('readonly')).getAll());
  return all.filter((w) => w.org === org).sort((a, b) => a.queuedAt.localeCompare(b.queuedAt));
}

export async function forget(w: Waiting): Promise<void> {
  await wrap((await store('readwrite')).delete(w.key));
}

/** Keeps a bill the server refused, with what it said, for a person to look at. */
export async function refused(w: Waiting, error: string): Promise<void> {
  await wrap((await store('readwrite')).put({ ...w, error }));
}
