import { formatDate } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { definition, member, ME } from './fixtures.ts';
import type { Member, TeamOverview } from './people.ts';
import { TeamPage } from './Team.tsx';

const TEAM = `${ME}/team`;
const person = (over: Partial<Member>): Member => ({ name: 'Ravi Kumar', email: 'ravi@acme.com', jobTitle: 'Seller', direct: true, onLeave: false, attendance: null, status: 'active', ...over });
const leave = record({ employee: 'ravi@acme.com', leaveType: 'casual', startDate: '2026-12-21', endDate: '2026-12-22', summary: 'A wedding', status: 'pending' }, { id: 'l1' });
const asked = record({ employee: 'RAVI@acme.com', title: 'A second screen', type: 'it', neededBy: '2026-12-30', details: 'For the desk', status: 'open' }, { id: 'q1' });
const review = record({ employee: 'ravi@acme.com', title: 'Year 2026', status: 'manager-review', selfAssessment: 'I sold a lot' }, { id: 'r1' });
const claim = record({ employee: 'ravi@acme.com', description: 'Train to Pune', amount: 800, category: 'travel', date: '2026-12-05', merchant: 'Railways', bill: { id: 'f1', name: 'bill.pdf', mime: 'application/pdf', size: 10 }, status: 'submitted' }, { id: 'e1' });
const taxi = record({ employee: 'tom@acme.com', description: 'Taxi', amount: 90, category: 'travel', date: '2026-12-06', status: 'submitted' }, { id: 'e2' });
const goal = record({ employee: 'ravi@acme.com', title: 'Ten deals', status: 'active', progress: 30 }, { id: 'g1' });
const team = (over: Partial<TeamOverview> = {}): TeamOverview => ({
  today: '2026-12-10',
  members: [person({ attendance: 'present' }), person({ name: null, email: 'nia@acme.com', jobTitle: null, direct: false, onLeave: true }), person({ name: 'Tom', email: 'tom@acme.com' })],
  goals: [goal],
  trainings: [
    record({ employee: 'ravi@acme.com', title: 'Fire safety', status: 'assigned', dueDate: '2026-12-01' }, { id: 't1' }), record({ employee: 'ravi@acme.com', title: 'Figma', status: 'in-progress', dueDate: '2026-12-31' }, { id: 't2' }),
    record({ employee: 'gone@acme.com', title: 'Rust', status: 'assigned' }, { id: 't3' }),
  ],
  reviews: [review],
  standsInFor: ['meera@acme.com'],
  timeApprovals: 'https://tracker.test/o/acme/approvals',
  waiting: { leave: [leave], requests: [asked, record({ employee: 'tom@acme.com', title: 'A letter', type: 'letter', status: 'open' }, { id: 'q2' })], expenses: [claim, taxi], reviews: [review], steps: [{ checklist: 'c1', title: 'First week', employeeName: 'Ravi Kumar', key: 's1', label: 'Say hello', due: '2026-12-12', late: false }] },
  ...over,
});
const quiet = { leave: [], requests: [], expenses: [], reviews: [], steps: [] };
const page = (path = '/o/acme/team') => renderPage(<TeamPage title="My team" />, { definition, session: member, path });
const dialog = () => within(screen.getByRole('dialog'));
const closed = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('My team', () => {
  it('answers leave and requests', async () => {
    const api = mockApi({ [`GET ${TEAM}/overview`]: team(), [`POST ${TEAM}/leave/l1/decision`]: {}, [`POST ${TEAM}/requests/q1/decision`]: {} });
    page();
    expect(await screen.findByText('Today you also answer for meera@acme.com.')).toBeInTheDocument();
    expect(screen.getByText(`Ravi Kumar · IT · needed by ${formatDate('2026-12-30')} · For the desk`)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Decline: Ravi Kumar, Casual' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Decline leave' }));
    expect(await dialog().findByText('Say why you decline it')).toBeInTheDocument();
    await userEvent.type(dialog().getByLabelText('Why'), 'We ship that week');
    await userEvent.click(dialog().getByRole('button', { name: 'Decline leave' }));
    await closed();
    expect(api.to(`POST ${TEAM}/leave/l1/decision`)[0]!.body).toEqual({ decision: 'declined', note: 'We ship that week' });

    await userEvent.click(screen.getByRole('button', { name: 'Approve: A second screen' }));
    expect(dialog().getByText('Ravi Kumar: A second screen. Whoever handles it sees your answer.')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Approve request' }));
    await closed();
    expect(api.to(`POST ${TEAM}/requests/q1/decision`)[0]!.body).toEqual({ decision: 'approved', note: '' });
    expect(api.to(`GET ${TEAM}/overview`)).toHaveLength(3);
  });

  it('answers an expense claim and shows one kind alone', async () => {
    const api = mockApi({ [`GET ${TEAM}/overview`]: team(), [`POST ${TEAM}/expenses/e1/decision`]: {} });
    page();
    expect(await screen.findByRole('link', { name: 'Open the receipt of Train to Pune' })).toHaveAttribute('href', `${TEAM}/expenses/e1/bill`);
    expect(screen.getByText(/^Taxi · .*no receipt$/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open its approvals' })).toHaveAttribute('href', 'https://tracker.test/o/acme/approvals');
    await userEvent.click(screen.getByRole('button', { name: 'Expenses (2)' }));
    expect(screen.queryByText('A second screen')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Approve: Train to Pune, Ravi Kumar' }));
    expect(dialog().getByText(/Finance sees your answer and has the last word/)).toBeInTheDocument();
    api.set(`GET ${TEAM}/overview`, team({ timeApprovals: null, waiting: { ...quiet, requests: [asked] } }));
    await userEvent.click(dialog().getByRole('button', { name: 'Approve expense claim' }));
    await closed();
    expect(api.to(`POST ${TEAM}/expenses/e1/decision`)[0]!.body).toEqual({ decision: 'approved', note: '' });
    expect(await screen.findByRole('button', { name: 'Approve: A second screen' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'All (1)' }));
    expect(screen.getByText('A second screen')).toBeInTheDocument();
  });

  it('finishes a review and a step', async () => {
    const api = mockApi({ [`GET ${TEAM}/overview`]: team(), [`POST ${TEAM}/reviews/r1`]: {}, [`POST ${ME}/checklists/c1/steps/s1`]: {} });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Write my part for Ravi Kumar' }));
    expect(dialog().getByText('I sold a lot')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Finish review' }));
    expect(await dialog().findByText('Choose a rating.')).toBeInTheDocument();
    expect(dialog().getByText('Write your assessment.')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('combobox', { name: /Rating/ }));
    await userEvent.click((await screen.findAllByRole('option'))[0]!);
    await userEvent.type(dialog().getByLabelText(/Your assessment/), 'A very good year');
    await userEvent.type(dialog().getByLabelText(/Score/), '9');
    await userEvent.click(dialog().getByRole('button', { name: 'Finish review' }));
    await closed();
    expect(api.to(`POST ${TEAM}/reviews/r1`)[0]!.body).toEqual({ rating: 'exceeds', score: 9, assessment: 'A very good year', actionPlan: '' });
    await userEvent.click(screen.getByRole('button', { name: 'Done: Say hello' }));
    await waitFor(() => expect(api.to(`GET ${TEAM}/overview`)).toHaveLength(3));
  });

  it('shows who is here', async () => {
    mockApi({ [`GET ${TEAM}/overview`]: team({ standsInFor: [], waiting: quiet }) });
    page();
    expect(await screen.findByText('Nothing waits for your answer.')).toBeInTheDocument();
    expect(screen.queryByText(/you also answer for/)).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /^People/ }));
    for (const text of ['Present', 'On leave', 'No mark yet', 'nia@acme.com', 'you stand in for their manager']) expect(screen.getByText(text)).toBeInTheDocument();
  });

  it('shows goals and trainings and writes a note', async () => {
    const api = mockApi({ [`GET ${TEAM}/overview`]: team(), [`POST ${TEAM}/goals/g1/note`]: {} });
    page('/o/acme/team?selectedtab=growth');
    expect(await screen.findByText('Ten deals, Ravi Kumar')).toBeInTheDocument();
    expect(screen.getAllByText('Late')).toHaveLength(1);
    expect(screen.getByText('gone@acme.com')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Write a note on Ten deals' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await closed();
    await userEvent.click(screen.getByRole('button', { name: 'Write a note on Ten deals' }));
    await userEvent.type(dialog().getByRole('textbox'), 'Keep going');
    await userEvent.click(dialog().getByRole('button', { name: 'Save note' }));
    await closed();
    expect(api.to(`POST ${TEAM}/goals/g1/note`)[0]!.body).toEqual({ note: 'Keep going' });
    await userEvent.click(screen.getByRole('tab', { name: /^Reviews/ }));
    expect(screen.getByText('Ravi Kumar, Year 2026')).toBeInTheDocument();
  });

  it('says when a team has nothing yet, and when there is no team', async () => {
    const api = mockApi({ [`GET ${TEAM}/overview`]: team({ goals: [], trainings: [], reviews: [] }) });
    const { unmount } = page('/o/acme/team?selectedtab=growth');
    expect(await screen.findByText('No goals are set for your team.')).toBeInTheDocument();
    expect(screen.getByText('Your team has finished every training.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /^Reviews/ }));
    expect(screen.getByText('No reviews of your team yet.')).toBeInTheDocument();
    unmount();
    api.set(`GET ${TEAM}/overview`, team({ members: [] }));
    page();
    expect(await screen.findByText('Nobody reports to you, and you stand in for nobody today.')).toBeInTheDocument();
  });
});
