/** Sample answers of the Salon server, a visit to a page of the portal, and helpers the page tests share. */
import type { PortalDefinition, PortalRecord } from '@dashapp/platform-ui';
import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import type { ComponentType } from 'react';
import { useLocation } from 'react-router-dom';
import { vi } from 'vitest';
import portal from '../../../portal.json';
import type { AppointmentPage, AppointmentValues, Line } from '../api.ts';

vi.setConfig({ testTimeout: 60_000 });

export const API = '/api/o/acme/salon';
export const M = '/api/o/acme/m';

export const rec = (id: string, values: Record<string, unknown>, titles: Record<string, string> = {}): PortalRecord => ({
  id, values, version: 1, createdAt: '2026-12-01T10:00:00Z', updatedAt: '2026-12-01T10:00:00Z', createdBy: 'asha@acme.com', updatedBy: 'asha@acme.com', deletedAt: null, source: null,
  refs: Object.fromEntries(Object.entries(titles).map(([k, title]) => [k, { id: `${k}1`, title, deleted: false }])),
});
export const list = (...items: PortalRecord[]) => ({ items, total: items.length, page: 1, pageSize: 100 });

/** A moment of 28 December in the browser's zone. */
export const at = (time: string): string => new Date(`2026-12-28T${time}:00`).toISOString();

export const line = (id: string, change: Partial<Line> = {}): Line => ({
  id, appointment: 'a1', service: 's1', what: 'Haircut', staff: 'p1', staffName: 'Asha', startsAt: at('10:00'), endsAt: at('10:30'), status: 'open', price: 500, net: 500, covered: 'client', ...change,
});
export const page = (values: Partial<AppointmentValues> = {}, change: Partial<AppointmentPage> = {}): AppointmentPage => ({
  appointment: rec('a1', {
    number: 'S1001', client: 'c1', clientName: 'Ida Moe', branch: 'b1', what: 'Haircut, Facial', startsAt: at('10:00'), endsAt: at('11:15'), status: 'booked', bookedBy: 'phone', subtotal: 1300, discount: 0,
    total: 1300, tip: 0, paid: 0, due: 1300, payment: 'unpaid', ...values,
  }) as unknown as AppointmentPage['appointment'],
  lines: [line('l1'), line('l2', { what: 'Facial', service: 's2', staff: 'p2', staffName: 'Bela', startsAt: at('10:30'), endsAt: at('11:15'), price: 800, net: 800 })],
  payments: [], ...change,
});

const CHOICES = {
  [`GET ${M}/branches`]: list(rec('b1', { name: 'Main' }), rec('b2', { name: 'Mall' })),
  [`GET ${M}/services`]: list(rec('s1', { name: 'Haircut' }), rec('s2', { name: 'Facial' })),
  [`GET ${M}/staff`]: list(rec('p1', { name: 'Asha' }), rec('p2', { name: 'Bela' })),
  [`GET ${M}/clients`]: list(rec('c1', { name: 'Ida Moe', phone: '+91 98765 43210' })),
  [`GET ${M}/packages`]: list(rec('k1', { name: '5 cuts' })),
  [`GET ${M}/memberships`]: list(rec('m1', { name: 'Club' })),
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
  const view = renderPage(<><Page title="Page" /><Where /></>, { definition: portal as PortalDefinition, session: sessionAs('salon', role), path: `/o/acme/${path}` });
  return { ...view, api };
}

type Name = string | RegExp;
export const click = async (name: Name, role = 'button') => fireEvent.click(await screen.findByRole(role, { name }));
export const type = (label: Name, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
/** Picks `option` in the select named `label`. */
export async function pick(label: Name, option: Name) {
  fireEvent.mouseDown(await screen.findByRole('combobox', { name: label }));
  fireEvent.click(await within(await screen.findByRole('listbox')).findByRole('option', { name: option }));
}
/** Finds a record in the field that searches while typing. */
export async function find(label: Name, option: Name) {
  const input = await screen.findByRole('combobox', { name: label });
  fireEvent.mouseDown(input);
  fireEvent.change(input, { target: { value: 'Ida' } });
  fireEvent.click(await screen.findByRole('option', { name: option }));
}
/** Answers the question that is open. */
export const answer = async (name: Name) => fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name }));
export const refused = (error: string, status = 409) => ({ status, body: { error } });
/** An answer that comes only when `come` is called. */
export function late(body: unknown) {
  let come = () => {};
  const answered = new Promise((done) => { come = () => done(body); });
  return { route: () => answered, come: () => come() };
}
