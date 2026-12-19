/** What is done with many orders at once. Each order answers for itself; those that cannot go along are named with the reason. */
import { notifySuccess, request } from '@dashapp/platform-ui';
import type { Order, SentOrder } from '../api.ts';

type Step = 'book' | 'labels';
const many = (api: string, what: Step, orders: string[]) => request<{ results: SentOrder[] }>(`${api}/shipping/${what}`, { method: 'POST', body: { orders } });

/** The reasons of those that were refused, as one text. */
export const refusedOf = (results: readonly SentOrder[]): string => results.filter((r) => !r.ok).map((r) => `${r.number || 'An order'}: ${r.error}`).join(' ');

/** Asks the recommended courier for every order. Throws the reasons of those it cannot take. */
export async function sendOut(api: string, orders: string[]): Promise<void> {
  const { results } = await many(api, 'book', [...new Set(orders)]);
  const asked = results.filter((r) => r.ok).length;
  if (asked) notifySuccess(`Couriers were asked for ${asked} ${asked === 1 ? 'parcel' : 'parcels'}. They answer in a moment.`);
  const problem = refusedOf(results);
  if (problem) throw new Error(problem);
}

/** The labels there are; the others are asked for. */
export const labelsOf = async (api: string, orders: string[]): Promise<SentOrder[]> => (await many(api, 'labels', orders)).results;

/** Everything the printed papers of these orders say. */
export const papersOf = async (api: string, orders: string[]): Promise<Order[]> => (await request<{ orders: Order[] }>(`${api}/shipping/papers`, { method: 'POST', body: { orders } })).orders;
