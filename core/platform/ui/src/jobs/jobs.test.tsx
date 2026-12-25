import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';
import { ColorModeProvider } from '../colorMode.tsx';
import { stubEventSource, FakeEventSource } from '../test/eventSource.ts';
import { jobFixture } from '../test/jobs.ts';
import { jsonResponse, mockApi, renderPage, sessionAs } from '../testing.tsx';
import { JobProgressCard, JobsDrawer, jobCounts, jobStats } from './JobsDrawer.tsx';

const job = (extra: Parameters<typeof jobFixture>[0] = {}) => jobFixture({ total: 240, succeeded: 117, failed: 3, percent: 0.5, ...extra });

function captureToasts() {
  const messages: string[] = [];
  const listen = (event: Event) => messages.push((event as CustomEvent<{ message: string }>).detail.message);
  window.addEventListener('dashapp:notify', listen);
  return { messages, stop: () => window.removeEventListener('dashapp:notify', listen) };
}

const card = (props: Parameters<typeof JobProgressCard>[0]) => render(
  <ColorModeProvider initial="light"><MemoryRouter><JobProgressCard {...props} /></MemoryRouter></ColorModeProvider>,
);

describe('jobCounts and jobStats', () => {
  it('says how far a job got, how many items failed, and the kind\'s counters', () => {
    expect(jobCounts(job())).toBe('120 of 240 · 3 failed');
    expect(jobCounts(job({ total: 0, succeeded: 5, failed: 0 }))).toBe('5 done');
    expect(jobStats(job({ stats: { found: 12, saved: 1200 } }))).toBe('found 12 · saved 1,200');
    expect(jobStats(job())).toBe('');
  });
});

describe('JobProgressCard', () => {
  it('shows a running job with its progress, counters, failures and Cancel', async () => {
    const onCancel = vi.fn().mockResolvedValue({});
    card({ job: job({ url: '/o/acme/leads', stats: { found: 12 }, failures: [{ id: 'a@x.com', message: 'bounced' }, { id: '', message: 'timeout' }] }), onCancel, onRetry: vi.fn(), onDismiss: vi.fn() });
    const article = screen.getByRole('article', { name: 'Recalculate scores' });
    expect(within(article).getByText('Running')).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: 'Recalculate scores progress' })).toHaveAttribute('aria-valuenow', '50');
    expect(screen.getByText('found 12')).toBeInTheDocument();
    expect(screen.getByText('Failures (2)')).toBeInTheDocument();
    expect(screen.getByText('a@x.com:')).toBeInTheDocument();
    expect(screen.getByText('timeout')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open' })).toHaveAttribute('href', '/o/acme/leads');
    expect(screen.queryByRole('button', { name: /Retry|Dismiss/ })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(onCancel).toHaveBeenCalledWith('j1');
    await waitFor(() => expect(screen.getByRole('button', { name: 'Cancel' })).toBeEnabled());
  });

  it('shows a running job of unknown size without a determinate bar, and no Cancel when it may not be cancelled', () => {
    card({ job: job({ total: 0, succeeded: 0, failed: 0, percent: null, canCancel: false }), onCancel: vi.fn() });
    expect(screen.getByRole('progressbar')).not.toHaveAttribute('aria-valuenow');
    expect(screen.getByText('0 done')).toBeInTheDocument();
    expect(screen.queryByText(/Failures/)).not.toBeInTheDocument();
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
  });

  it('offers Retry and Dismiss for a failed job, and reports what went wrong', async () => {
    const toasts = captureToasts();
    const onRetry = vi.fn().mockRejectedValue(new Error('locked'));
    const onDismiss = vi.fn().mockResolvedValue(undefined);
    const view = card({ job: job({ status: 'failed', canCancel: false, errorMessage: 'The server stopped' }), onRetry, onCancel: vi.fn(), onDismiss });
    expect(screen.getByRole('alert')).toHaveTextContent('The server stopped');
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Cancel' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Retry' }));
    await waitFor(() => expect(toasts.messages).toEqual(['Could not retry the job: locked']));
    await userEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
    expect(onDismiss).toHaveBeenCalledWith('j1');
    toasts.stop();
    view.unmount();

    card({ job: job({ status: 'cancelled', canCancel: false, errorMessage: 'Cancelled by Asha' }), onRetry });
    expect(screen.getByText('Cancelled')).toBeInTheDocument();
    expect(screen.getByRole('alert')).toHaveTextContent('Cancelled by Asha');
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument();
  });

  it('gives whoever imported a list the rows to fix', () => {
    const done = job({ kind: 'import-list', status: 'completed', canCancel: false, mine: true, failed: 2 });
    card({ job: done, toFix: '/rows' });
    expect(screen.getByRole('link', { name: 'Download the rows to fix' })).toHaveAttribute('href', '/rows');
    card({ job: { ...done, failed: 0 }, toFix: '/rows' });
    card({ job: { ...done, mine: false }, toFix: '/rows' });
    expect(screen.getAllByRole('link')).toHaveLength(1);
  });

  it('offers "Run again" for a done job with failures, and nothing when nothing failed', () => {
    const view = card({ job: job({ status: 'completed', canCancel: false, succeeded: 238, failed: 2, percent: 1 }), onRetry: vi.fn() });
    expect(screen.getByText('Done')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Run again' })).toBeInTheDocument();
    view.unmount();
    card({ job: job({ status: 'completed', canCancel: false, succeeded: 240, failed: 0, percent: 1 }), onRetry: vi.fn() });
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
  });
});

