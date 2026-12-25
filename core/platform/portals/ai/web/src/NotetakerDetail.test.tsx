import { mockApi } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { FAILED, show } from './fixtures.ts';
import { NotetakerDetail } from './NotetakerDetail.tsx';
import type { MeetingDetail } from './notetakerApi.ts';
import { detail, NT, sharing } from './notetakerFixtures.ts';

const ONE = `${NT}/meetings/m1`;
const GET = `GET ${ONE}`;

const open = (found: MeetingDetail, routes: Record<string, unknown> = {}, query = '') => {
  const onOpen = vi.fn();
  const api = mockApi({ [GET]: found, [`GET ${ONE}/transcript`]: { items: [], total: 0, page: 0, pageSize: 100, purgedAt: null, from: 'bot' }, [`GET ${ONE}/activity`]: { items: [] }, ...routes });
  show(<NotetakerDetail id="m1" onOpen={onOpen} />, { query });
  return { api, onOpen };
};
const buttons = () => screen.getAllByRole('button').map((b) => b.textContent);
const sure = async (name: string) => userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name }));

afterEach(() => vi.useRealTimers());

describe('a finished meeting', () => {
  it('shows who it was about, how it went and the notes', async () => {
    open(detail({ linked: { portal: 'crm', module: 'leads', id: 'l1', label: 'Ravi Kumar' }, owner: 'ravi@acme.com', guests: ['asha@blue.in'] }));
    expect(await screen.findByRole('heading', { name: 'Weekly sync' })).toBeInTheDocument();
    expect(screen.getByText('General meeting · Mixed languages · About Ravi Kumar · With asha@blue.in')).toBeInTheDocument();
    expect(screen.getByText('Completed')).toBeInTheDocument();
    expect(screen.getByText('Notes ready')).toBeInTheDocument();
    expect(screen.getByText('30 min')).toBeInTheDocument();
    expect(screen.getByText('6 of 6 parts heard')).toBeInTheDocument();
    expect(screen.getByText('120 lines')).toBeInTheDocument();
    expect(screen.getByText('ravi@acme.com')).toBeInTheDocument();
    expect(screen.getByText('The team agreed to ship on Friday.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open Google Meet' })).toHaveAttribute('href', 'https://meet.google.com/abc-defg-hij');
    expect(buttons()).toEqual(expect.arrayContaining(['Write notes again', 'Mark as reviewed', 'Export', 'Remove the words', 'Delete']));
    expect(buttons()).not.toContain('Join now');
  });

  it('marks the notes as reviewed', async () => {
    const { api } = open(detail());
    await screen.findByRole('button', { name: 'Mark as reviewed' });
    api.set(GET, detail({ reviewedAt: '2026-12-21T10:00:00.000Z', reviewedBy: 'asha@acme.com', actions: ['regenerate', 'export', 'remove-transcript', 'delete'] }));
    api.set(`POST ${ONE}/review`, detail());
    await userEvent.click(screen.getByRole('button', { name: 'Mark as reviewed' }));
    expect(await screen.findByText('Reviewed')).toBeInTheDocument();
    expect(screen.getByText(/Reviewed by asha@acme.com on/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Mark as reviewed' })).not.toBeInTheDocument();
    expect(api.to(`POST ${ONE}/review`)).toHaveLength(1);
  });

  it('asks before it writes the notes again', async () => {
    const { api } = open(detail(), { [`POST ${ONE}/regenerate`]: detail() });
    await userEvent.click(await screen.findByRole('button', { name: 'Write notes again' }));
    expect(await screen.findByText(/replaced, and so are the changes/)).toBeInTheDocument();
    await sure('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${ONE}/regenerate`)).toHaveLength(0);
    await userEvent.click(screen.getByRole('button', { name: 'Write notes again' }));
    await sure('Write them again');
    await waitFor(() => expect(api.to(`POST ${ONE}/regenerate`)).toHaveLength(1));
    expect(await screen.findByText('The notes were written again.')).toBeInTheDocument();
  });

  it('removes the words after asking', async () => {
    const { api } = open(detail(), { [`DELETE ${ONE}/transcript`]: detail({ transcriptLines: 0 }) });
    await userEvent.click(await screen.findByRole('button', { name: 'Remove the words' }));
    await sure('Remove the words');
    await waitFor(() => expect(api.to(`DELETE ${ONE}/transcript`)).toHaveLength(1));
    expect(await screen.findByText('The words are removed.')).toBeInTheDocument();
  });

  it('deletes the meeting after asking and goes back to the list', async () => {
    const { api, onOpen } = open(detail(), { [`DELETE ${ONE}`]: { ok: true } });
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('The notes and the words are deleted for good.')).toBeInTheDocument();
    await sure('Delete');
    await waitFor(() => expect(onOpen).toHaveBeenCalledWith(null));
    expect(api.to(`DELETE ${ONE}`)).toHaveLength(1);
  });

  it('stays where it is when the words or the meeting cannot be removed', async () => {
    const { onOpen } = open(detail({ linked: { portal: 'crm', module: 'leads', id: 'l7', label: '' } }), {
      [`DELETE ${ONE}/transcript`]: { status: 409, body: { error: 'The meeting is not over.' } }, [`DELETE ${ONE}`]: { status: 409, body: { error: 'Something is still recording.' } },
    });
    expect(await screen.findByText('General meeting · Mixed languages · About l7')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Remove the words' }));
    await sure('Remove the words');
    expect(await screen.findByText('The meeting is not over.')).toBeInTheDocument();
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await sure('Delete');
    expect(await screen.findByText('Something is still recording.')).toBeInTheDocument();
    expect(onOpen).not.toHaveBeenCalled();
  });

  it('says what went wrong when a change is refused', async () => {
    open(detail(), { [`POST ${ONE}/review`]: { status: 409, body: { error: 'The meeting has changed. Open it again.' } } });
    await userEvent.click(await screen.findByRole('button', { name: 'Mark as reviewed' }));
    expect(await screen.findByText('The meeting has changed. Open it again.')).toBeInTheDocument();
  });
});

describe('exporting the notes', () => {
  const files: Blob[] = [];
  const prepare = () => {
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: (file: Blob) => { files.push(file); return 'blob:x'; }, revokeObjectURL: () => {} }));
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
    return click;
  };

  it('downloads the notes as Markdown, as plain text, or with the words', async () => {
    const click = prepare();
    const asked = (call: { query: URLSearchParams }) => `${call.query.get('format')}-${call.query.get('transcript')}`;
    const { api } = open(detail(), { [`GET ${ONE}/export`]: { fileName: 'weekly-sync.md', mime: 'text/markdown', content: '# Weekly sync' } });
    await userEvent.click(await screen.findByRole('button', { name: 'Export' }));
    await userEvent.click(await screen.findByRole('menuitem', { name: 'Notes as Markdown' }));
    await waitFor(() => expect(click).toHaveBeenCalledTimes(1));
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await userEvent.click(await screen.findByRole('menuitem', { name: 'Notes as plain text' }));
    await waitFor(() => expect(click).toHaveBeenCalledTimes(2));
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await userEvent.click(await screen.findByRole('menuitem', { name: 'Notes and words as Markdown' }));
    await waitFor(() => expect(click).toHaveBeenCalledTimes(3));
    expect(api.to(`GET ${ONE}/export`).map(asked)).toEqual(['markdown-0', 'text-0', 'markdown-1']);
    expect(await files[0]!.text()).toBe('# Weekly sync');
    expect(files[0]!.type).toBe('text/markdown');
    click.mockRestore();
  });

  it('offers no export with the words when there are none, and can be left alone', async () => {
    open(detail({ transcriptLines: 0, actions: ['add-transcript', 'export', 'delete'] }));
    await userEvent.click(await screen.findByRole('button', { name: 'Export' }));
    expect(await screen.findByRole('menuitem', { name: 'Notes as plain text' })).toBeInTheDocument();
    expect(screen.queryByRole('menuitem', { name: 'Notes and words as Markdown' })).not.toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
  });

  it('says when the file could not be made', async () => {
    prepare();
    open(detail(), { [`GET ${ONE}/export`]: { status: 422, body: { error: 'There are no notes to export yet.' } } });
    await userEvent.click(await screen.findByRole('button', { name: 'Export' }));
    await userEvent.click(await screen.findByRole('menuitem', { name: 'Notes as Markdown' }));
    expect(await screen.findByText('There are no notes to export yet.')).toBeInTheDocument();
  });
});

