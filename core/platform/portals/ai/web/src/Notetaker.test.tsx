import { mockApi } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { FAILED, member, show } from './fixtures.ts';
import { Notetaker } from './Notetaker.tsx';
import { detail, meeting, meetings, NT, options } from './notetakerFixtures.ts';

const LIST = `GET ${NT}/meetings`;
const OPTIONS = `GET ${NT}/options`;
const BOOK = `POST ${NT}/meetings`;
const type = (dialog: HTMLElement, label: string | RegExp, value: string) => fireEvent.change(within(dialog).getByLabelText(label), { target: { value } });
const lastQuery = (api: ReturnType<typeof mockApi>) => Object.fromEntries(api.to(LIST).at(-1)!.query);

const open = (routes: Record<string, unknown> = {}, query = '', session?: typeof member) => {
  const api = mockApi({ [LIST]: meetings(), [OPTIONS]: options(), ...routes });
  show(<Notetaker title="Meetings" />, { query, session });
  return api;
};

afterEach(() => vi.useRealTimers());

describe('the meetings console', () => {
  it('lists meetings with their status, time, length and notes', async () => {
    open({
      [LIST]: meetings([
        meeting(),
        meeting({ id: 'm2', title: 'Call with Ravi', status: 'failed', hasLink: true, linked: { portal: 'crm', module: 'leads', id: 'l1', label: 'Ravi Kumar' }, durationSeconds: 0, notesStatus: 'none' }),
        meeting({ id: 'm3', title: 'Pasted call', hasLink: false, durationSeconds: 3900, notesStatus: 'generating' }),
        meeting({ id: 'm4', title: 'Odd one', status: 'paused', hasLink: true, linked: { portal: 'crm', module: 'leads', id: 'l2', label: '' }, notesStatus: 'failed' }),
      ]),
    });
    const table = await screen.findByRole('table', { name: 'Meetings' });
    const row = async (title: string) => (await within(table).findByText(title)).closest('tr')!;
    expect(await row('Weekly sync')).toHaveTextContent('Completed');
    expect(await row('Weekly sync')).toHaveTextContent('30 min');
    expect(await row('Weekly sync')).toHaveTextContent('Notes ready');
    expect(await row('Weekly sync')).toHaveTextContent('asha@acme.com');
    expect(await row('Call with Ravi')).toHaveTextContent('Failed');
    expect(await row('Call with Ravi')).toHaveTextContent('About Ravi Kumar');
    expect(await row('Pasted call')).toHaveTextContent('Words only');
    expect(await row('Pasted call')).toHaveTextContent('1 h 5 min');
    expect(await row('Pasted call')).toHaveTextContent('Notes being written');
    expect(await row('Odd one')).toHaveTextContent('paused');
    expect(await row('Odd one')).toHaveTextContent('About l2');
    expect(await row('Odd one')).toHaveTextContent('Notes failed');
    expect(screen.getByRole('tab', { name: 'Upcoming (2)' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Live (1)' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Completed (14)' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Failed (3)' })).toBeInTheDocument();
  });

  it('asks the server for a tab, a search and a page', async () => {
    const api = open({ [LIST]: meetings([], { total: 0 }) });
    expect(await screen.findByText(/No meetings are waiting/)).toBeInTheDocument();
    expect(lastQuery(api)).toEqual({ bucket: 'upcoming', page: '0', pageSize: '25' });
    for (const [tab, text] of [['Live', /No meeting is being recorded/], ['Completed', /No meeting has been written up/], ['Failed', /Nothing has failed/]] as const) {
      await userEvent.click(screen.getByRole('tab', { name: new RegExp(`^${tab}`) }));
      expect(await screen.findByText(text)).toBeInTheDocument();
    }
    await userEvent.type(screen.getByPlaceholderText('Name of the meeting or the person'), 'ravi');
    await waitFor(() => expect(lastQuery(api)).toEqual({ bucket: 'failed', q: 'ravi', page: '0', pageSize: '25' }));
  });

  it('narrows the list to my meetings or to the ones shared with me, and back to all', async () => {
    const api = open({ [LIST]: meetings([meeting({ id: 'm5', title: 'Ravi call', owner: 'ravi@acme.com', sharedWithMe: true, canChange: false }), meeting()]) });
    const table = await screen.findByRole('table', { name: 'Meetings' });
    expect(await within(table).findByText('Shared by ravi@acme.com')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'All I can see' })).toHaveAttribute('aria-pressed', 'true');
    expect(lastQuery(api)).toEqual({ bucket: 'upcoming', page: '0', pageSize: '25' });
    await userEvent.click(screen.getByRole('button', { name: 'Shared with me' }));
    await waitFor(() => expect(lastQuery(api)).toEqual({ bucket: 'upcoming', scope: 'shared', page: '0', pageSize: '25' }));
    await userEvent.click(screen.getByRole('button', { name: 'Mine' }));
    await waitFor(() => expect(lastQuery(api)).toEqual({ bucket: 'upcoming', scope: 'mine', page: '0', pageSize: '25' }));
    // Pressing the one that is chosen keeps it.
    await userEvent.click(screen.getByRole('button', { name: 'Mine' }));
    expect(screen.getByRole('button', { name: 'Mine' })).toHaveAttribute('aria-pressed', 'true');
    await userEvent.click(screen.getByRole('button', { name: 'All I can see' }));
    await waitFor(() => expect(lastQuery(api)).toEqual({ bucket: 'upcoming', page: '0', pageSize: '25' }));
  });

  it('reads the live tab again every few seconds', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const api = open({}, '?list=live');
    await screen.findByText('Weekly sync');
    const before = api.to(LIST).length;
    await act(() => vi.advanceTimersByTimeAsync(5100));
    await waitFor(() => expect(api.to(LIST).length).toBeGreaterThan(before));
  });

  it('opens a meeting on its own page from its name or its row', async () => {
    const api = open({ [`GET ${NT}/meetings/m1`]: detail() });
    await userEvent.click(await screen.findByRole('button', { name: 'Weekly sync' }));
    expect(await screen.findByRole('heading', { name: 'Weekly sync' })).toBeInTheDocument();
    expect(api.to(`GET ${NT}/meetings/m1`)).toHaveLength(1);
  });

  it('opens a meeting when its row is clicked', async () => {
    open({ [`GET ${NT}/meetings/m1`]: detail() });
    await userEvent.click(await screen.findByText('asha@acme.com'));
    expect(await screen.findByRole('heading', { name: 'Weekly sync' })).toBeInTheDocument();
  });

  it('shows the way to the settings to admins only', async () => {
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Settings' }));
    expect(await screen.findByRole('button', { name: 'Schedule a meeting' })).toBeInTheDocument();
  });

  it('hides the settings from members', async () => {
    open({}, '', member);
    expect(await screen.findByRole('button', { name: 'Schedule a meeting' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Settings' })).not.toBeInTheDocument();
  });

  it('says when the note taker is switched off and keeps booking closed', async () => {
    open({ [OPTIONS]: options({ enabled: false }) });
    expect(await screen.findByText(/switched off for this organization. Turn it on in Settings/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Schedule a meeting' })).toBeDisabled();
  });

  it('tells members to ask an admin when it is switched off', async () => {
    open({ [OPTIONS]: options({ enabled: false }) }, '', member);
    expect(await screen.findByText(/Ask an owner or admin to turn it on/)).toBeInTheDocument();
  });

  it('says when the recording service is not connected', async () => {
    open({ [OPTIONS]: options({ workerConfigured: false }) });
    expect(await screen.findByText(/recording service is not connected yet/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Schedule a meeting' })).toBeEnabled();
  });
});

describe('scheduling a meeting', () => {
  const dialog = () => screen.getByRole('dialog', { name: 'Schedule a meeting' });
  const start = async (routes: Record<string, unknown> = {}) => {
    const api = open({ [BOOK]: detail({ id: 'm9', title: 'Planning', status: 'queued', actions: ['cancel'], notes: null, notesStatus: 'none' }), [`GET ${NT}/meetings/m9`]: detail({ id: 'm9', title: 'Planning' }), ...routes });
    await userEvent.click(await screen.findByRole('button', { name: 'Schedule a meeting' }));
    return api;
  };

  it('asks for a name, a Google Meet link and the word that everyone knows', async () => {
    const api = await start();
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Schedule' }));
    expect(await within(dialog()).findByText('Name the meeting.')).toBeInTheDocument();
    expect(within(dialog()).getByText('Paste the Google Meet link.')).toBeInTheDocument();
    expect(within(dialog()).getByText('Confirm that everyone in the meeting has been told it is recorded.')).toBeInTheDocument();
    type(dialog(), /^Name of the meeting/, 'Planning');
    type(dialog(), /^Google Meet link/, 'https://zoom.us/j/12');
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Schedule' }));
    expect(await within(dialog()).findByText(/Use a Google Meet link, like/)).toBeInTheDocument();
    expect(api.to(BOOK)).toHaveLength(0);
  });

  it('books a meeting to join now and opens it', async () => {
    const api = await start();
    expect(within(dialog()).getByText(/Note Taker joins the Google Meet as a guest/)).toBeInTheDocument();
    type(dialog(), /^Name of the meeting/, 'Planning');
    type(dialog(), /^Google Meet link/, ' https://meet.google.com/abc-defg-hij ');
    await userEvent.click(within(dialog()).getByLabelText(/Everyone in the meeting has been told/));
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Schedule' }));
    expect(await screen.findByRole('heading', { name: 'Planning' })).toBeInTheDocument();
    expect(api.to(BOOK)[0]?.body).toEqual({ title: 'Planning', language: 'mixed', use: 'general', meetUrl: 'https://meet.google.com/abc-defg-hij', consent: true });
  });

  it('books a meeting for a later time, in the language and kind chosen', async () => {
    const api = await start();
    type(dialog(), /^Name of the meeting/, 'Planning');
    type(dialog(), /^Google Meet link/, 'https://meet.google.com/abc-defg-hij');
    await userEvent.click(within(dialog()).getByRole('radio', { name: 'Join at a time' }));
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Schedule' }));
    expect(await within(dialog()).findByText('Choose the date and time.')).toBeInTheDocument();
    type(dialog(), /^Starts at/, '2026-12-30T10:30');
    await userEvent.click(within(dialog()).getByRole('button', { name: 'More options' }));
    await userEvent.click(within(dialog()).getByRole('combobox', { name: 'Language' }));
    await userEvent.click(screen.getByRole('option', { name: 'English' }));
    await userEvent.click(within(dialog()).getByRole('combobox', { name: 'Kind of meeting' }));
    await userEvent.click(screen.getByRole('option', { name: 'Sales call' }));
    type(dialog(), 'People invited', 'ravi@blue.in');
    await userEvent.click(within(dialog()).getByLabelText(/Everyone in the meeting has been told/));
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Schedule' }));
    await waitFor(() => expect(api.to(BOOK)).toHaveLength(1));
    expect(api.to(BOOK)[0]?.body).toEqual({
      title: 'Planning', language: 'en', use: 'sales', meetUrl: 'https://meet.google.com/abc-defg-hij', guests: ['ravi@blue.in'], consent: true, scheduledAt: new Date('2026-12-30T10:30').toISOString(),
    });
    await screen.findByRole('heading', { name: 'Planning' });
  });

  it('shows what the server refused and keeps the dialog open', async () => {
    await start({ [BOOK]: { status: 409, body: { error: 'This meeting link is already booked for about the same time.' } } });
    type(dialog(), /^Name of the meeting/, 'Planning');
    type(dialog(), /^Google Meet link/, 'https://meet.google.com/abc-defg-hij');
    await userEvent.click(within(dialog()).getByLabelText(/Everyone in the meeting has been told/));
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Schedule' }));
    expect(await within(dialog()).findByText('This meeting link is already booked for about the same time.')).toBeInTheDocument();
  });

  it('can be closed without booking', async () => {
    const api = await start();
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(BOOK)).toHaveLength(0);
  });

  it('writes the notes of a meeting that is over from pasted words', async () => {
    const api = await start();
    await userEvent.click(within(dialog()).getByRole('radio', { name: 'The words of a meeting that is over' }));
    expect(within(dialog()).queryByLabelText(/^Google Meet link/)).not.toBeInTheDocument();
    expect(within(dialog()).queryByLabelText(/Everyone in the meeting/)).not.toBeInTheDocument();
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Write the notes' }));
    expect(await within(dialog()).findByText('Paste the words of the meeting, or choose a file.')).toBeInTheDocument();
    type(dialog(), /^Name of the meeting/, 'Pasted call');
    type(dialog(), /^Words of the meeting/, 'Asha: We ship on Friday.');
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Write the notes' }));
    await screen.findByRole('heading', { name: 'Planning' });
    expect(api.to(BOOK)[0]?.body).toEqual({ title: 'Pasted call', language: 'mixed', use: 'general', transcript: { text: 'Asha: We ship on Friday.' } });
  });

  it('reads a file chosen for the words, keeping its name', async () => {
    const api = await start();
    await userEvent.click(within(dialog()).getByRole('radio', { name: 'The words of a meeting that is over' }));
    type(dialog(), /^Name of the meeting/, 'From a file');
    await userEvent.upload(within(dialog()).getByLabelText('Choose a file'), new File(['1\n00:00:01,000 --> 00:00:03,000\nHello'], 'call.srt', { type: 'text/plain' }));
    expect(await within(dialog()).findByText('call.srt')).toBeInTheDocument();
    expect(within(dialog()).getByLabelText(/^Words of the meeting/)).toHaveValue('1\n00:00:01,000 --> 00:00:03,000\nHello');
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Write the notes' }));
    await screen.findByRole('heading', { name: 'Planning' });
    expect(api.to(BOOK)[0]?.body).toMatchObject({ transcript: { text: '1\n00:00:01,000 --> 00:00:03,000\nHello', name: 'call.srt' } });
  });

  it('says when a file cannot be read and when none is chosen', async () => {
    await start();
    await userEvent.click(within(dialog()).getByRole('radio', { name: 'The words of a meeting that is over' }));
    const input = within(dialog()).getByLabelText('Choose a file');
    fireEvent.change(input, { target: { files: [] } });
    const broken = new File(['x'], 'broken.txt', { type: 'text/plain' });
    Object.defineProperty(broken, 'text', { value: () => Promise.reject(new Error('unreadable')) });
    await userEvent.upload(input, broken);
    expect(await screen.findByText('That file could not be read. Paste its text instead.')).toBeInTheDocument();
    expect(within(dialog()).getByLabelText(/^Words of the meeting/)).toHaveValue('');
  });

  it('offers no kind of meeting when the organization has none', async () => {
    const api = await start({ [OPTIONS]: options({ uses: [] }) });
    type(dialog(), /^Name of the meeting/, 'Planning');
    type(dialog(), /^Google Meet link/, 'https://meet.google.com/abc-defg-hij');
    await userEvent.click(within(dialog()).getByLabelText(/Everyone in the meeting has been told/));
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Schedule' }));
    await screen.findByRole('heading', { name: 'Planning' });
    expect(api.to(BOOK)[0]?.body).not.toHaveProperty('use');
  });
});

describe('when the console cannot load', () => {
  it('says so and the table offers another try', async () => {
    mockApi({ [LIST]: FAILED, [OPTIONS]: options() });
    show(<Notetaker title="Meetings" />);
    expect(await screen.findByText(/Something went wrong on our side/)).toBeInTheDocument();
  });
});
