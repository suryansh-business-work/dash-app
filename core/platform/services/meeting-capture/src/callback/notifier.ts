import { errorName, log } from '../log.js';
import { SIGNATURE_HEADER, TIMESTAMP_HEADER, sign } from '../signing.js';
import { pause } from '../util/time.js';

/**
 * What the worker tells the portal: `POST <callback>` with the signature of `signing.ts`. Events of one session are
 * sent one after the other. A portal that does not answer is asked again with growing pauses; an event that still has
 * not gone through is kept in memory (never on disk) and tried again every minute until it is an hour old, then
 * dropped with a log line. A portal that refuses an event for good (a 4xx other than a wait) is not asked again.
 */

export interface CallbackEvent {
  event: 'status' | 'segment';
  session: string;
  [key: string]: unknown;
}

export interface Channel {
  /** Queues an event; resolves once it has gone through, been refused, or been put away for a later try. */
  send: (event: CallbackEvent) => Promise<void>;
  /** Resolves when everything queued so far has been dealt with. */
  settled: () => Promise<void>;
  /** Tries the events that did not go through once more; drops those that are too old. */
  retryLater: () => Promise<void>;
  /** Events waiting for a later try. */
  readonly undelivered: number;
}

export interface NotifierOptions {
  secret: string;
  /** Tries for one event before it is put away. */
  attempts: number;
  /** How old an undelivered event may get. */
  giveUpMs: number;
  send?: typeof fetch;
  now?: () => number;
  sleep?: (ms: number) => Promise<void>;
}

type Outcome = 'ok' | 'retry' | 'drop';

const REQUEST_MS = 15_000;
const MAX_PAUSE_MS = 30_000;

interface Waiting {
  event: CallbackEvent;
  since: number;
}

export class Notifier {
  private readonly options: Required<NotifierOptions>;

  constructor(options: NotifierOptions) {
    this.options = { send: fetch, now: Date.now, sleep: (ms) => pause(ms), ...options };
  }

  channel(callback: string): Channel {
    const { options } = this;
    let chain: Promise<void> = Promise.resolve();
    const waiting: Waiting[] = [];
    const path = new URL(callback).pathname;

    const post = async (event: CallbackEvent): Promise<Outcome> => {
      const body = JSON.stringify(event);
      const seconds = Math.floor(options.now() / 1000);
      try {
        const answer = await options.send(callback, {
          method: 'POST',
          headers: {
            'content-type': 'application/json',
            'user-agent': 'DashApp-MeetingCapture/1',
            [TIMESTAMP_HEADER]: String(seconds),
            [SIGNATURE_HEADER]: sign(options.secret, seconds, 'POST', path, body),
          },
          body,
          redirect: 'manual',
          signal: AbortSignal.timeout(REQUEST_MS),
        });
        if (answer.ok) {
          const said = (await answer.json().catch(() => null)) as { ignored?: unknown } | null;
          if (said?.ignored === true) log.info('callback.ignored', { session: event.session, event: event.event });
          return 'ok';
        }
        if (answer.status >= 500 || answer.status === 408 || answer.status === 425 || answer.status === 429) return 'retry';
        log.warn('callback.refused', { session: event.session, event: event.event, status: answer.status });
        return 'drop';
      } catch (error) {
        log.warn('callback.unreachable', { session: event.session, event: event.event, name: errorName(error) });
        return 'retry';
      }
    };

    const deliver = async (event: CallbackEvent): Promise<void> => {
      for (let attempt = 1; attempt <= options.attempts; attempt += 1) {
        if ((await post(event)) !== 'retry') return;
        if (attempt < options.attempts) await options.sleep(Math.min(1_000 * 2 ** (attempt - 1), MAX_PAUSE_MS));
      }
      waiting.push({ event, since: options.now() });
      log.warn('callback.put_away', { session: event.session, event: event.event });
    };

    const queue = (work: () => Promise<void>): Promise<void> => {
      chain = chain.then(work, work);
      return chain;
    };

    const again = async (): Promise<void> => {
      for (const item of waiting.splice(0)) {
        if (options.now() - item.since > options.giveUpMs) {
          log.warn('callback.dropped', { session: item.event.session, event: item.event.event });
        } else if ((await post(item.event)) === 'retry') {
          waiting.push(item);
        }
      }
    };

    return {
      send: (event) => queue(() => deliver(event)),
      settled: () => chain,
      retryLater: () => queue(again),
      get undelivered() {
        return waiting.length;
      },
    };
  }
}
