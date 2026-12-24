import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { TeamLine, TeamPerson, TeamReport, TeamVideo } from './api.ts';
import { API, owner } from './fixtures.ts';
import { TeamTraining } from './TeamTraining.tsx';

const line = (extra: Partial<TeamLine>): TeamLine => ({
  email: 'asha@acme.com', name: 'Asha', role: 'member', videos: 4, done: 2, started: 1, percent: 50, minutes: 12, activeDays: 3, streak: 1, lastAt: '2026-12-02T10:00:00Z', ...extra,
});
const ravi = line({ email: 'ravi@acme.com', name: 'Ravi', videos: 0, done: 0, started: 0, percent: 0, minutes: 0, activeDays: 0, streak: 0, lastAt: null });
const report: TeamReport = {
  from: '2026-12-01', to: '2026-12-02', videos: 4, areas: [{ value: 'sales', label: 'Sales' }],
  people: [line({}), ravi, line({ email: 'mia@acme.com', name: 'Mia', done: 4, percent: 100 })],
};
const video = (id: string, extra: Partial<TeamVideo>): TeamVideo => ({ id, title: id, durationSec: 100, done: false, percent: 0, played: null, skipped: false, lastAt: null, ...extra });
const person: TeamPerson = {
  from: '2026-12-01', to: '2026-12-02', person: line({}), daily: [{ date: '2026-12-01', minutes: 5 }, { date: '2026-12-02', minutes: 7 }],
  videos: [
    video('Sign in', { done: true, percent: 100, played: 96, lastAt: '2026-12-02T10:00:00Z' }),
    video('Refunds', { done: true, percent: 100, played: 8, skipped: true, lastAt: '2026-12-02T10:00:00Z' }),
    video('Replies', { percent: 40, played: 40, lastAt: '2026-12-02T10:00:00Z' }),
    video('Tickets', {}),
  ],
};
const TEAM = `GET ${API}/team-training`;
const asha = `${TEAM}/asha%40acme.com`;
const render = () => renderPage(<TeamTraining title="Team training" />, { session: owner });

describe('Team training', () => {
  it('shows how far everyone is, and asks again for an area', async () => {
    const api = mockApi({ [TEAM]: report });
    render();
    const table = within(await screen.findByRole('table', { name: 'People' }));
    expect(table.getByRole('row', { name: /Asha/ })).toHaveTextContent('2 of 4');
    expect(table.getByRole('row', { name: /Ravi/ })).toHaveTextContent('Never');
    expect(table.getByRole('progressbar', { name: 'Asha: 50% finished' })).toBeInTheDocument();
    expect(screen.getByText('2 of 3')).toBeInTheDocument();
    expect(screen.getByText('1 of 3')).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Area'));
    await userEvent.click(await screen.findByRole('option', { name: 'Sales' }));
    await waitFor(() => expect(api.to(TEAM).at(-1)?.query.get('area')).toBe('sales'));
  });

  it('opens one person with every video, and goes back', async () => {
    mockApi({ [TEAM]: report, [asha]: person });
    render();
    await userEvent.click(await screen.findByRole('button', { name: 'Asha' }));
    const table = within(await screen.findByRole('table', { name: 'Videos' }));
    expect(table.getByRole('row', { name: /Sign in/ })).toHaveTextContent('Finished96%');
    expect(table.getByRole('row', { name: /Refunds/ })).toHaveTextContent('Finished, mostly skipped8%');
    expect(table.getByRole('row', { name: /Replies/ })).toHaveTextContent('40% watched');
    expect(table.getByRole('row', { name: /Tickets/ })).toHaveTextContent('Not startedNot knownNever');
    expect(screen.getByText('1 day')).toBeInTheDocument();
    expect(screen.getByLabelText('Minutes per day from 2026-12-01 to 2026-12-02')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Back to the team' }));
    expect(await screen.findByRole('table', { name: 'People' })).toBeInTheDocument();
  });

  it('says when no video is meant for the person', async () => {
    mockApi({ [TEAM]: report, [asha]: { ...person, person: line({ streak: 0 }), videos: [] } });
    render();
    await userEvent.click(await screen.findByRole('button', { name: 'Asha' }));
    expect(await screen.findByText('No videos are meant for this person.')).toBeInTheDocument();
    expect(screen.getByText('0 days')).toBeInTheDocument();
  });

  it('tells a member that only managers see it', async () => {
    mockApi({ [TEAM]: { status: 403, body: { error: 'Only owners and admins see how the team is doing.' } } });
    render();
    expect(await screen.findByText('Only owners and admins see how the team is doing.')).toBeInTheDocument();
  });
});
