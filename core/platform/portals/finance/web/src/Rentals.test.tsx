import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { RentalDetail } from './desk.ts';
import { admin, byStatus, definition, FIN, M, member, noSteps, settingsAnswer } from './fixtures.ts';
import { Rentals } from './Rentals.tsx';

const OUT = { item: 'Projector', renter: 'Kiran', renterEmail: 'kiran@x.com', owner: 'Asha', rentAmount: 333, depositAmount: 1000, status: 'booked', startDate: '2026-12-01', endDate: '2026-12-03' };
const booked = record(OUT, { id: 'r1' });
const BACK = { ...OUT, status: 'returned', refundDue: 1000, refundStatus: 'in-payment', ownerAmount: 299.7, commissionAmount: 33.3, closedAt: '2026-12-04T10:00:00Z', pickUpAt: '2026-12-01T08:00:00Z' };
const payment = record({ reference: 'PAY-7', total: 1333, method: 'card', status: 'success' }, { id: 'p7' });
const refund = (over: Record<string, unknown> = {}) => record({ reference: 'PAY-7-R1', amount: 1000, orderTotal: 1333, mode: 'to-source', status: 'requested', attempts: 0, rental: 'r1', payment: 'p7', ...over }, { id: 'f1' });
const detail = (over: Partial<RentalDetail> = {}): RentalDetail => ({ record: booked, payment: null, refunds: [], story: [{ at: '2026-12-01T09:00:00Z', by: 'priya@acme.com', kind: 'rental', amount: null, what: 'Booked' }], releasesOn: '2026-12-06', terms: null, ...over });

const ONE = `GET ${FIN}/rentals/r1`;
const routes = (over: Record<string, unknown> = {}) => ({
  [`GET ${M('rentals')}`]: byStatus({ booked: [booked], returned: [record(BACK, { id: 'r9' })] }),
  'GET /api/o/acme/views/finance.rentals': { items: [] },
  [`GET ${FIN}/settings`]: settingsAnswer(),
  [ONE]: detail(),
  ...over,
});
const page = (session = admin) => renderPage(<Rentals title="Rented items" />, { session, definition });
const open = async (session = admin) => {
  page(session);
  await userEvent.click(await screen.findByRole('button', { name: 'Open' }));
  const drawer = await screen.findByRole('dialog', { name: 'Projector' });
  await within(drawer).findByText('The money');
  return drawer;
};
const press = (inside: HTMLElement, name: string) => userEvent.click(within(inside).getByRole('button', { name }));
const gone = (name: string | RegExp) => waitFor(() => expect(screen.queryByRole('dialog', { name })).not.toBeInTheDocument());

const FILE = { id: 'a1', name: 'before.png', size: 3, mime: 'image/png' };
/** Files are uploaded with their progress, which fetch does not tell. */
class FakeXhr {
  static last: FakeXhr;
  upload: { onprogress?: (e: unknown) => void } = {};
  status = 201;
  responseText = JSON.stringify(FILE);
  onload?: () => void;
  constructor() { FakeXhr.last = this; }
  open() { /* the address is the kit's matter */ }
  setRequestHeader() { /* nothing to keep */ }
  send() { /* the test answers */ }
  abort() { /* nothing to stop */ }
}
afterEach(() => vi.unstubAllGlobals());

