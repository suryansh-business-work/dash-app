/** Sample answers of the Bookings server, a visit to a page of the portal, and helpers the page tests share. */
import type { PortalDefinition, PortalRecord } from '@dashapp/platform-ui';
import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import type { ComponentType } from 'react';
import { useLocation } from 'react-router-dom';
import { vi } from 'vitest';
import portal from '../../../portal.json';
import type { Booking, BookingRow, EventPage, EventRow, Plan, Quote, SeriesPage, SettingsPage, Slots, Today } from '../api.ts';

vi.setConfig({ testTimeout: 60_000 });

export const HOUR = 3_600_000;
export const API = '/api/o/acme/bookings';
export const M = '/api/o/acme/m';
/** A moment so many hours from now. */
export const from = (hours: number) => new Date(Date.now() + hours * HOUR).toISOString();

export const record = (id: string, values: Record<string, unknown>): PortalRecord => ({
  id, values, version: 2, createdAt: '2026-01-01T10:00:00Z', updatedAt: '2026-01-01T10:00:00Z', createdBy: 'asha@acme.com', updatedBy: 'asha@acme.com',
} as unknown as PortalRecord);
export const list = (...items: PortalRecord[]) => ({ items, total: items.length, page: 1, pageSize: 100 });

export const row = (change: Partial<BookingRow> = {}): BookingRow => ({
  id: 'b1', number: 'BK-1', kind: 'service', what: 'Haircut', name: 'Ida Moe', guests: 1, startsAt: '2027-03-01T09:00:00Z', endsAt: '2027-03-01T10:00:00Z', timeZone: 'Europe/Berlin', status: 'confirmed', attended: 0,
  payment: 'unpaid', resource: 'r1', with: 'Ben', refundDue: 0, ticketType: '', upiReference: '', ...change,
});
export const eventRow = (change: Partial<EventRow> = {}): EventRow => ({
  id: 'e1', title: 'Yoga', startsAt: '2027-03-01T17:00:00Z', endsAt: '2027-03-01T18:00:00Z', timeZone: 'Europe/Berlin', seats: 10, booked: 3, attended: 1, waiting: 0, minGuests: 5, closesAt: '2027-03-01T15:00:00Z', missing: 2, held: 0, cost: 0, shortfall: 0, ...change,
});
export const today = (change: Partial<Today> = {}): Today => ({
  day: '2027-03-01', timeZone: 'Europe/Berlin', page: true, visits: [], events: [], pending: [], upi: [], refunds: [], refundsDue: 0, atRisk: [], heldAtRisk: 0, lastWeek: 4, weekBefore: 3, load: [], ...change,
});

export const booking = (values: Record<string, unknown> = {}, change: Partial<Booking> = {}): Booking => ({
  record: record('b1', {
    number: 'BK-1', name: 'Ida Moe', what: 'Haircut', kind: 'service', service: 's1', status: 'confirmed', payment: 'unpaid', startsAt: from(48), endsAt: from(49), timeZone: 'UTC', guests: 2, price: 40, discount: 0,
    paid: 0, refunded: 0, refundDue: 0, email: 'ida@example.com', ...values,
  }),
  guests: [{ name: 'Ida Moe', code: 'AAAA2222BBBB3333', came: '' }, { name: '', code: 'CCCC2222DDDD3333', came: '' }], answers: [], policy: { name: 'Standard', lines: ['Free until 24 hours before.'] }, crew: ['Ben'], place: 'Main Street',
  rule: '', fee: 0, partner: null, waitPay: false, waitTeam: false, owed: 0, kept: 0, back: 0, accepted: '', log: [], payments: [], talk: [], link: '', ask: null, outcome: null, invites: [], invitesMost: 1, claims: [], rating: null, ...change,
});

