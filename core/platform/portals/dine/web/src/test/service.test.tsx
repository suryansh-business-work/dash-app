import { dayOf } from '@dashapp/platform-ui';
import { screen, waitFor, within } from '@testing-library/react';
import { vi } from 'vitest';
import type { FloorTable, Settings, TeamDish } from '../api.ts';
import { custom } from '../custom.tsx';
import { hurry, waited } from '../Kitchen.tsx';
import { marginTone } from '../Menu.tsx';
import { answer, API, click, here, list, M, open, pick, rec, refused, type } from './fixtures.tsx';

const table = (change: Partial<FloorTable> = {}): FloorTable => ({ id: 't1', name: 'T1', branch: 'b1', area: 'indoor', seats: 4, status: 'busy', call: '', calledAt: '', code: 'abcdefabcdef', orders: [], next: null, ...change });

describe('the tables', () => {
  const Floor = custom.floor!;
  it('shows who sits where and what they ask for', async () => {
    const { api } = open(Floor, 'floor', {
      [`GET ${API}/floor`]: { tables: [
        table({ call: 'bill', calledAt: '2026-12-24T10:00:00Z', orders: [{ id: 'o1', number: 'D1001', status: 'served', total: 328, due: 328 }] }),
        table({ id: 't2', name: 'T2', area: 'terrace', status: 'cleaning', next: { id: 'r1', name: 'Ida', startsAt: '2026-12-24T12:00:00Z', guests: 2 } }),
      ] },
      [`POST ${API}/tables/t1`]: {}, [`POST ${API}/tables/t2`]: refused('Not now.'),
    });
    expect(await screen.findByText(/^The bill since/)).toBeInTheDocument();
    expect(screen.getByText(/^Ida at .*, 2 guests$/)).toBeInTheDocument();
    await click('Done');
    await waitFor(() => expect(api.to(`POST ${API}/tables/t1`)[0]!.body).toEqual({ set: 'answered' }));
    await click('It is free');
    expect(await screen.findByText('Not now.')).toBeInTheDocument();
    await pick('Area', 'Terrace');
    expect(here()).toBe('/floor?area=terrace');
    expect(screen.queryByText('T1')).not.toBeInTheDocument();
    await click('New order');
    expect(here()).toBe('/orders/new?branch=b1&table=t2');
  });

  it('opens the order of a table', async () => {
    open(Floor, 'floor?branch=b1', { [`GET ${API}/floor`]: { tables: [table({ orders: [{ id: 'o1', number: 'D1001', status: 'served', total: 328, due: 328 }] })] } });
    await click(/^D1001/);
    expect(here()).toBe('/orders/o1');
  });

  it('prints the codes, and owners make a new one', async () => {
    const print = vi.spyOn(window, 'print').mockImplementation(() => {});
    const { api } = open(Floor, 'floor', { [`GET ${API}/floor`]: { tables: [table()] }, [`POST ${API}/tables/t1`]: {} });
    await click('QR codes');
    expect(await screen.findByRole('img', { name: 'QR code of T1' })).toBeInTheDocument();
    await click('Print');
    expect(print).toHaveBeenCalled();
    await click('New code');
    await answer('Cancel');
    await click('New code');
    await answer('Make it');
    await waitFor(() => expect(api.to(`POST ${API}/tables/t1`)[0]!.body).toEqual({ set: 'renew' }));
    await click('Back to the tables');
    expect(here()).toBe('/floor');
  });

  it('gives members no new codes, and says when there are no tables', async () => {
    const { api } = open(Floor, 'floor/codes?branch=b1', { [`GET ${API}/floor`]: { tables: [table()] } }, 'member');
    await screen.findByRole('img', { name: 'QR code of T1' });
    expect(screen.queryByRole('button', { name: 'New code' })).not.toBeInTheDocument();
    api.set(`GET ${API}/floor`, { tables: [] });
    await click('Back to the tables');
    expect(here()).toBe('/floor?branch=b1');
    open(Floor, 'floor', { [`GET ${API}/floor`]: { tables: [] } });
    expect(await screen.findByText(/^No tables yet/)).toBeInTheDocument();
  });
});

