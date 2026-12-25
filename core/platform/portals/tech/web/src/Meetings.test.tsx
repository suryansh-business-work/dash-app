import { formatDateTime } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { emptyPage, gone, M, noMeetings, options, press, TECH } from './fixtures.ts';
import { Incidents } from './Incidents.tsx';
import { Meetings } from './Meetings.tsx';
import { kindLabel, type ActionItem, type MeetingList, type MeetingPage, type MeetingRequest, type MeetingRow } from './meetings.ts';
import { Releases } from './Releases.tsx';

const MEETINGS = `${TECH}/meetings`;
const AT = '2999-01-01T10:00:00.000Z';
const row = (over: Partial<MeetingRow> = {}): MeetingRow => ({
  id: 'm1', title: 'Post-mortem', status: 'completed', startsAt: AT, use: 'general', by: 'olga@acme.com', about: { module: 'incidents', id: 'i1', label: 'Shop is down' },
  hasNotes: true, openItems: 1, url: 'https://ai.test/o/acme/notetaker?meeting=m1', ...over,
});
const sent = (over: Partial<MeetingRequest> = {}): MeetingRequest => ({
  id: 'r1', title: 'Retro', startsAt: '', use: 'standup', state: 'sent', error: '', by: 'olga@acme.com', at: AT, label: 'Retro', url: null, ...over,
});
const list = (over: Partial<MeetingList> = {}): MeetingList => ({ items: [row()], requests: [], openItems: 0, ...over });
const action = (over: Partial<ActionItem> = {}): ActionItem => ({ index: 0, text: 'Add an alert', owner: 'Dev', due: 'Friday', done: false, tickedBy: '', issue: null, ...over });
const opened = (over: Partial<MeetingPage> = {}): MeetingPage => ({
  meeting: row(),
  notes: {
    summary: 'The disk was full.', decisions: ['Move the logs'], actionItems: [action(), action({ index: 1, text: 'Write it up', owner: '', due: '', issue: 'i9' })],
    followUps: ['Check again in a week'], blockers: ['Waiting for the host'], reviewedBy: 'olga@acme.com',
  },
  ...over,
});
const page = () => renderPage(<Meetings title="Meetings" />, options());
/** Types `value` into the field whose label matches, all at once (required ones end in a star). */
const fill = (place: HTMLElement, label: RegExp, value: string) => fireEvent.change(within(place).getByLabelText(label), { target: { value } });
const dialog = (name: string) => screen.findByRole('dialog', { name });

