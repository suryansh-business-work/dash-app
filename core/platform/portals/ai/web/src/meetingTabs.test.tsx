import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { FAILED, show } from './fixtures.ts';
import { NotetakerDetail } from './NotetakerDetail.tsx';
import type { MeetingDetail } from './notetakerApi.ts';
import { detail, line, notes, NT, speaker, speakers, steps, words } from './notetakerFixtures.ts';
import { lengthOf } from './notetakerParts.tsx';

const ONE = `${NT}/meetings/m1`;
const GET = `GET ${ONE}`;
const WORDS = `GET ${ONE}/transcript`;
const PUT = `PUT ${ONE}/notes`;

const open = (found: MeetingDetail, tab: string, routes: Record<string, unknown> = {}) => {
  const api = mockApi({ [GET]: found, [WORDS]: words(), [`GET ${ONE}/activity`]: steps(), ...routes });
  show(<NotetakerDetail id="m1" onOpen={() => {}} />, { query: `?selectedtab=${tab}` });
  return api;
};
const type = (dialog: HTMLElement, label: string | RegExp, value: string) => fireEvent.change(within(dialog).getByLabelText(label), { target: { value } });

describe('the notes of a meeting', () => {
  it('lists the summary and every part that has something in it', async () => {
    open(detail({ notes: notes({ requirements: ['A shared calendar'], outputs: ['The plan'] }), reviewedAt: '2026-12-21T10:00:00.000Z', reviewedBy: 'dev@acme.com' }), 'notes');
    expect(await screen.findByText('The team agreed to ship on Friday.')).toBeInTheDocument();
    for (const heading of ['Decisions', 'Requirements', 'Outputs', 'Follow-ups']) expect(screen.getByRole('heading', { name: heading })).toBeInTheDocument();
    for (const heading of ['Objections', 'Commitments', 'Completed work', 'Blockers']) expect(screen.queryByRole('heading', { name: heading })).not.toBeInTheDocument();
    expect(screen.getByText('A shared calendar')).toBeInTheDocument();
    expect(screen.getByText(/Reviewed by dev@acme.com on/)).toBeInTheDocument();
  });

  it('says when nobody has reviewed them, or when there is no summary', async () => {
    open(detail({ notes: notes({ summary: '' }) }), 'notes');
    expect(await screen.findByText('No summary.')).toBeInTheDocument();
    expect(screen.getByText('Not reviewed yet.')).toBeInTheDocument();
  });

  it('says why there are none yet', async () => {
    open(detail({ notes: null, notesStatus: 'none', status: 'recording', actions: ['stop'] }), 'notes');
    expect(await screen.findByText('There are no notes yet.')).toBeInTheDocument();
  });

  it('says when the notes could not be written, with the reason when there is one', async () => {
    open(detail({ notes: null, notesStatus: 'failed', notesError: 'The model did not answer.', actions: ['regenerate', 'export', 'delete'] }), 'notes');
    expect(await screen.findByText(/The model did not answer\. Use "Write notes again"/)).toBeInTheDocument();
  });

  it('says it plainly when the notes could not be written and nothing more is known', async () => {
    open(detail({ notes: null, notesStatus: 'failed', notesError: null }), 'notes');
    expect(await screen.findByText(/The notes could not be written\. Use/)).toBeInTheDocument();
  });

  it('offers no editing while the meeting is not over', async () => {
    open(detail({ status: 'processing', actions: [] }), 'notes');
    expect(await screen.findByText('The team agreed to ship on Friday.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Edit the notes' })).not.toBeInTheDocument();
  });
});

