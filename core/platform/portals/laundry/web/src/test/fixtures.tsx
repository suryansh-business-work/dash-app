/** Sample answers of the Laundry server, a visit to a page of the portal, and helpers the page tests share. */
import type { PortalDefinition, PortalRecord } from '@dashapp/platform-ui';
import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import type { ComponentType } from 'react';
import { useLocation } from 'react-router-dom';
import { vi } from 'vitest';
import portal from '../../../portal.json';
import type { ItemValues, OrderPage, OrderValues, Rec, TagPage } from '../api.ts';

vi.setConfig({ testTimeout: 60_000 });

export const API = '/api/o/acme/laundry';
export const M = '/api/o/acme/m';

export const record = (id: string, values: Record<string, unknown>, refs: Record<string, string> = {}): PortalRecord => ({
  id, values, version: 1, createdAt: '2026-12-01T10:00:00Z', updatedAt: '2026-12-01T10:00:00Z', createdBy: 'asha@acme.com', updatedBy: 'asha@acme.com', deletedAt: null, source: null,
  refs: Object.fromEntries(Object.entries(refs).map(([k, title]) => [k, { id: `${k}1`, title, deleted: false }])),
});
export const list = (...items: PortalRecord[]) => ({ items, total: items.length, page: 1, pageSize: 200 });

export const order = (values: Partial<OrderValues> = {}): Rec<OrderValues> => record('o1', {
  number: 'AND1024', customer: 'c1', customerName: 'Ida Moe', phone: '+91 98765 43210', branch: 'b1', status: 'received', express: false, pieces: 2, weightKg: 1, dueAt: '2026-12-24T10:00:00Z',
  subtotal: 200, discount: 0, quotaValue: 0, total: 200, paid: 50, due: 150, payment: 'partly', trackCode: 'TRACK1', ...values,
}, { branch: 'Andheri' }) as Rec<OrderValues>;
export const item = (id: string, values: Partial<ItemValues> = {}): Rec<ItemValues> => record(id, {
  tag: `AND1024-0${id.slice(1)}`, order: 'o1', garment: 'g1', service: 's1', stage: 'washing', branch: 'b1', price: 100, weightKg: 0.5, express: false, ...values,
}, { garment: 'Shirt', service: 'Wash and iron' }) as Rec<ItemValues>;
export const orderPage = (values: Partial<OrderValues> = {}, change: Partial<OrderPage> = {}): OrderPage => ({
  order: order(values), items: [item('i1'), item('i2', { stage: 'ready', express: true })], payments: [{ amount: 50, method: 'cash', by: 'asha@acme.com', at: '2026-12-22T10:00:00Z' }], ...change,
});
export const tagPage = (values: Partial<ItemValues> = {}, change: Partial<TagPage> = {}): TagPage => ({
  item: item('i1', values),
  history: [{ tag: 'AND1024-01', from: 'received', to: 'washing', act: 'done', by: 'ravi@acme.com', machine: '', batch: '', note: '', at: '2026-12-22T11:00:00Z' }],
  issues: [record('x1', { title: 'AND1024-01 stain left', kind: 'stain-left', status: 'rework', notes: 'Collar' }) as TagPage['issues'][number]],
  ...change,
});

/** The records forms choose from. */
export const CHOICES = {
  [`GET ${M}/branches`]: list(record('b1', { name: 'Andheri', code: 'AND' }), record('b2', { name: 'Bandra', code: 'BAN' })),
  [`GET ${M}/garments`]: list(record('g1', { name: 'Shirt' })),
  [`GET ${M}/services`]: list(record('s1', { name: 'Wash and iron', code: 'wi' })),
  [`GET ${M}/fabrics`]: list(record('f1', { name: 'Silk' })),
  [`GET ${M}/plans`]: list(record('p1', { name: 'Family 60' })),
  [`GET ${M}/customers`]: list(record('c1', { name: 'Ida Moe', phone: '+91 98765 43210' })),
};

let place = '';
const Where = () => {
  const { pathname, search } = useLocation();
  place = pathname.replace('/o/acme', '') + search;
  return null;
};
/** Where the portal is now, after `/o/acme`. */
export const here = () => place;

/** Opens a section's page at `path` (`orders/o1`) as an admin, or as a member. */
export function open(Page: ComponentType<{ title: string }>, path: string, routes: Record<string, unknown> = {}, role: 'admin' | 'member' = 'admin') {
  const api = mockApi({ ...CHOICES, ...routes });
  const view = renderPage(<><Page title="Page" /><Where /></>, { definition: portal as PortalDefinition, session: sessionAs('laundry', role), path: `/o/acme/${path}` });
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
/** Types a tag into the scanner field named `label` and presses Enter, as a scanner does. */
export function scan(label: Name, tag: string) {
  const input = screen.getByLabelText(label);
  fireEvent.change(input, { target: { value: tag } });
  fireEvent.keyDown(input, { key: 'Enter' });
}
/** The answer of a refused request. */
export const refused = (error: string, fields: Record<string, string> = {}, status = 422) => ({ status, body: { error, fields } });
