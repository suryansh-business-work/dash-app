/** The pieces the pages share: the transcript menu, a message's files, live reloads and the sound. */
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { tableBody } from './api.ts';
import { Files, filesOf } from './common.tsx';
import { agent, API, FakeEvents, stubEvents, stubSound } from './fixtures.ts';
import { chime, useLiveReload } from './live.ts';
import { TranscriptMenu } from './Transcript.tsx';

describe('Transcript', () => {
  const path = `${API}/tickets/t1`;
  const SEND = `POST ${path}/transcript/email`;

  it('downloads as a file, or goes to the customer by email', async () => {
    const api = mockApi({ [SEND]: { to: 'asha@example.com' } });
    renderPage(<TranscriptMenu path={path} email="asha@example.com" />, { session: agent });
    await userEvent.click(screen.getByRole('button', { name: 'Transcript' }));
    expect(screen.getByRole('menuitem', { name: 'Text file' })).toHaveAttribute('href', `${path}/transcript?format=txt`);
    expect(screen.getByRole('menuitem', { name: 'Word file' })).toHaveAttribute('href', `${path}/transcript?format=docx`);
    await userEvent.click(screen.getByRole('menuitem', { name: 'Email it…' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByLabelText('Send to')).toHaveValue('asha@example.com');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('The transcript is on its way to asha@example.com.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(SEND)[0]?.body).toEqual({ to: 'asha@example.com' });
  });

  it('checks the address, shows a refusal and closes on Cancel', async () => {
    const api = mockApi({ [SEND]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { to: 'This address does not take emails' } } } });
    renderPage(<TranscriptMenu path={path} email="" />, { session: agent });
    await userEvent.click(screen.getByRole('button', { name: 'Transcript' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Email it…' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send' }));
    expect(await within(dialog).findByText('Enter a valid email address')).toBeInTheDocument();
    expect(api.calls).toHaveLength(0);
    fireEvent.change(within(dialog).getByLabelText('Send to'), { target: { value: 'sam@example.com' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send' }));
    expect(await within(dialog).findByText('This address does not take emails')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});

describe('A table query', () => {
  it('leaves the order to the server when the table has none', () => {
    expect(tableBody({ search: 'x', page: 2, pageSize: 50, sort: null, filters: [] })).toEqual({ q: 'x', page: 2, pageSize: 50, filters: [], urgentFirst: false });
  });
});

describe('Files of a message', () => {
  it('shows pictures as previews and the rest by name', () => {
    const files = filesOf([{ id: 'f1', mime: 'image/png' }, { id: 'f2', name: 'bill.pdf', mime: 'application/pdf' }, { id: 'f3' }, null, 'junk', { name: 'no id' }]);
    renderPage(<Files files={files} />, { session: agent });
    expect(screen.getByRole('img', { name: 'Picture' })).toHaveAttribute('src', '/api/o/acme/files/f1');
    expect(screen.getByRole('link', { name: 'bill.pdf' })).toHaveAttribute('href', '/api/o/acme/files/f2');
    expect(screen.getByRole('link', { name: 'File' })).toBeInTheDocument();
    expect(filesOf(undefined)).toEqual([]);
  });
});

describe('Live updates', () => {
  it('reloads once for many changes, only for its modules, and after the connection was lost', async () => {
    const send = stubEvents();
    const reload = vi.fn();
    function Page() {
      useLiveReload(['tickets'], reload);
      return null;
    }
    renderPage(<Page />, { session: agent });
    send('record', { module: 'chats', id: 'h1', action: 'created' });
    send('record', { module: 'tickets', id: 't1', action: 'created' });
    send('record', { module: 'tickets', id: 't2', action: 'created' });
    await waitFor(() => expect(reload).toHaveBeenCalledTimes(1));
    await new Promise((done) => { setTimeout(done, 500); });
    expect(reload).toHaveBeenCalledTimes(1);
    send('resync', {});
    expect(reload).toHaveBeenCalledTimes(2);
    expect(FakeEvents.all).toHaveLength(1);
  });

  it('plays a short sound where the browser can', () => {
    expect(() => chime()).not.toThrow(); // no audio here: silent
    const sound = stubSound();
    chime();
    expect(sound).toEqual({ count: 1, closed: 1 });
  });
});
