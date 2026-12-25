import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { CRM, definition } from '../../fixtures.ts';
import { asked, counts, meeting, withAi } from '../detail/meetingsFixtures.ts';
import type { MeetingItem, MeetingPage } from '../detail/meetingsApi.ts';
import type { LeadPage, LeadRow } from '../api.ts';
import { NoteTakerPage } from './NoteTakerPage.tsx';

const LIST = `GET ${CRM}/meetings`;
const page = (items: MeetingItem[], over: Partial<MeetingPage['counts']> = {}): MeetingPage => ({ items, total: items.length, page: 1, pageSize: 25, counts: counts({ upcoming: 2, live: 1, completed: 3, failed: 1, ...over }) });
const lead = (id: string, name: string, city = ''): LeadRow => ({
  id, version: 1, createdAt: '2026-12-01T10:00:00Z', updatedAt: '2026-12-01T10:00:00Z', isDuplicate: false, assigneeName: '', quality: null, distanceKm: null, geoPrecision: null,
  values: { name, city },
});
const leads = (items: LeadRow[]): LeadPage => ({ items, total: items.length, page: 1, pageSize: 10, unlocated: null, lowQuality: 0 });

const show = (routes: Record<string, unknown>) => {
  const api = mockApi({ 'GET /api/o/acme/views/crm-notetaker': { items: [] }, ...routes });
  renderPage(<NoteTakerPage />, { session: withAi, definition, path: '/o/acme/notetaker' });
  return api;
};
const lastQuery = (api: ReturnType<typeof mockApi>) => api.to(LIST).at(-1)!.query;

