import { formatDate } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { member, ME } from './fixtures.ts';
import { Targets } from './Targets.tsx';

const open = record({ title: 'Close 10 deals', employee: 'asha@acme.com', month: '2026-12', status: 'assigned', targetValue: 10 }, { id: 't1' });
const done = record({ title: 'Ship the app', employee: 'asha@acme.com', month: '2026-11', status: 'reviewed', completionPercent: 90, reviewNote: 'Great work' }, { id: 't2' });
const page = () => renderPage(<Targets title="Targets" />, { session: member });

describe('Targets', () => {
  it('says so when there are none', async () => {
    mockApi({ [`GET ${ME}/records/targets`]: { items: [] } });
    page();
    expect(await screen.findByText('HR has not set you any targets yet.')).toBeInTheDocument();
  });

  it('shows the review and lets only an open target be reported', async () => {
    mockApi({ [`GET ${ME}/records/targets`]: { items: [open, done] } });
    page();
    expect(await screen.findByText('1 target waiting for your report.')).toBeInTheDocument();
    expect(screen.getByText('Great work')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Report progress' })).toHaveLength(1);
  });

  it('checks the report and sends it', async () => {
    const api = mockApi({ [`GET ${ME}/records/targets`]: { items: [open] }, [`POST ${ME}/targets/t1/submit`]: { target: open } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Report progress' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('What you achieved'), 'ok');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send to HR' }));
    expect(await within(dialog).findByText('Say what you achieved')).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText('How much is done'), { target: { value: 80 } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Achievements' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add an achievement' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send to HR' }));
    expect(await within(dialog).findByText('Name it')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Achievement'), 'Big client');
    await userEvent.type(within(dialog).getByLabelText('Details'), 'for a year');
    await userEvent.type(within(dialog).getByLabelText('Achieved value'), '8');
    await userEvent.type(within(dialog).getByLabelText('What you achieved'), ' and closed eight deals');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send to HR' }));
    await screen.findByText('Close 10 deals · 2026-12');
    expect(api.to(`POST ${ME}/targets/t1/submit`)[0]?.body).toEqual({ selfPercent: 80, achievedValue: 8, selfComment: 'ok and closed eight deals', achievements: [{ title: 'Big client', details: 'for a year' }], goalResults: [], version: 1 });
  });

  it('takes a number for each goal and says how much of them is done', async () => {
    const goals = record({ title: 'December', month: '2026-12', status: 'submitted', goals: 'New customers: 10\nCalls: 200 calls', goalResults: 'Calls: 100 of 200 calls', selfPercent: 25, reportNote: 'So far' }, { id: 't1' });
    const api = mockApi({ [`GET ${ME}/records/targets`]: { items: [goals] }, [`POST ${ME}/targets/t1/submit`]: { target: goals } });
    page();
    expect(await screen.findByText('100 of 200 calls')).toBeInTheDocument();
    expect(screen.getByText('10')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Correct my report' }));
    const dialog = within(screen.getByRole('dialog'));
    expect(dialog.getByText('By these numbers 25% of your goals is done.')).toBeInTheDocument();
    expect(dialog.getByLabelText('Calls')).toHaveValue(100);
    expect(dialog.queryByLabelText('Achieved value')).not.toBeInTheDocument();
    await userEvent.type(dialog.getByLabelText('New customers'), '12');
    expect(dialog.getByText('By these numbers 75% of your goals is done.')).toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Send to HR' }));
    await waitFor(() => expect(api.to(`POST ${ME}/targets/t1/submit`)).toHaveLength(1));
    expect(api.to(`POST ${ME}/targets/t1/submit`)[0]?.body).toMatchObject({ goalResults: [{ goal: 'New customers', achieved: 12 }, { goal: 'Calls', achieved: 100 }] });
  });

  it('shows a failed load with a retry', async () => {
    const api = mockApi({ [`GET ${ME}/records/targets`]: { status: 500, body: { error: 'The server is down.' } } });
    page();
    expect(await screen.findByText('The server is down.')).toBeInTheDocument();
    api.set(`GET ${ME}/records/targets`, { items: [done] });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Your monthly targets and how they were reviewed.')).toBeInTheDocument();
  });

  it('counts several open targets and shows the goal, due date and my own figures', async () => {
    const second = record({ title: 'Write the guide', employee: 'asha@acme.com', month: '2026-12', status: 'assigned', goal: 'Publish the onboarding guide', dueDate: '2026-12-31' }, { id: 't3' });
    const mineToo = record({ title: 'Hire two', employee: 'asha@acme.com', month: '2026-11', status: 'submitted', selfPercent: 75, selfComment: 'One joined' }, { id: 't4' });
    mockApi({ [`GET ${ME}/records/targets`]: { items: [open, second, mineToo] } });
    page();
    expect(await screen.findByText('2 targets waiting for your report.')).toBeInTheDocument();
    expect(screen.getByText('Publish the onboarding guide')).toBeInTheDocument();
    expect(screen.getByText(formatDate('2026-12-31'))).toBeInTheDocument();
    expect(screen.getByText('75%')).toBeInTheDocument();
    expect(screen.getByText('One joined')).toBeInTheDocument();
  });

  it('lets a sent report be corrected until the review, and closes without sending', async () => {
    const sent = record({ title: 'Hire two', month: '2026-12', status: 'submitted', selfPercent: 75, achievedValue: 1, reportNote: 'One joined', selfComment: 'One joined\n1. Ravi', achievements: '[{"title":"Ravi","details":""}]' }, { id: 't1', version: 4 });
    const api = mockApi({ [`GET ${ME}/records/targets`]: { items: [sent] } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Correct my report' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByLabelText('What you achieved')).toHaveValue('One joined');
    expect(within(dialog).getByLabelText('Achievement')).toHaveValue('Ravi');
    expect(within(dialog).getByLabelText('How much is done')).toHaveValue('75');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(api.to(`POST ${ME}/targets/t1/submit`)).toHaveLength(0);
  });
});
