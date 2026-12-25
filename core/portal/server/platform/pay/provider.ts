/** What the two payment services have in common. Each has a hosted page for the card; no card data ever comes here. */
import { createHmac, timingSafeEqual } from 'node:crypto';
import type { IncomingHttpHeaders } from 'node:http';
import { fetchService } from '../../clients/http.ts';
import type { Interval, PlanCurrency } from '../planRules.ts';
import { HttpError } from '../../validate.ts';

export const PROVIDERS = ['stripe', 'razorpay'] as const;
export type ProviderId = (typeof PROVIDERS)[number];

export type Order = {
  /** Our own id of this try, which comes back with everything the service says about it. */
  ref: string; org: string; orgName: string; email: string;
  plan: { id: string; name: string }; price: { currency: PlanCurrency; amount: number }; interval: Interval;
  /** The page to come back to. */
  back: string;
};

/** A subscription as the service has it now. */
export type State = {
  ref: string;
  status: 'pending' | 'active' | 'pastDue' | 'cancelled';
  /** The end of the period that is paid. */
  paidUntil: Date | null;
  /** It ends then, and is not paid again. */
  cancelling: boolean;
};

export type Payment = { id: string; amount: number; currency: string; paid: boolean; at: Date; url: string | null };
/** A webhook whose signature is right: which one it is, the subscription it is about, and a payment it tells of. */
export type News = { id: string; type: string; at: Date; subscription: string | null; payment: Payment | null };

export type Provider = {
  id: ProviderId; name: string;
  checkout(order: Order): Promise<{ url: string }>;
  state(subscription: string): Promise<State>;
  /** `now`: at once, when another subscription takes its place. Otherwise at the end of what is paid. */
  cancel(subscription: string, now: boolean): Promise<void>;
  /** The service's own page to change the card. */
  manage(subscription: string, back: string): Promise<string>;
  /** Throws when the signature is missing, wrong or too old. */
  read(body: Buffer, headers: IncomingHttpHeaders): News;
};

export const badSignature = () => new HttpError(400, 'The signature is not right');

export function signed(secret: string, parts: Array<string | Buffer>, given: string): boolean {
  const hmac = createHmac('sha256', secret);
  for (const part of parts) hmac.update(part);
  const due = Buffer.from(hmac.digest('hex'));
  const got = Buffer.from(given);
  return due.length === got.length && timingSafeEqual(due, got);
}

export type Json = Record<string, any>;

/** Asks a service. What it says about a mistake can name a person, so only the status and its own code are written down. */
export async function ask(name: string, url: string, init: RequestInit): Promise<Json> {
  const response = await fetchService(name, url, init);
  const body = (await response.json().catch(() => ({}))) as Json;
  if (response.ok) return body;
  console.error(`${name} answered ${response.status} (${String(body.error?.code ?? body.error?.type ?? 'no code').slice(0, 60)})`);
  throw new HttpError(502, `${name} could not do this. Try again in a few minutes.`);
}

export const seconds = (value: unknown): Date | null => (typeof value === 'number' && value > 0 ? new Date(value * 1000) : null);

/** An address a service gave us to send somebody to. */
export function pageOf(value: unknown, name: string, testing: boolean): string {
  const url = typeof value === 'string' ? URL.parse(value) : null;
  if (!url || (url.protocol !== 'https:' && !testing)) throw new HttpError(502, `${name} did not give an address to pay at`);
  return url.href;
}