describe('JobsDrawer', () => {
  it('counts running jobs, lists them live, cancels one and clears the finished ones', async () => {
    stubEventSource();
    const toasts = captureToasts();
    const api = mockApi({
      'GET /api/o/acme/jobs': { items: [job(), job({ id: 'j2', label: 'Verify emails', status: 'completed', canCancel: false, failed: 0, percent: 1 })], total: 2, page: 1, pageSize: 20 },
      'POST /api/o/acme/jobs/j1/cancel': job({ status: 'cancelled', canCancel: false }),
      'POST /api/o/acme/jobs/dismiss-finished': { dismissed: 1 },
    });
    renderPage(<JobsDrawer kind="crm.recalc" />);
    const button = await screen.findByRole('button', { name: 'Background jobs (1 running)' });
    expect(api.to('GET /api/o/acme/jobs')[0]!.query.get('kind')).toBe('crm.recalc');
    await userEvent.click(button);
    const drawer = screen.getByRole('dialog', { name: 'Background jobs' });
    expect(within(drawer).getByRole('article', { name: 'Verify emails' })).toBeInTheDocument();
    expect(within(within(drawer).getByRole('article', { name: 'Verify emails' })).getByRole('button', { name: 'Dismiss' })).toBeInTheDocument();

    FakeEventSource.all[0]!.send('job', job({ succeeded: 177 }));
    expect(await within(drawer).findByText('180 of 240 · 3 failed')).toBeInTheDocument();

    await userEvent.click(within(drawer).getByRole('button', { name: 'Cancel' }));
    expect(await within(drawer).findByText('Cancelled')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Background jobs (0 running)', hidden: true })).toBeInTheDocument();

    await userEvent.click(within(drawer).getByRole('button', { name: 'Clear finished' }));
    await waitFor(() => expect(toasts.messages).toEqual(['Cleared 1 finished job']));
    expect(within(drawer).getByText('No background jobs yet.')).toBeInTheDocument();
    expect(within(drawer).queryByRole('button', { name: 'Clear finished' })).not.toBeInTheDocument();

    await userEvent.click(within(drawer).getByRole('button', { name: 'Refresh' }));
    await waitFor(() => expect(api.to('GET /api/o/acme/jobs')).toHaveLength(2));
    await userEvent.click(within(drawer).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    toasts.stop();
  });

  it('lets a member dismiss only their own jobs, an admin anyone\'s, and reports a failed clear', async () => {
    stubEventSource();
    const toasts = captureToasts();
    const theirs = job({ id: 'j3', label: 'Their import', status: 'failed', canCancel: false, mine: false });
    const mine = job({ id: 'j4', label: 'My import', status: 'failed', canCancel: false });
    mockApi({
      'GET /api/o/acme/jobs': { items: [theirs, mine], total: 2, page: 1, pageSize: 20 },
      'POST /api/o/acme/jobs/dismiss-finished': { dismissed: 2 },
    });
    const view = renderPage(<JobsDrawer />, { session: sessionAs('crm', 'member') });
    await userEvent.click(await screen.findByRole('button', { name: 'Background jobs (0 running)' }));
    const drawer = screen.getByRole('dialog');
    await within(drawer).findByRole('article', { name: 'Their import' });
    expect(within(within(drawer).getByRole('article', { name: 'Their import' })).queryByRole('button', { name: 'Dismiss' })).not.toBeInTheDocument();
    expect(within(within(drawer).getByRole('article', { name: 'My import' })).getByRole('button', { name: 'Dismiss' })).toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Clear finished' }));
    await waitFor(() => expect(toasts.messages).toEqual(['Cleared 2 finished jobs']));
    view.unmount();

    mockApi({
      'GET /api/o/acme/jobs': { items: [theirs, mine], total: 2, page: 1, pageSize: 20 },
      'POST /api/o/acme/jobs/dismiss-finished': { status: 500, body: { error: 'down' } },
    });
    renderPage(<JobsDrawer />, { session: sessionAs('crm', 'admin') });
    await userEvent.click(await screen.findByRole('button', { name: 'Background jobs (0 running)' }));
    const admin = screen.getByRole('dialog');
    await within(admin).findByRole('article', { name: 'Their import' });
    expect(within(within(admin).getByRole('article', { name: 'Their import' })).getByRole('button', { name: 'Dismiss' })).toBeInTheDocument();
    await userEvent.click(within(admin).getByRole('button', { name: 'Clear finished' }));
    await waitFor(() => expect(toasts.messages.at(-1)).toBe('Could not clear the finished jobs: down'));
    toasts.stop();
  });

  it('shows loading, an error, and an empty list', async () => {
    stubEventSource();
    let answer: () => Promise<Response> = () => new Promise<Response>(() => undefined);
    vi.stubGlobal('fetch', vi.fn(() => answer()));
    renderPage(<JobsDrawer title="Imports" />);
    await userEvent.click(screen.getByRole('button', { name: 'Imports (0 running)' }));
    const drawer = screen.getByRole('dialog', { name: 'Imports' });
    expect(within(drawer).getByRole('progressbar', { name: 'Loading jobs' })).toBeInTheDocument();
    expect(within(drawer).queryByText('No background jobs yet.')).not.toBeInTheDocument();

    answer = async () => jsonResponse({ error: 'Jobs are down' }, 500);
    await userEvent.click(within(drawer).getByRole('button', { name: 'Refresh' }));
    expect(await within(drawer).findByText('Jobs are down')).toBeInTheDocument();
    expect(within(drawer).queryByText('No background jobs yet.')).not.toBeInTheDocument();

    answer = async () => jsonResponse({ items: [], total: 0, page: 1, pageSize: 20 });
    await userEvent.click(within(drawer).getByRole('button', { name: 'Refresh' }));
    expect(await within(drawer).findByText('No background jobs yet.')).toBeInTheDocument();
    fireEvent.keyDown(drawer, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});
