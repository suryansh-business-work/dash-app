import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { vi } from 'vitest';
import type { Board, Floor, Live as LiveData } from '../api.ts';
import { FloorPage, tableSchema } from '../Floor.tsx';
import { choicesProblem, since, tone } from '../food.ts';
import { Kitchen } from '../Kitchen.tsx';
import { Live } from '../Live.tsx';
import { MenuPage, menuItemSchema } from '../Menu.tsx';
import { Requests, taskSchema } from '../Requests.tsx';
import { API, click, dialog, here, list, M, open, pick, press, record, type } from './fixtures.tsx';

const photo = { id: 'f1', name: 'tea.png', mime: 'image/png', size: 10 };

describe('what the table-service pages check', () => {
  it('reads sizes, extras and hours as the server does', () => {
    expect(choicesProblem('Small\nLarge | 40\n\n Honey|5.5 ')).toBeNull();
    expect(choicesProblem('Large | x')).toBe('“Large | x”: write name | price added, like Large | 40.');
    expect(choicesProblem(' | 4')).toBe('“| 4”: give it a name of at most 60 characters.');
    expect(choicesProblem('Large\nlarge | 2')).toBe('“large” is there twice.');
    expect(since(0)).toBe('just now');
    expect(since(7)).toBe('7 min');
    expect(tone('busy')).toBe('warn');
    expect(tone('unknown')).toBeUndefined();
    const item = { name: 'Tea', price: '10', category: '', station: '', description: '', variants: 'Large | x', modifiers: '', availableFrom: '7.30', availableTo: '23:59', onMenu: true, photo: [] };
    expect(checkForm(menuItemSchema, item).errors).toEqual({ variants: '“Large | x”: write name | price added, like Large | 40.', availableFrom: 'Use a time like 07:30.' });
    expect(checkForm(menuItemSchema, { ...item, name: '', price: '-1', variants: '', availableFrom: '' }).errors).toEqual({ name: 'Name the item.', price: 'Use 0 or more' });
    expect(checkForm(tableSchema, { name: '', area: '', kind: '', seats: '501' }).errors).toEqual({ name: 'Name the table.', kind: 'Choose what it is.', seats: 'Use 0 to 500' });
    expect(checkForm(taskSchema, { table: '', kind: '', note: '' }).errors).toEqual({ table: 'Choose the table.', kind: 'Choose what is needed.' });
  });
});

