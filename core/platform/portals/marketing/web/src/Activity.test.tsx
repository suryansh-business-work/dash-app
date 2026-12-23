import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { Activity } from './Activity.tsx';
import type { Run, RunDetail } from './api.ts';
import { API, definition, member, owner } from './fixtures.ts';

const run: Run = {
  id: 'r1', workflow: 'publishing', name: 'Scheduled posts', trigger: 'schedule', status: 'partial', startedAt: '2026-12-12T06:30:00Z', finishedAt: '2026-12-12T06:30:02Z', seconds: 2,
  steps: [{ label: 'Launch', ok: true, detail: 'Sent to the publishing queue' }, { label: 'Teaser', ok: false, detail: 'This record was changed a moment ago.' }],
};

describe('Activity', () => {
  it('says when nothing ran yet', async () => {
    mockApi({ [`GET ${API}/runs`]: { items: [], total: 0, page: 1, pageSize: 50, failedThisWeek: 0 } });
    renderPage(<Activity title="Activity" />, { definition, session: member });
    expect(await screen.findByText(/No runs yet/)).toBeInTheDocument();
  });

  it('shows an error with a retry', async () => {
    mockApi({ [`GET ${API}/runs`]: { status: 500, body: { error: 'Runs are not available' } } });
    renderPage(<Activity title="Activity" />, { definition, session: member });
    expect(await screen.findByText('Runs are not available')).toBeInTheDocument();
  });

  it('lists runs, opens their steps and filters by status', async () => {
    const api = mockApi({ [`GET ${API}/runs`]: { items: [run], total: 120, page: 1, pageSize: 50, failedThisWeek: 3 } });
    renderPage(<Activity title="Activity" />, { definition, session: member });
    expect(await screen.findByText('Scheduled posts')).toBeInTheDocument();
    expect(screen.getByText('3 failed this week')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: '2 steps' }));
    expect(screen.getByText('Teaser: This record was changed a moment ago.')).toBeInTheDocument();
    expect(screen.getByText('Page 1 of 3')).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Status'));
    await userEvent.click(screen.getByRole('option', { name: 'Failed' }));
    await screen.findByText('Scheduled posts');
    expect(api.to(`GET ${API}/runs`).at(-1)?.query.get('status')).toBe('failed');
  });
});

describe('Activity, more', () => {
  it('names unknown workflows and manual runs, hides steps and pages through runs', async () => {
    const manual: Run = { ...run, id: 'r2', workflow: 'custom-job', name: 'Custom job', trigger: 'manual', status: 'completed', steps: [{ label: 'Only', ok: true, detail: 'Done' }] };
    const api = mockApi({ [`GET ${API}/runs`]: { items: [manual], total: 120, page: 1, pageSize: 50, failedThisWeek: 0 } });
    renderPage(<Activity title="Activity" />, { definition, session: member });
    expect(await screen.findByText(/custom-job · By hand/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: '1 step' }));
    expect(screen.getByText('Only: Done')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Hide steps' }));
    await waitFor(() => expect(screen.queryByText('Only: Done')).toBeNull());
    expect(screen.getByRole('button', { name: 'Newer' })).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Older' }));
    expect(await screen.findByText('Page 2 of 3')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Older' }));
    expect(await screen.findByText('Page 3 of 3')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Older' })).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Newer' }));
    expect(await screen.findByText('Page 2 of 3')).toBeInTheDocument();
    expect(api.to(`GET ${API}/runs`).at(-1)?.query.get('page')).toBe('2');
  });
});

const detail = (more: Partial<RunDetail> = {}): RunDetail => ({
  ...run, status: 'failed', by: 'owner@acme.com', error: 'The network said no.', retries: 2, agentName: 'Mia', canCancel: false, cancelRequested: false, canRetry: true,
  ai: { calls: 2, failed: 0, tokens: 900, usd: 0.0042, unpriced: 1 },
  calls: [{ service: 'AI', what: 'Write the post', at: '2026-12-12T06:30:01Z', ms: 800, ok: true, error: '' }, { service: 'Instagram', what: 'Publish', at: '2026-12-12T06:30:02Z', ms: 90, ok: false, error: '' }],
  ...more,
});

