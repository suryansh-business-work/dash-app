import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { agent, API, definition, M, rows, stubUploads, T } from './fixtures.ts';
import { PublicPage } from './PublicPage.tsx';
import { SosAlerts } from './SosAlerts.tsx';

const BASE = '/api/public/o/acme/support';
const FILES = `POST ${BASE}/files`;
const info = (over: object = {}) => ({
  org: 'Acme Corp', extras: ['chat', 'sos'], chatWelcome: 'Hi!', files: { maxMb: 1, screenshots: 2 },
  problem: { categories: [{ value: 'BUG', label: 'Bug' }], question: 'What is wrong?', hint: '', minLength: 5 }, ...over,
});
const show = (tab: string) => {
  window.history.replaceState(null, '', `/help/acme?tab=${tab}`);
  return render(<PublicPage page={{ kind: 'help', org: 'acme' }} />);
};
const png = (name = 'shot.png', size = 5) => new File([new Uint8Array(size)], name, { type: 'image/png' });
const box = () => document.querySelector<HTMLInputElement>('input[type="file"]')!;
const add = (...files: File[]) => fireEvent.change(box(), { target: { files } });
/** The server takes every file, in pieces of three bytes. */
const takes = (key = 'u1') => ({ [FILES]: { status: 201, body: { upload: key, partBytes: 3 } }, [`${FILES}/${key}/0`]: { status: 204 }, [`${FILES}/${key}/1`]: { status: 204 }, [`${FILES}/${key}/done`]: { upload: key } });

beforeEach(() => localStorage.clear());
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
  window.history.replaceState(null, '', '/');
});

describe('Files of people without sign-in', () => {
  const problem = async () => {
    show('');
    await userEvent.click(await screen.findByRole('tab', { name: 'Report a problem' }));
  };

  it('sends a screenshot in pieces and names its key in the report', async () => {
    const api = mockApi({ [`GET ${BASE}`]: info(), [`GET ${BASE}/faqs`]: { items: [], categories: [], audiences: [] }, [`POST ${BASE}/problems`]: { message: 'Thank you.' }, ...takes() });
    await problem();
    expect(box()).toHaveAttribute('accept', 'image/png,image/jpeg,image/gif,image/webp');
    expect(screen.getByText('Up to 2, 1 MB each.')).toBeInTheDocument();
    add(png());
    expect(await screen.findByText('shot.png')).toBeInTheDocument();
    expect(api.to(FILES)[0]?.body).toEqual({ for: 'problem', name: 'shot.png', size: 5 });
    const piece = (n: number) => (api.to(`${FILES}/u1/${n}`)[0]?.body as Blob).size;
    expect([piece(0), piece(1)]).toEqual([3, 2]);
    fireEvent.change(screen.getByLabelText('Your name'), { target: { value: 'Asha' } });
    fireEvent.change(screen.getByLabelText('What happened'), { target: { value: 'White page' } });
    await userEvent.click(screen.getByLabelText('What is it about'));
    await userEvent.click(screen.getByRole('option', { name: 'Bug' }));
    await userEvent.click(screen.getByRole('button', { name: 'Send report' }));
    expect(await screen.findByText('Thank you.')).toBeInTheDocument();
    expect(api.to(`POST ${BASE}/problems`)[0]?.body).toMatchObject({ reporter: 'Asha', files: ['u1'] });
  });

  it('says what is wrong with a file at the box, and takes one off', async () => {
    const api = mockApi({ [`GET ${BASE}`]: info(), [`GET ${BASE}/faqs`]: { items: [], categories: [], audiences: [] }, ...takes() });
    await problem();
    add(png('big.png', 1024 * 1024 + 1));
    expect(await screen.findByRole('alert')).toHaveTextContent('big.png is too big: use a file of at most 1 MB.');
    expect(api.to(FILES)).toHaveLength(0);
    api.set(`${FILES}/u1/done`, { status: 422, body: { error: 'Check the highlighted fields.', fields: { file: 'Use a picture: PNG, JPEG, GIF or WebP.' } } });
    add(png('page.png'));
    expect(await screen.findByText('page.png: Use a picture: PNG, JPEG, GIF or WebP.')).toBeInTheDocument();
    api.set(`${FILES}/u1/1`, { status: 500 });
    add(png('lost.png'));
    expect(await screen.findByText('lost.png: The file could not be sent. Try again.')).toBeInTheDocument();
    expect(screen.queryByRole('list', { name: 'Added files' })).not.toBeInTheDocument();
    api.set(FILES, { status: 503, body: { error: 'Try again later.' } });
    add(png('later.png'));
    expect(await screen.findByText('later.png: Try again later.')).toBeInTheDocument();
    for (const [key, answer] of Object.entries(takes())) api.set(key, answer);
    add(png('a.png'), png('b.png'), png('c.png'));
    expect(await screen.findByText('Add at most 2 files.')).toBeInTheDocument();
    expect(await screen.findByText('b.png')).toBeInTheDocument();
    expect(box()).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Take off a.png' }));
    expect(screen.queryByText('a.png')).not.toBeInTheDocument();
    expect(box()).toBeEnabled();
    fireEvent.change(box(), { target: { files: null } });
    expect(screen.getByText('b.png')).toBeInTheDocument();
  });

  it('takes one file where only one is allowed, and none when screenshots are off', async () => {
    mockApi({ [`GET ${BASE}`]: info({ files: { maxMb: 1, screenshots: 1 } }), [`GET ${BASE}/faqs`]: { items: [], categories: [], audiences: [] }, ...takes() });
    await problem();
    expect(box()).not.toHaveAttribute('multiple');
    add(png('a.png'), png('b.png'));
    expect(await screen.findByText('Add at most 1 file.')).toBeInTheDocument();
  });

  it('asks for no screenshot when Settings has them off', async () => {
    mockApi({ [`GET ${BASE}`]: info({ files: { maxMb: 1, screenshots: 0 } }), [`GET ${BASE}/faqs`]: { items: [], categories: [], audiences: [] } });
    await problem();
    expect(box()).toBeNull();
  });

  it('holds a report back until its files are sent, but never an alert', async () => {
    let go: () => void = () => undefined;
    const held = () => new Promise((done) => { go = () => done({ upload: 'u1' }); });
    const api = mockApi({ [`GET ${BASE}`]: info(), [`GET ${BASE}/faqs`]: { items: [], categories: [], audiences: [] }, [`POST ${BASE}/sos`]: { message: 'Help is coming.' }, ...takes(), [`${FILES}/u1/done`]: held });
    await problem();
    add(png());
    expect(await screen.findByText('shot.png · sending…')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Send report' }));
    expect(await screen.findByText('Wait until every file is sent')).toBeInTheDocument();
    go();
    expect(await screen.findByText('shot.png')).toBeInTheDocument();
    expect(screen.queryByText('Wait until every file is sent')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Urgent help' }));
    add(png('door.png'));
    expect(await screen.findByText('door.png · sending…')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Phone'), { target: { value: '+919800000000' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send the alert' }));
    expect(await screen.findByText('Help is coming.')).toBeInTheDocument();
    expect(api.to(`POST ${BASE}/sos`)[0]?.body).toMatchObject({ phone: '+919800000000', files: [] });
  });
});

