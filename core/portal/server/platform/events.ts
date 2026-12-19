/**
 * The super-admin's side of the portal events (core/platform/README.md "Events"). Changes to organizations and
 * members are written to `platformOutbox` and published to RabbitMQ with publisher confirms, so nothing is lost while
 * RabbitMQ is down. When a portal starts it asks for a snapshot, and the super-admin republishes everything. When the
 * super-admin connects it asks the Admin portal for the partners, so it learns what was decided while it was away.
 *
 *   PORTAL_AMQP_URL  amqp://superadmin:…@rabbitmq:5672/%2f — without it events are off (local use)
 */
import { randomUUID } from 'node:crypto';
import amqp from 'amqplib';
import { getDb } from '../db.ts';

export const EXCHANGE = 'dashapp.events';
export const DLX = 'dashapp.dlx';
const QUEUE = 'superadmin';
const SNAPSHOT = 'platform.snapshot.requested';
/** A key of its own: the super-admin's RabbitMQ user may publish nothing but `superadmin.*`. */
export const PARTNERS_ASKED = 'superadmin.partners.requested';

type OutboxDoc = { _id: string; routingKey: string; body: string; createdAt: Date };
export type Envelope = { id: string; type: string; source: 'superadmin'; orgId: string; occurredAt: string; actor: string; hops: number; data: unknown };

/** What another module wants to hear: `parse` throws for an event that is not genuine, `apply` is safe to repeat. */
type Listener = { keys: readonly string[]; receive: (routingKey: string, body: unknown) => () => Promise<void> };
const listeners: Listener[] = [];

/** Registers a module for the portals' events `keys`. Called when the module loads, before [startEvents]. */
export function listen<T>(keys: readonly string[], parse: (routingKey: string, body: unknown) => T, apply: (event: T) => Promise<unknown>): void {
  listeners.push({
    keys,
    receive: (routingKey, body) => {
      const event = parse(routingKey, body);
      return async () => void (await apply(event));
    },
  });
}

/** Checks an event from the queue and answers how to apply it. Throws when nobody asked for it or it is not genuine. */
export function receive(routingKey: string, body: unknown): () => Promise<void> {
  const listener = listeners.find((l) => l.keys.includes(routingKey));
  if (!listener) throw new Error('nobody listens to this event');
  return listener.receive(routingKey, body);
}

const ORG_SLUG = /^[a-z0-9][a-z0-9-]{0,38}[a-z0-9]$/;
export const isOrgSlug = (value: unknown): value is string => typeof value === 'string' && ORG_SLUG.test(value);

/** The parts every event of a portal has, checked: who sent it, when, and its data. `orgId` is as it was sent. */
export function parseEnvelope(routingKey: string, body: unknown, source: string) {
  if (!body || typeof body !== 'object') throw new Error('not a JSON object');
  const e = body as Record<string, unknown>;
  const text = (value: unknown) => (typeof value === 'string' ? value : '');
  const type = text(e.type);
  if (type !== routingKey) throw new Error(`type ${type} does not match routing key ${routingKey}`);
  if (e.source !== source || !type.startsWith(`${source}.`)) throw new Error(`unexpected source ${text(e.source)}`);
  const data = e.data && typeof e.data === 'object' ? (e.data as Record<string, unknown>) : {};
  const occurredAt = new Date(text(e.occurredAt));
  if (Number.isNaN(occurredAt.getTime())) throw new Error('invalid occurredAt');
  return { type, orgId: text(e.orgId), occurredAt, actor: text(e.actor), data };
}

/** [parseEnvelope] of something that happened in an organization. */
export function parseEvent(routingKey: string, body: unknown, source: string) {
  const event = parseEnvelope(routingKey, body, source);
  if (!isOrgSlug(event.orgId)) throw new Error(`invalid orgId ${event.orgId}`);
  return event;
}

/** [parseEvent] of a change to a record: which record, and its values. */
export function parseRecordEvent(routingKey: string, body: unknown, source: string) {
  const { data, ...event } = parseEvent(routingKey, body, source);
  const recordId = typeof data.id === 'string' ? data.id : '';
  if (!recordId || recordId.length > 200 || recordId.includes('/')) throw new Error('missing data.id');
  return { ...event, recordId, values: data.values && typeof data.values === 'object' ? (data.values as Record<string, unknown>) : {} };
}

const outbox = () => getDb().collection<OutboxDoc>('platformOutbox');
let wake: (() => void) | null = null;
let snapshotProvider: (() => Promise<void>) | null = null;
let state: 'off' | 'ok' | 'down' = 'off';

export const eventsStatus = () => state;

export function envelope(type: string, orgId: string, actor: string, data: unknown): Envelope {
  return { id: randomUUID(), type, source: 'superadmin', orgId, occurredAt: new Date().toISOString(), actor, hops: 0, data };
}