describe('editing the notes', () => {
  const edit = async (routes: Record<string, unknown> = {}) => {
    const api = open(detail(), 'notes', { [PUT]: detail(), ...routes });
    await userEvent.click(await screen.findByRole('button', { name: 'Edit the notes' }));
    return { api, dialog: screen.getByRole('dialog', { name: 'Edit the notes of Weekly sync' }) };
  };

  it('shows every part as it is and saves what was changed', async () => {
    const { api, dialog } = await edit();
    expect(within(dialog).getByLabelText('Summary')).toHaveValue('The team agreed to ship on Friday.');
    expect(within(dialog).getByLabelText('Decisions')).toHaveValue('Ship on Friday');
    expect(within(dialog).getAllByLabelText(/^What needs doing/)).toHaveLength(2);
    type(dialog, 'Summary', 'We will ship on Friday.');
    type(dialog, 'Decisions', 'Ship on Friday\n\n  Hire a designer  ');
    type(dialog, 'Blockers', 'The room is taken');
    type(dialog, 'Outputs', '');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add an action item' }));
    const added = within(dialog).getAllByLabelText(/^What needs doing/)[2]!;
    fireEvent.change(added, { target: { value: 'Call the vendor' } });
    fireEvent.change(within(dialog).getAllByLabelText('Who')[2]!, { target: { value: 'Ravi' } });
    fireEvent.change(within(dialog).getAllByLabelText('By when')[2]!, { target: { value: 'Tuesday' } });
    await userEvent.click(within(dialog).getAllByRole('switch', { name: 'Done' })[0]!);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Remove Action item 2' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(PUT)).toHaveLength(1));
    expect(api.to(PUT)[0]?.body).toEqual({
      summary: 'We will ship on Friday.',
      actionItems: [{ text: 'Send the plan', owner: 'Asha', due: 'Monday', done: true }, { text: 'Call the vendor', owner: 'Ravi', due: 'Tuesday', done: false }],
      decisions: ['Ship on Friday', 'Hire a designer'], requirements: [], objections: [], commitments: [], completedWork: [], outputs: [], blockers: ['The room is taken'], followUps: ['Meet again next week'],
    });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('asks what needs doing for every action item', async () => {
    const { api, dialog } = await edit();
    type(dialog, 'Decisions', 'x'.repeat(601));
    fireEvent.change(within(dialog).getAllByLabelText(/^What needs doing/)[0]!, { target: { value: ' ' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Say what needs doing.')).toBeInTheDocument();
    expect(within(dialog).getByText('Keep each point to 600 characters.')).toBeInTheDocument();
    expect(api.to(PUT)).toHaveLength(0);
  });

  it('keeps the dialog open with the reason when the server refuses', async () => {
    const { dialog } = await edit({ [PUT]: { status: 422, body: { error: 'Notes can be edited once the meeting is over.' } } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Notes can be edited once the meeting is over.')).toBeInTheDocument();
  });

  it('can be closed without saving', async () => {
    const { api, dialog } = await edit();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(PUT)).toHaveLength(0);
  });
});

describe('the action items of a meeting', () => {
  it('lists who does what and by when, and ticks one off', async () => {
    const api = open(detail(), 'actions', { [PUT]: detail() });
    expect(await screen.findByText('Send the plan')).toBeInTheDocument();
    expect(screen.getByText(/Asha · by Monday/)).toBeInTheDocument();
    const send = screen.getByRole('checkbox', { name: /Send the plan/ });
    const book = screen.getByRole('checkbox', { name: /Book the room/ });
    expect([send, book].map((c) => (c as HTMLInputElement).checked)).toEqual([false, true]);
    await userEvent.click(send);
    await waitFor(() => expect(api.to(PUT)).toHaveLength(1));
    expect((api.to(PUT)[0]!.body as { actionItems: { done: boolean }[] }).actionItems.map((i) => i.done)).toEqual([true, true]);
    expect(await screen.findByText('Marked as done.')).toBeInTheDocument();
    await userEvent.click(book);
    await waitFor(() => expect(api.to(PUT)).toHaveLength(2));
    expect((api.to(PUT)[1]!.body as { actionItems: { done: boolean }[] }).actionItems.map((i) => i.done)).toEqual([false, false]);
    expect(await screen.findByText('Marked as not done.')).toBeInTheDocument();
  });

  it('shows only the owner, or only the date, when that is all there is', async () => {
    open(detail({ notes: notes({ actionItems: [{ text: 'A', owner: 'Ravi', due: '', done: false }, { text: 'B', owner: '', due: 'Friday', done: false }] }) }), 'actions');
    expect(await screen.findByText('Ravi')).toBeInTheDocument();
    expect(screen.getByText('by Friday')).toBeInTheDocument();
  });

  it('leaves the items alone for a person who may not change the meeting, or one that is not over', async () => {
    open(detail({ canChange: false }), 'actions');
    expect(await screen.findByRole('checkbox', { name: /Send the plan/ })).toBeDisabled();
  });

  it('is disabled while the meeting is still going', async () => {
    open(detail({ status: 'processing', actions: [] }), 'actions');
    expect(await screen.findByRole('checkbox', { name: /Send the plan/ })).toBeDisabled();
  });

  it('says when something goes wrong with a tick', async () => {
    open(detail(), 'actions', { [PUT]: { status: 409, body: { error: 'The notes have changed. Open them again.' } } });
    await userEvent.click(await screen.findByRole('checkbox', { name: /Send the plan/ }));
    expect(await screen.findByText('The notes have changed. Open them again.')).toBeInTheDocument();
  });

  it('says when there are none', async () => {
    open(detail({ notes: notes({ actionItems: [] }) }), 'actions');
    expect(await screen.findByText('No action items were found in this meeting.')).toBeInTheDocument();
  });

  it('says when there are no notes at all', async () => {
    open(detail({ notes: null, notesStatus: 'none' }), 'actions');
    expect(await screen.findByText('No action items were found in this meeting.')).toBeInTheDocument();
  });
});

describe('the words of a meeting', () => {
  it('shows who said what and when, and where the words came from', async () => {
    open(detail(), 'words');
    expect(await screen.findByText('We ship on Friday.')).toBeInTheDocument();
    expect(screen.getByText('Asha:')).toBeInTheDocument();
    expect(screen.getByText('0:05')).toBeInTheDocument();
    expect(screen.getByText('1:02:05')).toBeInTheDocument();
    expect(screen.getByText('Fine with me.')).toBeInTheDocument();
    expect(screen.getByText('2 lines, recorded by the note taker.')).toBeInTheDocument();
  });

  it('shows a line without a time and a source it does not know', async () => {
    open(detail(), 'words', { [WORDS]: words([line({ startMs: null, endMs: null })], { from: 'imported' }) });
    expect(await screen.findByText('We ship on Friday.')).toBeInTheDocument();
    expect(screen.getByText('1 lines, imported.')).toBeInTheDocument();
  });

  it('searches the words on the server and says when no line has them', async () => {
    const api = open(detail(), 'words');
    await screen.findByText('We ship on Friday.');
    api.set(WORDS, words([], { total: 0 }));
    await userEvent.type(screen.getByLabelText('Search the words'), ' zebra ');
    expect(await screen.findByText('No line has those words.')).toBeInTheDocument();
    expect(Object.fromEntries(api.to(WORDS).at(-1)!.query)).toEqual({ q: 'zebra', page: '0' });
  });

  it('pages through a long meeting', async () => {
    const api = open(detail({ transcriptLines: 250 }), 'words', { [WORDS]: words([line()], { total: 250 }) });
    await screen.findByText('We ship on Friday.');
    await userEvent.click(screen.getByRole('button', { name: 'Go to page 2' }));
    await waitFor(() => expect(Object.fromEntries(api.to(WORDS).at(-1)!.query)).toEqual({ page: '1' }));
  });

  it('has no pager for a short one', async () => {
    open(detail(), 'words');
    await screen.findByText('We ship on Friday.');
    expect(screen.queryByRole('navigation')).not.toBeInTheDocument();
  });

  it('says when the words were removed for good after the days the organization keeps them', async () => {
    const api = open(detail({ transcriptLines: 0, transcriptPurgedAt: '2026-12-01T00:00:00.000Z', transcriptDays: 30, actions: ['add-transcript', 'export', 'delete'] }), 'words');
    expect(await screen.findByText(/The words were removed on .* for 30 days\. The notes are kept\./)).toBeInTheDocument();
    expect(api.to(WORDS)).toHaveLength(0);
  });

  it('says when there are no words yet', async () => {
    const api = open(detail({ transcriptLines: 0, status: 'recording', actions: ['stop'] }), 'words');
    expect(await screen.findByText('There are no words for this meeting yet.')).toBeInTheDocument();
    expect(api.to(WORDS)).toHaveLength(0);
  });

  it('says when the words could not be loaded and tries again', async () => {
    const api = open(detail(), 'words', { [WORDS]: FAILED });
    expect(await screen.findByText(/Something went wrong on our side/)).toBeInTheDocument();
    api.set(WORDS, words());
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('We ship on Friday.')).toBeInTheDocument();
  });
});

describe('what happened to a meeting', () => {
  it('lists the steps with who took them', async () => {
    open(detail(), 'activity');
    const table = await screen.findByRole('table', { name: 'Activity' });
    expect(within(table).getByText('Notes ready')).toBeInTheDocument();
    expect(within(table).getByText('Processing')).toBeInTheDocument();
    expect(within(table).getByText('The meeting ended')).toBeInTheDocument();
    expect(within(table).getAllByText('notetaker@system')).toHaveLength(2);
    expect(within(table).getByText('—')).toBeInTheDocument();
  });

  it('says when nothing has happened', async () => {
    open(detail(), 'activity', { [`GET ${ONE}/activity`]: { items: [] } });
    expect(await screen.findByText('Nothing has happened to this meeting yet.')).toBeInTheDocument();
  });
});

describe('who spoke in a meeting', () => {
  const SPEAKERS = `GET ${ONE}/speakers`;
  const RENAME = `PUT ${ONE}/speakers`;

  it('lists each name with its lines, words, time and share, and says what has no name', async () => {
    open(detail(), 'speakers', { [SPEAKERS]: speakers() });
    const table = await screen.findByRole('table', { name: 'Speakers' });
    const asha = within(table).getByText('Asha').closest('tr')!;
    expect([...asha.querySelectorAll('td')].map((c) => c.textContent).slice(0, 5)).toEqual(['Asha', '14', '220', lengthOf(330), '65%']);
    expect(within(table).getByText('Ravi').closest('tr')).toHaveTextContent('35%');
    expect(screen.getByText('2 of 24 lines have no name, so they are not counted above.')).toBeInTheDocument();
    expect(screen.getByText(/Notes written before a rename keep the old name/)).toBeInTheDocument();
  });

  it('gives a speaker another name for the whole meeting', async () => {
    const api = open(detail(), 'speakers', { [SPEAKERS]: speakers(), [RENAME]: speakers({ renamed: 8 }) });
    await userEvent.click(await screen.findByRole('button', { name: 'Rename Ravi' }));
    const dialog = screen.getByRole('dialog', { name: 'Rename Ravi' });
    expect(within(dialog).getByLabelText(/^New name/)).toHaveValue('Ravi');
    type(dialog, /^New name/, ' Ravi Kumar ');
    const before = api.to(SPEAKERS).length;
    await userEvent.click(within(dialog).getByRole('button', { name: 'Rename' }));
    await waitFor(() => expect(api.to(RENAME)).toHaveLength(1));
    expect(api.to(RENAME)[0]?.body).toEqual({ from: 'Ravi', to: 'Ravi Kumar' });
    expect(await screen.findByText('The speaker was renamed.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await waitFor(() => expect(api.to(SPEAKERS).length).toBeGreaterThan(before));
  });

  it('asks for a name of a sensible length, and can be closed without saving', async () => {
    const api = open(detail(), 'speakers', { [SPEAKERS]: speakers(), [RENAME]: speakers() });
    await userEvent.click(await screen.findByRole('button', { name: 'Rename Asha' }));
    const dialog = screen.getByRole('dialog', { name: 'Rename Asha' });
    type(dialog, /^New name/, '  ');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Rename' }));
    expect(await within(dialog).findByText('Give the speaker a name.')).toBeInTheDocument();
    type(dialog, /^New name/, 'x'.repeat(61));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Rename' }));
    expect(await within(dialog).findByText(/60/)).toBeInTheDocument();
    expect(api.to(RENAME)).toHaveLength(0);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('keeps the dialog open with the reason when the server refuses', async () => {
    open(detail(), 'speakers', { [SPEAKERS]: speakers(), [RENAME]: { status: 422, body: { error: 'Nobody in this meeting has that name.' } } });
    await userEvent.click(await screen.findByRole('button', { name: 'Rename Ravi' }));
    const dialog = screen.getByRole('dialog', { name: 'Rename Ravi' });
    type(dialog, /^New name/, 'Ravi K');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Rename' }));
    expect(await within(dialog).findByText('Nobody in this meeting has that name.')).toBeInTheDocument();
  });

  it('offers no renaming to somebody who may not change the meeting, or while it is not over', async () => {
    open(detail({ canChange: false }), 'speakers', { [SPEAKERS]: speakers() });
    expect(await screen.findByText('Ravi')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Rename/ })).not.toBeInTheDocument();
    expect(screen.queryByText(/Notes written before a rename/)).not.toBeInTheDocument();
  });

  it('does not offer it while the meeting is still going either', async () => {
    open(detail({ status: 'recording', actions: ['stop'] }), 'speakers', { [SPEAKERS]: speakers() });
    expect(await screen.findByText('Ravi')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Rename/ })).not.toBeInTheDocument();
  });

  it('says so when nobody was named, and has no note about lines it did not count', async () => {
    open(detail(), 'speakers', { [SPEAKERS]: speakers({ items: [], unnamed: speaker({ name: '', lines: 24, words: 300, seconds: 0, share: 0 }), lines: 24 }) });
    expect(await screen.findByText('Nobody was named on the transcript.')).toBeInTheDocument();
    expect(screen.getByText('24 of 24 lines have no name, so they are not counted above.')).toBeInTheDocument();
    expect(screen.queryByText(/Notes written before a rename/)).not.toBeInTheDocument();
  });

  it('has nothing to say about lines when every one has a name', async () => {
    open(detail(), 'speakers', { [SPEAKERS]: speakers({ unnamed: speaker({ name: '', lines: 0, words: 0, seconds: 0, share: 0 }) }) });
    expect(await screen.findByText('Ravi')).toBeInTheDocument();
    expect(screen.queryByText(/have no name/)).not.toBeInTheDocument();
  });

  it('says when the words were removed or are not there yet, and asks nothing', async () => {
    const api = open(detail({ transcriptLines: 0, transcriptPurgedAt: '2026-12-01T00:00:00.000Z' }), 'speakers');
    expect(await screen.findByText(/The words were removed, so there is nobody to list\./)).toBeInTheDocument();
    expect(api.to(SPEAKERS)).toHaveLength(0);
  });

  it('says when there are no words yet', async () => {
    const api = open(detail({ transcriptLines: 0, status: 'recording', actions: ['stop'] }), 'speakers');
    expect(await screen.findByText('There are no words for this meeting yet, so nobody is listed.')).toBeInTheDocument();
    expect(api.to(SPEAKERS)).toHaveLength(0);
  });

  it('says when the speakers could not be loaded and tries again', async () => {
    const api = open(detail(), 'speakers', { [SPEAKERS]: FAILED });
    expect(await screen.findByText(/Something went wrong on our side/)).toBeInTheDocument();
    api.set(SPEAKERS, speakers());
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Ravi')).toBeInTheDocument();
  });
});