describe('the kitchen', () => {
  const Kitchen = custom.kitchen!;
  it('moves tickets on and takes them back', async () => {
    const sentAt = new Date().toISOString();
    const { api } = open(Kitchen, 'kitchen', {
      [`GET ${API}/kitchen`]: { tickets: [rec('k1', { number: 'K1', place: 'T1', status: 'new', items: '1 × Pizza', note: 'Fast', recalled: true, sentAt }), rec('k2', { number: 'K2', place: 'takeaway', status: 'ready', items: '1 × Naan', sentAt })] },
      [`POST ${API}/tickets/k1/bump`]: {}, [`POST ${API}/tickets/k2/recall`]: refused('This order already left.'),
    });
    await click('Start');
    await waitFor(() => expect(api.to(`POST ${API}/tickets/k1/bump`)).toHaveLength(1));
    expect(screen.getByText('Make it again')).toBeInTheDocument();
    await click('Not right yet');
    expect(await screen.findByText('This order already left.')).toBeInTheDocument();
    await pick('Station', 'Tandoor');
    expect(here()).toBe('/kitchen?station=tandoor');
    await waitFor(() => expect(api.to(`GET ${API}/kitchen`).at(-1)!.query.get('station')).toBe('tandoor'));
  });

  it('says when there is nothing to make, and which tickets wait long', async () => {
    open(Kitchen, 'kitchen', { [`GET ${API}/kitchen`]: { tickets: [] } });
    expect(await screen.findByText('Nothing to make.')).toBeInTheDocument();
    expect(waited('2026-12-24T10:00:00Z', Date.parse('2026-12-24T10:12:30Z'))).toBe(12);
    expect([5, 12, 25].map(hurry)).toEqual(['neutral', 'warn', 'bad']);
  });
});

describe('the menu', () => {
  const dish = (change: Partial<TeamDish> = {}): TeamDish => ({ id: 'd1', name: 'Pizza', category: 'mains', diet: 'veg', price: 200, available: true, cost: 60, marginPercent: 70, ...change });
  it('turns dishes off and on, and shows what is left', async () => {
    const { api } = open(custom.menu!, 'menu', {
      [`GET ${API}/menu`]: { dishes: [dish(), dish({ id: 'd2', name: 'Cola', available: false, cost: null, marginPercent: null })] },
      [`POST ${API}/menu/d1`]: {}, [`POST ${API}/menu/d2`]: refused('Try again.'), [`GET ${M}/dishes`]: list(rec('d1', { name: 'Pizza' })),
    });
    expect(await screen.findByText('70%')).toBeInTheDocument();
    expect(screen.getByText('No recipe')).toBeInTheDocument();
    await click('Pizza is available', 'switch');
    await waitFor(() => expect(api.to(`POST ${API}/menu/d1`)[0]!.body).toEqual({ available: false }));
    expect(await screen.findByText('Nobody can order it now.')).toBeInTheDocument();
    await click('Cola is available', 'switch');
    expect(await screen.findByText('Try again.')).toBeInTheDocument();
    await click('Change the menu');
    expect(await screen.findByText('Pizza')).toBeInTheDocument();
    await click('Back to the menu');
    expect(here()).toBe('/menu');
    expect([20, 50, 80].map(marginTone)).toEqual(['bad', 'warn', 'good']);
  });
});