export const plan = (change: Partial<Plan> = {}): Plan => ({
  title: 'Yoga', category: '', description: 'Bring a mat.', image: '', start: '2027-03-01T18:00', minutes: 60, place: 'p1', leader: 'r1', room: 'r2', link: '', seats: 10, minGuests: 0, maxGuests: 4, price: 15, cost: 0, payment: 'at-visit',
  closesHours: 2, policy: '', questions: '', prepare: '', public: true, unlisted: false, linkName: '', types: [], asks: [], approval: false, colour: '', look: '', imageCredit: '', chat: false, ...change,
});
export const event = (values: Record<string, unknown> = {}, change: Partial<EventPage> = {}): EventPage => ({
  record: record('e1', {
    title: 'Yoga', status: 'published', startsAt: from(48), endsAt: from(49), timeZone: 'UTC', seats: 10, booked: 2, waiting: 0, interested: 1, attended: 0, closesAt: from(46), price: 15, ...values,
  }),
  plan: plan(), place: 'Main Street', leader: 'Ben', room: 'Studio', bookings: [], worth: 30, sold: {}, waitlist: [], said: [], rating: { average: 0, count: 0 }, page: 'https://bookings.example.com/p/acme/e/e1', ...change,
});
export const series = (change: Partial<SeriesPage> = {}): SeriesPage => ({
  record: record('x1', { title: 'Yoga', active: true, made: 8 }), plan: plan(), rule: { every: 'week', interval: 1, weekdays: ['mon'], until: '' }, skipped: [],
  ahead: [{ id: 'e1', startsAt: '2027-03-01T17:00:00Z', timeZone: 'UTC', booked: 2, seats: 10, status: 'published' }], ...change,
});
export const slots = (change: Partial<Slots> = {}): Slots => ({
  from: '2027-03-01', until: '2027-03-07', timeZone: 'UTC',
  slots: [{ start: '2027-03-01T09:00:00Z', end: '2027-03-01T10:00:00Z', day: '2027-03-01', time: '09:00', left: 1, price: 40, rule: '' }, { start: '2027-03-01T10:00:00Z', end: '2027-03-01T11:00:00Z', day: '2027-03-01', time: '10:00', left: 3, price: 0, rule: '' }], ...change,
});
export const quote = (change: Partial<Quote> = {}): Quote => ({ each: 40, people: 1, rule: '', discount: 0, coupon: '', fee: 0, total: 40, now: 0, tax: 0, taxRate: 0, taxIncluded: false, ...change });
export const settings = (change: Partial<SettingsPage> = {}): SettingsPage => ({
  page: true, name: '', headline: '', about: '', colour: '#1d4ed8', look: 'auto', shape: 'round', email: '', phone: '', website: '', terms: '', privacyUrl: '', timeZone: '', payNote: '', payLink: '', payOnline: true, holdMinutes: 60, offerHours: 24,
  reminders: [24, 5], whatsapp: false, teamEmail: '', partnerApi: false, seriesDays: 60, nudgeMinutes: 0, ratingHours: 0, upiId: '', tax: { on: false, rate: 18, included: false, number: '' }, version: 3, usedName: 'Acme Corp', usedZone: 'Europe/Berlin', address: 'https://bookings.example.com/p/acme', canEdit: true, ...change,
});

/** The records forms choose from. */
export const CHOICES = {
  [`GET ${M}/services`]: list(record('s1', { name: 'Haircut' })), [`GET ${M}/places`]: list(record('p1', { name: 'Main Street' })), [`GET ${M}/policies`]: list(record('q1', { name: 'Strict' })),
  [`GET ${M}/resources`]: ({ query }: { query: URLSearchParams }) => {
    const all = [record('r1', { name: 'Ben', kind: 'person' }), record('r2', { name: 'Studio', kind: 'room' }), record('r3', { name: 'Projector', kind: 'equipment' })];
    const kind = query.get('f.kind');
    return list(...all.filter((r) => !kind || r.values.kind === kind));
  },
  [`GET ${M}/events`]: list(record('e1', { title: 'Yoga' }), record('e2', { title: 'Pilates' })),
  [`GET ${API}/services/s1/crew`]: { people: ['r1'], rooms: [], equipment: [] }, [`GET ${API}/services/s1/lengths`]: { lengths: [] }, [`GET ${API}/services/s1/slots`]: slots(), [`POST ${API}/quote`]: quote(),
};

let place = '';
const Where = () => {
  const { pathname, search } = useLocation();
  place = pathname.replace('/o/acme', '') + search;
  return null;
};
/** Where the portal is now, after `/o/acme`. */
export const here = () => place;

/** Opens a section's page at `path` (`bookings/b1`) as an admin, or as a member. */
export function open(Page: ComponentType<{ title: string }>, path: string, routes: Record<string, unknown> = {}, role: 'admin' | 'member' = 'admin') {
  const api = mockApi({ ...CHOICES, ...routes });
  const view = renderPage(<><Page title="Page" /><Where /></>, { definition: portal as PortalDefinition, session: sessionAs('bookings', role), path: `/o/acme/${path}` });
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