describe('a meeting on its way', () => {
  it.each([
    ['queued', ['cancel'], /Waiting for the note taker to be free/],
    ['joining', ['stop'], /opening the Google Meet/],
    ['waiting-admission', ['stop'], /Let it in from the Google Meet/],
    ['recording', ['stop'], /in the meeting and listening/],
    ['processing', [], /notes are being written/],
  ])('says what is going on while it is %s', async (status, actions, text) => {
    open(detail({ status, actions, notes: null, notesStatus: 'none' }));
    expect(await screen.findByText(text)).toBeInTheDocument();
  });

  it('stops the note taker after asking, and reads itself again while it is busy', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { api } = open(detail({ status: 'recording', actions: ['stop'], notes: null, notesStatus: 'none', active: true }), { [`POST ${ONE}/stop`]: detail() });
    await userEvent.click(await screen.findByRole('button', { name: 'Stop' }));
    expect(await screen.findByText(/leaves the meeting and writes the notes/)).toBeInTheDocument();
    await sure('Stop and write the notes');
    await waitFor(() => expect(api.to(`POST ${ONE}/stop`)).toHaveLength(1));
    const before = api.to(GET).length;
    await act(() => vi.advanceTimersByTimeAsync(5100));
    await waitFor(() => expect(api.to(GET).length).toBeGreaterThan(before));
  });

  it('keeps reading itself while the notes are being written, and says so', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { api } = open(detail({ notesStatus: 'generating', notes: null }));
    expect(await screen.findAllByText('The notes are being written. This page updates by itself.')).not.toHaveLength(0);
    const before = api.to(GET).length;
    await act(() => vi.advanceTimersByTimeAsync(5100));
    await waitFor(() => expect(api.to(GET).length).toBeGreaterThan(before));
  });

  it('does not read itself again once it is over', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { api } = open(detail());
    await screen.findByRole('heading', { name: 'Weekly sync' });
    const before = api.to(GET).length;
    await act(() => vi.advanceTimersByTimeAsync(11_000));
    expect(api.to(GET)).toHaveLength(before);
  });

  it('joins a scheduled meeting now, cancels it after asking, or deletes it', async () => {
    const { api } = open(detail({ status: 'scheduled', actions: ['join-now', 'cancel', 'delete'], notes: null, notesStatus: 'none' }), {
      [`POST ${ONE}/join`]: detail({ status: 'queued' }), [`POST ${ONE}/cancel`]: detail({ status: 'cancelled' }),
    });
    expect(await screen.findByText('Scheduled')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Join now' }));
    await waitFor(() => expect(api.to(`POST ${ONE}/join`)).toHaveLength(1));
    expect(await screen.findByText('The note taker will join shortly.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(await screen.findByText('The note taker will not join it.')).toBeInTheDocument();
    await sure('Cancel the meeting');
    await waitFor(() => expect(api.to(`POST ${ONE}/cancel`)).toHaveLength(1));
    expect(await screen.findByText('The meeting is cancelled.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Delete' })).toBeInTheDocument();
  });
});

