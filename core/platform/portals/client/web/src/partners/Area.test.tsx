import { mockApi } from '@dashapp/platform-ui/testing';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';
import { Area } from './Area.tsx';
import type { Case, Home, Payment } from './api.ts';

const one: Case = {
  id: 'c1', version: 1, createdAt: '2026-12-01T10:00:00Z', updatedAt: '2026-12-01T10:00:00Z', number: 'P-0001', kind: 'support', title: 'Late payment', status: 'waiting', about: '', name: '', company: 'Rao',
  answers: null, files: [{ id: 'f1', name: 'a.pdf', mime: 'application/pdf', size: 3 }], thread: [{ from: 'team', by: '', text: 'Which month?', at: '2026-12-02T10:00:00Z' }],
};
const home: Home = {
  org: 'Acme', logo: null, name: 'Rao Foods', email: 'gita@rao.test', word: 'Supplier', kinds: ['supplier'], services: [{ value: 'supplier', label: 'Supplier' }, { value: 'agency', label: 'Agency' }],
  papers: [{ key: 'tax', label: 'Tax paper', required: true, status: 'missing', case: '' }, { key: 'id', label: 'Identity', required: false, status: 'approved', case: 'c2' }],
  maxMb: 1, maxFiles: 2, open: 1, waiting: 1, money: { currency: 'USD', paid: 100, coming: 40, waiting: 0 }, trend: { months: ['2026-11-01', '2026-12-01'], earned: [0, 80], paid: [0, 20] }, recent: [one], gigs: false, bookings: null, phone: null,
};
const at = '/api/partner/acme/rao';
const open = (where = '/partner/acme/rao') => render(<MemoryRouter initialEntries={[where]}><Area /></MemoryRouter>);
const broken = (error: string) => ({ status: 500, body: { error } });

