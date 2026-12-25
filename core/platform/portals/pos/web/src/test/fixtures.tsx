/** Sample answers of the Counter POS server, a visit to a page of the portal, and helpers the page tests share. */
import type { PortalDefinition, PortalRecord } from '@dashapp/platform-ui';
import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import type { ComponentType } from 'react';
import { useLocation } from 'react-router-dom';
import { vi } from 'vitest';
import portal from '../../../portal.json';
import type { Catalog, Sale, Shift } from '../api.ts';

vi.setConfig({ testTimeout: 60_000 });

export const API = '/api/o/acme/pos';
export const M = '/api/o/acme/m';

export const record = (id: string, values: Record<string, unknown>): PortalRecord => ({
  id, values, version: 2, createdAt: '2026-01-01T10:00:00Z', updatedAt: '2026-01-01T10:00:00Z', createdBy: 'asha@acme.com', updatedBy: 'asha@acme.com',
} as unknown as PortalRecord);
export const list = (...items: PortalRecord[]) => ({ items, total: items.length, page: 1, pageSize: 100 });

export const tea = { id: 'i1', name: 'Tea', sku: 'T1', price: 100, unit: 'pcs', category: 'general', tax: 'gst-5' };
export const cake = { id: 'i2', name: 'Cake', sku: 'C1', price: 250, unit: 'pcs', category: 'general', tax: '' };
export const rules = {
  shopName: 'Corner Cafe', address: 'Main street', phone: '12345', taxNumber: 'TAX1', defaultTax: '', discountLimit: 10, requireShift: true, receiptFooter: 'Thank you', orderLink: '', version: 1,
  tableService: true, qrOrdering: true, payOnline: false, tellGuests: false, utcOffset: '+05:30', cashFloat: 100, printer: '', counterQr: false, paper: '80' as const, autoReceipt: false,
};
export const catalog = (change: Partial<Catalog> = {}): Catalog => ({
  items: [tea, cake], taxes: [{ name: 'gst-5', rate: 5, inclusive: false }], registers: [{ id: 'r1', name: 'Till 1', outlet: 'o1' }, { id: 'r2', name: 'Till 2', outlet: 'o1' }],
  paymentTypes: ['cash', 'card', 'upi'], rules, currency: 'INR', ...change,
});
export const shift = (values: Record<string, unknown> = {}, change: Partial<Shift> = {}): Shift => ({
  id: 'sh1', version: 1, values: { title: 'Till 1 · 2026-12-22', register: 'r1', staff: 'st1', status: 'open', openedAt: '2026-12-22T09:00:00Z', openingCash: 100, ...values } as Shift['values'], expected: 100, ...change,
});
export const sale = (values: Record<string, unknown> = {}, change: Partial<Sale> = {}): Sale => ({
  id: 'sa1', version: 1,
  values: {
    number: 'BILL-00001', status: 'completed', soldAt: '2026-12-22T10:00:00Z', customerName: 'Ida', customerPhone: '', subtotal: 450, discount: 0, tax: 10, total: 460, refunded: 0, cash: 460,
    paymentType: 'cash', coupon: '', approvedBy: '', offline: false, register: 'r1', shift: 'sh1', items: '', ...values,
  } as Sale['values'],
  detail: { lines: [{ item: 'i1', name: 'Tea', unit: 'pcs', qty: 2, price: 100, gross: 200, discount: 0, taxName: 'gst-5', rate: 5, tax: 10, total: 210 }], payments: [{ type: 'cash', amount: 460, tendered: 500, reference: '' }], change: 40, warnings: [] },
  rules, refunds: [], ...change,
});

/** The records forms choose from, and what every page asks. */
export const CHOICES = {
  [`GET ${M}/staff`]: list(record('st1', { name: 'Carl', role: 'cashier', active: true, pinSet: true }), record('st2', { name: 'Mina', role: 'manager', active: true, pinSet: false }), record('st3', { name: 'Old', role: 'cashier', active: false })),
  [`GET ${API}/managers`]: { managers: [{ id: 'st2', name: 'Mina' }] },
};

let place = '';
const Where = () => {
  const { pathname, search } = useLocation();
  place = pathname.replace('/o/acme', '') + search;
  return null;
};
/** Where the portal is now, after `/o/acme`. */
export const here = () => place;

/** Opens a section's page at `path` as an admin, or as a member. */
export function open(Page: ComponentType<{ title: string }>, path: string, routes: Record<string, unknown> = {}, role: 'admin' | 'member' = 'admin') {
  const api = mockApi({ ...CHOICES, ...routes });
  const view = renderPage(<><Page title="Page" /><Where /></>, { definition: portal as PortalDefinition, session: sessionAs('pos', role), path: `/o/acme/${path}` });
  return { ...view, api };
}

type Name = string | RegExp;
export const click = (name: Name, role = 'button') => fireEvent.click(screen.getByRole(role, { name }));
export const press = async (name: Name, role = 'button') => fireEvent.click(await screen.findByRole(role, { name }));
export const type = (label: Name, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
/** Picks `option` in the select named `label`. */
export async function pick(label: Name, option: Name) {
  fireEvent.mouseDown(await screen.findByRole('combobox', { name: label }));
  fireEvent.click(await within(await screen.findByRole('listbox')).findByRole('option', { name: option }));
}
export const dialog = async () => within(await screen.findByRole('dialog'));
