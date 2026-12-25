/** Razorpay: subscriptions with their hosted page (`short_url`), and webhooks signed with `X-Razorpay-Signature`. */
import { createHash } from 'node:crypto';
import { getDb } from '../../db.ts';
import { ask, badSignature, pageOf, seconds, signed, type Json, type News, type Order, type Provider, type State } from './provider.ts';

const NAME = 'Razorpay';
const STATES: Record<string, State['status']> = { active: 'active', pending: 'pastDue', halted: 'pastDue', cancelled: 'cancelled', completed: 'cancelled', expired: 'cancelled' };
/** Razorpay wants to know how often it charges; this is ten years. */
const TIMES = { month: 120, year: 10 } as const;

export function razorpay(env: NodeJS.ProcessEnv): Provider | null {
  const { PORTAL_RAZORPAY_KEY_ID: id, PORTAL_RAZORPAY_KEY_SECRET: key, PORTAL_RAZORPAY_WEBHOOK_SECRET: secret, PORTAL_RAZORPAY_API: api = 'https://api.razorpay.com' } = env;
  if (!id || !key || !secret) return null;
  const testing = Boolean(env.PORTAL_RAZORPAY_API);
  const call = (method: string, path: string, body?: Json) => ask(NAME, `${api}/v1${path}`, {
    method, headers: { authorization: `Basic ${Buffer.from(`${id}:${key}`).toString('base64')}`, 'content-type': 'application/json' }, ...(body ? { body: JSON.stringify(body) } : {}),
  });
  const get = (subscription: string) => call('GET', `/subscriptions/${encodeURIComponent(subscription)}`);

  /** Razorpay sells plans of its own. One is made for each price and used again; a changed price makes another. */
  async function planOf({ plan, price, interval }: Order): Promise<string> {
    const made = getDb().collection<{ _id: string; theirs: string }>('platformPayPlans');
    const _id = createHash('sha256').update([id, plan.id, plan.name, interval, price.currency, price.amount].join('|')).digest('hex');
    const known = await made.findOne({ _id });
    if (known) return known.theirs;
    const answer = await call('POST', '/plans', { period: interval === 'month' ? 'monthly' : 'yearly', interval: 1, item: { name: `DashApp ${plan.name}`, amount: price.amount, currency: price.currency } });
    await made.updateOne({ _id }, { $setOnInsert: { theirs: String(answer.id) } }, { upsert: true });
    return String(answer.id);
  }

  return {
    id: 'razorpay', name: NAME,
    async checkout(order) {
      const subscription = await call('POST', '/subscriptions', {
        plan_id: await planOf(order), total_count: TIMES[order.interval], quantity: 1, customer_notify: 1, notify_info: { notify_email: order.email }, notes: { ref: order.ref, org: order.org },
      });
      return { url: pageOf(subscription.short_url, NAME, testing) };
    },
    async state(subscription) {
      const s = await get(subscription);
      return { ref: String(s.notes?.ref ?? ''), status: STATES[String(s.status)] ?? 'pending', paidUntil: seconds(s.current_end), cancelling: s.cancel_at_cycle_end === true || s.cancel_at_cycle_end === 1 };
    },
    async cancel(subscription, now) {
      await call('POST', `/subscriptions/${encodeURIComponent(subscription)}/cancel`, { cancel_at_cycle_end: now ? 0 : 1 });
    },
    // The same page as for paying lets the person change the card.
    manage: async (subscription) => pageOf((await get(subscription)).short_url, NAME, testing),
    read(body, headers): News {
      if (!signed(secret, [body], String(headers['x-razorpay-signature'] ?? ''))) throw badSignature();
      const event = JSON.parse(body.toString('utf8')) as Json;
      const type = String(event.event);
      const payment = event.payload?.payment?.entity as Json | undefined;
      const at = seconds(event.created_at) ?? new Date();
      const paid = type === 'subscription.charged';
      return {
        // The header with its id is not part of what is signed; what was signed is the same each time it is sent.
        id: createHash('sha256').update(body).digest('hex'), type, at, subscription: typeof event.payload?.subscription?.entity?.id === 'string' ? event.payload.subscription.entity.id : null,
        payment: payment && paid ? { id: String(payment.id), amount: Number(payment.amount ?? 0), currency: String(payment.currency ?? ''), paid, at, url: null } : null,
      };
    },
  };
}
