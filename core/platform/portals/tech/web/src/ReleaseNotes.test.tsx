import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { ReleaseNotes as Notes } from './api.ts';
import { emptyPage, fill, gone, M, noMeetings, options, press, TECH } from './fixtures.ts';
import { Releases } from './Releases.tsx';

const NOTES = `${TECH}/releases/r1/notes`;
const row = { id: 'r1', release: '1.4.0', name: null, environment: 'production', status: 'released', releaseDate: '2026-12-15', before: 4, after: 4, worse: false, began: [] };
const notes: Notes = {
  release: record({ release: '1.4.0', notes: 'You can pay later.' }, { id: 'r1' }), recipients: ['ana@example.com'], canManage: true,
  mails: [{ id: 'm1', to: 'bo@example.com', subject: 'What is new in 1.4.0', status: 'queued', error: null, by: 'olga@acme.com', at: '2026-12-15T10:00:00Z' }],
};
const routes = { [`GET ${TECH}/releases/compare`]: { days: 3, items: [row] }, [`GET ${M}/releases`]: emptyPage, [`GET ${TECH}/meetings`]: noMeetings };

async function open() {
  renderPage(<Releases title="Releases" />, options());
  await userEvent.click(await screen.findByRole('button', { name: 'Notes of 1.4.0, Production' }));
  return screen.findByRole('dialog', { name: 'Release 1.4.0' });
}

describe('Release notes', () => {
  it('writes them from commits and sends them to chosen people', async () => {
    const api = mockApi({
      ...routes, [`GET ${NOTES}`]: { ...notes, release: record({ release: '1.4.0' }, { id: 'r1' }) }, [`POST ${NOTES}/send`]: { sent: 2 },
      [`POST ${NOTES}/draft`]: { notes: 'New\n- Pay later', by: 'rules', why: 'No AI provider is connected.' },
    });
    const drawer = await open();
    expect(await within(drawer).findByText('No notes yet.')).toBeInTheDocument();
    expect(within(drawer).getByText('On its way')).toBeInTheDocument();
    fill(drawer, 'To', '');
    await press(drawer, 'Send');
    expect(await within(drawer).findByText('Write what is new, in at most 4000 characters.')).toBeInTheDocument();
    expect(within(drawer).getByText('Choose who gets it.')).toBeInTheDocument();
    await press(drawer, 'Write from commits');
    const dialog = await screen.findByRole('dialog', { name: 'Write from commits' });
    await press(dialog, 'Write');
    expect(await within(dialog).findByText(/Paste the commits/)).toBeInTheDocument();
    fill(dialog, 'Commits', 'feat: pay later');
    await press(dialog, 'Write');
    await gone('Write from commits');
    expect(within(drawer).getByText(/The AI did not write this: No AI provider is connected/)).toBeInTheDocument();
    expect(within(drawer).getByLabelText('Notes')).toHaveValue('New\n- Pay later');
    fill(drawer, 'To', 'ana@example.com\nbo@example.com');
    await press(drawer, 'Send');
    expect(await screen.findByText('2 emails are on their way.')).toBeInTheDocument();
    expect(api.to(`POST ${NOTES}/draft`)[0]?.body).toEqual({ commits: 'feat: pay later', ai: true });
    expect(api.to(`POST ${NOTES}/send`)[0]?.body).toEqual({ subject: '', notes: 'New\n- Pay later', to: ['ana@example.com', 'bo@example.com'] });
  });

  it('starts from the notes and the people there are, and closes', async () => {
    mockApi({ ...routes, [`GET ${NOTES}`]: notes, [`POST ${NOTES}/send`]: { sent: 1 }, [`POST ${NOTES}/draft`]: { notes: 'By AI.', by: 'ai' } });
    const drawer = await open();
    expect(await within(drawer).findByLabelText('To')).toHaveValue('ana@example.com');
    await press(drawer, 'Write from commits');
    await press(await screen.findByRole('dialog', { name: 'Write from commits' }), 'Cancel');
    await gone('Write from commits');
    await press(drawer, 'Write from commits');
    const dialog = await screen.findByRole('dialog', { name: 'Write from commits' });
    fill(dialog, 'Commits', 'feat: pay later');
    await press(dialog, 'Write');
    await gone('Write from commits');
    expect(within(drawer).getByLabelText('Notes')).toHaveValue('By AI.');
    expect(within(drawer).queryByText(/The AI did not write this/)).not.toBeInTheDocument();
    await press(drawer, 'Send');
    expect(await screen.findByText('One email is on its way.')).toBeInTheDocument();
    await press(drawer, 'Close');
    await gone();
  });

  it('lets a member read them only', async () => {
    mockApi({ ...routes, [`GET ${NOTES}`]: { ...notes, canManage: false, mails: [] } });
    const drawer = await open();
    expect(await within(drawer).findByText('You can pay later.')).toBeInTheDocument();
    expect(within(drawer).getByText('An owner or an admin writes and sends the notes.')).toBeInTheDocument();
    expect(within(drawer).queryByRole('button', { name: 'Send' })).not.toBeInTheDocument();
  });
});
