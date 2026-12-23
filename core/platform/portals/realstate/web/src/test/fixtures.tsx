/** Sample answers of the Realstate server, a visit to a page of the portal, and helpers the page tests share. */
import type { PortalDefinition, PortalRecord } from '@dashapp/platform-ui';
import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import type { ComponentType } from 'react';
import { useLocation } from 'react-router-dom';
import { vi } from 'vitest';
import portal from '../../../portal.json';
import type { Booking, Collections, Inventory, Quote, Settings, UnitCard } from '../api.ts';

vi.setConfig({ testTimeout: 60_000 });

export const API = '/api/o/acme/realstate';
export const M = '/api/o/acme/m';

export const record = (id: string, values: Record<string, unknown>): PortalRecord => ({
  id, values, version: 2, createdAt: '2026-01-01T10:00:00Z', updatedAt: '2026-01-01T10:00:00Z', createdBy: 'asha@acme.com', updatedBy: 'asha@acme.com',
} as unknown as PortalRecord);
export const list = (...items: PortalRecord[]) => ({ items, total: items.length, page: 1, pageSize: 100 });

export const unit = (change: Partial<UnitCard> = {}): UnitCard => ({
  id: 'u1', number: 'A-101', floor: 1, status: 'available', kind: 'apartment', configuration: '2bhk', carpetArea: 800, facing: 'east', price: 8_000_000,
  heldBy: '', holdUntil: '', holdNote: '', who: null, booking: '', ...change,
});
export const inventory = (units: UnitCard[] = [unit()], change: Partial<Inventory> = {}): Inventory => ({
  project: { id: 'p1', name: 'Skyline', code: 'SKY', towers: ['A'] },
  towers: [{ name: 'A', floors: [{ floor: 0, units: [] }, { floor: 1, units }] }],
  counts: { available: units.length }, worth: { available: 8_000_000 }, total: units.length, ...change,
});
export const rows = [{ what: 'Base price', amount: 8_000_000, text: '₹80,00,000' }, { what: 'All in', amount: 9_000_000, text: '₹90,00,000' }];
export const quote = (values: Record<string, unknown> = {}, change: Partial<Quote> = {}): Quote => ({
  record: record('q1', { number: 'CS-SKY-0001', status: 'draft', validUntil: '2027-01-10', total: 9_000_000, ...values }), rows,
  ask: { unit: 'u1', buyer: 'b1', plan: 'pl1', discount: 0, discountReason: '', leaveOut: [] },
  unit: { id: 'u1', number: 'A-101', status: 'available', holdFor: '' }, buyer: { id: 'b1', name: 'Asha Rao', email: 'asha@x.test' }, ...change,
});
export const booking = (values: Record<string, unknown> = {}, change: Partial<Booking> = {}): Booking => ({
  record: record('bk1', {
    number: 'BK-SKY-0001', status: 'booked', agreementValue: 8_340_000, total: 9_000_000, collected: 500_000, outstanding: 300_000, refundDue: 0, brokerage: 0, brokerageStatus: 'none',
    loanStatus: 'none', ...values,
  }),
  detail: { allottedOn: '', agreementOn: '', registeredOn: '', cancelledOn: '', keysTo: '', forfeited: 0, brokeragePaidOn: '', log: [{ at: '2026-12-22T10:00:00Z', by: 'asha@acme.com', what: 'Booked' }] },
  unit: { id: 'u1', name: 'A-101', email: '', phone: '' }, project: { id: 'p1', name: 'Skyline', email: '', phone: '' }, buyer: { id: 'b1', name: 'Asha Rao', email: 'a@x.test', phone: '' },
  partner: null, plan: { id: 'pl1', name: 'CLP', email: '', phone: '' },
  dues: [
    record('d1', { title: 'On booking', total: 874_200, paid: 500_000, balance: 374_200, dueOn: '2026-12-22', status: 'partly-paid', demandNumber: 'DL-1' }),
    record('d2', { title: 'On slab', total: 6_000_000, paid: 0, balance: 6_000_000, status: 'upcoming' }),
    record('d3', { title: 'Old', total: 1, paid: 1, balance: 0, status: 'paid' }),
  ],
  receipts: [
    record('r1', { number: 'RC-1', amount: 500_000, receivedOn: '2026-12-22', mode: 'cheque', reference: '123', status: 'received' }),
    record('r2', { number: 'RC-2', amount: 1, receivedOn: '2026-12-22', mode: 'upi', status: 'bounced' }),
  ],
  snags: [], ...change,
});
export const collections = (change: Partial<Collections> = {}): Collections => ({
  dueNow: 100, overdue: 50, next30: 20, toDemand: 2, collectedThisMonth: 500,
  buckets: [{ days: '0-30', amount: 50 }, { days: '31-60', amount: 0 }],
  escrow: [{ project: 'p1', name: 'Skyline', collected: 1000, inEscrow: 600, required: 700, short: 100 }, { project: 'p2', name: 'Lake', collected: 10, inEscrow: 7, required: 7, short: 0 }],
  defaulters: [{ booking: 'bk1', number: 'BK-1', buyer: 'Asha', overdue: 50, days: 40 }],
  recent: [record('r1', { number: 'RC-1', amount: 500, receivedOn: '2026-12-22', status: 'cleared' })], ...change,
});
export const settings = (change: Partial<Settings> = {}): Settings => ({
  holdHours: 48, holdsPerBuyer: 2, leadDays: 90, discountLimit: 2, quoteDays: 15, demandDays: 15, reminderDays: [-3, 0, 7], poLimit: 100000,
  teamEmail: '', company: 'Skyline Homes', address: '', signatory: '', version: 1, leadKeySet: false, ...change,
});

/** The records forms choose from. */
export const CHOICES = {
  [`GET ${M}/projects`]: list(record('p1', { name: 'Skyline' })),
  [`GET ${M}/buyers`]: list(record('b1', { name: 'Asha Rao' })),
  [`GET ${M}/units`]: list(record('u1', { number: 'A-101' })),
  [`GET ${M}/plans`]: list(record('pl1', { name: 'CLP' })),
  [`GET ${M}/quotes`]: list(record('q1', { number: 'CS-SKY-0001', status: 'draft', total: 9_000_000, validUntil: '2027-01-10' })),
  [`GET ${M}/bookings`]: list(record('bk1', { number: 'BK-SKY-0001', status: 'booked', bookedOn: '2026-12-22', total: 9_000_000, collected: 500_000 })),
  [`GET ${M}/leases`]: list(record('l1', { tenant: 'Ravi' })),
};

let place = '';
const Where = () => {
  const { pathname, search } = useLocation();
  place = pathname.replace('/o/acme', '') + search;
  return null;
};
/** Where the portal is now, after `/o/acme`. */
export const here = () => place;

/** Opens a section's page at `path` (`bookings/bk1`) as an admin, or as a member. */
export function open(Page: ComponentType<{ title: string }>, path: string, routes: Record<string, unknown> = {}, role: 'admin' | 'member' = 'admin') {
  const api = mockApi({ ...CHOICES, ...routes });
  const view = renderPage(<><Page title="Page" /><Where /></>, { definition: portal as PortalDefinition, session: sessionAs('realstate', role), path: `/o/acme/${path}` });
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
