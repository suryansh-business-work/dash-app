import { formatDate } from '@dashapp/platform-ui';
import { checkForm, mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { Kind, Mine, One, Paper, Settings } from './api.ts';
import { Identity } from './Identity.tsx';
import { exported, filterBy } from '../fixtures.ts';
import { fits, sendSchema, settingsSchema } from './schemas.ts';

const at = '/api/o/acme/admin/identity';
const passport: Kind = { key: 'passport', label: 'Passport', on: true, hint: 'The page with your photo', number: 'full', format: '', file: true, expires: true };
const address: Kind = { key: 'address', label: 'Proof of address', on: true, hint: '', number: 'none', format: '', file: false, expires: false };
const tax: Kind = { key: 'tax', label: 'Tax number', on: true, hint: '', number: 'last', format: 'AA-99', file: false, expires: false };
const old: Kind = { ...address, key: 'old', label: 'Old card', on: false };
const paper: Paper = {
  id: 'd1', version: 2, person: 'ravi@acme.com', kind: 'passport', label: 'Passport', status: 'sent', number: '•••• 4567', full: true, nameOn: 'Ravi K', expiresOn: '2030-01-31', expired: false,
  files: [{ id: 'f1', name: 'front.png', mime: 'image/png', size: 3 }, { id: 'f2', name: 'all.pdf', mime: 'application/pdf', size: 3 }],
  note: '', dueOn: '', late: false, askedBy: '', sentBy: 'ravi@acme.com', sentAt: '2026-12-10T10:00:00Z', reason: '', reviewedBy: '', reviewedAt: null, canSend: true,
};
const asked: Paper = { ...paper, id: 'd2', kind: 'tax', label: 'Tax number', status: 'asked', number: '', full: false, nameOn: '', expiresOn: '', files: [], note: 'For the visit', dueOn: '2026-12-01', late: true, askedBy: 'olga@acme.com', sentBy: '', sentAt: null };
const mine = (items: Mine['items'], more = {}): Mine => ({ ready: true, intro: '', items, left: 3, perDay: 10, ...more });
const settings: Settings = { ready: true, intro: '', kinds: [passport, address, tax, old], perDay: 10, version: 1 };
const page = (items: unknown[], more = {}) => ({ items, total: items.length, pageSize: 25, todo: items.length, ...more });
const line = { id: 'l1', at: '2026-12-10T10:00:00Z', by: 'ravi@acme.com', person: 'ravi@acme.com', document: 'd1', label: 'Passport', what: 'sent', text: '' };
const one: One = { ...paper, name: 'Ravi Kumar', sameName: false, canReview: true, history: [line, { ...line, id: 'l2', by: 'olga@acme.com', what: 'rejected', text: 'Too dark' }] };

const show = (path = '/o/acme', role: 'owner' | 'member' = 'owner') => renderPage(<Identity title="Identity documents" />, { session: sessionAs('admin', role), path });
const dialog = async () => within(await screen.findByRole('dialog'));
const pick = (files: File[]) => fireEvent.change(document.querySelector('input[type=file]')!, { target: { files } });
const png = (name: string, size = 3) => {
  const file = new File(['abc'], name, { type: 'image/png' });
  if (size !== 3) Object.defineProperty(file, 'size', { value: size });
  return file;
};

describe('my documents', () => {
  it('says why, where each stands and when nothing can be sent', async () => {
    const api = mockApi({ [`GET ${at}/mine`]: { status: 500, body: { error: 'Broken' } } });
    const first = show('/o/acme', 'member');
    expect(await screen.findByText('Broken')).toBeInTheDocument();
    api.set(`GET ${at}/mine`, mine([
      { kind: passport, document: { ...paper, status: 'approved', reason: 'All good', canSend: false } }, { kind: tax, document: asked },
      { kind: old, document: { ...paper, id: 'd3', kind: 'old', label: 'Old card', status: 'rejected', reason: 'Too dark', expired: true, expiresOn: '2020-01-31', number: '', files: [] } },
    ], { intro: 'We check who guides people.' }));
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    for (const text of ['We check who guides people.', 'Approved', '•••• 4567', 'All good', 'Asked for', 'Late', 'olga@acme.com: For the visit', /Needed by/, 'Too dark', 'Ended', `Ended ${formatDate('2020-01-31')}`]) {
      expect(await screen.findByText(text)).toBeInTheDocument();
    }
    expect(screen.getAllByRole('button', { name: /^Send (it|another):/ })).toHaveLength(1);
    expect(screen.queryByRole('tab')).toBeNull();
    first.unmount();
    api.set(`GET ${at}/mine`, mine([], { ready: false, left: 0 }));
    show('/o/acme', 'member');
    expect(await screen.findByText('Your organization asks for no documents.')).toBeInTheDocument();
    expect(screen.getByText(/has no key to seal them with/)).toBeInTheDocument();
    expect(screen.getByText(/You sent 10 documents in a day/)).toBeInTheDocument();
  });

  it('sends a document with its files', async () => {
    const api = mockApi({
      [`GET ${at}/mine`]: mine([{ kind: passport, document: null }]), [`POST ${at}/files`]: { id: 'f9', partBytes: 2 },
      [`POST ${at}/files/f9/0`]: new Response(null, { status: 204 }), [`POST ${at}/files/f9/1`]: new Response(null, { status: 204 }), [`POST ${at}/send`]: paper,
    });
    show('/o/acme', 'member');
    await userEvent.click(await screen.findByRole('button', { name: 'Send it: Passport' }));
    const d = await dialog();
    expect(d.getByText('The page with your photo')).toBeInTheDocument();
    await userEvent.click(d.getByRole('button', { name: 'Send' }));
    for (const text of ['Enter the name as it is on the document.', /3 to 40 letters and digits/, 'Enter the day it ends.', 'Add from 1 to 5 pictures or PDF files.']) expect(await d.findByText(text)).toBeInTheDocument();
    await userEvent.type(d.getByLabelText(/Name on the document/), 'Ravi Kumar');
    await userEvent.type(d.getByLabelText(/^Number/), 'k-1234 567');
    fireEvent.change(d.getByLabelText(/Ends on/), { target: { value: '2030-01-31' } });
    pick([png('front.png'), png('huge.png', 11 * 1024 * 1024)]);
    expect(await d.findByText(/huge.png is too big/)).toBeInTheDocument();
    await waitFor(() => expect(d.queryByText(/sending/)).toBeNull());
    expect(api.to(`POST ${at}/files/f9/1`)).toHaveLength(1);
    api.set(`POST ${at}/files/f9/0`, { status: 422, body: { fields: { files: 'Use a picture or a PDF.' } } });
    pick([png('odd.png')]);
    expect(await d.findByText('odd.png: Use a picture or a PDF.')).toBeInTheDocument();
    api.set(`POST ${at}/files/f9/0`, new Response('oh', { status: 502 }));
    pick([png('odd.png')]);
    expect(await d.findByText('odd.png: The file could not be sent. Try again.')).toBeInTheDocument();
    api.set(`POST ${at}/files/f9/0`, new Response(null, { status: 204 }));
    pick(Array.from({ length: 5 }, (_, i) => png(`n${i}.png`)));
    expect(await d.findByText('Add at most 5 files.')).toBeInTheDocument();
    expect(await d.findByText('n3.png')).toBeInTheDocument();
    await waitFor(() => expect(d.queryByText(/sending/)).toBeNull());
    await userEvent.click(d.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Sent. It is checked by a person.')).toBeInTheDocument();
    expect(api.to(`POST ${at}/send`)[0]!.body).toEqual({ person: '', number: 'k-1234 567', nameOn: 'Ravi Kumar', expiresOn: '2030-01-31', kind: 'passport', files: ['f9', 'f9', 'f9', 'f9', 'f9'] });
  });

  it('asks only for what the kind needs, and takes a file off again', async () => {
    let arrive = (_: Response) => undefined as void;
    mockApi({ [`GET ${at}/mine`]: mine([{ kind: tax, document: { ...paper, kind: 'tax', label: 'Tax number', status: 'again', reason: 'Use more light', files: [] } }]), [`POST ${at}/files`]: { id: 'f9', partBytes: 9 }, [`POST ${at}/files/f9/0`]: () => new Promise<Response>((done) => { arrive = done; }) });
    show('/o/acme', 'member');
    await userEvent.click(await screen.findByText('Send another'));
    const d = await dialog();
    expect(d.getByText('Like AA-99. Only its last characters are kept.')).toBeInTheDocument();
    expect(d.queryByLabelText(/Ends on/)).toBeNull();
    pick([png('a.png')]);
    expect(await d.findByText('a.png · sending…')).toBeInTheDocument();
    await userEvent.type(d.getByLabelText(/Name on the document/), 'Ravi');
    await userEvent.type(d.getByLabelText(/^Number/), 'ab 12');
    await userEvent.click(d.getByRole('button', { name: 'Send' }));
    expect(await d.findByText('Wait until every file is sent.')).toBeInTheDocument();
    arrive(new Response(null, { status: 204 }));
    await userEvent.click(await d.findByRole('button', { name: 'Take off a.png' }));
    expect(d.queryByText('a.png')).toBeNull();
    await userEvent.click(d.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('takes one back, and opens its files', async () => {
    const api = mockApi({ [`GET ${at}/mine`]: mine([{ kind: passport, document: { ...paper, expired: false, dueOn: '2030-01-01', note: 'Please' } }]), [`POST ${at}/documents/d1`]: { status: 409, body: { error: 'Somebody decided already.' } } });
    show('/o/acme', 'member');
    await userEvent.click(await screen.findByRole('button', { name: 'Take it back' }));
    await userEvent.click((await dialog()).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Take it back' }));
    await userEvent.click((await dialog()).getByRole('button', { name: 'Take it back' }));
    expect(await screen.findByText('Somebody decided already.')).toBeInTheDocument();
    api.set(`POST ${at}/documents/d1`, paper);
    await userEvent.click(await screen.findByRole('button', { name: 'Take it back' }));
    await userEvent.click((await dialog()).getByRole('button', { name: 'Take it back' }));
    expect(await screen.findByText('Taken back.')).toBeInTheDocument();
    expect(api.to(`POST ${at}/documents/d1`).at(-1)!.body).toEqual({ action: 'withdraw', version: 2 });

    api.set(`GET ${at}/files/f1`, { status: 404 });
    await userEvent.click(screen.getByRole('button', { name: 'Open front.png' }));
    expect(await screen.findByText('This file could not be opened.')).toBeInTheDocument();
    api.set(`GET ${at}/files/f1`, () => new Response('abc'));
    await userEvent.click(screen.getByRole('button', { name: 'Open front.png' }));
    expect(await screen.findByRole('img', { name: 'front.png' })).toHaveAttribute('src', expect.stringMatching(/^data:/));
    await userEvent.click(screen.getByRole('button', { name: 'Close picture' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getByRole('button', { name: 'Open front.png' }));
    await screen.findByRole('img', { name: 'front.png' });
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    const saved: Blob[] = [];
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: (b: Blob) => { saved.push(b); return 'blob:x'; }, revokeObjectURL: () => undefined }));
    api.set(`GET ${at}/files/f2`, new Response('pdf'));
    await userEvent.click(screen.getByRole('button', { name: 'Open all.pdf' }));
    await waitFor(() => expect(saved).toHaveLength(1));
  });
});

describe('the review', () => {
  it('lists what waits, with filters and pages', async () => {
    const api = mockApi({ [`GET ${at}/settings`]: { ...settings, ready: false }, [`GET ${at}`]: page([{ ...paper, name: 'Ravi Kumar' }, { ...asked, name: '' }], { total: 60 }) });
    show();
    expect(await screen.findByText('Ravi Kumar (ravi@acme.com)')).toBeInTheDocument();
    expect(await screen.findByText(/ADMIN_SEAL_KEY/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Ask for documents' })).toBeNull();
    expect(Object.fromEntries(api.to(`GET ${at}`)[0]!.query)).toEqual({ state: 'todo', page: '1', pageSize: '25' });
    expect(await exported()).toMatch(/Ravi Kumar \(ravi@acme\.com\).*Passport.*In review/);
    await userEvent.click(screen.getByRole('button', { name: 'Go to next page' }));
    await waitFor(() => expect(api.to(`GET ${at}`).at(-1)!.query.get('page')).toBe('2'));
    await filterBy('document', 'Passport', 'Tax number');
    await filterBy('state', 'Waits for you');
    api.set(`GET ${at}`, page([]));
    await userEvent.type(screen.getByRole('searchbox', { name: 'Search by address' }), 'ravi');
    expect(await screen.findByText('No rows match the search and filters.')).toBeInTheDocument();
    expect(Object.fromEntries(api.to(`GET ${at}`).at(-1)!.query)).toEqual({ kind: 'passport,tax', q: 'ravi', page: '1', pageSize: '25' });
    api.set(`GET ${at}`, { status: 500, body: { error: 'Broken' } });
    await userEvent.type(screen.getByRole('searchbox', { name: 'Search by address' }), 'x');
    expect(await screen.findByText('Broken')).toBeInTheDocument();
  });

  it('opens a document, shows its number, and decides', async () => {
    const api = mockApi({
      [`GET ${at}/settings`]: settings, [`GET ${at}`]: page([{ ...paper, name: '' }]), [`GET ${at}/documents/d1`]: { status: 500, body: { error: 'Broken' } },
      [`POST ${at}/documents/d1/number`]: { number: 'K1234567' }, [`POST ${at}/documents/d1`]: one,
    });
    show();
    await userEvent.click(await screen.findByText('ravi@acme.com'));
    const d = await dialog();
    expect(await d.findByText('Broken')).toBeInTheDocument();
    api.set(`GET ${at}/documents/d1`, one);
    await userEvent.click(d.getByRole('button', { name: 'Try again' }));
    expect(await d.findByRole('heading', { name: 'Passport of Ravi Kumar' })).toBeInTheDocument();
    expect(d.getByText(/is not the name in their profile \(Ravi Kumar\)/)).toBeInTheDocument();
    expect(d.getByText(/olga@acme.com · Rejected it: Too dark/)).toBeInTheDocument();
    await userEvent.click(d.getByRole('button', { name: 'Reveal' }));
    expect(await d.findByText('K1234567')).toBeInTheDocument();
    await userEvent.click(d.getByRole('button', { name: 'Save and tell them' }));
    expect(await d.findByText('Choose what to do.')).toBeInTheDocument();
    await userEvent.click(d.getByRole('radio', { name: 'Reject' }));
    await userEvent.click(d.getByRole('button', { name: 'Save and tell them' }));
    expect(await d.findByText('Say why, the person reads it.')).toBeInTheDocument();
    await userEvent.type(d.getByLabelText('Reason'), 'Too dark');
    api.set(`GET ${at}/documents/d1`, { ...one, version: 3, status: 'again', reason: 'Too dark', reviewedBy: 'olga@acme.com', sameName: null, name: '', full: false, number: '', nameOn: '', expiresOn: '', dueOn: '2030-01-01' });
    await userEvent.click(d.getByRole('button', { name: 'Save and tell them' }));
    expect(await screen.findByText('Saved. The person gets an email.')).toBeInTheDocument();
    expect(api.to(`POST ${at}/documents/d1`)[0]!.body).toEqual({ action: 'reject', text: 'Too dark', version: 2 });
    expect(await d.findByText('olga@acme.com: Too dark')).toBeInTheDocument();
    expect(d.queryByRole('radio', { name: 'Ask for it again' })).toBeNull();
    // Somebody of the team adds it for them.
    api.set(`POST ${at}/send`, paper);
    await userEvent.click(d.getByRole('button', { name: 'Add it for them' }));
    expect(await screen.findByText('For ravi@acme.com')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await d.findByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('adds one for a person', async () => {
    const api = mockApi({ [`GET ${at}/settings`]: settings, [`GET ${at}`]: page([]), [`GET ${at}/documents/d2`]: { ...one, ...asked, sameName: null }, [`POST ${at}/send`]: paper });
    show('/o/acme?document=d2');
    expect(await screen.findByText('Nothing of it is kept now')).toBeInTheDocument();
    expect(screen.queryByRole('form')).toBeNull();
    await userEvent.click(await screen.findByRole('button', { name: 'Add it for them' }));
    await userEvent.type(await screen.findByLabelText(/Name on the document/), 'Ravi');
    await userEvent.type(screen.getByLabelText(/^Number/), 'AB12');
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Sent. It is checked by a person.')).toBeInTheDocument();
    expect(api.to(`POST ${at}/send`)[0]!.body).toMatchObject({ person: 'ravi@acme.com', kind: 'tax', files: [] });
  });

  it('lets nobody decide about their own', async () => {
    mockApi({ [`GET ${at}`]: page([]), [`GET ${at}/documents/d1`]: { ...one, canReview: false } });
    show('/o/acme?document=d1');
    expect(await screen.findByText(/This is your own document/)).toBeInTheDocument();
    expect(screen.queryByRole('form')).toBeNull();
  });

  it('asks people for documents', async () => {
    const members = { items: [{ email: 'ravi@acme.com', name: 'Ravi Kumar', status: 'active' }, { email: 'gone@acme.com', name: 'Gone', status: 'left' }] };
    const skipped = [{ person: 'ravi@acme.com', label: 'Passport', why: 'It is approved already.' }];
    const api = mockApi({ [`GET ${at}/settings`]: settings, [`GET ${at}`]: page([]), 'GET /api/o/acme/admin/members': members, [`POST ${at}/ask`]: { asked: 1, skipped } });
    show();
    const ask = async () => {
      await userEvent.click(await screen.findByRole('button', { name: 'Ask for documents' }));
      const d = await dialog();
      await userEvent.click(d.getByLabelText('People'));
      await userEvent.click(await screen.findByRole('option', { name: 'Ravi Kumar' }));
      await userEvent.click(d.getByRole('checkbox', { name: 'Passport' }));
      return d;
    };
    await userEvent.click(await screen.findByRole('button', { name: 'Ask for documents' }));
    const first = await dialog();
    await userEvent.click(first.getByRole('button', { name: 'Ask' }));
    expect(await first.findByText('Choose from 1 to 50 people.')).toBeInTheDocument();
    expect(first.getByText('Choose at least one document.')).toBeInTheDocument();
    expect(first.queryByRole('checkbox', { name: 'Old card' })).toBeNull();
    await userEvent.click(first.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click((await ask()).getByRole('button', { name: 'Ask' }));
    expect(await screen.findByText('Asked. Documents asked for: 1.')).toBeInTheDocument();
    expect(await screen.findByText('ravi@acme.com, Passport: It is approved already.')).toBeInTheDocument();
    expect(api.to(`POST ${at}/ask`)[0]!.body).toEqual({ people: ['ravi@acme.com'], kinds: ['passport'], note: '', dueOn: '' });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    api.set(`POST ${at}/ask`, { asked: 0, skipped: [] });
    await userEvent.click((await ask()).getByRole('button', { name: 'Ask' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });
});

describe('the log and the settings', () => {
  it('shows who did what', async () => {
    const api = mockApi({ [`GET ${at}/log`]: page([line, { ...line, id: 'l2', what: 'moved', label: '', text: 'old@acme.com' }], { total: 60 }) });
    show('/o/acme?selectedtab=log');
    expect(await screen.findByText('Now signs in with another address')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Go to next page' }));
    await waitFor(() => expect(api.calls.at(-1)!.query.get('page')).toBe('2'));
    await filterBy('what', 'Opened a file');
    await userEvent.click(screen.getByLabelText('Days'));
    api.set(`GET ${at}/log`, page([]));
    await userEvent.click(await screen.findByRole('option', { name: 'Last day' }));
    expect(await screen.findByText('No rows match the search and filters.')).toBeInTheDocument();
    expect(Object.fromEntries(api.calls.at(-1)!.query)).toEqual({ what: 'saw-file', days: '1', page: '1', pageSize: '25' });
    api.set(`GET ${at}/log`, { status: 500, body: { error: 'Broken' } });
    await userEvent.type(screen.getByRole('searchbox', { name: 'Search by address' }), 'x');
    expect(await screen.findByText('Broken')).toBeInTheDocument();
  });

  it('saves which documents are asked for', async () => {
    const api = mockApi({ [`GET ${at}/settings`]: { status: 500, body: { error: 'Broken' } } });
    show('/o/acme?selectedtab=settings');
    expect(await screen.findByText('Broken')).toBeInTheDocument();
    api.set(`GET ${at}/settings`, { ...settings, kinds: [address] });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByDisplayValue('Proof of address')).toBeInTheDocument();
    expect(screen.queryByLabelText('How it looks')).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Ask for a number, a file or both.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('switch', { name: 'A picture or PDF is needed' }));
    await userEvent.click(screen.getByRole('button', { name: 'Add a document' }));
    await userEvent.type(screen.getAllByRole('textbox', { name: 'Name' })[1]!, 'Guide licence');
    expect(screen.getByLabelText('How it looks')).toBeInTheDocument();
    api.set(`PUT ${at}/settings`, { ...settings, version: 2 });
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${at}/settings`)[0]!.body).toEqual({
      intro: '', perDay: 10, version: 1,
      kinds: [{ ...address, file: true }, { key: '', label: 'Guide licence', on: true, hint: '', number: 'full', format: '', file: true, expires: false }],
    });
  });

  it('checks numbers as the server does', () => {
    expect([fits(' abcde 1234 f', 'AAAAA-9999-A'), fits('ABCDE12345', 'AAAAA9999A'), fits('INx7', 'IN*9'), fits('DEx7', 'IN*9'), fits('k-1', ''), fits('12', '')]).toEqual([true, false, true, false, false, false]);
    expect(checkForm(sendSchema(address), { nameOn: 'x', files: [] }).errors).toEqual({});
    expect(Object.keys(checkForm(settingsSchema, { intro: '', perDay: '51', kinds: [{ ...passport, label: '' }] }).errors).sort()).toEqual(['kinds.0.label', 'perDay']);
  });
});
