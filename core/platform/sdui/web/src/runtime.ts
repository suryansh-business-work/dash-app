/** Templates, conditions, the action runner and the server-signal feed: the same rules as the Kotlin runtime. */
import { EVENT_REF, SIGNAL_REF, isObject, type Action, type Condition, type Json, type SignalBatch, type Tone } from './schema.ts';
import { isBlank, truthy, type SignalBus, type SignalStore } from './signals.ts';

function path(root: Json, dotted: string): Json {
  let at: Json = root;
  for (const key of dotted.split('.')) {
    if (!isObject(at)) return null;
    at = (at as Record<string, Json>)[key] ?? null;
  }
  return at;
}

/** Replaces `$signal:x`, `$event` and `$event.a.b` strings anywhere inside `value`. */
export function resolve(value: Json | undefined, store: SignalStore, event: Json = null): Json {
  if (value === undefined) return null;
  if (Array.isArray(value)) return value.map((v) => resolve(v, store, event));
  if (isObject(value)) return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, resolve(v as Json, store, event)]));
  if (typeof value !== 'string') return value;
  if (value.startsWith(SIGNAL_REF)) return store.get(value.slice(SIGNAL_REF.length));
  if (value === EVENT_REF) return event;
  if (value.startsWith(`${EVENT_REF}.`)) return path(event, value.slice(EVENT_REF.length + 1));
  return value;
}

/** The signal names a template reads. */
export function signalsIn(value: unknown): string[] {
  if (typeof value === 'string') return value.startsWith(SIGNAL_REF) ? [value.slice(SIGNAL_REF.length)] : [];
  if (Array.isArray(value)) return value.flatMap(signalsIn);
  if (isObject(value)) return Object.values(value).flatMap(signalsIn);
  return [];
}

function same(a: Json, b: Json): boolean {
  if (typeof a === 'number' && typeof b === 'number') return a === b;
  return JSON.stringify(a) === JSON.stringify(b);
}

export function evaluate(c: Condition | undefined, store: SignalStore): boolean {
  if (!c) return true;
  if (c.all && !c.all.every((x) => evaluate(x, store))) return false;
  if (c.any && !c.any.some((x) => evaluate(x, store))) return false;
  if (c.not && evaluate(c.not, store)) return false;
  if (!c.signal) return true;
  const v = store.get(c.signal);
  const want = c.value ?? null;
  switch (c.op) {
    case 'eq': return same(v, want);
    case 'ne': return !same(v, want);
    case 'in': return Array.isArray(want) && want.some((w) => same(v, w));
    case 'empty': return isBlank(v);
    case 'notEmpty': return !isBlank(v);
    case 'falsy': return !truthy(v);
    default: return truthy(v);
  }
}

export function conditionSignals(c: Condition | undefined): string[] {
  if (!c) return [];
  return [...new Set([...(c.signal ? [c.signal] : []), ...(c.all ?? []).flatMap(conditionSignals), ...(c.any ?? []).flatMap(conditionSignals), ...conditionSignals(c.not)])];
}

/** What an action needs from the page it runs in. */
export type ActionHost = {
  fetch(method: string, url: string, body: Json | undefined): Promise<{ ok: boolean; status: number; data: Json }>;
  navigate(route: string): void;
  back(): void;
  reload(): void;
  toast(text: string, tone: Tone): void;
  openUrl(url: string): void;
  share(text: string, url: string): void;
  switchOrg(org: string): void;
  confirm(title: string, text: string, label: string): Promise<boolean>;
};

/** The message of an error answer: `{ error }`, else a plain line by status. */
export function errorText(status: number, data: Json): string {
  if (isObject(data) && typeof data.error === 'string' && data.error) return data.error;
  if (status === 0) return 'You seem to be offline. Try again.';
  if (status === 403) return 'You cannot do this.';
  if (status === 404) return 'This was not found. It may have been removed.';
  if (status === 409) return 'Someone else changed this. Reload and try again.';
  return 'Something went wrong. Try again.';
}

export class ActionRunner {
  private running = new Set<string>();

  private store: SignalStore;
  private bus: SignalBus;
  private host: ActionHost;

