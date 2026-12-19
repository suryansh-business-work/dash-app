import { mockApi } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { Job, JobRun, OrgStorage } from './api.ts';
import { API, show, toast } from './fixtures.ts';
import { when } from './format.ts';
import { everyLine, Jobs, runLine } from './Jobs.tsx';

const run = (over: Partial<JobRun> = {}): JobRun => ({ id: 'run1', startedAt: '2026-12-02T10:00:00Z', tookMs: 2000, outcome: 'done', detail: '12 events deleted.', by: '', ...over });
const job = (over: Partial<Job> = {}): Job => ({
  key: 'sweep', title: 'Delete old data', about: 'Deletes what is older than the days to keep.', everySeconds: 21_600, running: false, nextAt: '2026-12-02T16:00:00Z', last: run(), runs: 30, failed: 1, ...over,
});
const MB = 1024 ** 2;
const orgs: OrgStorage[] = [
  { org: 'acme', name: 'Acme', countedAt: '2026-12-02T10:00:00Z', bytes: 90 * MB, limit: { bytes: 100 * MB, percent: 90, step: 80, reason: 'Plan', by: 'op@dashapp.test', at: '2026-12-01T10:00:00Z' } },
  { org: 'beta', name: 'Beta', countedAt: null, bytes: 0, limit: null },
];
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('Jobs', () => {
  it('writes how often a job runs and what a run said', () => {
    expect(everyLine(300)).toMatch(/^Every 5\s?m/);
    expect(runLine(run({ by: 'op@dashapp.test' }))).toBe('12 events deleted. Asked for by op@dashapp.test.');
    expect(runLine(run({ outcome: 'stopped', detail: '' }))).toBe('The server stopped before it ended.');
    expect(runLine(run({ detail: '' }))).toBe('');
  });

  it('lists the jobs, runs one now and shows its runs page by page', async () => {
    const RUN = `POST ${API}/jobs/sweep/run`;
    const RUNS = `GET ${API}/jobs/sweep/runs`;
    const api = mockApi({
      [`GET ${API}/jobs`]: { keptDays: 30, jobs: [job(), job({ key: 'notices', title: 'Send notices', last: null, running: true, runs: 0, failed: 0 })] },
      [RUN]: { asked: true },
      [RUNS]: { title: 'Delete old data', total: 25, pageSize: 20, runs: [run(), run({ id: 'run2', outcome: 'running', tookMs: null, detail: '' })] },
      [`GET ${API}/jobs/notices/runs`]: { title: 'Send notices', total: 0, pageSize: 20, runs: [] },
    });
    show(<Jobs title="Jobs" />);
    expect(await screen.findByText('Runs of the last 30 days are kept.')).toBeInTheDocument();
    for (const text of ['Running now', 'Not yet']) expect(screen.getByText(text)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Run now: Send notices' })).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Run now: Delete old data' }));
    await toast('Delete old data starts in a moment. Refresh to see how it went.');
    expect(api.to(RUN)).toHaveLength(1);
    api.set(RUN, { status: 409, body: { error: 'This job runs already.' } });
    await userEvent.click(await screen.findByRole('button', { name: 'Run now: Delete old data' }));
    await toast('This job runs already.');
    await userEvent.click(await screen.findByRole('button', { name: 'Refresh' }));
    await waitFor(() => expect(api.to(`GET ${API}/jobs`)).toHaveLength(4));

    await userEvent.click(await screen.findByRole('button', { name: 'See runs: Delete old data' }));
    const dialog = within(await screen.findByRole('dialog', { name: 'Runs: Delete old data' }));
    expect(await dialog.findByText(/^took /)).toBeInTheDocument();
    expect(dialog.getByText('Running')).toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Go to page 2' }));
    await waitFor(() => expect(api.to(RUNS).at(-1)!.query.get('page')).toBe('2'));
    await userEvent.click(dialog.getByRole('button', { name: 'Close' }));
    await gone();
    await userEvent.click(screen.getByRole('button', { name: 'See runs: Send notices' }));
    expect(await screen.findByText('It has not run yet.')).toBeInTheDocument();
  });

  it('lists what organizations store and sets a limit', async () => {
    const ALL = `${API}/storage/all`;
    const api = mockApi({ [`GET ${API}/jobs`]: { keptDays: 30, jobs: [] }, [`GET ${ALL}`]: { bytes: 90 * MB, organizations: orgs }, [`PUT ${ALL}`]: { saved: true } });
    show(<Jobs title="Jobs" />);
    await userEvent.click(screen.getByRole('tab', { name: 'Storage' }));
    expect(await screen.findByText('Together they store 90 MB in Analytics.')).toBeInTheDocument();
    const acme = within(screen.getByRole('row', { name: /Acme/ }));
    for (const text of ['90 MB', '100 MB', '90%', when('2026-12-02T10:00:00Z')]) expect(acme.getByText(text)).toBeInTheDocument();
    expect(within(screen.getByRole('row', { name: /Beta/ })).getByText('None')).toBeInTheDocument();
    for (const header of ['Limit', 'Used', 'Counted']) {
      await userEvent.click(screen.getByRole('button', { name: header }));
      expect(screen.getByRole('columnheader', { name: new RegExp(header) })).toHaveAttribute('aria-sort');
    }

    const open = async (name: string) => {
      await userEvent.click(await screen.findByRole('button', { name: `Set limit of ${name}` }));
      const dialog = within(await screen.findByRole('dialog', { name: `Storage limit of ${name}` }));
      const write = async (field: string, text: string) => {
        await userEvent.clear(dialog.getByRole('textbox', { name: field }));
        if (text) await userEvent.type(dialog.getByRole('textbox', { name: field }), text);
      };
      return { dialog, write, press: (label: string) => userEvent.click(dialog.getByRole('button', { name: label })) };
    };
    const beta = await open('Beta');
    await beta.write('Limit in MB', 'lots');
    await beta.press('Save');
    expect(await beta.dialog.findByText('Use a whole number from 1, or nothing for no limit.')).toBeInTheDocument();
    expect(beta.dialog.getByText('Say why')).toBeInTheDocument();
    await beta.write('Limit in MB', '500');
    await beta.write('Why', 'Agreed plan');
    await beta.press('Save');
    await toast('Beta has a limit of 500 MB.');
    await gone();

    const none = await open('Acme');
    expect(none.dialog.getByRole('textbox', { name: 'Limit in MB' })).toHaveValue('100');
    await none.write('Limit in MB', '');
    await none.write('Why', 'New plan');
    await none.press('Save');
    await toast('Acme has no limit.');
    expect(api.to(`PUT ${ALL}`).map((c) => c.body)).toEqual([{ org: 'beta', megabytes: 500, reason: 'Agreed plan' }, { org: 'acme', megabytes: null, reason: 'New plan' }]);
    await gone();
    await (await open('Acme')).press('Cancel');
    await gone();
  });
});