describe('Rentals', () => {
  it('closes a damaged rental only with a claim', async () => {
    const api = mockApi(routes({ [`POST ${FIN}/rentals/r1/close`]: { record: booked } }));
    const drawer = await open();
    expect(within(drawer).getByText(/Then it counts as returned in good shape on/)).toBeInTheDocument();
    await press(drawer, 'Close rental');
    const dialog = await screen.findByRole('dialog', { name: 'Close the rental of Projector' });
    await userEvent.click(within(dialog).getByLabelText('What happened'));
    await userEvent.click(screen.getByRole('option', { name: 'Returned damaged' }));
    await press(dialog, 'Close rental');
    expect(await within(dialog).findByText('Enter what the damage costs.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Damage claim'), '250');
    api.set(ONE, detail({ record: record({ ...BACK, status: 'damaged', damageClaim: 250, refundDue: 750 }, { id: 'r1' }), releasesOn: null, refunds: [refund({ amount: 750, mode: 'manual' })] }));
    await press(dialog, 'Close rental');
    await gone(/Close the rental/);
    expect(api.to(`POST ${FIN}/rentals/r1/close`)[0]?.body).toEqual({ outcome: 'damaged', damageClaim: 250, notes: '' });
    expect(await within(drawer).findByText('By hand')).toBeInTheDocument();
    expect(within(drawer).queryByRole('button', { name: 'Close rental' })).not.toBeInTheDocument();
    // The queue and the list are read again.
    expect(api.to(`GET ${M('rentals')}`).length).toBeGreaterThanOrEqual(4);
  });

  it('closes a returned rental with notes and no claim; Cancel saves nothing', async () => {
    const plain = record({ item: 'Projector', rentAmount: 100, status: 'booked', startDate: '2026-12-05' }, { id: 'r1' });
    const CLOSE = `POST ${FIN}/rentals/r1/close`;
    const api = mockApi(routes({ [ONE]: detail({ record: plain, releasesOn: null }), [`GET ${M('rentals')}`]: byStatus({ booked: [plain] }), [CLOSE]: { record: plain } }));
    const drawer = await open();
    expect(within(drawer).queryByText(/counts as returned/)).not.toBeInTheDocument();
    expect(within(drawer).queryByRole('button', { name: 'Email the terms' })).not.toBeInTheDocument();
    expect(screen.getByRole('table', { name: 'Out on rent', hidden: true })).toHaveTextContent('—');
    await press(drawer, 'Close rental');
    await press(await screen.findByRole('dialog', { name: /Close the rental/ }), 'Cancel');
    await gone(/Close the rental/);
    await press(drawer, 'Close rental');
    const dialog = await screen.findByRole('dialog', { name: /Close the rental/ });
    await userEvent.type(within(dialog).getByLabelText('Notes'), ' Came back clean ');
    await press(dialog, 'Close rental');
    await gone(/Close the rental/);
    expect(api.to(CLOSE).map((c) => c.body)).toEqual([{ outcome: 'returned', damageClaim: 0, notes: 'Came back clean' }]);
  });

  it('shows the payment and the refund of a deposit, and sends the refund through the gateway', async () => {
    const SEND = `POST ${FIN}/gateway/send`;
    const full = { record: refund(), breakdown: null, payment, others: [], stuckSince: null, order: null };
    const paid = { record: payment, free: 0, invoices: [], refunds: [], cases: [], asked: [], story: [], progress: noSteps };
    const api = mockApi(routes({
      [ONE]: detail({ record: record({ ...BACK, autoClosed: true, proof: [FILE] }, { id: 'r1' }), payment, refunds: [refund()], releasesOn: null, terms: 'Bring it back clean.' }),
      [`GET ${FIN}/payments/p7`]: paid, [`GET ${FIN}/refunds/f1`]: full, [SEND]: { sent: 0, skipped: [{ id: 'f1', why: 'The gateway is switched off for refunds.' }] },
    }));
    const drawer = await open();
    expect(within(drawer).getByText('Nobody closed it in time, so it counts as returned in good shape.')).toBeInTheDocument();
    expect(within(drawer).getByText('Bring it back clean.')).toBeInTheDocument();
    expect(within(drawer).getByRole('link', { name: 'before.png' })).toBeInTheDocument();
    expect(within(drawer).getByText('Back the way it was paid')).toBeInTheDocument();
    // Its money is under way, so neither the payment nor the refund can be chosen again.
    expect(within(drawer).queryByRole('button', { name: /payment$/ })).toHaveTextContent('Open the payment');
    expect(within(drawer).queryByRole('button', { name: 'Give the money back' })).not.toBeInTheDocument();
    await press(drawer, 'Open the payment');
    await press(await screen.findByRole('dialog', { name: 'PAY-7' }), 'Close');
    await gone('PAY-7');

    await press(drawer, 'Open PAY-7-R1');
    const one = await screen.findByRole('dialog', { name: 'PAY-7-R1' });
    await press(one, 'Send through the gateway');
    expect(await screen.findByText('The gateway is switched off for refunds.')).toBeInTheDocument();
    api.set(SEND, { sent: 1, skipped: [] });
    api.set(`GET ${FIN}/refunds/f1`, { ...full, record: refund({ status: 'processing' }) });
    await userEvent.click(await within(one).findByRole('button', { name: 'Send through the gateway' }));
    expect(await screen.findByText('The gateway is asked to send it.')).toBeInTheDocument();
    await waitFor(() => expect(within(one).queryByRole('button', { name: 'Send through the gateway' })).not.toBeInTheDocument());
    expect(api.to(SEND)[0]?.body).toEqual({ module: 'refunds', ids: ['f1'] });
    await press(one, 'Close');
    await gone('PAY-7-R1');
  });

  it('says when the gateway cannot be reached', async () => {
    mockApi(routes({ [ONE]: detail({ record: record(BACK, { id: 'r1' }), refunds: [refund({ status: 'failed', error: 'Balance too low' })] }), [`POST ${FIN}/gateway/send`]: { status: 503, body: { error: 'Integrations does not answer' } } }));
    const drawer = await open();
    expect(within(drawer).getByText('Balance too low')).toBeInTheDocument();
    await press(drawer, 'Open PAY-7-R1');
    await press(await screen.findByRole('dialog', { name: 'PAY-7-R1' }), 'Send through the gateway');
    expect(await screen.findByText('Integrations does not answer')).toBeInTheDocument();
  });

  it('asks again for a dropped refund, after another payment was chosen', async () => {
    const PAY = `POST ${FIN}/rentals/r1/payment`;
    const owed = detail({ record: record(BACK, { id: 'r1' }), payment, refunds: [refund({ status: 'dropped' })], releasesOn: null });
    const api = mockApi(routes({ [ONE]: owed, [PAY]: { record: booked }, [`POST ${FIN}/rentals/r1/refund`]: { record: booked }, [`GET ${M('payments')}`]: { items: [record({ reference: 'PAY-8' }, { id: 'p8' })], total: 1, page: 1, pageSize: 10 } }));
    const drawer = await open();
    expect(within(drawer).getByText(/did not get their money back/)).toBeInTheDocument();
    await press(drawer, 'Change the payment');
    const dialog = await screen.findByRole('dialog', { name: 'How Projector was paid' });
    const field = within(dialog).getByRole('combobox', { name: /Paid with/ });
    expect(field).toHaveValue('PAY-7');
    await userEvent.click(field);
    await userEvent.click(await screen.findByRole('option', { name: 'PAY-8' }));
    await press(dialog, 'Save');
    await gone(/How Projector/);
    expect(api.to(PAY)[0]?.body).toEqual({ payment: 'p8' });
    await press(drawer, 'Give the money back');
    expect(await screen.findByText('The refund is asked for.')).toBeInTheDocument();
    expect(api.to(`POST ${FIN}/rentals/r1/refund`)).toHaveLength(1);
  });

  it('chooses the first payment, and emails the terms', async () => {
    const api = mockApi(routes({ [`POST ${FIN}/rentals/r1/terms`]: { sent: true }, [`POST ${FIN}/rentals/r1/payment`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { payment: 'Choose a payment that was received.' } } } }));
    const drawer = await open();
    await press(drawer, 'Choose the payment');
    const dialog = await screen.findByRole('dialog', { name: 'How Projector was paid' });
    await press(dialog, 'Save');
    expect(await within(dialog).findByText('Choose a payment that was received.')).toBeInTheDocument();
    await press(dialog, 'Cancel');
    await gone(/How Projector/);
    await press(drawer, 'Email the terms');
    expect(await screen.findByText('The terms are on their way.')).toBeInTheDocument();
    expect(api.to(`POST ${FIN}/rentals/r1/terms`)).toHaveLength(1);
  });

  it('adds photos, and lets members do only that', async () => {
    const PHOTOS = `POST ${FIN}/rentals/r1/photos`;
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    const api = mockApi(routes({ [PHOTOS]: { record: booked }, [`GET ${FIN}/access/me`]: { readOnly: false } }));
    const drawer = await open(member);
    for (const name of ['Close rental', 'Choose the payment', 'Email the terms']) expect(within(drawer).queryByRole('button', { name })).not.toBeInTheDocument();
    await press(drawer, 'Add photos');
    const dialog = await screen.findByRole('dialog', { name: 'Photos of Projector' });
    await press(dialog, 'Add');
    expect(await within(dialog).findByText('Choose at least one photo.')).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText('Upload Photos or papers'), { target: { files: [new File(['x'], 'before.png', { type: 'image/png' })] } });
    await act(async () => FakeXhr.last.onload!());
    expect(await within(dialog).findByText('before.png')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('What they show'), 'Before');
    await press(dialog, 'Add');
    await gone('Photos of Projector');
    expect(api.to(PHOTOS)[0]?.body).toEqual({ files: [FILE], note: 'Before' });
    await press(drawer, 'Close');
    await gone('Projector');
  });

  it('books a rental and opens it', async () => {
    const BOOK = `POST ${FIN}/new/rentals`;
    const api = mockApi(routes({ [BOOK]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { startDate: 'Booking closes 2 hours before the start.' } } } }));
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'New rental' }));
    let dialog = await screen.findByRole('dialog', { name: 'New rental' });
    await press(dialog, 'Cancel');
    await gone('New rental');
    await userEvent.click(screen.getByRole('button', { name: 'New rental' }));
    dialog = await screen.findByRole('dialog', { name: 'New rental' });
    await press(dialog, 'Book');
    expect(await within(dialog).findByText('Item is required')).toBeInTheDocument();
    expect(within(dialog).getByText('From is required')).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText(/^Item\b(?! owner)/), { target: { value: 'Projector' } });
    fireEvent.change(within(dialog).getByLabelText(/^From/), { target: { value: '2026-12-01' } });
    fireEvent.change(within(dialog).getByLabelText(/^Rent\b(?!er)/), { target: { value: '333' } });
    await press(dialog, 'Book');
    expect(await within(dialog).findByText('Booking closes 2 hours before the start.')).toBeInTheDocument();
    api.set(BOOK, booked);
    await press(dialog, 'Book');
    expect(await screen.findByText('The rental is booked.')).toBeInTheDocument();
    expect(await screen.findByRole('dialog', { name: 'Projector' })).toBeInTheDocument();
    expect(api.to(BOOK).at(-1)?.body).toMatchObject({ values: { item: 'Projector', startDate: '2026-12-01', rentAmount: 333, depositAmount: null, payment: null } });
  });

  it('opens one of the list, and says when it cannot be read', async () => {
    mockApi(routes({ [`GET ${FIN}/rentals/r9`]: { status: 500, body: { error: 'Rentals are down' } } }));
    page();
    const list = await screen.findByRole('table', { name: 'Rented items' });
    await userEvent.click((await within(list).findAllByText('Projector'))[1]!);
    expect(await within(await screen.findByRole('dialog', { name: 'Rental' })).findByText('Rentals are down')).toBeInTheDocument();
  });

  it('checks the rental settings and says what they do', async () => {
    const api = mockApi(routes({ [`PUT ${FIN}/settings`]: settingsAnswer() }));
    page();
    const days = await screen.findByLabelText('Release deposits automatically after (days)');
    expect(screen.getByText(/A rental nobody closed counts as returned/)).toBeInTheDocument();
    await userEvent.clear(days);
    await userEvent.type(days, '0');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Enter a whole number from 1 to 60.')).toBeInTheDocument();
    expect(api.to(`PUT ${FIN}/settings`)).toHaveLength(0);
  });
});