  constructor(store: SignalStore, bus: SignalBus, host: ActionHost) {
    this.store = store;
    this.bus = bus;
    this.host = host;
  }

  async run(actions: Action[] | undefined, event: Json = null): Promise<void> {
    for (const a of actions ?? []) {
      const go = await this.one(a, event);
      if (!go) return;
    }
  }

  /** Runs one action; false stops the rest of the list (a cancelled confirm, a failed request). */
  private async one(a: Action, event: Json): Promise<boolean> {
    switch (a.type) {
      case 'navigate': {
        const route = resolve(a.route, this.store, event);
        if (typeof route === 'string' && route) this.host.navigate(route);
        return true;
      }
      case 'back': this.host.back(); return true;
      case 'reload': this.host.reload(); return true;
      case 'emit': this.bus.emit(a.signal, resolve(a.value, this.store, event)); return true;
      case 'set': this.store.set(a.signal, resolve(a.value, this.store, event)); return true;
      case 'toast': this.host.toast(a.text, a.tone); return true;
      case 'openUrl': {
        const url = resolve(a.url, this.store, event);
        if (typeof url === 'string' && url) this.host.openUrl(url);
        return true;
      }
      case 'share': {
        const [text, url] = [a.text, a.url].map((v) => resolve(v, this.store, event));
        if (typeof url === 'string' && url) this.host.share(typeof text === 'string' ? text : '', url);
        return true;
      }
      case 'switchOrg': this.host.switchOrg(a.org); return true;
      case 'confirm': {
        if (await this.host.confirm(a.title, a.text ?? '', a.confirmLabel)) await this.run(a.then, event);
        return false;
      }
      case 'request': return this.request(a, event);
      default: return true;
    }
  }

  private async request(a: Extract<Action, { type: 'request' }>, event: Json): Promise<boolean> {
    const key = a.busy ?? `${a.method} ${a.url}`;
    if (this.running.has(key)) return false;
    this.running.add(key);
    if (a.busy) this.store.set(a.busy, true);
    if (a.errors) this.store.set(a.errors, {});
    try {
      const body = a.body === undefined ? undefined : resolve(a.body, this.store, event);
      let answer: { ok: boolean; status: number; data: Json };
      try {
        answer = await this.host.fetch(a.method, a.url, body);
      } catch {
        answer = { ok: false, status: 0, data: null };
      }
      if (answer.ok) {
        if (a.into) this.store.set(a.into, answer.data);
        if (a.busy) this.store.set(a.busy, false);
        await this.run(a.onSuccess, answer.data);
        return true;
      }
      const fields = isObject(answer.data) && isObject(answer.data.fields) ? (answer.data.fields as Json) : null;
      if (a.errors && fields) this.store.set(a.errors, fields);
      if (a.onError?.length) await this.run(a.onError, answer.data);
      else if (!(a.errors && fields)) this.host.toast(errorText(answer.status, answer.data), 'error');
      return false;
    } finally {
      this.running.delete(key);
      if (a.busy) this.store.set(a.busy, false);
    }
  }
}

/**
 * The long poll on `GET <url>?after=<cursor>&wait=25`: the first answer only sets the cursor, later ones deliver
 * their signals to the bus. Errors back off up to 30 seconds. `stop()` ends it.
 */
export function startFeed(url: string, bus: SignalBus, get: (url: string, signal: AbortSignal) => Promise<SignalBatch>, sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))): { stop: () => void } {
  const abort = new AbortController();
  let cursor: string | null = null;
  let failures = 0;
  void (async () => {
    while (!abort.signal.aborted) {
      try {
        const q = cursor === null ? '' : `?after=${encodeURIComponent(cursor)}&wait=25`;
        const batch = await get(`${url}${q}`, abort.signal);
        if (abort.signal.aborted) return;
        if (cursor !== null) batch.items.forEach((s) => bus.emit(s.name, s.data ?? null));
        cursor = batch.cursor;
        failures = 0;
      } catch {
        if (abort.signal.aborted) return;
        failures += 1;
        await sleep(Math.min(30_000, 1000 * 2 ** Math.min(failures, 5)));
      }
    }
  })();
  return { stop: () => abort.abort() };
}
