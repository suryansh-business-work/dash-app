import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { DoNotContact } from './DoNotContact.tsx';
import type { Blocked, BlockedPage } from './doNotContactApi.ts';
import { API, definition, member, owner } from './fixtures.ts';
import { choose } from './planner/fixtures.ts';

vi.setConfig({ testTimeout: 30_000 });
const L = `${API}/do-not-contact`;
const at = '2026-12-18T10:00:00Z';
const entry = (id: string, more: Partial<Blocked>): Blocked => ({
  id, channel: 'email', address: `${id}@example.com`, reason: 'bounced', source: 'report', note: '', lifted: false, createdAt: at, updatedAt: at,
  history: [{ at, by: 'sam@acme.com', what: 'Emails to this address come back' }], ...more,
});
const ben = entry('ben', { note: 'No such user' });
const asha = entry('asha', { channel: 'whatsapp', address: '9876543210', reason: 'unsubscribed', source: 'whatsapp' });
const page = (items: Blocked[], more: Partial<BlockedPage> = {}): BlockedPage => ({ items, total: items.length, page: 1, pageSize: 25, counts: { bounced: 1, unsubscribed: 1 }, asked: null, ...more });
const show = (session = owner) => renderPage(<DoNotContact title="Do not contact" />, { definition, session });
const press = async (name: string | RegExp, scope: HTMLElement = document.body) => userEvent.click(await within(scope).findByRole('button', { name }));
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

describe('Do not contact', () => {
  it('lists the addresses, narrows them and says whether one may be written to', async () => {
    const api = mockApi({ [`GET ${L}`]: { status: 500, body: { error: 'Down' } } });
    show(member);
    expect(await screen.findByText('Down')).toBeInTheDocument();
    api.set(`GET ${L}`, page([ben, asha], { total: 30 }));
    await press('Try again');
    expect(await screen.findByText('ben@example.com')).toBeInTheDocument();
    expect(screen.getByText('STOP on WhatsApp')).toBeInTheDocument();
    // What a person said themselves is taken back by an owner or admin only.
    expect(screen.getByRole('button', { name: 'Take off ben@example.com' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Take off … 9876543210' })).toBeNull();
    const asked = () => Object.fromEntries(api.to(`GET ${L}`).at(-1)!.query);
    await userEvent.click(screen.getByRole('button', { name: 'Go to page 2' }));
    await waitFor(() => expect(asked()).toEqual({ q: '', why: '', lifted: 'false', page: '2' }));
    await choose('Reason', 'Emails come back (1)');
    await waitFor(() => expect(asked()).toEqual({ q: '', why: 'bounced', lifted: 'false', page: '1' }));
    api.set(`GET ${L}`, page([], { asked: { address: 'x@y.co', channel: 'email', why: null } }));
    await userEvent.type(screen.getByLabelText('Search or check an address'), 'x@y.co');
    expect(await screen.findByText('Marketing may write to x@y.co.')).toBeInTheDocument();
    expect(screen.getByText('No address is on the list here.')).toBeInTheDocument();
    api.set(`GET ${L}`, page([], { asked: { address: 'x@y.co', channel: 'email', why: 'Emails to this address come back' } }));
    await userEvent.click(screen.getByLabelText('Show the ones taken off'));
    expect(await screen.findByText('Marketing does not write to x@y.co: Emails to this address come back.')).toBeInTheDocument();
    expect(screen.getByText('Nothing was taken off the list.')).toBeInTheDocument();
  });

  it('adds what somebody pastes or reads from a file', async () => {
    const api = mockApi({ [`GET ${L}`]: page([]), [`POST ${L}`]: { added: 1, already: 0, bad: 0, badOnes: [] } });
    show();
    await press('Add addresses');
    let dialog = await screen.findByRole('dialog');
    await press('Add to the list', dialog);
    expect(await within(dialog).findByText('Write or paste at least one address')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Email addresses and phone numbers'), 'a@b.co');
    await press('Add to the list', dialog);
    expect(await screen.findByText('1 address added.')).toBeInTheDocument();
    expect(api.to(`POST ${L}`).at(-1)?.body).toEqual({ addresses: 'a@b.co', why: 'do-not-contact', note: '', fromFile: false });
    await gone();

    api.set(`POST ${L}`, { added: 2, already: 3, bad: 1, badOnes: ['bad@nowhere'] });
    await press('Add addresses');
    dialog = await screen.findByRole('dialog');
    const file = within(dialog).getByLabelText('File with addresses');
    fireEvent.change(file, { target: { files: [] } });
    await userEvent.upload(file, new File(['c@d.co\nbad@nowhere'], 'list.csv', { type: 'text/csv' }));
    await waitFor(() => expect(within(dialog).getByLabelText('Email addresses and phone numbers')).toHaveValue('c@d.co\nbad@nowhere'));
    await press('Add to the list', dialog);
    expect(await screen.findByText('2 addresses added. 3 on the list already. 1 could not be read: bad@nowhere.')).toBeInTheDocument();
    expect(api.to(`POST ${L}`).at(-1)?.body).toMatchObject({ fromFile: true });
    await gone();
    await press('Add addresses');
    await press('Cancel', await screen.findByRole('dialog'));
    await gone();
  });

  it('takes an address off, puts it back and keeps a note', async () => {
    const api = mockApi({ [`GET ${L}`]: page([asha, ben]), [`POST ${L}/asha`]: { status: 403, body: { error: 'Not allowed' } }, [`POST ${L}/ben`]: ben });
    show();
    await press('Take off … 9876543210');
    await press('Cancel', await screen.findByRole('dialog'));
    await gone();
    expect(api.to(`POST ${L}/asha`)).toHaveLength(0);
    await press('Take off … 9876543210');
    await press('Take off the list', await screen.findByRole('dialog'));
    expect(await screen.findByText('Not allowed')).toBeInTheDocument();
    await gone();
    api.set(`GET ${L}`, page([{ ...ben, lifted: true }]));
    await press('Take off ben@example.com');
    await press('Take off the list', await screen.findByRole('dialog'));
    expect(await screen.findByText('Taken off the list.')).toBeInTheDocument();
    await gone();
    await press('Put back ben@example.com');
    await press('Put back on the list', await screen.findByRole('dialog'));
    expect(await screen.findByText('Back on the list.')).toBeInTheDocument();
    expect(api.to(`POST ${L}/ben`).map((c) => c.body)).toEqual([{ lifted: true }, { lifted: false }]);
    await gone();

    await press('Details of ben@example.com');
    expect(await screen.findByText(/Emails to this address come back · sam@acme.com$/)).toBeInTheDocument();
    await press('Change the note');
    const dialog = await screen.findByRole('dialog', { name: 'Change the note' });
    await press('Cancel', dialog);
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Change the note' })).toBeNull());
    await press('Change the note');
    const note = await screen.findByLabelText('Note');
    await userEvent.clear(note);
    await userEvent.type(note, 'Asked twice');
    api.set(`GET ${L}`, page([asha]));
    await press('Save');
    expect(await screen.findByText('Note saved.')).toBeInTheDocument();
    expect(api.to(`POST ${L}/ben`).at(-1)?.body).toEqual({ note: 'Asked twice' });
    await gone();
    await press('Details of … 9876543210');
    await press('Close');
    await gone();
  });
});
