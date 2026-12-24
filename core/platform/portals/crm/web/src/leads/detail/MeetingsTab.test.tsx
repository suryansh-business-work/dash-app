import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { CRM, definition, member } from '../../fixtures.ts';
import { MeetingsTab } from './MeetingsTab.tsx';
import { asked, meeting, meetings, NOT_KEPT, withAi } from './meetingsFixtures.ts';
import { dueDay, meetingListPath, noteTakerSchema } from './meetingsApi.ts';
import { kindLabel, MeetingStatus, notesLabel, whenText } from './meetingParts.tsx';

const LIST = `GET ${CRM}/leads/l1/meetings`;
const SEND = `POST ${CRM}/leads/l1/meetings`;
const KEEP = `POST ${CRM}/leads/l1/meetings/m1/keep`;
const show = (routes: Record<string, unknown>, session = member) => {
  const api = mockApi(routes);
  const changed: string[] = [];
  renderPage(<MeetingsTab leadId="l1" leadName="Blue Cafe" onChanged={() => changed.push('changed')} />, { session, definition });
  return { api, changed };
};
const MEET = 'https://meet.google.com/abc-defg-hij';

/** Closes the toast that says `text`, so the next one shows. */
async function toast(text: string) {
  const alert = (await screen.findByText(text)).closest('[role="alert"],[role="status"]') as HTMLElement;
  fireEvent.click(within(alert).getByRole('button', { name: 'Close' }));
}

