/** Stripe: Checkout in subscription mode, its billing portal, and webhooks signed with `Stripe-Signature`. */
import { ask, badSignature, pageOf, seconds, signed, type Json, type News, type Provider, type State } from './provider.ts';

const NAME = 'Stripe';
/** A webhook older than this is refused, also with a right signature: it was sent before. */
const MAX_AGE_SECONDS = 300;

/** Nested values the way Stripe takes them: `line_items[0][price_data][currency]`. */
function flat(value: Json, before = ''): Array<[string, string]> {
  return Object.entries(value).flatMap(([key, part]): Array<[string, string]> => {
    const name = before ? `${before}[${key}]` : key;
    return part !== null && typeof part === 'object' ? flat(part as Json, name) : [[name, String(part)]];
  });
}

const STATES: Record<string, State['status']> = { active: 'active', trialing: 'active', past_due: 'pastDue', unpaid: 'pastDue', canceled: 'cancelled', incomplete_expired: 'cancelled' };
const idOf = (value: unknown): string | null => (typeof value === 'string' ? value : typeof (value as Json | null)?.id === 'string' ? (value as Json).id : null);

/** The subscription an event is about. Newer versions of Stripe's API keep it deeper in an invoice. */
function subscriptionOf(type: string, object: Json): string | null {
  if (type.startsWith('customer.subscription.')) return idOf(object);
  return idOf(object.subscription) ?? idOf(object.parent?.subscription_details?.subscription);
}

export function stripe(env: NodeJS.ProcessEnv): Provider | null {
  const { PORTAL_STRIPE_SECRET_KEY: key, PORTAL_STRIPE_WEBHOOK_SECRET: secret, PORTAL_STRIPE_API: api = 'https://api.stripe.com' } = env;
  if (!key || !secret) return null;
  const testing = Boolean(env.PORTAL_STRIPE_API);
  const call = (method: string, path: string, body?: Json, idempotency?: string) => ask(NAME, `${api}/v1${path}`, {
    method,
    headers: { authorization: `Bearer ${key}`, 'stripe-version': '2024-06-20', 'content-type': 'application/x-www-form-urlencoded', ...(idempotency ? { 'idempotency-key': idempotency } : {}) },
    ...(body ? { body: new URLSearchParams(flat(body)) } : {}),
  });
  const get = (id: string) => call('GET', `/subscriptions/${encodeURIComponent(id)}`);

  return {
    id: 'stripe', name: NAME,
    async checkout({ ref, org, email, plan, price, interval, back }) {
      const about = { ref, org };
      const session = await call('POST', '/checkout/sessions', {
        mode: 'subscription', client_reference_id: ref, customer_email: email, success_url: `${back}?paid=1`, cancel_url: back, metadata: about, subscription_data: { metadata: about },
        line_items: { 0: { quantity: 1, price_data: { currency: price.currency.toLowerCase(), unit_amount: price.amount, recurring: { interval }, product_data: { name: `DashApp ${plan.name}` } } } },
      }, ref);
      return { url: pageOf(session.url, NAME, testing) };
    },
    async state(id) {
      const s = await get(id);
      return {
        ref: String(s.metadata?.ref ?? ''), status: STATES[String(s.status)] ?? 'pending',
        paidUntil: seconds(s.current_period_end ?? s.items?.data?.[0]?.current_period_end), cancelling: s.cancel_at_period_end === true,
      };
    },
    async cancel(id, now) {
      const path = `/subscriptions/${encodeURIComponent(id)}`;
      await (now ? call('DELETE', path) : call('POST', path, { cancel_at_period_end: true }));
    },
    async manage(id, back) {
      const session = await call('POST', '/billing_portal/sessions', { customer: idOf((await get(id)).customer) ?? '', return_url: back });
      return pageOf(session.url, NAME, testing);
    },
    read(body, headers): News {
      const parts = String(headers['stripe-signature'] ?? '').split(',').map((part) => part.trim().split('=', 2));
      const time = parts.find(([k]) => k === 't')?.[1] ?? '';
      const fresh = Math.abs(Date.now() / 1000 - Number(time)) <= MAX_AGE_SECONDS;
      // More than one while a secret is being changed.
      if (!time || !fresh || !parts.some(([k, v]) => k === 'v1' && signed(secret, [time, '.', body], v ?? ''))) throw badSignature();
      const event = JSON.parse(body.toString('utf8')) as Json;
      const type = String(event.type);
      const object = (event.data?.object ?? {}) as Json;
      const at = seconds(event.created) ?? new Date();
      const paid = type === 'invoice.paid';
      const page = typeof object.hosted_invoice_url === 'string' && object.hosted_invoice_url.startsWith('https://') ? object.hosted_invoice_url : null;
      return {
        id: String(event.id), type, at, subscription: subscriptionOf(type, object),
        payment: paid || type === 'invoice.payment_failed'
          ? { id: String(object.id), amount: Number((paid ? object.amount_paid : object.amount_due) ?? 0), currency: String(object.currency ?? '').toUpperCase(), paid, at, url: page } : null,
      };
    },
  };
}
