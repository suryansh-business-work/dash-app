import { mockApi, record } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { MailRun, ReportAnswer } from './api.ts';
import { API, M, board, emptyPage, member, show, tile, toast, window2 } from './fixtures.ts';
import { Reports } from './Reports.tsx';

const monthly = record({ name: 'Board pack', pages: ['growth', 'revenue'], days: '30', schedule: 'monthly', recipients: ['olga@acme.com', 'max@acme.com'] }, { id: 'r1' });
const bare = record({ name: 'Draft', schedule: undefined }, { id: 'r2' });
const unsent = record({ name: 'Costs', pages: ['costs'], schedule: 'weekly', recipients: [] }, { id: 'r4' });
const run: MailRun = { status: 'failed', error: 'The address does not exist', lastSentAt: '2026-12-01T09:00:00Z', nextAt: '2027-01-01T09:00:00Z' };
const opened: ReportAnswer = {
  id: 'r1', name: 'Board pack', description: 'For the board', madeAt: '2026-12-02T10:00:00Z', window: { ...window2, days: 30 },
  pages: [{ area: 'growth', label: 'Growth', board: board([tile('growth-signups', 'Sign-ups', 4, 2)]) }, { area: 'revenue', label: 'Revenue', board: board([tile('revenue-collected', 'Collected', null, null, 'currency')]) }],
};
const routes = {
  [`GET ${M}/reports`]: { ...emptyPage, items: [monthly, bare, unsent], total: 3 },
  [`GET ${API}/mail-state`]: { r1: run },
  [`GET ${API}/reports/r1`]: opened,
};
const table = async () => within(await screen.findByRole('table', { name: 'Reports to open' }));

describe('Reports', () => {
  it('says what each report holds, when it goes out and how the last mail ended', async () => {
    mockApi(routes);
    show(<Reports title="Reports" />);
    const rows = await table();
    const row = within(rows.getByRole('row', { name: /Board pack/ }));
    expect(row.getByText('Growth, Revenue')).toBeInTheDocument();
    expect(row.getByText('Monthly')).toBeInTheDocument();
    expect(await row.findByText('Failed')).toBeInTheDocument();
    expect(row.getByText('The address does not exist')).toBeInTheDocument();
    const draft = within(rows.getByRole('row', { name: /Draft/ }));
    expect(draft.getByText('None chosen')).toBeInTheDocument();
    expect(draft.getByText('On demand')).toBeInTheDocument();
    expect(draft.getByRole('button', { name: 'Open Draft' })).toBeDisabled();
    expect(draft.getByRole('button', { name: 'Send now: Draft' })).toBeDisabled();
    expect(rows.getByRole('button', { name: 'Open Costs' })).toBeEnabled();
    expect(rows.getByRole('button', { name: 'Send now: Costs' })).toBeDisabled();
  });

  it('opens a report with the figures of now', async () => {
    mockApi(routes);
    show(<Reports title="Reports" />);
    await userEvent.click((await table()).getByRole('button', { name: 'Open Board pack' }));
    const dialog = within(await screen.findByRole('dialog', { name: 'Board pack' }));
    expect(await dialog.findByLabelText('Sign-ups')).toHaveTextContent('+100% vs the period before');
    expect(dialog.getByLabelText('Collected')).toHaveTextContent('No data yet');
    expect(dialog.getByText(/^For the board · The last 30 days, made/)).toBeInTheDocument();
    expect(dialog.getAllByRole('button', { name: 'Export' })).toHaveLength(2);
    expect(dialog.queryByText(/^Not open to you/)).not.toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('names the dashboards in it that are closed to the viewer', async () => {
    mockApi({ ...routes, [`GET ${API}/reports/r1`]: { ...opened, closed: ['Revenue', 'People'] } });
    show(<Reports title="Reports" />, member);
    await userEvent.click((await table()).getByRole('button', { name: 'Open Board pack' }));
    expect(await screen.findByText(/^Not open to you: Revenue, People\./)).toBeInTheDocument();
  });

  it('sends a report after asking, and says when that fails', async () => {
    const answers: unknown[] = [{ sent: 2 }, { sent: 1 }, { status: 400, body: { error: 'This report has no email address to go to.' } }];
    const api = mockApi({ ...routes, [`POST ${API}/reports/r1/send`]: () => answers.shift() });
    show(<Reports title="Reports" />);
    const send = async (answer: 'Send' | 'Cancel') => {
      await userEvent.click((await table()).getByRole('button', { name: 'Send now: Board pack' }));
      const asked = within(await screen.findByRole('dialog', { name: 'Send Board pack now?' }));
      expect(asked.getByText('It goes to olga@acme.com, max@acme.com.')).toBeInTheDocument();
      await userEvent.click(asked.getByRole('button', { name: answer }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    };
    await send('Cancel');
    expect(api.to(`POST ${API}/reports/r1/send`)).toHaveLength(0);
    await send('Send');
    await toast('2 mails are on their way.');
    await send('Send');
    await toast('One mail is on its way.');
    await send('Send');
    await toast('This report has no email address to go to.');
    expect(api.to(`GET ${API}/mail-state`)).toHaveLength(4);
  });

  it('cannot be sent twice while a mail is on its way', async () => {
    mockApi({ ...routes, [`POST ${API}/reports/r1/send`]: { sent: 1 } });
    const answer = fetch;
    let go = () => {};
    const held = new Promise<void>((resolve) => { go = resolve; });
    vi.stubGlobal('fetch', async (path: string, init?: RequestInit) => {
      if (init?.method === 'POST') await held;
      return answer(path, init);
    });
    show(<Reports title="Reports" />);
    const button = (await table()).getByRole('button', { name: 'Send now: Board pack' });
    await userEvent.click(button);
    await userEvent.click(await screen.findByRole('button', { name: 'Send' }));
    await waitFor(() => expect(button).toHaveTextContent('Sending…'));
    expect(button).toBeDisabled();
    go();
    await waitFor(() => expect(button).toBeEnabled());
  });

  it('lets members open reports, not send them', async () => {
    mockApi({ ...routes, [`GET ${M}/reports`]: { ...emptyPage, items: [record({ name: 'Old', pages: ['pets'], schedule: 'on-demand' }, { id: 'r3' })], total: 1 } });
    show(<Reports title="Reports" />, member);
    const rows = await table();
    expect(rows.getByText('pets')).toBeInTheDocument();
    expect(rows.getByRole('button', { name: 'Open Old' })).toBeEnabled();
    expect(rows.queryByRole('button', { name: /Send/ })).not.toBeInTheDocument();
  });

  it('says when there are none', async () => {
    mockApi({ ...routes, [`GET ${M}/reports`]: emptyPage });
    show(<Reports title="Reports" />);
    expect(await screen.findByText('No reports yet. Add one below and choose its dashboards.')).toBeInTheDocument();
  });

  it('names a report that lost its name', async () => {
    mockApi({ ...routes, [`GET ${M}/reports`]: { ...emptyPage, items: [record({ pages: ['growth'] }, { id: 'r1' })], total: 1 }, [`GET ${API}/reports/r1`]: { ...opened, description: '' } });
    show(<Reports title="Reports" />);
    await userEvent.click((await table()).getByRole('button', { name: /^Open/ }));
    expect(await screen.findByRole('dialog', { name: 'Report' })).toBeInTheDocument();
    expect(await screen.findByText(/^The last 30 days, made/)).toBeInTheDocument();
  });
});
