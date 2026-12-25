import { formatDateTime } from '@dashapp/platform-ui';
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { definition, ME, member } from './fixtures.ts';
import { Meetings } from './Meetings.tsx';
import { kindLabel, type ActionItem, type MeetingList, type MeetingPage, type MeetingRequest, type MeetingRow } from './meetings.ts';

const M = `${ME}/meetings`;
const AT = '2999-01-01T10:00:00.000Z';
const row = (over: Partial<MeetingRow> = {}): MeetingRow => ({
  id: 'm1', title: 'Planning', status: 'completed', scheduledAt: AT, use: 'general', mine: true, about: 'Asha Rao', aboutMe: true, hasNotes: true, openItems: 1,
  url: 'https://ai.test/o/acme/notetaker?meeting=m1', standup: null, ...over,
});
const sent = (over: Partial<MeetingRequest> = {}): MeetingRequest => ({
  id: 'r1', title: 'Retro', scheduledAt: '', use: 'standup', status: 'sent', error: '', meetingId: '', about: 'Asha Rao', createdAt: AT, url: null, ...over,
});
const list = (over: Partial<MeetingList> = {}): MeetingList => ({ items: [row()], requests: [], openItems: 0, people: [], ...over });
const item = (over: Partial<ActionItem> = {}): ActionItem => ({ index: 0, text: 'Write the notes', owner: 'Asha', due: 'Friday', done: false, mine: true, canTick: true, doneBy: '', doneAt: '', ...over });
const opened = (over: Partial<MeetingPage> = {}): MeetingPage => ({
  meeting: row(),
  notes: { summary: 'We agreed the plan.', decisions: ['Ship on Friday'], items: [item(), item({ index: 1, text: 'Book a room', owner: '', due: '', mine: false, canTick: false })], followUps: ['Meet again'], blockers: ['Waiting for design'], reviewedBy: 'asha@acme.com', meetingAt: AT },
  standup: null,
  ...over,
});
const page = (at = '/o/acme/meetings') => renderPage(<Meetings title="Meetings" />, { definition, session: member, path: at });
const inDialog = async (name: RegExp | string) => within(await screen.findByRole('dialog', { name }));