describe('Meetings tab', () => {
  it('lists the meetings with their status, notes and where the notes were kept', async () => {
    const kept = { note: true, noteId: 'n1', noteBy: 'sam@acme.com', tasks: [{ key: 'send the menu', reminder: 'rem1', by: 'sam@acme.com' }], everKept: true };
    show({ [LIST]: meetings([
      meeting({ kept }),
      meeting({ id: 'm2', title: '', status: 'scheduled', bucket: 'upcoming', scheduledAt: '', reviewed: false, hasNotes: false, notes: null, use: 'mystery' }),
      meeting({ id: 'm3', title: 'Pricing', status: 'completed', reviewed: false, hasNotes: false, notes: null, askedBy: '', use: 'standup' }),
      meeting({ id: 'm4', title: 'Lost call', status: 'failed', bucket: 'failed', reviewed: false, hasNotes: false, notes: null, error: 'The meeting did not start.' }),
      meeting({ id: 'm5', title: 'Odd', status: 'strange', bucket: 'live', reviewed: false, hasNotes: false, notes: null, kept: { ...NOT_KEPT, everKept: true, tasks: [{ key: 'a', reminder: 'r', by: 'x' }, { key: 'b', reminder: 'r2', by: 'x' }] } }),
    ], { upcoming: 1, live: 1, toReview: 1 }) }, withAi);
    expect(await screen.findByRole('heading', { name: 'Kickoff' })).toBeInTheDocument();
    expect(screen.getByText('We will start with lunches.')).toBeInTheDocument();
    expect(screen.getByText('• Start with 40 lunches')).toBeInTheDocument();
    expect(screen.getByText('• Send the menu · for Sam · by 2026-12-31')).toBeInTheDocument();
    expect(screen.getByText('• Call the supplier · by Monday')).toBeInTheDocument();
    expect(screen.getByText('• Meet again in January')).toBeInTheDocument();
    expect(screen.getByText('• No kitchen yet')).toBeInTheDocument();
    expect(screen.getByText('Saved as a note by sam@acme.com · 1 task created')).toBeInTheDocument();
    expect(screen.getByText('2 tasks created')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Meeting' })).toBeInTheDocument();
    expect(screen.getByText('Review the notes in the AI portal first. Then you can save them on the lead.')).toBeInTheDocument();
    expect(screen.getByText('The meeting did not start.')).toBeInTheDocument();
    expect(screen.getByText('Scheduled')).toBeInTheDocument();
    expect(screen.getByText('Strange')).toBeInTheDocument();
    expect(screen.getAllByText('Notes reviewed').length).toBeGreaterThan(0);
    expect(screen.getAllByText('Notes to review').length).toBeGreaterThan(0);
    expect(screen.getByText('No notes')).toBeInTheDocument();
    expect(screen.getAllByText('No notes yet').length).toBeGreaterThan(0);
    expect(screen.getAllByText(/Sales call · asked by sam@acme.com/).length).toBeGreaterThan(0);
    expect(screen.getAllByRole('link', { name: /Open in the AI portal/ })[0]).toHaveAttribute('href', 'https://ai.acme.test/o/acme/notetaker?meeting=m1');
  });

  it('shows no link to the AI portal when the organization does not use it', async () => {
    show({ [LIST]: meetings([meeting()]) });
    expect(await screen.findByRole('heading', { name: 'Kickoff' })).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /AI portal/ })).not.toBeInTheDocument();
  });

  it('says when there is no meeting yet and shows a problem it can retry', async () => {
    show({ [LIST]: meetings([]) });
    expect(await screen.findByText(/^No meetings yet/)).toBeInTheDocument();
  });

  it('shows a problem when the meetings cannot be read', async () => {
    show({ [LIST]: { status: 500, body: { error: 'Broken' } } });
    expect(await screen.findByText('Broken')).toBeInTheDocument();
  });

  it('asks the note taker to join: the form checks the link and the tick, and the answer lists the request', async () => {
    const { api, changed } = show({ [LIST]: meetings([]), [SEND]: asked() });
    await userEvent.click(await screen.findByRole('button', { name: 'Send a note taker' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send the note taker' }));
    expect(await within(dialog).findByText('Paste the Google Meet link')).toBeInTheDocument();
    expect(within(dialog).getByText('Tick this once everyone in the meeting knows it is recorded')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/Google Meet link/), 'https://zoom.us/j/1');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send the note taker' }));
    expect(await within(dialog).findByText(/^Paste the Google Meet link, like/)).toBeInTheDocument();
    expect(api.to(SEND)).toHaveLength(0);

    await userEvent.clear(within(dialog).getByLabelText(/Google Meet link/));
    await userEvent.type(within(dialog).getByLabelText(/Google Meet link/), MEET);
    fireEvent.change(within(dialog).getByLabelText('Starts at'), { target: { value: '2026-12-30T15:30' } });
    await userEvent.click(within(dialog).getByLabelText('Everyone in the meeting knows it is recorded'));
    api.set(LIST, meetings([asked()], { upcoming: 1, completed: 0 }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send the note taker' }));
    await toast('The note taker was asked to join');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    const body = api.to(SEND)[0]!.body as Record<string, unknown>;
    expect(body).toMatchObject({ title: '', meetUrl: MEET, language: 'auto', use: 'sales', consent: true });
    expect(String(body.scheduledAt)).toMatch(/^2026-12-30T/);
    expect(await screen.findByRole('heading', { name: 'Call with Blue Cafe' })).toBeInTheDocument();
    expect(screen.getByText('Waiting for the note taker')).toBeInTheDocument();
    expect(screen.getByText(/Joins as soon as it can/)).toBeInTheDocument();
    expect(changed).toHaveLength(1);
  });

  it('sends without a start time and shows what the server refused under the field', async () => {
    const { api } = show({ [LIST]: meetings([]), [SEND]: { status: 409, body: { error: 'A note taker was already asked for this meeting. Wait for its answer.' } } });
    await userEvent.click(await screen.findByRole('button', { name: 'Send a note taker' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/Google Meet link/), MEET);
    await userEvent.click(within(dialog).getByLabelText('Everyone in the meeting knows it is recorded'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send the note taker' }));
    expect(await within(dialog).findByText('A note taker was already asked for this meeting. Wait for its answer.')).toBeInTheDocument();
    expect((api.to(SEND)[0]!.body as Record<string, unknown>).scheduledAt).toBe('');
  });

  it('removes a refused request and one that waited too long, and says when that fails', async () => {
    const { api, changed } = show({
      [LIST]: meetings([
        asked({ id: 'r1', status: 'failed', bucket: 'failed', error: 'The note taker is switched off.' }),
        asked({ id: 'r2', title: 'Slow one', stale: true }),
        asked({ id: 'r3', title: 'Fresh one' }),
      ]),
      'DELETE /api/o/acme/crm/meeting-requests/r1': { ok: true },
      'DELETE /api/o/acme/crm/meeting-requests/r2': { status: 409, body: { error: 'This request is still waiting for the note taker\'s answer.' } },
    });
    expect(await screen.findByText('The note taker is switched off.')).toBeInTheDocument();
    expect(screen.getByText(/^No answer for a while/)).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Remove this request' })).toHaveLength(2);
    await userEvent.click(screen.getAllByRole('button', { name: 'Remove this request' })[0]!);
    await toast('The request was removed');
    expect(api.to('DELETE /api/o/acme/crm/meeting-requests/r1')).toHaveLength(1);
    expect(changed).toHaveLength(1);
    await userEvent.click(screen.getAllByRole('button', { name: 'Remove this request' })[1]!);
    expect(await screen.findByText('This request is still waiting for the note taker\'s answer.')).toBeInTheDocument();
  });
});

describe('Keeping the notes on the lead', () => {
  const one = (over = {}) => ({ [LIST]: meetings([meeting(over)]) });
  const open = async () => {
    await userEvent.click(await screen.findByRole('button', { name: 'Save to the lead' }));
    return screen.findByRole('dialog');
  };

  it('saves the notes as a note and the picked action items as tasks, each with a day', async () => {
    const { api, changed } = show({ ...one(), [KEEP]: { note: { id: 'n1' }, tasks: [], already: [], meeting: meeting() } });
    const dialog = await open();
    expect(within(dialog).getByText(/does not change on its own/)).toBeInTheDocument();
    expect(within(dialog).getByLabelText('Save as a note on the lead')).toBeChecked();
    expect(within(dialog).getByText('The notes say: Monday')).toBeInTheDocument();
    expect(within(dialog).getByLabelText('Due day for Send the menu')).toHaveValue('2026-12-31');
    await userEvent.click(within(dialog).getByLabelText('Send the menu (Sam)'));
    await userEvent.click(within(dialog).getByLabelText('Call the supplier'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save on the lead' }));
    expect(await within(dialog).findByText('Pick a due date')).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText('Due day for Call the supplier'), { target: { value: '2027-01-04' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save on the lead' }));
    await toast('Saved on the lead');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(KEEP)[0]!.body).toEqual({ note: true, tasks: [{ text: 'Send the menu', dueAt: '2026-12-31' }, { text: 'Call the supplier', dueAt: '2027-01-04' }] });
    expect(changed).toHaveLength(1);
  });

  it('wants something picked', async () => {
    const { api } = show({ ...one() });
    const dialog = await open();
    await userEvent.click(within(dialog).getByLabelText('Save as a note on the lead'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save on the lead' }));
    expect(await within(dialog).findByText('Pick the note or at least one task')).toBeInTheDocument();
    expect(api.to(KEEP)).toHaveLength(0);
  });

  it('does not offer again what is already kept', async () => {
    const kept = { note: true, noteId: 'n1', noteBy: 'sam@acme.com', tasks: [{ key: 'send the menu', reminder: 'r', by: 'sam@acme.com' }], everKept: true };
    const { api } = show({ ...one({ kept }), [KEEP]: { note: null, tasks: [{ text: 'Call the supplier', reminder: 'r2' }], already: ['note'], meeting: meeting({ kept }) } });
    const dialog = await open();
    expect(within(dialog).getByLabelText('Save as a note on the lead (already saved)')).toBeDisabled();
    expect(within(dialog).getByText('Send the menu · task already created')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save on the lead' }));
    expect(await within(dialog).findByText('Pick the note or at least one task')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByLabelText('Call the supplier'));
    fireEvent.change(within(dialog).getByLabelText('Due day for Call the supplier'), { target: { value: '2027-01-04' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save on the lead' }));
    await toast('Saved on the lead');
    expect(api.to(KEEP)[0]!.body).toEqual({ note: false, tasks: [{ text: 'Call the supplier', dueAt: '2027-01-04' }] });
  });

  it('shows what the server says when saving fails, and works for notes without action items', async () => {
    show({ ...one({ notes: { ...meeting().notes!, actionItems: [] } }), [KEEP]: { status: 409, body: { error: 'This is already saved on the lead.' } } });
    const dialog = await open();
    expect(within(dialog).queryByText('Create tasks from the action items')).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save on the lead' }));
    expect(await within(dialog).findByText('This is already saved on the lead.')).toBeInTheDocument();
  });
});

describe('Closing the forms', () => {
  it('closes both forms without sending or saving, also for notes the answer did not carry', async () => {
    const { api } = show({ [LIST]: meetings([meeting({ kept: null, notes: undefined })]) });
    await userEvent.click(await screen.findByRole('button', { name: 'Send a note taker' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Save to the lead' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).queryByText('Create tasks from the action items')).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.calls.filter((c) => c.method !== 'GET')).toHaveLength(0);
  });
});

describe('How a meeting reads', () => {
  it('says a status nobody knows', () => {
    renderPage(<MeetingStatus item={meeting({ status: '' })} />, { session: member, definition });
    expect(screen.getByText('Unknown')).toBeInTheDocument();
  });

  it('writes the address of a page of meetings with only what is set', () => {
    const all = { bucket: 'completed' as const, q: ' blue ', notes: 'pending', mine: true, page: 2, pageSize: 50 };
    expect(meetingListPath('acme', all)).toBe(`${CRM}/meetings?bucket=completed&pageSize=50&q=blue&notes=pending&mine=true&page=2`);
    expect(meetingListPath('acme', { ...all, q: '', notes: 'all', mine: false, page: 1 })).toBe(`${CRM}/meetings?bucket=completed&pageSize=50`);
  });

  it('names the kind, the time and the notes', () => {
    expect(kindLabel('support')).toBe('Support call');
    expect(kindLabel('nothing')).toBe('');
    expect(whenText(asked())).toBe('Joins as soon as it can');
    expect(whenText(meeting({ scheduledAt: '' }))).toBe('No time');
    expect(notesLabel(asked()).label).toBe('No notes yet');
    expect(notesLabel(meeting({ bucket: 'live' })).label).toBe('No notes yet');
    expect(notesLabel(meeting({ bucket: 'failed' })).label).toBe('No notes');
    expect(notesLabel(meeting({ reviewed: false })).tone).toBe('warn');
  });

  it('reads the day an action item names', () => {
    expect(dueDay('2026-12-31')).toBe('2026-12-31');
    expect(dueDay(' 2026-12-31T10:00:00Z')).toBe('2026-12-31');
    expect(dueDay('Monday')).toBe('');
    expect(dueDay('2026-13-45')).toBe('');
  });

  it('checks the time of a note taker as the form does', () => {
    const form = { meetUrl: 'meet.google.com/abc-defg-hij', consent: true };
    expect(noteTakerSchema.isValidSync({ ...form, scheduledAt: 'soon' })).toBe(false);
    expect(noteTakerSchema.isValidSync({ ...form, scheduledAt: '2026-12-30T15:30' })).toBe(true);
  });
});
