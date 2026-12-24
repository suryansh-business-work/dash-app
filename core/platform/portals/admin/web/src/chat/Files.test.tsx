import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it } from 'vitest';
import { stubEventSource } from '../../../../../ui/src/test/eventSource.ts';
import { definition, owner } from '../fixtures.ts';
import { CHAT, message, overview, stubUploads, thread } from './fakes.ts';
import { TeamChat } from './TeamChat.tsx';

const SEND = `POST ${CHAT}/threads/c-1/messages`;
const file = (id: string, name: string, mime: string, size = 2048) => ({ id, name, mime, size, voice: null });
const base = (over = {}) => ({
  [`GET ${CHAT}`]: overview(), [`GET ${CHAT}/calls`]: { items: [], ice: [] }, [`POST ${CHAT}/threads/c-1/read`]: { read: true },
  [`GET ${CHAT}/threads/c-1/messages`]: { thread: thread(), messages: [message()], pinned: [], more: false, marks: [] }, ...over,
});
const open = async () => {
  renderPage(<TeamChat title="Team chat" />, { definition, session: owner });
  await userEvent.click(await screen.findByRole('button', { name: /# sales/ }));
  await screen.findByRole('list', { name: 'Messages' });
};
const picker = () => screen.getByText('Add files').parentElement!.querySelector<HTMLInputElement>('input[type=file]')!;
const pick = (...files: File[]) => userEvent.upload(picker(), files, { applyAccept: false });

beforeEach(() => { stubEventSource(); });

describe('files in team chat', () => {
  it('shows photos and videos in the message and other files as links', async () => {
    const files = [file('f1', 'desk.png', 'image/png'), file('f2', 'tour.mp4', 'video/mp4'), file('f3', 'plan.pdf', 'application/pdf')];
    mockApi(base({ [`GET ${CHAT}/threads/c-1/messages`]: { thread: thread(), messages: [message({ text: '', files }), message({ id: 'm2', text: 'Nice', replyTo: 'm1' })], pinned: [message({ text: '', files })], more: false, marks: [] } }));
    await open();
    expect(await screen.findByRole('img', { name: 'desk.png' })).toHaveAttribute('src', `${CHAT}/files/f1`);
    expect(screen.getByLabelText('tour.mp4')).toHaveAttribute('src', `${CHAT}/files/f2`);
    expect(screen.getByRole('link', { name: 'plan.pdf' })).toHaveAttribute('href', `${CHAT}/files/f3`);
    expect(screen.getByText('· 2 KB')).toBeInTheDocument();
    expect(screen.getAllByText('Asha: desk.png, tour.mp4, plan.pdf')).toHaveLength(2);
  });

  it('sends files with or without words, and takes one off', async () => {
    const api = mockApi(base({ [SEND]: message({ id: 'm9' }), [`DELETE ${CHAT}/files/f2`]: { status: 404, body: { error: 'gone' } } }));
    let arrive: (v?: unknown) => void = () => undefined;
    const wait = new Promise((done) => { arrive = done; });
    const sent = stubUploads({ body: file('f1', 'a.png', 'image/png'), wait }, { wait, body: file('f2', 'b.png', 'image/png') });
    await open();
    await pick(new File(['a'], 'a.png'), new File(['b'], 'b.png'));
    expect(screen.getByText('a.png · sending…')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Wait until every file has arrived')).toBeInTheDocument();
    // One that is still on its way can be taken off too.
    await pick(new File(['c'], 'c.png'));
    await userEvent.click(screen.getByRole('button', { name: 'Take off c.png' }));
    arrive();
    expect(await screen.findByText('b.png')).toBeInTheDocument();
    expect(sent.map((s) => s.name)).toEqual(['a.png', 'b.png', 'c.png']);
    expect(sent[0]!.url).toBe(`${CHAT}/threads/c-1/files`);
    await userEvent.click(screen.getByRole('button', { name: 'Take off b.png' }));
    await waitFor(() => expect(api.to(`DELETE ${CHAT}/files/f2`)).toHaveLength(1));
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    await waitFor(() => expect(api.to(SEND)[0]?.body).toEqual({ text: '', replyTo: null, files: ['f1'] }));
    await waitFor(() => expect(screen.queryByText('a.png')).not.toBeInTheDocument());
  });

  it('says why a file cannot be added', async () => {
    mockApi(base());
    stubUploads({ status: 422, body: { error: 'Invalid', fields: { file: 'This type of file is not allowed.' } } }, { status: 500, body: { error: 'Down' } });
    await open();
    await pick(new File(['x'], 'run.exe'));
    expect(await screen.findByText('run.exe: This type of file is not allowed.')).toBeInTheDocument();
    await pick(new File(['x'], 'b.txt'));
    expect(await screen.findByText('b.txt: Down')).toBeInTheDocument();
    const big = new File(['x'], 'film.mp4');
    Object.defineProperty(big, 'size', { value: 26 * 1024 * 1024 });
    await pick(big);
    expect(await screen.findByText('film.mp4 is too big: use a file of at most 25 MB.')).toBeInTheDocument();
    stubUploads({ body: file('f1', 'a.png', 'image/png') });
    await pick(...Array.from({ length: 11 }, (_, i) => new File(['a'], `p${i}.png`)));
    expect(await screen.findByText('Send at most 10 files at once.')).toBeInTheDocument();
    expect(within(screen.getByRole('list', { name: 'Added files' })).getAllByRole('listitem')).toHaveLength(10);
    expect(picker()).toBeDisabled();
  });
});