describe("the partner's side", () => {
  it('goes straight on for one partner, lets others choose, and says when there is none', async () => {
    const seat = { org: 'acme', orgName: 'Acme', partner: 'rao', name: 'Rao Foods' };
    const api = mockApi({ 'GET /api/partner': { email: 'gita@rao.test', partners: [seat] }, [`GET ${at}`]: home });
    const first = open('/partner/elsewhere');
    expect(await screen.findByRole('heading', { name: 'Rao Foods' })).toBeInTheDocument();
    first.unmount();
    api.set('GET /api/partner', { email: 'gita@rao.test', partners: [seat, { org: 'globex', orgName: 'Globex', partner: 'p9', name: 'Rao' }] });
    const second = open('/partner');
    expect(await screen.findByRole('link', { name: 'Globex · Rao' })).toHaveAttribute('href', '/partner/globex/p9');
    second.unmount();
    api.set('GET /api/partner', { email: 'gita@rao.test', partners: [] });
    const third = open('/partner');
    expect(await screen.findByText(/Nothing is shared with gita@rao.test/)).toBeInTheDocument();
    third.unmount();
    api.set('GET /api/partner', broken('Broken'));
    open('/partner');
    expect(await screen.findByText('Broken')).toBeInTheDocument();
  });

  it('shows what waits, the money and the latest requests', async () => {
    const api = mockApi({ [`GET ${at}`]: home });
    const first = open();
    expect(await screen.findByText('We still need: Tax paper')).toBeInTheDocument();
    expect(screen.getByText('$100.00')).toBeInTheDocument();
    expect(screen.getByText('You work with us as: Supplier')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Your money, month by month' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'P-0001 Late payment' })).toBeInTheDocument();
    first.unmount();
    api.set(`GET ${at}`, { ...home, recent: [], papers: [], kinds: [], waiting: 0 });
    const second = open();
    expect(await screen.findByText('You have not asked for anything yet.')).toBeInTheDocument();
    expect(screen.queryByRole('tab', { name: 'Documents' })).toBeNull();
    second.unmount();
    api.set(`GET ${at}`, { status: 404, body: { error: 'There is no page at this address.' } });
    open();
    expect(await screen.findByText('There is no page at this address.')).toBeInTheDocument();
  });

  it('shows the numbers of the bookings and never who booked', async () => {
    const next = [{ what: 'Table for lunch', at: '2026-12-28T10:00:00Z', guests: 1, status: 'pending' }, { what: 'Workshop', at: '2026-12-29T10:00:00Z', guests: 3, status: 'confirmed' }];
    const bookings = { coming: 7, done: 12, cancelled: 3, missed: 2, guests: 30, next, trend: { months: ['2026-11-01', '2026-12-01'], done: [4, 8], cancelled: [1, 2] } };
    const api = mockApi({ [`GET ${at}`]: { ...home, bookings } });
    const first = open();
    const list = within(await screen.findByRole('list', { name: 'Next bookings' }));
    expect(list.getByText('Table for lunch')).toBeInTheDocument();
    expect(list.getAllByText('Not confirmed yet')).toHaveLength(1);
    expect(screen.getByText('30 guests')).toBeInTheDocument();
    first.unmount();
    api.set(`GET ${at}`, { ...home, bookings: { ...bookings, next: [] } });
    open();
    expect(await screen.findByRole('heading', { name: 'Your bookings, month by month' })).toBeInTheDocument();
    expect(screen.queryByRole('list', { name: 'Next bookings' })).toBeNull();
  });

  it('asks a question and for another service', async () => {
    const api = mockApi({ [`GET ${at}`]: home, [`GET ${at}/cases`]: { items: [] }, [`POST ${at}/cases`]: one, [`POST ${at}/files`]: { id: 'f9', name: 'x.pdf', mime: 'application/pdf', size: 1 } });
    open('/partner/acme/rao?selectedtab=requests');
    await userEvent.click(await screen.findByRole('button', { name: 'Ask a question' }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(screen.getByRole('button', { name: 'Ask a question' }));
    const form = screen.getByRole('form', { name: 'Ask a question' });
    await userEvent.click(within(form).getByRole('button', { name: 'Send' }));
    expect(await within(form).findByText('Say what it is about.')).toBeInTheDocument();
    await userEvent.type(within(form).getByLabelText(/What is it about/), 'Payment');
    await userEvent.type(within(form).getByLabelText(/Your message/), 'When?');
    await userEvent.upload(within(form).getByLabelText('Add files'), new File(['x'], 'x.pdf'));
    await within(form).findByRole('button', { name: 'Remove x.pdf' });
    await userEvent.click(within(form).getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Your request is sent.')).toBeInTheDocument();
    expect(api.to(`POST ${at}/cases`)[0]!.body).toEqual({ kind: 'support', title: 'Payment', text: 'When?', files: ['f9'] });
    await userEvent.click(screen.getByRole('button', { name: 'Ask for another service' }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(screen.getByRole('button', { name: 'Ask for another service' }));
    await userEvent.click(screen.getByLabelText(/I also want to work as/));
    await userEvent.click(await screen.findByRole('option', { name: 'Agency' }));
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    await waitFor(() => expect(api.to(`POST ${at}/cases`)[1]?.body).toEqual({ kind: 'service', about: 'agency', text: '', files: [] }));
  });

  it('opens a request, answers in it and takes it back', async () => {
    const back = `POST ${at}/cases/c1/withdraw`;
    const api = mockApi({
      [`GET ${at}`]: { ...home, services: [] }, [`GET ${at}/cases`]: { items: [one, { ...one, id: 'c3', number: 'P-0003', status: 'odd' }] }, [`GET ${at}/cases/c1`]: one,
      [`POST ${at}/cases/c1`]: one, [back]: { status: 422, body: { error: 'This is decided.' } },
    });
    open('/partner/acme/rao?selectedtab=requests');
    await userEvent.click(await screen.findByRole('button', { name: /P-0001 Late payment/ }));
    expect(await screen.findByRole('link', { name: 'a.pdf' })).toHaveAttribute('href', `${at}/cases/c1/files/f1`);
    expect(screen.getByText('Which month?')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/Your message/), 'March');
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    await waitFor(() => expect(api.to(`POST ${at}/cases/c1`)[0]?.body).toEqual({ text: 'March', files: [] }));
    const take = () => userEvent.click(screen.getByRole('button', { name: 'Take this request back' }));
    const closed = () => waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await take();
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    await closed();
    await take();
    await userEvent.click(await screen.findByRole('button', { name: 'Take it back' }));
    expect(await screen.findByText('This is decided.')).toBeInTheDocument();
    await closed();
    api.set(`GET ${at}/cases/c1`, { ...one, status: 'withdrawn', thread: [] });
    api.set(back, one);
    await take();
    await userEvent.click(await screen.findByRole('button', { name: 'Take it back' }));
    expect(await screen.findByText('Taken back')).toBeInTheDocument();
    expect(screen.queryByLabelText(/Your message/)).toBeNull();
    await closed();
    await userEvent.click(screen.getByRole('button', { name: 'All requests' }));
    expect(await screen.findByText('P-0003 Late payment')).toBeInTheDocument();
  });

  it('leads to the learning videos when there are any', async () => {
    const api = mockApi({ [`GET ${at}`]: home });
    const first = open();
    expect(await screen.findByRole('tab', { name: 'Money' })).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Learning videos' })).toBeNull();
    first.unmount();
    api.set(`GET ${at}`, { ...home, videos: 'https://support.test/help/acme?tab=learnings' });
    open();
    expect(await screen.findByRole('link', { name: 'Learning videos' })).toHaveAttribute('href', 'https://support.test/help/acme?tab=learnings');
  });

  it('says what went wrong in a tab', async () => {
    mockApi({ [`GET ${at}`]: home, [`GET ${at}/cases`]: broken('Broken'), [`GET ${at}/money`]: broken('Money broke'), [`GET ${at}/reading`]: broken('Reading broke') });
    const first = open('/partner/acme/rao?selectedtab=requests');
    expect(await screen.findByText('Broken')).toBeInTheDocument();
    first.unmount();
    const second = open('/partner/acme/rao?selectedtab=requests&case=c9');
    expect(await screen.findByText('No mock for GET /api/partner/acme/rao/cases/c9')).toBeInTheDocument();
    second.unmount();
    open('/partner/acme/rao?selectedtab=money');
    expect(await screen.findByText('Money broke')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Policies and answers' }));
    expect(await screen.findByText('Reading broke')).toBeInTheDocument();
  });

  it('sends a document that is asked for', async () => {
    const api = mockApi({ [`GET ${at}`]: home, [`POST ${at}/cases`]: one, [`POST ${at}/files`]: { id: 'f9', name: 'tax.pdf', mime: 'application/pdf', size: 1 } });
    open('/partner/acme/rao?selectedtab=documents');
    const form = await screen.findByRole('form', { name: 'Tax paper' });
    expect(screen.getByRole('heading', { name: 'Identity (optional)' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'See what was sent' })).toBeInTheDocument();
    await userEvent.click(within(form).getByRole('button', { name: 'Send' }));
    expect(await within(form).findByText('Add the document.')).toBeInTheDocument();
    await userEvent.upload(within(form).getByLabelText('Add the document'), new File(['x'], 'tax.pdf'));
    await within(form).findByRole('button', { name: 'Remove tax.pdf' });
    await userEvent.click(within(form).getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Your document is sent.')).toBeInTheDocument();
    expect(api.to(`POST ${at}/cases`)[0]!.body).toEqual({ kind: 'document', about: 'tax', text: '', files: ['f9'] });
  });

  it('shows the money and makes a statement', async () => {
    const pay = (more: Partial<Payment>): Payment => ({ kind: 'payouts', about: '', amount: 10, state: 'paid', day: '2026-03-31', reference: 'UTR1', gross: null, commission: null, tax: null, ...more });
    const items = [pay({}), pay({ kind: 'withdrawals', state: 'stopped', day: '', reference: '' }), pay({ about: 'March', state: 'coming', day: '2026-04-01' })];
    const sums = { currency: 'USD', paid: 10, coming: 20, waiting: 30, wallet: null, requests: [] };
    const api = mockApi({ [`GET ${at}`]: home, [`GET ${at}/money`]: { ...sums, items }, [`GET ${at}/statement`]: () => new Response('%PDF') });
    URL.createObjectURL = () => 'blob:x';
    URL.revokeObjectURL = () => {};
    const save = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockReturnValue();
    const first = open('/partner/acme/rao?selectedtab=money');
    const table = await screen.findByRole('table', { name: 'Payments' });
    for (const text of ['Payment', 'Withdrawal', 'March', 'Not paid', 'On its way', 'Amount']) expect(within(table).getByText(text)).toBeInTheDocument();
    expect(within(table).queryByText('Commission')).toBeNull();
    const form = screen.getByRole('form', { name: 'Statement' });
    await userEvent.type(within(form).getByLabelText(/From/), '2026-03-31');
    await userEvent.type(within(form).getByLabelText(/To/), '2026-03-01');
    await userEvent.click(within(form).getByRole('button', { name: 'Download as PDF' }));
    expect(await within(form).findByText('This day is before the first one.')).toBeInTheDocument();
    await userEvent.clear(within(form).getByLabelText(/To/));
    await userEvent.type(within(form).getByLabelText(/To/), '2026-04-30');
    await userEvent.click(within(form).getByRole('button', { name: 'Download as PDF' }));
    await waitFor(() => expect(save).toHaveBeenCalled());
    expect(Object.fromEntries(api.to(`GET ${at}/statement`)[0]!.query)).toEqual({ from: '2026-03-31', to: '2026-04-30' });
    first.unmount();
    api.set(`GET ${at}/money`, { ...sums, items: [pay({ state: 'wallet', amount: 80, gross: 100, commission: 12, tax: 8 }), pay({})] });
    const second = open('/partner/acme/rao?selectedtab=money');
    const split = await screen.findByRole('row', { name: /In the wallet/ });
    expect(within(split).getAllByRole('cell').slice(1, 5).map((c) => c.textContent)).toEqual(['$100.00', '$12.00', '$8.00', '$80.00']);
    expect(screen.getByRole('columnheader', { name: 'You get' })).toBeInTheDocument();
    second.unmount();
    api.set(`GET ${at}/money`, { ...sums, items: [] });
    open('/partner/acme/rao?selectedtab=money');
    expect(await screen.findByText('Nothing was paid yet.')).toBeInTheDocument();
  });

  it('shows policies and answers', async () => {
    const api = mockApi({ [`GET ${at}`]: home, [`GET ${at}/reading`]: { policies: [{ title: 'Returns', text: 'Ten days', topic: '', since: '' }], faqs: [] } });
    const first = open('/partner/acme/rao?selectedtab=reading');
    await userEvent.click(await screen.findByText('Returns'));
    expect(screen.getByText('Ten days')).toBeInTheDocument();
    expect(screen.getByText('There are no answers here yet.')).toBeInTheDocument();
    first.unmount();
    api.set(`GET ${at}/reading`, { policies: [], faqs: [{ title: 'When?', text: 'Fridays', topic: 'Money', since: '' }, { title: 'Who?', text: 'Us', topic: '', since: '' }] });
    open('/partner/acme/rao?selectedtab=reading');
    expect(await screen.findByText('No policy is published.')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Money' })).toBeInTheDocument();
    expect(screen.getByText('Who?')).toBeInTheDocument();
  });
});