describe('a meeting that failed', () => {
  const failed = detail({ status: 'failed', actions: ['retry', 'add-transcript', 'delete'], notes: null, notesStatus: 'none', transcriptLines: 0, durationSeconds: 0, segmentsTotal: 0, failureCode: 'DENIED', failureReason: 'The host did not let the note taker in.' });

  it('says why and offers another try', async () => {
    const { api } = open(failed, { [`POST ${ONE}/retry`]: detail({ status: 'queued' }) });
    expect(await screen.findByText('The host did not let the note taker in.')).toBeInTheDocument();
    expect(screen.getByText('There are no notes yet.')).toBeInTheDocument();
    expect(screen.queryByText(/parts heard/)).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(api.to(`POST ${ONE}/retry`)).toHaveLength(1));
  });

  it('warns, and does not call it a failure, when a meeting that goes on stopped early', async () => {
    open(detail({ status: 'processing', actions: [], failureCode: 'CRASHED', failureReason: 'The note taker stopped early.', notes: null, notesStatus: 'none' }));
    const alert = await screen.findByText('The note taker stopped early.');
    expect(alert.closest('[role="alert"]')).toHaveClass('MuiAlert-colorWarning');
  });

  it('takes the words of a meeting by hand', async () => {
    const { api } = open(failed, { [`POST ${ONE}/transcript`]: detail() });
    await userEvent.click(await screen.findByRole('button', { name: 'Add the words' }));
    const first = screen.getByRole('dialog', { name: 'Add the words of Weekly sync' });
    await userEvent.click(within(first).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Add the words' }));
    const dialog = screen.getByRole('dialog', { name: 'Add the words of Weekly sync' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Write the notes' }));
    expect(await within(dialog).findByText('Paste the words of the meeting, or choose a file.')).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText(/^Words of the meeting/), { target: { value: 'Asha: Hello' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Write the notes' }));
    await waitFor(() => expect(api.to(`POST ${ONE}/transcript`)[0]?.body).toEqual({ text: 'Asha: Hello' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('keeps the name of a file that was chosen', async () => {
    const { api } = open(failed, { [`POST ${ONE}/transcript`]: detail() });
    await userEvent.click(await screen.findByRole('button', { name: 'Add the words' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.upload(within(dialog).getByLabelText('Choose a file'), new File(['Hello'], 'call.vtt', { type: 'text/vtt' }));
    await within(dialog).findByText('call.vtt');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Write the notes' }));
    await waitFor(() => expect(api.to(`POST ${ONE}/transcript`)[0]?.body).toEqual({ text: 'Hello', name: 'call.vtt' }));
  });
});

describe('a meeting that is somebody else\'s', () => {
  it('can be read and exported, not changed', async () => {
    open(detail({ canChange: false }));
    expect(await screen.findByRole('heading', { name: 'Weekly sync' })).toBeInTheDocument();
    expect(buttons()).toContain('Export');
    for (const name of ['Write notes again', 'Mark as reviewed', 'Remove the words', 'Delete', 'Edit the notes']) expect(screen.queryByRole('button', { name })).not.toBeInTheDocument();
  });
});

describe('a meeting that cannot be opened', () => {
  it('says so and leads back to the list', async () => {
    const { onOpen } = open(detail(), { [GET]: { status: 404, body: { error: 'This meeting was not found.' } } });
    expect(await screen.findByText('This meeting was not found.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'All meetings' }));
    expect(onOpen).toHaveBeenCalledWith(null);
  });

  it('shows a spinner while it loads, and a way to try again', async () => {
    const { api } = open(detail(), { [GET]: FAILED });
    expect(await screen.findByText(/Something went wrong on our side/)).toBeInTheDocument();
    api.set(GET, detail());
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('heading', { name: 'Weekly sync' })).toBeInTheDocument();
  });
});

describe('sharing a meeting', () => {
  const SHARE = `PUT ${ONE}/sharing`;
  const named = detail({ sharing: sharing({ sharedWith: ['ravi@acme.com', 'mia@acme.com'] }) });
  const share = async (found = named, routes: Record<string, unknown> = {}) => {
    const { api } = open(found, { [SHARE]: sharing(), ...routes });
    await userEvent.click(await screen.findByRole('button', { name: 'Share' }));
    return { api, dialog: screen.getByRole('dialog', { name: 'Share Weekly sync' }) };
  };
  const type = (dialog: HTMLElement, value: string) => fireEvent.change(within(dialog).getByLabelText(/^People who may read it/), { target: { value } });

  it('says how many people it is shared with and has a tab for who spoke', async () => {
    open(named);
    expect(await screen.findByText('Shared with 2')).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Speakers' })).toBeInTheDocument();
  });

  it('names the colleagues who may read it and saves the list', async () => {
    const { api, dialog } = await share();
    expect(within(dialog).getByLabelText(/^People who may read it/)).toHaveValue('ravi@acme.com\nmia@acme.com');
    expect(within(dialog).getByText(/Name up to 20 colleagues/)).toBeInTheDocument();
    expect(within(dialog).queryByText(/switched off/)).not.toBeInTheDocument();
    type(dialog, 'ravi@acme.com, lena@acme.com\n');
    const before = api.to(GET).length;
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(SHARE)).toHaveLength(1));
    expect(api.to(SHARE)[0]?.body).toEqual({ emails: ['ravi@acme.com', 'lena@acme.com'] });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await waitFor(() => expect(api.to(GET).length).toBeGreaterThan(before));
  });

  it('stops sharing with an empty list', async () => {
    const { api, dialog } = await share();
    type(dialog, '');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(SHARE)[0]?.body).toEqual({ emails: [] }));
  });

  it('asks for email addresses, and not too many', async () => {
    const { api, dialog } = await share(detail());
    type(dialog, 'nobody');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Enter email addresses separated by commas or lines.')).toBeInTheDocument();
    type(dialog, Array.from({ length: 21 }, (_, i) => `p${i}@acme.com`).join('\n'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Share with 20 people at most.')).toBeInTheDocument();
    expect(api.to(SHARE)).toHaveLength(0);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('keeps the dialog open with the reason when the server refuses', async () => {
    const { dialog } = await share(named, { [SHARE]: { status: 422, body: { error: 'The note taker cannot share this.', fields: { emails: '"ghost@x.com" is not a member of this organization.' } } } });
    type(dialog, 'ghost@x.com');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('"ghost@x.com" is not a member of this organization.')).toBeInTheDocument();
  });

  it('warns that sharing is off when people can only be taken off the list', async () => {
    const { dialog } = await share(detail({ sharing: sharing({ enabled: false, sharedWith: ['ravi@acme.com'] }) }));
    expect(within(dialog).getByText(/Sharing is switched off for this organization\. You can only remove people\./)).toBeInTheDocument();
  });

  it('offers no sharing when it is off and nobody is on the list, or when it is not the person\'s to share', async () => {
    open(detail({ sharing: sharing({ enabled: false }) }));
    await screen.findByRole('heading', { name: 'Weekly sync' });
    expect(screen.queryByRole('button', { name: 'Share' })).not.toBeInTheDocument();
    expect(screen.queryByText(/^Shared with/)).not.toBeInTheDocument();
  });

  it('tells a colleague who shared it, and lets them read and nothing more', async () => {
    open(detail({ canChange: false, sharedWithMe: true, owner: 'ravi@acme.com', sharing: sharing({ canShare: false, sharedWithMe: true }) }));
    expect(await screen.findByText('ravi@acme.com shared this meeting with you. You can read it but not change it.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Share' })).not.toBeInTheDocument();
    expect(screen.queryByText(/^Shared with/)).not.toBeInTheDocument();
  });
});