describe('Files in a chat', () => {
  const CHATS = `POST ${BASE}/chats`;
  const chat = (attached: object[]) => ({
    status: 'active', agent: 'Ravi', withAi: false, typing: false, readAt: null, rating: null, mayReply: true, welcome: 'Welcome',
    messages: [{ id: 'm1', who: 'you', name: null, body: '', files: attached.length, attached, at: '2026-12-10T10:00:00Z' }],
  });

  it('sends a file without words', async () => {
    localStorage.setItem('dashapp.chat.acme', 'k1');
    const api = mockApi({ [`GET ${BASE}`]: info(), [`${CHATS}/look`]: chat([]), [`${CHATS}/messages`]: chat([{ id: 'f1', name: 'bill.pdf', mime: 'application/pdf', size: 5 }]), ...takes() });
    show('chat');
    await userEvent.click(await screen.findByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Write a message or add a file')).toBeInTheDocument();
    expect(box().accept).toContain('.pdf');
    add(png('bill.pdf'));
    expect(await screen.findByRole('button', { name: 'Take off bill.pdf' })).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByText(/sending…/)).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByRole('button', { name: 'bill.pdf' })).toBeInTheDocument();
    expect(api.to(`${CHATS}/messages`)[0]?.body).toEqual({ key: 'k1', message: '', files: ['u1'] });
    expect(screen.queryByRole('list', { name: 'Added files' })).not.toBeInTheDocument();
  });

  it('opens a picture here and saves another file, asking with the key and never in an address', async () => {
    localStorage.setItem('dashapp.chat.acme', 'k1');
    const saved: Blob[] = [];
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: (b: Blob) => { saved.push(b); return 'blob:x'; }, revokeObjectURL: () => undefined }));
    vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);
    const files = [{ id: 'f1', name: 'door.png', mime: 'image/png', size: 3 }, { id: 'f2', name: null, mime: null, size: 3 }];
    const api = mockApi({ [`GET ${BASE}`]: info(), [`${CHATS}/look`]: chat(files), [`${CHATS}/file`]: { status: 404 } });
    show('chat');
    await userEvent.click(await screen.findByRole('button', { name: 'door.png' }));
    expect(await screen.findByText('This file could not be opened.')).toBeInTheDocument();
    api.set(`${CHATS}/file`, () => new Response(new Blob(['png'], { type: 'image/png' })));
    await userEvent.click(screen.getByRole('button', { name: 'door.png' }));
    expect((await screen.findByRole('img', { name: 'door.png' })).getAttribute('src')).toMatch(/^data:/);
    await userEvent.click(screen.getByRole('button', { name: 'File' }));
    await waitFor(() => expect(saved).toHaveLength(1));
    expect(api.to(`${CHATS}/file`).map((c) => c.body)).toEqual([{ key: 'k1', file: 'f1' }, { key: 'k1', file: 'f1' }, { key: 'k1', file: 'f2' }]);
  });
});

describe('Pictures of an urgent alert', () => {
  const photo = { id: 'p1', name: 'door.png', mime: 'image/png', size: 5 };
  it('are added by an agent and shown on its page', async () => {
    stubUploads(photo);
    const alert = record({ alertNo: 'SOS-1', name: 'Asha', phone: '+919800000000', status: 'open', photos: [photo] }, { id: 'a1' });
    const api = mockApi({ [T('sos-alerts')]: rows([]), [`POST ${API}/sos`]: { status: 201, body: { alert } }, [`GET ${M('sos-alerts')}/a1`]: alert });
    renderPage(<SosAlerts title="Urgent alerts" />, { definition, session: agent });
    await userEvent.click(await screen.findByRole('button', { name: 'Log an alert' }));
    const dialog = screen.getByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText('Phone'), { target: { value: '+919800000000' } });
    fireEvent.change(dialog.querySelector('input[type="file"]')!, { target: { files: [png('door.png')] } });
    expect(await within(dialog).findByText('door.png')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Raise the alert' }));
    expect(await screen.findByRole('img', { name: 'door.png' })).toBeInTheDocument();
    expect(api.to(`POST ${API}/sos`)[0]?.body).toMatchObject({ photos: [photo] });
  });
});