/** Queues an event. Without PORTAL_AMQP_URL nothing is queued (there is no one to tell). */
export async function queueEvent(type: string, orgId: string, actor: string, data: unknown): Promise<void> {
  if (!process.env.PORTAL_AMQP_URL) return;
  const e = envelope(type, orgId, actor, data);
  await outbox().insertOne({ _id: e.id, routingKey: e.type, body: JSON.stringify(e), createdAt: new Date() });
  wake?.();
}

/** Called when a portal asks for a snapshot: queue every organization and member again. */
export function onSnapshotRequest(provider: () => Promise<void>): void {
  snapshotProvider = provider;
}

async function drain(channel: amqp.ConfirmChannel): Promise<void> {
  for (;;) {
    const batch = await outbox().find().sort({ createdAt: 1, _id: 1 }).limit(100).toArray();
    if (batch.length === 0) return;
    for (const doc of batch) {
      channel.publish(EXCHANGE, doc.routingKey, Buffer.from(doc.body), { persistent: true, contentType: 'application/json', messageId: doc._id });
      await channel.waitForConfirms();
      await outbox().deleteOne({ _id: doc._id });
    }
  }
}

/** Asks the Admin portals who may sign in for a partner (partners.ts). They answer with a snapshot of each. */
export const askForPartners = (): Promise<void> => queueEvent(PARTNERS_ASKED, '', '', {});

async function session(url: string): Promise<void> {
  const connection = await amqp.connect(url);
  try {
    const closed = new Promise<void>((resolve) => connection.on('close', () => resolve()));
    connection.on('error', () => undefined);
    const channel = await connection.createConfirmChannel();
    await channel.assertExchange(EXCHANGE, 'topic', { durable: true });
    await channel.assertExchange(DLX, 'direct', { durable: true });
    await channel.assertQueue(`${QUEUE}.dead`, { durable: true });
    await channel.bindQueue(`${QUEUE}.dead`, DLX, QUEUE);
    await channel.assertQueue(QUEUE, { durable: true, arguments: { 'x-dead-letter-exchange': DLX, 'x-dead-letter-routing-key': QUEUE } });
    await channel.bindQueue(QUEUE, EXCHANGE, SNAPSHOT);
    // What the portals ask for: integration requests (requests.ts), access changes (memberChanges.ts); the legal links of a brand (legalLinks.ts) and the partners (partners.ts).
    for (const key of listeners.flatMap((l) => l.keys)) await channel.bindQueue(QUEUE, EXCHANGE, key);
    await channel.prefetch(5);
    let busy = Promise.resolve();
    const run = (task: () => Promise<void>) => {
      busy = busy.then(task).catch((error) => console.error('platform events:', error instanceof Error ? error.message : error));
      return busy;
    };
    await channel.consume(QUEUE, (message) => {
      if (!message) return;
      const routingKey = message.fields.routingKey;
      if (routingKey === SNAPSHOT) {
        void run(async () => {
          await snapshotProvider?.();
          await drain(channel);
        }).then(() => channel.ack(message));
        return;
      }
      let apply: () => Promise<void>;
      try {
        apply = receive(routingKey, JSON.parse(message.content.toString('utf8')));
      } catch (error) {
        // Not a valid event: park it in superadmin.dead instead of retrying forever.
        console.error(`platform events: rejected ${routingKey}:`, error instanceof Error ? error.message : error);
        channel.nack(message, false, false);
        return;
      }
      void run(() => apply().then(
        () => channel.ack(message),
        (error: unknown) => {
          console.error('platform events: could not store an event; retrying:', error instanceof Error ? error.message : error);
          setTimeout(() => {
            try {
              channel.nack(message, false, true);
            } catch {
              // The channel closed meanwhile; RabbitMQ redelivers unacknowledged messages.
            }
          }, 5_000);
        },
      ));
    });
    wake = () => void run(() => drain(channel));
    const tick = setInterval(() => wake?.(), 5_000);
    state = 'ok';
    console.log('Platform events connected');
    await run(async () => {
      await askForPartners();
      await drain(channel);
    });
    await closed;
    clearInterval(tick);
  } finally {
    wake = null;
    await connection.close().catch(() => undefined);
  }
}

/** Keeps a RabbitMQ connection open (reconnecting with backoff) while the process runs. */
export function startEvents(): void {
  const url = process.env.PORTAL_AMQP_URL;
  if (!url) return;
  state = 'down';
  let delay = 1_000;
  const loop = async () => {
    for (;;) {
      try {
        await session(url);
        delay = 1_000;
      } catch (error) {
        console.error('Platform events unavailable; retrying:', error instanceof Error ? error.message : error);
      }
      state = 'down';
      await new Promise((resolve) => setTimeout(resolve, delay));
      delay = Math.min(delay * 2, 30_000);
    }
  };
  void loop();
}