describe('the menu', () => {
  const items = list(
    record('i1', { name: 'Tea', price: 20, category: 'general', station: 'drinks', onMenu: true, availableFrom: '07:00', photo }),
    record('i2', { name: 'Cake', price: 50, onMenu: false }),
    record('i3', { name: 'Soup', price: 80, category: 'general', availableTo: '22:00', photo: [photo], onMenu: true }),
  );
  const routes = { [`GET ${M}/items`]: items, [`PUT ${M}/items/i1`]: {}, [`PUT ${M}/items/i2`]: {}, [`POST ${M}/items`]: { id: 'i9' } };

  it('lists items by category, takes them off and edits them', async () => {
    const { api } = open(MenuPage, 'menu', routes);
    expect(await screen.findByText('No category')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Tea' })).toHaveAttribute('src', '/api/o/acme/files/f1');
    expect(screen.getByText(/Drinks · 07:00–24:00/)).toBeInTheDocument();
    expect(screen.getByText(/00:00–22:00/)).toBeInTheDocument();
    fireEvent.click(screen.getAllByRole('button', { name: 'Take off' })[0]!);
    await waitFor(() => expect(api.to(`PUT ${M}/items/i1`)).toHaveLength(1));
    expect(api.to(`PUT ${M}/items/i1`)[0]!.body).toMatchObject({ values: { onMenu: false }, version: 2 });
    click('Put on');
    await waitFor(() => expect(api.to(`PUT ${M}/items/i2`)).toHaveLength(1));
    fireEvent.click(screen.getAllByRole('button', { name: 'Edit' })[0]!);
    const d = await dialog();
    fireEvent.change(d.getByLabelText(/^Name/), { target: { value: 'Green tea' } });
    fireEvent.click(d.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${M}/items/i1`)).toHaveLength(2));
    expect(api.to(`PUT ${M}/items/i1`)[1]!.body).toMatchObject({ values: { name: 'Green tea', photo: { id: 'f1' }, station: 'drinks' } });
  });

  it('adds an item, and says what is wrong with its sizes', async () => {
    const { api } = open(MenuPage, 'menu', routes);
    await press('New menu item');
    type(/^Name/, 'Pizza');
    type(/^Price/, '200');
    type(/^Sizes/, 'Large | x');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('“Large | x”: write name | price added, like Large | 40.')).toBeInTheDocument();
    type(/^Sizes/, 'Large | 40');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`POST ${M}/items`)).toHaveLength(1));
    expect(api.to(`POST ${M}/items`)[0]!.body).toMatchObject({ values: { name: 'Pizza', price: 200, variants: 'Large | 40', onMenu: true, photo: null, active: true } });
  });

  it('is only read by members, and says when it is empty', async () => {
    open(MenuPage, 'menu', { [`GET ${M}/items`]: list() }, 'member');
    expect(await screen.findByText('Nothing is on the menu yet.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'New menu item' })).not.toBeInTheDocument();
  });
});

const t1 = {
  id: 't1', version: 1, name: 'T1', area: 'inside', kind: 'table', seats: 4, x: 10, y: 10, status: 'busy', due: 120, since: '2026-12-22T10:00:00Z',
  orders: [{ id: 'o1', number: 'ORD-00001', status: 'open', total: 120 }], calls: [{ id: 'r1', kind: 'water', title: 'Water', note: 'cold' }],
};
const r1 = { ...t1, id: 'r2', name: 'R1', area: 'outside', kind: 'room', seats: 2, status: 'free', due: 0, orders: [], calls: [] };
const floor: Floor = { areas: [{ value: 'inside', label: 'Inside' }, { value: 'outside', label: 'Outside' }], tables: [t1, r1] };

describe('the floor', () => {
  const routes = {
    [`GET ${API}/floor`]: floor, [`POST ${API}/tables/t1/status`]: {}, [`POST ${API}/tables/t1/qr`]: { url: 'https://pos.example/s/tok', table: 'T1' },
    [`POST ${API}/requests/r1/done`]: {}, [`POST ${API}/tables/r2/place`]: {}, [`POST ${M}/tables`]: { id: 't9' },
  };
  const tap = (name: RegExp) => {
    const b = screen.getByRole('button', { name });
    fireEvent.pointerDown(b);
    fireEvent.pointerUp(b);
  };

  it('shows tables by area, with their orders, calls, status and QR', async () => {
    const print = vi.fn();
    vi.stubGlobal('print', print);
    const { api } = open(FloorPage, 'floor', routes);
    expect(await screen.findByText('1 calling')).toBeInTheDocument();
    expect(screen.getByText(/Inside · 1 open/)).toBeInTheDocument();
    await pick(/^Area/, 'Outside');
    expect(screen.queryByRole('button', { name: /^T1/ })).not.toBeInTheDocument();
    await pick(/^Area/, 'All areas');
    tap(/^T1/);
    expect(await screen.findByText(/4 seats · .*120.* not billed/)).toBeInTheDocument();
    await pick(/^Status/, 'Cleaning');
    await waitFor(() => expect(api.to(`POST ${API}/tables/t1/status`)[0]!.body).toEqual({ status: 'cleaning' }));
    click('Done');
    await waitFor(() => expect(api.to(`POST ${API}/requests/r1/done`)).toHaveLength(1));
    click('Show the QR');
    expect(await screen.findByText('https://pos.example/s/tok')).toBeInTheDocument();
    click('Make a new QR');
    await waitFor(() => expect(api.to(`POST ${API}/tables/t1/qr`)[1]!.body).toEqual({ renew: true }));
    click('Print');
    expect(print).toHaveBeenCalled();
    click(/^ORD-00001/);
    expect(here()).toBe('/orders/o1');
    click('Start an order here');
    expect(here()).toBe('/orders?table=t1');
  });

  it('moves a table where it is dragged, and adds a table', async () => {
    const { api } = open(FloorPage, 'floor', routes);
    const plan = await screen.findByLabelText('Floor plan');
    fireEvent.pointerMove(plan, { clientX: 5, clientY: 5 });
    const room = screen.getByRole('button', { name: /^R1/ });
    fireEvent.pointerDown(room);
    fireEvent.pointerMove(plan, { clientX: 50, clientY: 30 });
    fireEvent.pointerUp(screen.getByRole('button', { name: /^R1/ }));
    await waitFor(() => expect(api.to(`POST ${API}/tables/r2/place`)).toHaveLength(1));
    expect(api.to(`POST ${API}/tables/r2/place`)[0]!.body).toEqual({ x: 95, y: 95 });
    click('New table');
    type(/^Name/, 'T2');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(api.to(`POST ${M}/tables`)).toHaveLength(1));
    expect(api.to(`POST ${M}/tables`)[0]!.body).toEqual({ values: { name: 'T2', area: '', kind: 'table', seats: 4, status: 'free', active: true, x: 5, y: 5 } });
  });

  it('lets members look but not move tables or make a new QR', async () => {
    const { api } = open(FloorPage, 'floor', routes, 'member');
    tap(await screen.findByRole('button', { name: /^R1/ }).then(() => /^R1/));
    expect(await screen.findByText('2 seats')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Make a new QR' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'New table' })).not.toBeInTheDocument();
    expect(api.to(`POST ${API}/tables/r2/place`)).toHaveLength(0);
  });
});

describe('calls and tasks', () => {
  it('are answered and added', async () => {
    const requests = list(
      record('r1', { title: 'Water', kind: 'water', table: 't1', from: 'guest', note: 'cold', status: 'open' }),
      record('r2', { title: 'Clear the table', kind: 'clear', table: 't1', from: 'system', status: 'done', doneAt: '2026-12-22T11:00:00Z' }),
    );
    const { api } = open(Requests, 'requests', {
      [`GET ${M}/requests`]: requests, [`GET ${M}/tables`]: list(record('t1', { name: 'T1' })), [`POST ${API}/requests/r1/done`]: {}, [`POST ${API}/requests`]: {},
    });
    expect(await screen.findByText('T1 · Water')).toBeInTheDocument();
    expect(screen.getByText(/system · done/)).toBeInTheDocument();
    click('Done');
    await waitFor(() => expect(api.to(`POST ${API}/requests/r1/done`)).toHaveLength(1));
    click('New task');
    await pick(/^Table/, 'T1');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(api.to(`POST ${API}/requests`)[0]!.body).toEqual({ table: 't1', kind: 'clear', note: '' }));
  });
});

const ticket = (id: string, more: Record<string, unknown> = {}) => ({
  id, number: `KOT-${id}`, order: 'o1', station: 'kitchen', status: 'new', items: ['2 × Pizza'], note: '', recalled: false, sentAt: '2026-12-22T10:00:00Z', minutes: 2, table: 'T1', ...more,
});

describe('the live desk', () => {
  it('shows tables, takings, the kitchen and calls', async () => {
    const live: LiveData = {
      from: '2026-12-22T00:00:00Z', tables: { busy: [t1], count: 2 }, sales: { bills: 3, takings: 900, byHour: [{ hour: 9, takings: 900 }] },
      kitchen: [ticket('k1', { minutes: 20 }), ticket('k2', { table: '' })], calls: [{ id: 'r1', kind: 'water', title: 'Water', note: 'cold', table: 'T1' }],
      orders: { orders: 4, open: 2, byStatus: {}, byKind: {}, takings: 900, kitchenMinutes: null, rating: null, rated: 0 },
    };
    open(Live, 'live', { [`GET ${API}/live`]: live });
    expect(await screen.findByText('1 of 2')).toBeInTheDocument();
    expect(screen.getByText('T1 · Water')).toBeInTheDocument();
    expect(screen.getByText('09:00')).toBeInTheDocument();
    expect(screen.getByText('KOT-k2')).toBeInTheDocument();
    expect(screen.getByText('20 min')).toBeInTheDocument();
  });
});

describe('the kitchen screen', () => {
  const board: Board = {
    tickets: [ticket('k1', { note: 'no onions', recalled: true, minutes: 20 }), ticket('k2', { status: 'preparing', table: '', minutes: 10 }), ticket('k3', { status: 'ready', minutes: 0 })],
    done: [ticket('k8', { status: 'done' }), ticket('k9', { status: 'done', table: '' })], stations: [{ value: 'kitchen', label: 'Kitchen' }, { value: 'drinks', label: 'Drinks' }], paper: '80',
  };

  it('bumps and recalls tickets of the chosen station', async () => {
    const { api } = open(Kitchen, 'kitchen', { [`GET ${API}/kitchen`]: board, [`POST ${API}/tickets/k1/bump`]: {}, [`POST ${API}/tickets/k9/recall`]: {} });
    expect(await screen.findByText('Note: no onions')).toBeInTheDocument();
    expect(screen.getByText('new · recalled')).toBeInTheDocument();
    expect(screen.getByText('just now')).toBeInTheDocument();
    click('Start');
    await waitFor(() => expect(api.to(`POST ${API}/tickets/k1/bump`)).toHaveLength(1));
    const done = within(screen.getByRole('list', { name: 'Done lately' }));
    fireEvent.click(done.getAllByRole('button', { name: 'Recall' })[1]!);
    await waitFor(() => expect(api.to(`POST ${API}/tickets/k9/recall`)).toHaveLength(1));
    await pick(/^Station/, 'Drinks');
    await waitFor(() => expect(api.to(`GET ${API}/kitchen`).at(-1)!.query.get('station')).toBe('drinks'));
    expect(localStorage.getItem('pos.station.acme')).toBe('drinks');
    expect(screen.getByRole('button', { name: 'Ready' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Done' })).toBeInTheDocument();
  });

  it('says when nothing is waiting', async () => {
    open(Kitchen, 'kitchen', { [`GET ${API}/kitchen`]: { ...board, tickets: [] } });
    expect(await screen.findByText('Nothing is waiting.')).toBeInTheDocument();
  });
});