describe('Meetings', () => {
  it('names the kinds, and keeps a kind it does not know', () => {
    expect([kindLabel('standup'), kindLabel('other')]).toEqual(['Standup', 'other']);
  });

  it('is empty until a note taker was sent, then checks the form and sends one', async () => {
    const api = mockApi({ [`GET ${M}`]: list({ items: [] }), [`POST ${M}`]: { status: 201, body: { request: sent() } } });
    page();
    expect(await screen.findByText('No meeting yet. Send a note taker to one.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Send a note taker' }));
    const d = await inDialog('Send a note taker');
    await userEvent.click(d.getByRole('button', { name: 'Send' }));
    for (const text of ['Give the meeting a name.', 'Paste the Google Meet link.', 'Tick this when everyone was told.']) expect(await d.findByText(text)).toBeInTheDocument();
    expect(d.queryByLabelText(/Who it is about/)).not.toBeInTheDocument();
    await userEvent.type(d.getByLabelText(/Meeting name/), 'Retro');
    await userEvent.type(d.getByLabelText(/Google Meet link/), 'https://zoom.us/j/1');
    await userEvent.click(d.getByRole('button', { name: 'Send' }));
    expect(await d.findByText('Use a Google Meet link, like https://meet.google.com/abc-defg-hij.')).toBeInTheDocument();
    await userEvent.clear(d.getByLabelText(/Google Meet link/));
    await userEvent.type(d.getByLabelText(/Google Meet link/), 'https://meet.google.com/abc-defg-hij');
    await userEvent.click(d.getByRole('checkbox', { name: /was told that it is recorded/ }));
    api.set(`GET ${M}`, list({ items: [], requests: [sent()] }));
    await userEvent.click(d.getByRole('button', { name: 'Send' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${M}`)[0]!.body).toEqual({ title: 'Retro', meetUrl: 'https://meet.google.com/abc-defg-hij', use: 'general', consent: true });
    expect(await screen.findByText('Waiting for an answer')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Send a note taker' }));
    await userEvent.click((await inDialog('Send a note taker')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('sends the time, language, kind and the person it is about', async () => {
    const api = mockApi({
      [`GET ${M}`]: list({ items: [], people: [{ email: 'ravi@acme.com', name: 'Ravi Kumar' }, { email: 'nina@acme.com', name: '' }] }),
      [`POST ${M}`]: { status: 201, body: { request: sent() } },
    });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Send a note taker' }));
    const d = await inDialog('Send a note taker');
    await userEvent.type(d.getByLabelText(/Meeting name/), 'One to one');
    await userEvent.type(d.getByLabelText(/Google Meet link/), 'https://meet.google.com/abc-defg-hij?authuser=1');
    await userEvent.click(d.getByRole('button', { name: 'Time, kind and people' }));
    fireEvent.change(d.getByLabelText('Starts'), { target: { value: '2999-01-01T10:00' } });
    await userEvent.click(d.getByRole('combobox', { name: /Kind of meeting/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'Interview' }));
    await userEvent.click(d.getByRole('combobox', { name: /Language/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'Hindi' }));
    await userEvent.click(d.getByRole('combobox', { name: /Who it is about/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'Ravi Kumar' }));
    await userEvent.click(d.getByRole('checkbox', { name: /was told that it is recorded/ }));
    await userEvent.click(d.getByRole('button', { name: 'Send' }));
    await waitFor(() => expect(api.to(`POST ${M}`)).toHaveLength(1));
    expect(api.to(`POST ${M}`)[0]!.body).toEqual({
      title: 'One to one', meetUrl: 'https://meet.google.com/abc-defg-hij?authuser=1', use: 'interview', consent: true, language: 'hi', about: 'ravi@acme.com',
      scheduledAt: new Date('2999-01-01T10:00').toISOString(),
    });
  });

  it('shows what the note taker answered and what is given to me', async () => {
    mockApi({
      [`GET ${M}`]: list({
        openItems: 2,
        requests: [sent(), sent({ id: 'r2', title: 'Interview', status: 'booked', meetingId: 'm9', url: 'https://ai.test/o/acme/notetaker?meeting=m9', scheduledAt: AT }), sent({ id: 'r3', title: 'Demo', status: 'refused', error: 'The note taker is not switched on.' })],
        items: [row(), row({ id: 'm2', title: 'Chat', status: 'recording', mine: false, aboutMe: false, about: 'Ravi Kumar', hasNotes: false }), row({ id: 'm3', title: 'Odd', status: 'strange', about: '', aboutMe: false })],
      }),
    });
    page();
    expect(await screen.findByText('2 action items are given to you.')).toBeInTheDocument();
    expect(screen.getByText('The note taker will join')).toBeInTheDocument();
    expect(screen.getByText('Not booked')).toBeInTheDocument();
    expect(screen.getByText('The note taker is not switched on.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open it in the Note Taker' })).toHaveAttribute('href', 'https://ai.test/o/acme/notetaker?meeting=m9');
    expect(screen.getAllByText('Now · Standup')).toHaveLength(2);
    const table = within(screen.getByRole('table', { name: 'Meetings' }));
    expect(table.getByText('Done')).toBeInTheDocument();
    expect(table.getByText('Recording')).toBeInTheDocument();
    expect(table.getByText('strange')).toBeInTheDocument();
    expect(table.getByText('Ravi Kumar')).toBeInTheDocument();
    expect(table.getAllByText('You').length).toBeGreaterThan(0);
    expect(table.getAllByText(formatDateTime(AT)).length).toBeGreaterThan(0);
  });

  it('says it in the singular', async () => {
    mockApi({ [`GET ${M}`]: list({ openItems: 1 }) });
    page();
    expect(await screen.findByText('1 action item is given to you.')).toBeInTheDocument();
  });

  it('opens a meeting, reads its notes and ticks an action item', async () => {
    const api = mockApi({
      [`GET ${M}`]: list(), [`GET ${M}/m1`]: opened(), [`POST ${M}/m1/items/0`]: opened({ notes: { ...opened().notes!, items: [item({ done: true })] } }),
    });
    page();
    await userEvent.click(await screen.findByText('Planning'));
    const d = await inDialog('Planning');
    expect(await d.findByText('We agreed the plan.')).toBeInTheDocument();
    for (const text of ['Ship on Friday', 'Meet again', 'Waiting for design', 'Book a room']) expect(d.getByText(text)).toBeInTheDocument();
    expect(d.getByRole('checkbox', { name: /Book a room/ })).toBeDisabled();
    expect(d.getByRole('link', { name: 'Open the whole meeting in the Note Taker' })).toHaveAttribute('href', 'https://ai.test/o/acme/notetaker?meeting=m1');
    await userEvent.click(d.getByRole('checkbox', { name: /Write the notes/ }));
    await waitFor(() => expect(api.to(`POST ${M}/m1/items/0`)).toHaveLength(1));
    expect(api.to(`POST ${M}/m1/items/0`)[0]!.body).toEqual({ done: true });
    await waitFor(() => expect(api.to(`GET ${M}`)).toHaveLength(2));
    await userEvent.click(d.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('tells when an item cannot be ticked', async () => {
    mockApi({ [`GET ${M}`]: list(), [`GET ${M}/m1`]: opened(), [`POST ${M}/m1/items/0`]: { status: 409, body: { error: 'The notes changed a moment ago.' } } });
    page('/o/acme/meetings?meeting=m1');
    const d = await inDialog('Planning');
    await userEvent.click(await d.findByRole('checkbox', { name: /Write the notes/ }));
    expect(await screen.findByText('The notes changed a moment ago.')).toBeInTheDocument();
  });

  it('leaves out the parts the notes do not have', async () => {
    const bare = { summary: 'Short.', decisions: [], items: [], followUps: [], blockers: [], reviewedBy: '', meetingAt: AT };
    mockApi({ [`GET ${M}`]: list(), [`GET ${M}/m1`]: opened({ notes: bare }) });
    page('/o/acme/meetings?meeting=m1');
    const d = await inDialog('Planning');
    expect(await d.findByText('Short.')).toBeInTheDocument();
    for (const part of ['Decisions', 'Action items', 'Follow-ups', 'Blockers']) expect(d.queryByText(part)).not.toBeInTheDocument();
  });

  it('says why a meeting has no notes', async () => {
    const api = mockApi({ [`GET ${M}`]: list(), [`GET ${M}/m1`]: opened({ notes: null, meeting: row({ status: 'recording', hasNotes: false, about: '', aboutMe: false, mine: false }) }) });
    page('/o/acme/meetings?meeting=m1');
    const d = await inDialog('Meeting');
    expect(await d.findByText(/The notes are not ready yet/)).toBeInTheDocument();
    expect(d.getByText('Someone else')).toBeInTheDocument();
    expect(d.getByText('—')).toBeInTheDocument();
    api.set(`GET ${M}/m1`, opened({ notes: null, meeting: row({ status: 'failed', hasNotes: false }) }));
    await userEvent.click(d.getByRole('button', { name: 'Close' }));
    await userEvent.click(await screen.findByText('Planning'));
    expect(await (await inDialog('Planning')).findByText(/the meeting was not recorded/)).toBeInTheDocument();
  });

  it('reads a standup as yesterday, today and blockers', async () => {
    const standup = { yesterday: ['Fixed the login'], today: [], blockers: ['Waiting for design'] };
    mockApi({
      [`GET ${M}`]: list({ items: [row({ id: 's1', title: 'Daily', use: 'standup', standup }), row({ id: 'g1', title: 'Other' })] }),
      [`GET ${M}/s1`]: opened({ meeting: row({ id: 's1', title: 'Daily', use: 'standup', standup }), standup }),
    });
    page('/o/acme/meetings?selectedtab=standups');
    expect(await screen.findByText('Fixed the login')).toBeInTheDocument();
    expect(screen.getByText('Nothing said')).toBeInTheDocument();
    expect(screen.queryByText('Other')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Open notes' }));
    const d = await inDialog('Daily');
    expect(await d.findByText('Standup')).toBeInTheDocument();
    expect(d.getByText('Waiting for design')).toBeInTheDocument();
  });

  it('has no standups yet', async () => {
    mockApi({ [`GET ${M}`]: list() });
    page('/o/acme/meetings?selectedtab=standups');
    expect(await screen.findByText(/No standup notes yet/)).toBeInTheDocument();
  });
});