describe('Meetings', () => {
  it('names the kinds, and keeps a kind it does not know', () => {
    expect([kindLabel('standup'), kindLabel('other')]).toEqual(['Standup', 'other']);
  });

  it('is empty until a note taker was sent, then checks the form and sends one', async () => {
    const api = mockApi({ [`GET ${MEETINGS}`]: noMeetings, [`POST ${MEETINGS}`]: { status: 201, body: { request: sent() } } });
    page();
    expect(await screen.findByText('No meeting yet. Send a note taker to one.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Send a note taker' }));
    const d = await dialog('Send a note taker');
    await press(d, 'Send');
    for (const text of ['Give the meeting a name.', 'Paste the Google Meet link.', 'Tick this when everyone was told.']) expect(await within(d).findByText(text)).toBeInTheDocument();
    fill(d, /Meeting name/, 'Retro');
    fill(d, /Google Meet link/, 'https://zoom.us/j/1');
    await press(d, 'Send');
    expect(await within(d).findByText('Use a Google Meet link, like https://meet.google.com/abc-defg-hij.')).toBeInTheDocument();
    fill(d, /Google Meet link/, 'https://meet.google.com/abc-defg-hij');
    await userEvent.click(within(d).getByRole('checkbox', { name: /was told that it is recorded/ }));
    api.set(`GET ${MEETINGS}`, list({ items: [], requests: [sent()] }));
    await press(d, 'Send');
    await gone('Send a note taker');
    expect(api.to(`POST ${MEETINGS}`)[0]!.body).toEqual({ title: 'Retro', meetUrl: 'https://meet.google.com/abc-defg-hij', use: 'general', consent: true });
    expect(await screen.findByText('Waiting for an answer')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Send a note taker' }));
    await press(await dialog('Send a note taker'), 'Cancel');
    await gone('Send a note taker');
  });

  it('sends the time, the language and the kind', async () => {
    const api = mockApi({ [`GET ${MEETINGS}`]: noMeetings, [`POST ${MEETINGS}`]: { status: 201, body: { request: sent() } } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Send a note taker' }));
    const d = await dialog('Send a note taker');
    fill(d, /Meeting name/, 'Review');
    fill(d, /Google Meet link/, 'https://meet.google.com/abc-defg-hij?authuser=1');
    await userEvent.click(within(d).getByRole('button', { name: 'Time, kind and language' }));
    fireEvent.change(within(d).getByLabelText('Starts'), { target: { value: '2999-01-01T10:00' } });
    await userEvent.click(within(d).getByRole('combobox', { name: /Kind of meeting/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'Interview' }));
    await userEvent.click(within(d).getByRole('combobox', { name: /Language/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'Hindi' }));
    await userEvent.click(within(d).getByRole('checkbox', { name: /was told that it is recorded/ }));
    await press(d, 'Send');
    await waitFor(() => expect(api.to(`POST ${MEETINGS}`)).toHaveLength(1));
    expect(api.to(`POST ${MEETINGS}`)[0]!.body).toEqual({
      title: 'Review', meetUrl: 'https://meet.google.com/abc-defg-hij?authuser=1', use: 'interview', consent: true, language: 'hi', scheduledAt: new Date('2999-01-01T10:00').toISOString(),
    });
  });

  it('shows what the note taker answered and what is left to do', async () => {
    mockApi({
      [`GET ${MEETINGS}`]: list({
        openItems: 2,
        requests: [
          sent(), sent({ id: 'r2', title: 'Interview', state: 'booked', url: 'https://ai.test/o/acme/notetaker?meeting=m9', startsAt: AT }),
          sent({ id: 'r3', title: 'Demo', state: 'refused', error: 'The note taker is not switched on.' }),
        ],
        items: [
          row(), row({ id: 'm2', title: 'Team talk', status: 'recording', hasNotes: false, about: { module: 'meetings', id: 'm2', label: 'Team talk' } }),
          row({ id: 'm3', title: 'Odd', status: 'strange', startsAt: '' }),
        ],
      }),
    });
    page();
    expect(await screen.findByText('2 action items are not done yet.')).toBeInTheDocument();
    expect(screen.getByText('The note taker will join')).toBeInTheDocument();
    expect(screen.getByText('Not booked')).toBeInTheDocument();
    expect(screen.getByText('The note taker is not switched on.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open it in the Note Taker' })).toHaveAttribute('href', 'https://ai.test/o/acme/notetaker?meeting=m9');
    expect(screen.getByText(`${formatDateTime(AT)} · Standup · olga@acme.com`)).toBeInTheDocument();
    const table = within(screen.getByRole('table', { name: 'Meetings' }));
    expect(table.getAllByText('Shop is down')).toHaveLength(2);
    expect(table.getByText('Recording')).toBeInTheDocument();
    expect(table.getByText('strange')).toBeInTheDocument();
    expect(table.getAllByText('—')).toHaveLength(2);
  });

  it('says it in the singular', async () => {
    mockApi({ [`GET ${MEETINGS}`]: list({ openItems: 1 }) });
    page();
    expect(await screen.findByText('1 action item is not done yet.')).toBeInTheDocument();
  });

  it('opens a meeting, reads its notes, ticks an item and makes an issue of one', async () => {
    const ticked = opened({ notes: { ...opened().notes!, actionItems: [action({ done: true }), action({ index: 1, text: 'Write it up', issue: null })] } });
    const api = mockApi({
      [`GET ${MEETINGS}`]: list(), [`GET ${MEETINGS}/m1`]: opened(), [`POST ${MEETINGS}/m1/actions/0`]: ticked,
      [`POST ${MEETINGS}/m1/actions/0/issue`]: { ...opened(), issue: 'i10' },
    });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Notes of Post-mortem' }));
    const d = within(await dialog('Post-mortem'));
    expect(await d.findByText('The disk was full.')).toBeInTheDocument();
    for (const text of ['Move the logs', 'Check again in a week', 'Waiting for the host']) expect(d.getByText(text)).toBeInTheDocument();
    expect(d.getByText('Issue made')).toBeInTheDocument();
    expect(d.getByRole('link', { name: 'Open the whole meeting in the Note Taker' })).toHaveAttribute('href', 'https://ai.test/o/acme/notetaker?meeting=m1');
    await userEvent.click(d.getByRole('checkbox', { name: /Add an alert/ }));
    await waitFor(() => expect(api.to(`POST ${MEETINGS}/m1/actions/0`)).toHaveLength(1));
    expect(api.to(`POST ${MEETINGS}/m1/actions/0`)[0]!.body).toEqual({ done: true });
    expect(await screen.findByText('Saved.')).toBeInTheDocument();
    await waitFor(() => expect(api.to(`GET ${MEETINGS}`)).toHaveLength(2));
    await userEvent.click(await d.findByRole('button', { name: 'Make an issue of: Add an alert' }));
    await waitFor(() => expect(api.to(`POST ${MEETINGS}/m1/actions/0/issue`)).toHaveLength(1));
    expect(await screen.findByText('The issue was made.')).toBeInTheDocument();
  });

  it('tells when an action item cannot be ticked', async () => {
    mockApi({ [`GET ${MEETINGS}`]: list(), [`GET ${MEETINGS}/m1`]: opened(), [`POST ${MEETINGS}/m1/actions/0`]: { status: 409, body: { error: 'The notes changed a moment ago.' } } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Notes of Post-mortem' }));
    await userEvent.click(await within(await dialog('Post-mortem')).findByRole('checkbox', { name: /Add an alert/ }));
    expect(await screen.findByText('The notes changed a moment ago.')).toBeInTheDocument();
  });

  it('leaves out the parts the notes do not have', async () => {
    const bare = { summary: 'Short.', decisions: [], actionItems: [], followUps: [], blockers: [], reviewedBy: '' };
    mockApi({ [`GET ${MEETINGS}`]: list(), [`GET ${MEETINGS}/m1`]: opened({ notes: bare }) });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Notes of Post-mortem' }));
    const d = within(await dialog('Post-mortem'));
    expect(await d.findByText('Short.')).toBeInTheDocument();
    for (const part of ['Decisions', 'Action items', 'Follow-ups', 'Blockers']) expect(d.queryByText(part)).not.toBeInTheDocument();
  });

  it('says why a meeting has no notes', async () => {
    const api = mockApi({ [`GET ${MEETINGS}`]: list({ items: [row({ hasNotes: false })] }), [`GET ${MEETINGS}/m1`]: opened({ notes: null, meeting: row({ status: 'recording', hasNotes: false }) }) });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Notes of Post-mortem' }));
    expect(await within(await dialog('Post-mortem')).findByText(/The notes are not ready yet/)).toBeInTheDocument();
    api.set(`GET ${MEETINGS}/m1`, opened({ notes: null, meeting: row({ status: 'failed', hasNotes: false }) }));
    await press(await dialog('Post-mortem'), 'Close');
    await gone('Post-mortem');
    await userEvent.click(screen.getByRole('button', { name: 'Notes of Post-mortem' }));
    expect(await within(await dialog('Post-mortem')).findByText(/the meeting was not recorded/)).toBeInTheDocument();
  });
});

describe('Meetings about a record', () => {
  const about = { module: 'incidents', id: 'i1' };

  it('are the post-mortem notes of an incident, and a note taker sent there is about it', async () => {
    const incident = record({ title: 'Shop is down', status: 'resolved', public: false }, { id: 'i1' });
    const api = mockApi({
      [`GET ${M}/incidents`]: { ...emptyPage, items: [incident], total: 1 }, [`GET ${TECH}/incidents/i1/updates`]: { incident, updates: [] },
      [`GET ${TECH}/status/mails/i1`]: { items: [] }, [`GET ${MEETINGS}`]: list(), [`POST ${MEETINGS}`]: { status: 201, body: { request: sent() } },
    });
    renderPage(<Incidents title="Incidents" />, options());
    expect(await screen.findByText('Post-mortem notes')).toBeInTheDocument();
    expect(await screen.findByRole('button', { name: 'Notes of Post-mortem' })).toBeInTheDocument();
    expect(api.to(`GET ${MEETINGS}`)[0]!.query.get('about')).toBe(`${about.module}:${about.id}`);
    await userEvent.click(screen.getByRole('button', { name: 'Send a note taker' }));
    const d = await dialog('Send a note taker');
    fill(d, /Meeting name/, 'Post-mortem');
    fill(d, /Google Meet link/, 'https://meet.google.com/abc-defg-hij');
    await userEvent.click(within(d).getByRole('checkbox', { name: /was told that it is recorded/ }));
    await press(d, 'Send');
    await waitFor(() => expect(api.to(`POST ${MEETINGS}`)).toHaveLength(1));
    expect(api.to(`POST ${MEETINGS}`)[0]!.body).toMatchObject({ title: 'Post-mortem', about });
  });

  it('are the meeting notes of a release', async () => {
    const release = { id: 'r1', release: '1.4.0', name: null, environment: 'production', status: 'released', releaseDate: '2026-12-15', before: 4, after: 4, worse: false, began: [] };
    const api = mockApi({
      [`GET ${TECH}/releases/compare`]: { days: 3, items: [release] }, [`GET ${M}/releases`]: emptyPage, [`GET ${TECH}/releases/r1/notes`]: { release: record({ release: '1.4.0' }, { id: 'r1' }), recipients: [], canManage: true, mails: [] },
      [`GET ${MEETINGS}`]: noMeetings,
    });
    renderPage(<Releases title="Releases" />, options());
    await userEvent.click(await screen.findByRole('button', { name: 'Notes of 1.4.0, Production' }));
    const drawer = await dialog('Release 1.4.0');
    expect(await within(drawer).findByText('Meeting notes')).toBeInTheDocument();
    expect(await within(drawer).findByText(/No meeting about this yet/)).toBeInTheDocument();
    expect(api.to(`GET ${MEETINGS}`)[0]!.query.get('about')).toBe('releases:r1');
  });
});