describe('Note Taker page', () => {
  it('lists the upcoming meetings first, with the lead, who asked and where the notes stand', async () => {
    const api = show({ [LIST]: page([
      meeting({ id: 'm1', title: 'Kickoff', status: 'scheduled', bucket: 'upcoming', reviewed: false, hasNotes: false }),
      asked({ id: 'r1', title: 'Quick call', status: 'failed', bucket: 'failed', error: 'The note taker is switched off.' }),
      asked({ id: 'r2', title: '', lead: { id: 'l2', name: '' } }),
    ]) });
    expect(await screen.findByText('Kickoff')).toBeInTheDocument();
    expect(lastQuery(api).get('bucket')).toBe('upcoming');
    expect(screen.getByRole('tab', { name: 'Upcoming (2)' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('tab', { name: 'Live (1)' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Done (3)' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Failed (1)' })).toBeInTheDocument();
    expect(screen.getAllByRole('link', { name: 'Blue Cafe' })[0]).toHaveAttribute('href', '/o/acme/leads/l1');
    expect(screen.getAllByRole('link', { name: 'Open lead' })[0]).toHaveAttribute('href', '/o/acme/leads/l1');
    expect(screen.getAllByText('sam@acme.com').length).toBeGreaterThan(0);
    expect(screen.getByText('The note taker is switched off.')).toBeInTheDocument();
    expect(screen.getAllByRole('link', { name: 'Open in the AI portal' })).toHaveLength(1);
    expect(screen.getAllByText('No notes yet').length).toBeGreaterThan(0);
    expect(screen.getByRole('link', { name: 'Lead' })).toHaveAttribute('href', '/o/acme/leads/l2');
    expect(screen.getByRole('cell', { name: /^Meeting Joins as soon as it can/ })).toBeInTheDocument();
  });

  it('shows another tab, and filters by notes, by who asked and by words', async () => {
    const api = show({ [LIST]: page([meeting({ reviewed: false })]) });
    await screen.findByText('Kickoff');
    await userEvent.click(screen.getByRole('tab', { name: /^Done/ }));
    await waitFor(() => expect(lastQuery(api).get('bucket')).toBe('completed'));
    expect(screen.getByText('Notes to review')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('combobox', { name: 'Notes' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Notes to review' }));
    await waitFor(() => expect(lastQuery(api).get('notes')).toBe('pending'));
    await userEvent.click(screen.getByRole('switch', { name: 'Only the ones I asked for' }));
    await waitFor(() => expect(lastQuery(api).get('mine')).toBe('true'));
    await userEvent.type(screen.getByPlaceholderText('Search the title, the lead or who asked'), 'blue');
    await waitFor(() => expect(lastQuery(api).get('q')).toBe('blue'));
  });

  it('removes a refused request, or says why it cannot be removed', async () => {
    const api = show({
      [LIST]: page([asked({ id: 'r1', status: 'failed', bucket: 'failed' }), asked({ id: 'r2', title: 'Stuck', stale: true })]),
      'DELETE /api/o/acme/crm/meeting-requests/r1': { ok: true },
      'DELETE /api/o/acme/crm/meeting-requests/r2': { status: 409, body: { error: 'Still waiting.' } },
    });
    const buttons = await screen.findAllByRole('button', { name: 'Remove' });
    expect(buttons).toHaveLength(2);
    await userEvent.click(buttons[0]!);
    expect(await screen.findByText('The request was removed')).toBeInTheDocument();
    expect(api.to('DELETE /api/o/acme/crm/meeting-requests/r1')).toHaveLength(1);
    await userEvent.click(screen.getAllByRole('button', { name: 'Remove' })[1]!);
    expect(await screen.findByText('Still waiting.')).toBeInTheDocument();
  });

  it('sends a note taker for any lead: finds it, then asks for the meeting', async () => {
    const api = show({
      [LIST]: page([]),
      [`GET ${CRM}/leads`]: leads([lead('l9', 'Green Gym', 'Pune'), lead('l8', 'Greenery')]),
      [`POST ${CRM}/leads/l9/meetings`]: asked({ id: 'r9' }),
    });
    await userEvent.click(await screen.findByRole('button', { name: 'Send a note taker' }));
    const picker = await screen.findByRole('dialog');
    await userEvent.type(within(picker).getByLabelText('Search leads'), 'g');
    await userEvent.type(within(picker).getByLabelText('Search leads'), 'reen');
    expect(await within(picker).findByText('Green Gym · Pune')).toBeInTheDocument();
    expect(within(picker).getByText('Greenery')).toBeInTheDocument();
    await userEvent.click(within(picker).getByRole('button', { name: 'Choose Green Gym' }));
    const dialog = await screen.findByRole('dialog', { name: /Green Gym/ });
    await userEvent.type(within(dialog).getByLabelText(/Google Meet link/), 'https://meet.google.com/abc-defg-hij');
    await userEvent.click(within(dialog).getByLabelText('Everyone in the meeting knows it is recorded'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send the note taker' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/leads/l9/meetings`)).toHaveLength(1));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await waitFor(() => expect(api.to(LIST).length).toBeGreaterThan(1));
  });

  it('says when no lead is found, forgets a short search, shows a failed search and can be cancelled', async () => {
    const api = show({ [LIST]: page([]), [`GET ${CRM}/leads`]: leads([]) });
    await userEvent.click(await screen.findByRole('button', { name: 'Send a note taker' }));
    const picker = await screen.findByRole('dialog');
    const box = within(picker).getByLabelText('Search leads');
    await userEvent.type(box, 'zzz');
    expect(await within(picker).findByText('No lead found.')).toBeInTheDocument();
    await userEvent.clear(box);
    await waitFor(() => expect(within(picker).queryByText('No lead found.')).not.toBeInTheDocument());
    api.set(`GET ${CRM}/leads`, { status: 500, body: { error: 'Search is down' } });
    await userEvent.type(box, 'zzz');
    expect(await within(picker).findByRole('alert')).toHaveTextContent('Search is down');
    fireEvent.click(within(picker).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('closes the form without sending', async () => {
    show({ [LIST]: page([]), [`GET ${CRM}/leads`]: leads([lead('l9', '', '')]) });
    await userEvent.click(await screen.findByRole('button', { name: 'Send a note taker' }));
    await userEvent.type(within(await screen.findByRole('dialog')).getByLabelText('Search leads'), 'zz');
    await userEvent.click(await screen.findByRole('button', { name: 'Choose lead' }));
    const dialog = await screen.findByRole('dialog', { name: /lead/ });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});
