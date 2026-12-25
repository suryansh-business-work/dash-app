import { formatDateTime } from '@dashapp/platform-ui';
import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { ScheduledJob, ScheduledJobs as Report } from './api.ts';
import { options, pick, TECH } from './fixtures.ts';
import { ScheduledJobs } from './ScheduledJobs.tsx';

const root = options(sessionAs('tech', 'member', 'root@dashapp.cloud', true));
const JOBS = `${TECH}/runtime/jobs`;
const PAST = '2020-01-01T10:00:00.000Z';

const job = (over: Partial<ScheduledJob>): ScheduledJob => ({
  id: 'tech:tech.monitors', portal: 'Tech', job: 'tech.monitors', own: true, status: 'ok', runs: 40, failures: 0, consecutive: 0,
  lastOk: PAST, lastFailure: null, lastError: null, lastSeconds: 3, next: PAST, ...over,
});

describe('Scheduled jobs', () => {
  const report: Report = {
    days: 7, problems: 2,
    jobs: [
      job({ id: 'tech:tech.upkeep', job: 'tech.upkeep', status: 'stalled', runs: 1, lastOk: null, lastSeconds: null }),
      job({ id: 'crm:crm.digest', portal: 'CRM', job: 'crm.digest', own: false, status: 'failing', runs: null, failures: 3, consecutive: null, lastOk: null, lastFailure: PAST, lastError: 'Could not mail [email]', lastSeconds: null, next: null }),
      job({ id: 'tech:tech.monitors', status: 'running' }),
      job({ id: 'tech:tech.limits', job: 'tech.limits', status: 'waiting', runs: 0, lastOk: null }),
      job({ id: 'tech:tech.domains', job: 'tech.domains', status: 'overdue', consecutive: 1 }),
      job({ id: 'tech:tech.readings', job: 'tech.readings', status: 'ok', failures: 1, consecutive: 0, lastError: 'earlier', lastFailure: PAST }),
    ],
  };
  const row = (name: string) => within(screen.getByText(name).closest('tr') as HTMLElement);

  it('lists every job with its state, what is known of its runs and its last error', async () => {
    const api = mockApi({ [`GET ${JOBS}`]: report });
    renderPage(<ScheduledJobs org="acme" />, root);
    expect(await screen.findByText('2 jobs need a look.')).toBeInTheDocument();
    expect(row('tech.upkeep').getByText('Stalled, a run did not end')).toBeInTheDocument();
    const crm = row('crm.digest');
    expect(crm.getByText('Failing')).toBeInTheDocument();
    expect(crm.getByText('Could not mail [email]')).toBeInTheDocument();
    expect(crm.getByText('CRM')).toBeInTheDocument();
    expect(crm.getAllByText('—').length).toBeGreaterThan(2);
    expect(row('tech.monitors').getByText('Running now')).toBeInTheDocument();
    expect(row('tech.monitors').getByText('3 s')).toBeInTheDocument();
    expect(row('tech.monitors').getByText(formatDateTime(PAST))).toBeInTheDocument();
    expect(row('tech.limits').getByText('Waiting for its first run')).toBeInTheDocument();
    expect(row('tech.domains').getByText('Late, not started')).toBeInTheDocument();
    expect(row('tech.readings').getByText('Working')).toBeInTheDocument();
    expect(screen.getByText(/Another portal tells only of a run that failed/)).toBeInTheDocument();
    expect(api.to(`GET ${JOBS}`).map((c) => c.query.get('days'))).toEqual(['7']);
  });

  it('runs one at once after a question, and says when it cannot', async () => {
    const [stalled, , running] = report.jobs;
    const api = mockApi({ [`GET ${JOBS}`]: { ...report, jobs: [stalled, { ...running, about: 'Checks every monitor.' }, job({ id: 'tech:x', job: 'x', about: 'Does x.' })] }, [`POST ${JOBS}`]: { asked: true } });
    renderPage(<ScheduledJobs org="acme" />, root);
    expect(await screen.findByRole('button', { name: 'Run tech.monitors now' })).toBeDisabled();
    expect(screen.getByText('Tech · Checks every monitor.')).toBeInTheDocument();
    for (const answer of ['Cancel', 'Run now']) {
      await userEvent.click(screen.getByRole('button', { name: 'Run x now' }));
      const dialog = await screen.findByRole('dialog');
      expect(within(dialog).getByText(/Does x\./)).toBeInTheDocument();
      await userEvent.click(within(dialog).getByRole('button', { name: answer }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    }
    expect(await screen.findByText('It starts within a minute.')).toBeInTheDocument();
    expect(api.to(`POST ${JOBS}`).map((c) => c.body)).toEqual([{ id: 'tech:x' }]);
    api.set(`POST ${JOBS}`, { status: 409, body: { error: 'It is running now.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Run tech.upkeep now' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Run now' }));
    expect(await screen.findByText('It is running now.')).toBeInTheDocument();
  });

  it('counts the days of failures, and says when all is well', async () => {
    const api = mockApi({ [`GET ${JOBS}`]: report });
    renderPage(<ScheduledJobs org="acme" />, root);
    await screen.findByText('2 jobs need a look.');
    api.set(`GET ${JOBS}`, { days: 30, problems: 1, jobs: [report.jobs[0]] });
    await pick(document.body, 'Failures in', 'Last 30 days');
    expect(await screen.findByText('1 job needs a look.')).toBeInTheDocument();
    api.set(`GET ${JOBS}`, { days: 1, problems: 0, jobs: [] });
    await pick(document.body, 'Failures in', 'Today');
    expect(await screen.findByText('No job has a problem.')).toBeInTheDocument();
    expect(screen.getByText('No job is known yet.')).toBeInTheDocument();
    expect(api.to(`GET ${JOBS}`).map((c) => c.query.get('days'))).toEqual(['7', '30', '1']);
  });
});