describe('reservations', () => {
  it('keeps a table at a free time, and says what became of it', async () => {
    const booked = rec('r1', { name: 'Ida', phone: '9876543210', startsAt: '2026-12-25T14:30:00Z', guests: 2, status: 'booked' }, { table: 'T1' });
    const { api } = open(custom.reservations!, 'reservations', {
      [`GET ${M}/reservations`]: list(booked, rec('r2', { ...booked.values, name: 'Bo', status: 'seated' })), [`GET ${API}/free`]: { day: '2026-12-25', times: [{ at: '2026-12-25T14:30:00Z', time: '20:00' }] },
      [`POST ${API}/reservations`]: refused('No table is free then.'), [`POST ${API}/reservations/r1`]: {},
    });
    await pick(/^Restaurant/, 'Casa');
    await waitFor(() => expect(api.to(`GET ${API}/free`).at(-1)!.query.get('guests')).toBe('2'));
    expect(api.to(`GET ${API}/free`)[0]!.query.get('day')).toBe(dayOf(new Date()));
    await pick(/^Time/, '20:00');
    type(/^Name/, 'Ida');
    type(/^Phone(?!.*code)/, '9876543210');
    await click('Keep a table');
    expect(await screen.findByText('No table is free then.')).toBeInTheDocument();
    api.set(`POST ${API}/reservations`, booked);
    await click('Keep a table');
    await waitFor(() => expect(api.to(`POST ${API}/reservations`).at(-1)!.body).toMatchObject({ branch: 'b1', guests: 2, startsAt: '2026-12-25T14:30:00Z', name: 'Ida' }));
    await waitFor(() => expect(screen.getByLabelText(/^Name/)).toHaveValue(''));
    api.set(`GET ${API}/free`, { day: '2026-12-25', times: [] });
    await pick(/^Restaurant/, 'Mall');
    expect(await screen.findByText('No table is free on this day.')).toBeInTheDocument();

    for (const [button, status] of [['Seated', 'seated'], ['Did not come', 'no-show']] as const) {
      await click(button);
      await waitFor(() => expect(api.to(`POST ${API}/reservations/r1`).at(-1)!.body).toEqual({ status }));
    }
    const row = within(screen.getByRole('table', { name: 'Reservations' }));
    row.getByRole('button', { name: 'Cancel' }).click();
    await answer('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    row.getByRole('button', { name: 'Cancel' }).click();
    api.set(`POST ${API}/reservations/r1`, refused('It was answered.'));
    await answer('Cancel it');
    await waitFor(() => expect(api.to(`POST ${API}/reservations/r1`).at(-1)!.body).toEqual({ status: 'cancelled' }));
  });
});

describe('the rules', () => {
  const rules: Settings = { autoAccept: false, taxIncluded: false, payOnline: false, cashOnDelivery: true, tableMinutes: 90, mostGuests: 10, remindHours: 3, notifyGuests: true, savedAt: '', savedBy: '' };
  it('are saved by owners and read by members', async () => {
    const { api, unmount } = open(custom.settings!, 'settings', { [`GET ${API}/settings`]: rules, [`PUT ${API}/settings`]: refused('Not saved.') });
    await click(/pay online/, 'switch');
    type(/^Minutes a reservation/, '5');
    await click('Save');
    expect(await screen.findByText('Use 15 to 600.')).toBeInTheDocument();
    type(/^Minutes a reservation/, '120');
    await click('Save');
    expect(await screen.findByText('Not saved.')).toBeInTheDocument();
    api.set(`PUT ${API}/settings`, rules);
    api.set(`GET ${API}/settings`, { ...rules, savedAt: '2026-12-24T10:00:00Z', savedBy: 'asha@acme.com' });
    await click('Save');
    expect(await screen.findByText(/by asha@acme.com/)).toBeInTheDocument();
    expect(api.to(`PUT ${API}/settings`).at(-1)!.body).toEqual({ autoAccept: false, taxIncluded: false, payOnline: true, cashOnDelivery: true, tableMinutes: 120, mostGuests: 10, remindHours: 3, notifyGuests: true });
    unmount();
    open(custom.settings!, 'settings', { [`GET ${API}/settings`]: rules }, 'member');
    expect(await screen.findByText('Only owners and admins change these.')).toBeInTheDocument();
    expect(await screen.findByRole('button', { name: 'Save' })).toBeDisabled();
  });
});