describe('a run in detail', () => {
  const list = { items: [run], total: 1, page: 1, pageSize: 50, failedThisWeek: 0 };
  const open = async (session = owner) => {
    renderPage(<Activity title="Activity" />, { definition, session });
    await userEvent.click(await screen.findByRole('button', { name: 'Details of Scheduled posts' }));
    return screen.findByRole('dialog');
  };

  it('shows what it did, what the AI cost and the calls, and tries again', async () => {
    const api = mockApi({ [`GET ${API}/runs`]: list, [`GET ${API}/runs/r1`]: detail(), [`POST ${API}/runs/r1/retry`]: { run: 'r2' } });
    const box = await open();
    expect(await within(box).findByText('The network said no.')).toBeInTheDocument();
    expect(within(box).getByText('Teaser: This record was changed a moment ago.')).toBeInTheDocument();
    expect(within(box).getByText('2 AI calls, 900 tokens, $0.0042 (1 without a price).')).toBeInTheDocument();
    expect(within(box).getByText('AI: Write the post · 800 ms')).toBeInTheDocument();
    expect(within(box).getByText('Instagram: Publish · 90 ms · failed')).toBeInTheDocument();
    expect(within(box).getByText('2 times')).toBeInTheDocument();
    expect(within(box).queryByRole('button', { name: 'Stop this run' })).not.toBeInTheDocument();
    await userEvent.click(within(box).getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(api.to(`POST ${API}/runs/r1/retry`)).toHaveLength(1));
    await userEvent.click(within(box).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('stops a run that is still going, after a yes', async () => {
    const api = mockApi({
      [`GET ${API}/runs`]: list,
      [`GET ${API}/runs/r1`]: detail({ status: 'running', canCancel: true, canRetry: false, error: '', by: '', trigger: 'manual', retries: 0, seconds: null as unknown as number, agentName: '', ai: { calls: 1, failed: 0, tokens: 10, usd: 0.5, unpriced: 0 }, calls: [] }),
      [`POST ${API}/runs/r1/cancel`]: detail({ status: 'running', canCancel: true, cancelRequested: true }),
    });
    const box = await open();
    await userEvent.click(await within(box).findByRole('button', { name: 'Stop this run' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Stop this run?' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Stop this run?' })).toBeNull());
    expect(api.to(`POST ${API}/runs/r1/cancel`)).toHaveLength(0);
    await userEvent.click(await screen.findByRole('button', { name: 'Stop this run' }));
    api.set(`GET ${API}/runs/r1`, detail({ status: 'running', canCancel: true, cancelRequested: true, canRetry: false, ai: { calls: 1, failed: 0, tokens: 10, usd: 0.5, unpriced: 0 }, calls: [] }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Stop this run?' })).getByRole('button', { name: 'Stop it' }));
    await waitFor(() => expect(api.to(`POST ${API}/runs/r1/cancel`)).toHaveLength(1));
    expect(await screen.findByRole('button', { name: 'Stopping…' })).toBeDisabled();
    expect(within(box).getByText('1 AI call, 10 tokens, $0.50.')).toBeInTheDocument();
    expect(within(box).getByText('None.')).toBeInTheDocument();
  });

  it('offers a member nothing to press, and says when the AI was not used or the run is missing', async () => {
    mockApi({ [`GET ${API}/runs`]: list, [`GET ${API}/runs/r1`]: detail({ trigger: 'schedule', by: '', ai: { calls: 0, failed: 0, tokens: 0, usd: 0, unpriced: 0 }, retries: 1, error: '' }) });
    const box = await open(member);
    expect(await within(box).findByText('The AI was not used.')).toBeInTheDocument();
    expect(within(box).getByText('On schedule')).toBeInTheDocument();
    expect(within(box).getByText('1 time')).toBeInTheDocument();
    expect(within(box).queryByRole('button', { name: 'Try again' })).not.toBeInTheDocument();
  });

  it('says when the run cannot be opened', async () => {
    mockApi({ [`GET ${API}/runs`]: list, [`GET ${API}/runs/r1`]: { status: 404, body: { error: 'This run no longer exists.' } } });
    const box = await open();
    expect(await within(box).findByText('This run no longer exists.')).toBeInTheDocument();
  });
});
