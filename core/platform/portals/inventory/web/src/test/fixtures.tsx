/** Sample answers of the Inventory server, and a visit to a page of the portal. */
export { answer, click, here, list, pick, rec, refused, type } from '@dashapp/platform-ui/testing';
import type { PortalDefinition } from '@dashapp/platform-ui';
import { list, opener, rec } from '@dashapp/platform-ui/testing';
import { vi } from 'vitest';
import portal from '../../../portal.json';
import type { CountPage, ItemPage, OrderPage, StockItem } from '../api.ts';

vi.setConfig({ testTimeout: 60_000 });

export const API = '/api/o/acme/inventory';
export const M = '/api/o/acme/m';

export const rice = (change: Partial<StockItem> = {}): StockItem => ({ id: 'i1', name: 'Rice', sku: 'R1', barcode: '890123', category: 'ingredients', unit: 'kg', quantity: 4, cost: 50, worth: 200, low: true, reorderAt: 5, supplier: 'p1', ...change });
export const salt = rice({ id: 'i2', name: 'Salt', sku: '', barcode: '', category: '', quantity: 10, cost: 10, worth: 100, low: false });

export const itemPage = (values: Record<string, unknown> = {}, more: Partial<ItemPage> = {}): ItemPage => ({
  item: rec('i1', { name: 'Rice', sku: 'R1', unit: 'kg', onHand: 4, cost: 50, worth: 200, low: true, reorderAt: 5, ...values }, { supplier: 'Farm' }),
  levels: [rec('l1', { store: 's2', quantity: 1 }, { store: 'Shed' }), rec('l2', { store: 's1', quantity: 3, countedAt: '2026-12-24T10:00:00Z' }, { store: 'Shop' })],
  moves: [rec('m1', { kind: 'received', quantity: 5, worth: 250 }, { store: 'Shop' }), rec('m2', { kind: 'used', quantity: -1, worth: 50, note: 'Lunch' }, { store: 'Shop' })],
  ...more,
});

export const orderPage = (values: Record<string, unknown> = {}): OrderPage => ({
  order: rec('o1', { number: 'PO1001', supplier: 'p1', supplierName: 'Farm', status: 'draft', lines: 2, total: 470, received: 0, expectedOn: '2026-12-27', ...values }, { store: 'Shop' }),
  lines: [rec('n1', { label: 'Rice', unit: 'kg', quantity: 10, received: 4, price: 45, total: 450 }), rec('n2', { label: 'Salt', unit: 'kg', quantity: 2, received: 2, price: 10, total: 20 })],
  invoices: [invoice()],
});

export const invoice = (values: Record<string, unknown> = {}) => rec('v1', {
  label: 'Invoice F-7 for PO1001', number: 'F-7', supplierName: 'Farm', order: 'o1', status: 'submitted', amount: 590, tax: 90, currency: 'USD', worth: 47200, date: '2026-12-20', dueOn: '2027-01-20', sentBy: 'Ida', sentAt: '2026-12-21T10:00:00Z',
  file: { id: 'f1', name: 'f-7.pdf', mime: 'application/pdf', size: 9 }, ...values,
}, { order: 'PO1001', supplier: 'Farm' });
export const contact = (id: string, values: Record<string, unknown> = {}) => rec(id, { name: 'Ida', email: 'ida@farm.test', supplier: 'p1', status: 'active', signedInAt: '2026-12-21T10:00:00Z', ...values }, { supplier: 'Farm' });

export const countPage = (values: Record<string, unknown> = {}, counted: Record<string, unknown> = {}): CountPage => ({
  count: rec('c1', { label: 'Shop 2026-12-24', status: 'open', items: 2, different: 0, lost: 0, found: 0, ...values }, { store: 'Shop' }),
  lines: [rec('n1', { label: 'Rice', unit: 'kg', expected: 4, ...counted }), rec('n2', { label: 'Salt', unit: 'kg', expected: 10 })],
});

export const open = opener(portal as PortalDefinition, {
  [`GET ${M}/stores`]: list(rec('s1', { name: 'Shop' }), rec('s2', { name: 'Shed' })), [`GET ${M}/suppliers`]: list(rec('p1', { name: 'Farm' })), [`GET ${API}/stock`]: { items: [rice(), salt] },
});
