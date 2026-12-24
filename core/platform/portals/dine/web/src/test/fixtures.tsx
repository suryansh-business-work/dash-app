/** Sample answers of the Dine server, and a visit to a page of the portal. */
export { answer, click, here, list, pick, rec, refused, type } from '@dashapp/platform-ui/testing';
import type { PortalDefinition } from '@dashapp/platform-ui';
import { list, opener, rec } from '@dashapp/platform-ui/testing';
import { vi } from 'vitest';
import portal from '../../../portal.json';
import type { GuestMenu, OrderPage } from '../api.ts';

vi.setConfig({ testTimeout: 60_000 });

export const API = '/api/o/acme/dine';
export const M = '/api/o/acme/m';
export const PUBLIC = '/api/public/dine/acme';

const dish = { description: '', diet: 'veg', popular: false, photo: '', now: true, groups: [] };
export const menu: GuestMenu = {
  restaurant: { id: 'b1', name: 'Casa', address: '', phone: '', opens: '10:00', closes: '23:00', open: true },
  categories: [
    {
      id: 'mains', name: 'Mains', dishes: [{
        ...dish, id: 'd1', name: 'Pizza', description: 'Wood fired', price: 200, popular: true, photo: 'f1',
        groups: [
          { name: 'Size', one: true, choices: [{ id: 's1', name: 'Small', price: 0 }, { id: 's2', name: 'Large', price: 100 }, { id: 's3', name: 'Child', price: -50 }] },
          { name: 'Extras', one: false, choices: [{ id: 'x1', name: 'Olives', price: 30 }] },
        ],
      }],
    },
    { id: 'drinks', name: 'Drinks', dishes: [{ ...dish, id: 'd2', name: 'Cola', price: 50 }, { ...dish, id: 'd3', name: 'Lassi', price: 60, now: false }] },
  ],
};

export const order = (values: Record<string, unknown> = {}) => rec('o1', {
  number: 'D1001', kind: 'dine-in', branch: 'b1', table: 't1', status: 'preparing', origin: 'counter', items: '1 × Pizza (Small)\n2 × Cola', subtotal: 300, discount: 0, tax: 28, fee: 0, total: 328, paid: 0, due: 328, payment: 'due', ...values,
}, values.kind && values.kind !== 'dine-in' ? { branch: 'Casa' } : { branch: 'Casa', table: 'T1' });

export const page = (values: Record<string, unknown> = {}, more: Partial<OrderPage> = {}): OrderPage => ({
  order: order(values),
  lines: [rec('l1', { what: 'Pizza', options: 'Small', note: 'crisp', quantity: 1, total: 200 }), rec('l2', { what: 'Cola', options: '', note: '', quantity: 2, total: 100 })],
  tickets: [rec('k1', { number: 'K1', station: 'kitchen', status: 'new' })], payments: [], ...more,
});

const branches = [rec('b1', { name: 'Casa' }), rec('b2', { name: 'Mall' })];
export const tables = list(rec('t1', { name: 'T1' }), rec('t2', { name: 'T2' }));
export const open = opener(portal as PortalDefinition, {
  [`GET ${M}/branches`]: list(...branches), [`GET ${M}/tables`]: tables, [`GET ${PUBLIC}/menu/b1`]: menu, [`GET ${PUBLIC}/menu/b2`]: { ...menu, categories: [] },
});
export const one = list(branches[0]!);
