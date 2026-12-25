import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { RentalDesk as Desk } from './desk.ts';
import { admin, definition, FIN, M, member } from './fixtures.ts';
import { RentalDesk } from './RentalDesk.tsx';

const thing = (id: string, name: string, more: Record<string, unknown> = {}) => record({ name, stock: 3, rentPerDay: 100, deposit: 500, active: true, ...more }, { id, version: 4 });
const rental = (id: string, more: Record<string, unknown>) => record({ item: 'Tent', renter: 'Kiran', status: 'booked', rentAmount: 300, startDate: '2026-12-01', endDate: '2026-12-03', ...more }, { id });
const DESK: Desk = {
  day: '2026-12-05',
  things: [
    { record: thing('t1', 'Tent', { owner: 'Asha' }), out: 2, ahead: 1, free: 1, short: 0 },
    { record: thing('t2', 'Bike'), out: 3, ahead: 0, free: 0, short: 0 },
    { record: thing('t3', 'Lamp', { active: false }), out: 0, ahead: 0, free: 3, short: 0 },
    { record: thing('t4', 'Stove'), out: 4, ahead: 0, free: 0, short: 1 },
  ],
  out: [{ record: rental('r1', { item: 'Bike', renter: null, endDate: null }), quantity: 3, daysLate: 0 }],
  overdue: [{ record: rental('r2', {}), quantity: 1, daysLate: 1 }, { record: rental('r3', { item: 'Stove' }), quantity: 4, daysLate: 2 }],
};
const GET = `GET ${FIN}/rental-desk`;
const SAVE = `PUT ${FIN}/rental-items`;
const start = (session = admin, over: Record<string, unknown> = {}) => {
  const api = mockApi({ [GET]: DESK, [SAVE]: { record: thing('t1', 'Tent') }, [`GET ${M('payments')}`]: { items: [], total: 0, page: 1, pageSize: 10 }, ...over });
  renderPage(<RentalDesk title="Rental desk" />, { session, definition });
  return api;
};
const press = async (name: string, inside: HTMLElement = document.body) => userEvent.click(await within(inside).findByRole('button', { name }));
const gone = (name: string) => waitFor(() => expect(screen.queryByRole('dialog', { name })).not.toBeInTheDocument());

describe('RentalDesk', () => {
  it('shows what is out, late and free', async () => {
    start(member, { [`GET ${FIN}/access/me`]: { readOnly: false } });
    const things = await screen.findByRole('table', { name: 'Things for rent' });
    for (const said of ['Free', 'All out', 'Not for rent', '1 too few']) expect(within(things).getAllByText(said).length).toBeGreaterThan(0);
    const late = screen.getByRole('table', { name: 'Late' });
    expect(within(late).getByText('1 day')).toBeInTheDocument();
    expect(within(late).getByText('2 days')).toBeInTheDocument();
    expect(screen.getByRole('table', { name: 'Out today' })).toHaveTextContent('Bike');
    // A member rents out, but does not decide what came back or what there is.
    expect(screen.getByRole('button', { name: 'Rent out Tent' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Rent out Lamp' })).not.toBeInTheDocument();
    for (const name of ['Mark back', 'Change Tent', 'Add a thing']) expect(screen.queryByRole('button', { name })).not.toBeInTheDocument();
  });

  it('marks a rental back', async () => {
    const api = start(admin, { [`POST ${FIN}/rentals/r2/close`]: { record: rental('r2', {}) } });
    await press('Mark back', await screen.findByRole('table', { name: 'Late' }).then((t) => within(t).getAllByRole('row')[1]!));
    const dialog = await screen.findByRole('dialog', { name: 'Close the rental of Tent' });
    api.set(GET, { ...DESK, overdue: [] });
    await press('Close rental', dialog);
    expect(await screen.findByText('The rental is closed.')).toBeInTheDocument();
    expect(await screen.findByText('Nothing is late.')).toBeInTheDocument();
    expect(api.to(`POST ${FIN}/rentals/r2/close`)[0]?.body).toEqual({ outcome: 'returned', damageClaim: 0, notes: '' });
  });

  it('rents a thing out only while pieces are free', async () => {
    const BOOK = `POST ${FIN}/new/rentals`;
    const api = start(admin, { [BOOK]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { quantity: 'Only 1 free on these days.' } } } });
    await press('Rent out Tent');
    const dialog = await screen.findByRole('dialog', { name: 'Rent out Tent' });
    expect(within(dialog).queryByLabelText(/^Item/)).not.toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText(/^Pieces/), { target: { value: '2' } });
    fireEvent.change(within(dialog).getByLabelText(/^From/), { target: { value: '2026-12-06' } });
    await press('Book', dialog);
    expect(await within(dialog).findByText('Only 1 free on these days.')).toBeInTheDocument();
    api.set(BOOK, rental('r9', {}));
    await press('Book', dialog);
    expect(await screen.findByText('The rental is booked.')).toBeInTheDocument();
    await gone('Rent out Tent');
    expect(api.to(BOOK).at(-1)?.body).toMatchObject({ values: { thing: 't1', quantity: 2, startDate: '2026-12-06', rentAmount: null, depositAmount: null } });
  });

  it('adds a thing, and changes one', async () => {
    const api = start();
    await press('Add a thing');
    const dialog = await screen.findByRole('dialog', { name: 'Add a thing for rent' });
    await press('Save', dialog);
    expect(await within(dialog).findByText('Enter a name.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/^Name/), 'Kayak');
    await press('Save', dialog);
    expect(await screen.findByText('The thing is saved.')).toBeInTheDocument();
    await gone('Add a thing for rent');
    expect(api.to(SAVE)[0]?.body).toEqual({ name: 'Kayak', stock: 1, rentPerDay: 0, deposit: 0, owner: '', ownerEmail: '', notes: '', paused: false });

    api.set(SAVE, { status: 422, body: { error: 'Check the highlighted fields.', fields: { stock: '2 are out or booked already, so there cannot be fewer.' } } });
    await press('Change Tent');
    const change = await screen.findByRole('dialog', { name: 'Change Tent' });
    fireEvent.change(within(change).getByLabelText(/^How many/), { target: { value: '1' } });
    await press('Save', change);
    expect(await within(change).findByText(/cannot be fewer/)).toBeInTheDocument();
    expect(api.to(SAVE)[1]?.body).toMatchObject({ id: 't1', version: 4, stock: 1, owner: 'Asha', paused: false });
    await press('Cancel', change);
    await gone('Change Tent');
  });

  it('opens a rental', async () => {
    start(admin, { [`GET ${FIN}/rentals/r1`]: { record: rental('r1', { item: 'Bike' }), payment: null, refunds: [], story: [], releasesOn: null, terms: null } });
    await press('Open the rental of Bike');
    const drawer = await screen.findByRole('dialog', { name: 'Bike' });
    await press('Close', drawer);
    await gone('Bike');
  });
});
