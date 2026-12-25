/** Sample answers of the booking page's API, and a visit to one of its addresses. */
import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, render, screen } from '@testing-library/react';
import { vi } from 'vitest';
import { BookingApp } from '../public/BookingApp.tsx';
import type { EventCard, EventFacts, Facts, Mine, Service } from '../public/page.ts';
import { click, from, quote, slots, type } from './fixtures.tsx';

export const BASE = '/api/public/bookings/acme';
export const GET = (path: string) => `GET ${BASE}${path}`;
export const POST = (path: string) => `POST ${BASE}${path}`;

export const policy = { name: 'Standard', lines: ['Free until 24 hours before.'], text: '' };
export const service = (change: Partial<Service> = {}): Service => ({
  id: 's1', name: 'Haircut', category: '', description: 'Wash and cut.', image: null, duration: 60, lengths: [], seats: 1, maxGuests: 1, price: 40, fee: 0, perPerson: false, payment: 'at-visit', approval: false, invites: 0, place: 'p1', online: false,
  timeZone: 'UTC', people: [], questions: [], policy, until: '2099-12-31', ...change,
});
export const facts = (change: Partial<Facts> = {}): Facts => ({
  name: 'Acme Studio', logo: false, headline: '', about: '', colour: '#1d4ed8', look: 'auto', shape: 'round', email: '', phone: '', website: '', terms: '', privacyUrl: '', timeZone: 'UTC', currency: 'EUR', taxExtra: '', services: [service()],
  places: [{ id: 'p1', name: 'Main Street', address: '1 Main Street', city: 'Berlin', phone: '', map: '', directions: '', facilities: [] }], serviceCategories: [], eventCategories: [], cancelReasons: [], ...change,
});
export const card = (change: Partial<EventCard> = {}): EventCard => ({
  id: 'e1', title: 'Yoga', category: '', description: 'Bring a mat.', image: null, startsAt: from(48), endsAt: from(49), closesAt: from(46), timeZone: 'UTC', place: 'p1', leader: null, room: null, left: 5, maxGuests: 3, price: 15,
  payment: 'at-visit', open: true, interested: 0, types: [], ...change,
});
export const eventFacts = (change: Partial<EventFacts> = {}): EventFacts => ({ ...card(), status: 'published', approval: false, questions: [], policy, prepare: '', colour: '', look: '', imageCredit: '', ...change });
export const events = (...all: EventCard[]) => ({ total: all.length, pageSize: 24, events: all });
export const mine = (change: Partial<Mine> = {}): Mine => ({
  number: 'BK-1', kind: 'service', what: 'Haircut', service: 's1', event: '', ticketType: '', startsAt: from(48), endsAt: from(49), timeZone: 'UTC', place: 'p1', with: 'Ben', name: 'Ida Moe', email: 'ida@example.com', phone: '',
  guests: [{ name: 'Ida Moe', code: 'AAAA2222BBBB3333', qr: ['101', '010', '101'], came: false }], status: 'confirmed', price: 40, discount: 0, fee: 0, paid: 0, refunded: 0, refundDue: 0, payment: 'unpaid', owed: 0, holdUntil: '', payNote: '', payLink: null,
  waitTeam: false, canCancel: true, back: 0, canMove: true, policy, prepare: '', link: '', cancelNote: '', payPage: { on: false, status: 'none', url: '' }, tax: 0, taxName: 'Tax', taxRate: null, upi: { code: '', id: '', amount: 0, waiting: null, rejected: null }, chat: false, canRate: false, rating: null, invites: [], invitesMost: 0,
  talk: [], ...change,
});

/** Opens an address of the booking page of "acme". */
export function visit(path: string, routes: Record<string, unknown> = {}, page: Partial<Facts> = {}) {
  window.scrollTo = vi.fn() as unknown as typeof window.scrollTo;
  window.history.pushState({}, '', `/p/acme${path}`);
  const api = mockApi({
    [GET('')]: facts(page), [GET('/events')]: events(), [GET('/slots')]: slots(), [POST('/quote')]: quote(), [POST('/code')]: { ticket: 't1' }, [POST('/verify')]: { proof: 'proof1' }, [POST('/view')]: { ok: true }, ...routes,
  });
  return { api, ...render(<BookingApp org="acme" />) };
}
export const here = () => window.location.pathname.replace('/p/acme', '') + window.location.hash;

/** Shows that an address is theirs. */
export async function prove(email = 'ida@example.com') {
  fireEvent.change(await screen.findByLabelText(/^Email/), { target: { value: email } });
  click('Send me a code');
  await screen.findByText(email);
  type(/^Code/, '123 456');
  click('Confirm');
}
