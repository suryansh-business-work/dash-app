import { mockApi, record, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { EnvMatrix, PackageReport, Runtime } from './api.ts';
import { emptyPage, M, options, TECH } from './fixtures.ts';
import { Environments, PackageUpdates, PortalHealth, RuntimeHealth } from './Operations.tsx';

const runtime = (hours: number): Runtime => ({
  hours,
  since: '2026-12-11T10:00:00Z',
  until: '2026-12-12T10:00:00Z',
  totals: { errors: 3, crashes: 1, warnings: 1, events: 5 },
  apps: [{ app: 'shop', errors: 2, crashes: 1, warnings: 1, lastAt: '2026-12-12T09:50:00Z' }],
  routes: [{ page: '/cart', failures: 2, lastAt: '2026-12-12T09:50:00Z', lastMessage: 'Cannot read total' }],
  operations: [],
  trend: { bucket: hours <= 48 ? 'hour' : 'day', points: [{ at: '2026-12-12T09:00:00Z', errors: 3, crashes: 1, warnings: 1 }] },
  deployments: [{ id: 'r1', release: '1.4.0', environment: 'production', date: '2026-12-12' }],
});

describe('Runtime health', () => {
  it('shows totals, apps, failing routes and releases, and changes the window', async () => {
    const api = mockApi({
      [`GET ${TECH}/runtime`]: (call: { query: URLSearchParams }) => runtime(Number(call.query.get('hours'))),
      [`GET ${M}/runtime-errors`]: emptyPage,
    });
    renderPage(<RuntimeHealth title="Runtime health" />, options());
    expect(await screen.findByText('Cannot read total')).toBeInTheDocument();
    expect(screen.getByText(/Released in this window: 1\.4\.0 \(production, 2026-12-12\)/)).toBeInTheDocument();
    expect(screen.getByRole('list', { name: 'Errors per hour' })).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Window'));
    await userEvent.click(await screen.findByRole('option', { name: 'Last 7 days' }));
    expect(await screen.findByRole('list', { name: 'Errors per day' })).toBeInTheDocument();
    expect(api.to(`GET ${TECH}/runtime`).map((c) => c.query.get('hours'))).toContain('168');
  });
});

describe('Runtime health for the platform team', () => {
  it('adds what goes wrong inside the portals themselves', async () => {
    mockApi({ [`GET ${TECH}/runtime`]: runtime(24), [`GET ${M}/runtime-errors`]: emptyPage, [`GET ${TECH}/runtime/own`]: { total: 0, days: [], portals: [], top: [] }, [`GET ${TECH}/runtime/jobs`]: { days: 7, problems: 0, jobs: [] } });
    renderPage(<RuntimeHealth title="Runtime health" />, options(sessionAs('tech', 'member', 'root@dashapp.cloud', true)));
    expect(await screen.findByText('No portal reported an error in these days.')).toBeInTheDocument();
    expect(await screen.findByText('No job is known yet.')).toBeInTheDocument();
  });
});

describe('Package updates', () => {
  const report: PackageReport = {
    counts: { major: 1, internal: 1 },
    projects: [{ project: 'web', total: 2, outdated: 1, major: 1 }],
    drift: [],
    items: [
      { ...record({ package: 'react', project: 'web', range: '^18.2.0', latest: '19.2.0', updateType: 'unknown' }, { id: 'p1' }), grade: 'major', stale: true },
      { ...record({ package: '@acme/ui', project: 'web', range: 'workspace:*', updateType: 'internal' }, { id: 'p2' }), grade: 'internal', stale: false },
    ],
  };

  it('lists what is behind and grades again', async () => {
    const api = mockApi({ [`GET ${TECH}/packages`]: report, [`POST ${TECH}/packages/refresh`]: { checked: 2, changed: 1, unanswered: 0 }, [`GET ${M}/package-updates`]: emptyPage });
    renderPage(<PackageUpdates title="Package updates" />, options());
    const behind = await screen.findByRole('table', { name: 'Behind' });
    expect(within(behind).getByText('react')).toBeInTheDocument();
    expect(within(behind).queryByText('@acme/ui')).not.toBeInTheDocument();
    expect(screen.getByText(/1 package has a stored grade that no longer matches/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Ask the registries' }));
    expect(await screen.findByText('Asked about 2 packages: 1 changed, 0 got no answer.')).toBeInTheDocument();
    expect(api.to(`POST ${TECH}/packages/refresh`)).toHaveLength(1);
  });
});

describe('Environments', () => {
  it('shows each key as set, missing or not used, never a value', async () => {
    const matrix: EnvMatrix = {
      environments: ['development', 'staging', 'production'],
      services: ['api'],
      missing: 1,
      rows: [{ service: 'api', name: 'DATABASE_URL', cells: {
        production: { id: 'k1', present: true, required: true, secret: true, rotatedOn: null },
        staging: { id: 'k2', present: false, required: true, secret: true, rotatedOn: null },
      } }],
    };
    mockApi({ [`GET ${TECH}/environments`]: matrix, [`GET ${M}/env-keys`]: emptyPage });
    renderPage(<Environments title="Environments" />, options());
    const table = await screen.findByRole('table', { name: 'Environment keys' });
    const row = within(table).getByText('DATABASE_URL').closest('tr')!;
    expect(within(row).getByText('Set')).toBeInTheDocument();
    expect(within(row).getByText('Missing')).toBeInTheDocument();
    expect(within(row).getByText('—')).toBeInTheDocument();
    expect(screen.getByText('1 required key has no value set.')).toBeInTheDocument();
  });
});

describe('Operations: every state', () => {
  const fail = { status: 500, body: { error: 'Reports are unavailable' } };

  it('shows each page’s load failure', async () => {
    mockApi({ [`GET ${TECH}/runtime`]: fail, [`GET ${TECH}/packages`]: fail, [`GET ${TECH}/environments`]: fail });
    for (const page of [<RuntimeHealth key="r" title="Runtime health" />, <PackageUpdates key="p" title="Package updates" />, <Environments key="e" title="Environments" />]) {
      const { unmount } = renderPage(page, options());
      expect(await screen.findByText('Reports are unavailable')).toBeInTheDocument();
      unmount();
    }
  });

  it('says when nothing was reported, and names unknown releases and operations', async () => {
    const quiet: Runtime = {
      ...runtime(24),
      totals: { errors: 0, crashes: 0, warnings: 0, events: 0 },
      apps: [],
      routes: [],
      operations: [{ operation: 'PlaceOrder', failures: 4, lastAt: '2026-12-12T09:50:00Z', lastMessage: 'Timed out' }],
      deployments: [{ id: 'r2', release: null, environment: null, date: '2026-12-12' }],
    };
    const failures = mockApi({
      [`GET ${TECH}/runtime`]: quiet,
      [`GET ${M}/runtime-errors`]: emptyPage,
      [`GET ${TECH}/runtime/failures`]: {
        total: 2,
        messages: [{ message: 'Timed out', failures: 2, lastAt: '2026-12-12T09:50:00Z' }],
        latest: [record({ app: 'shop', message: 'Timed out', occurredAt: '2026-12-12T09:50:00Z' }, { id: 'f1' })],
      },
    });
    renderPage(<RuntimeHealth title="Runtime health" />, options());
    expect(await screen.findByText('Nothing reported in this window.')).toBeInTheDocument();
    expect(screen.getByText('No app reported anything.')).toBeInTheDocument();
    expect(screen.getByText(/Released in this window: \? \(\?, 2026-12-12\)/)).toBeInTheDocument();
    const ops = screen.getByRole('table', { name: 'Failing operations' });
    expect(within(ops).getByText('PlaceOrder')).toBeInTheDocument();
    expect(within(ops).getByText('Timed out')).toBeInTheDocument();
    await userEvent.click(within(ops).getByRole('button', { name: 'Details: PlaceOrder' }));
    const drawer = await screen.findByRole('dialog', { name: 'PlaceOrder' });
    expect(await within(drawer).findByText('Failed 2 times in this window.')).toBeInTheDocument();
    expect(within(drawer).getByRole('table', { name: 'Latest reports' })).toHaveTextContent('shopTimed out');
    expect(failures.to(`GET ${TECH}/runtime/failures`)[0]?.query.get('operation')).toBe('PlaceOrder');
    failures.set(`GET ${TECH}/runtime/failures`, { total: 1, messages: [], latest: [] });
    await userEvent.click(within(drawer).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(within(ops).getByRole('button', { name: 'Details: PlaceOrder' }));
    expect(await screen.findByText('Failed once in this window.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(screen.getByText('None.')).toBeInTheDocument();
  });

  it('asks every portal for its health', async () => {
    const well = { url: 'http://crm', ms: 12, error: null, database: 'ok', events: 'ok' };
    const api = mockApi({
      [`GET ${TECH}/portals`]: {
        at: '2026-12-19T10:00:00Z',
        items: [
          { ...well, id: 'crm', name: 'CRM', state: 'ok', cache: { status: 'ok', hits: 3, misses: 1 } },
          { ...well, id: 'hr', name: 'HR', state: 'degraded', mode: 'maintenance', events: 'down', cache: { status: 'off' } },
          { id: 'old', name: 'Old', url: 'http://old', ms: 6000, state: 'down', error: 'No answer within 6 seconds.' },
          { ...well, id: 'cms', name: 'CMS', state: 'ok', mode: 'coming-soon', cache: { status: 'ok', hits: 0, misses: 2 } },
          { ...well, id: 'ai', name: 'AI', state: 'ok', cache: { status: 'ok', hits: 2 } },
        ],
      },
    });
    renderPage(<PortalHealth title="Portal health" />, options());
    expect(await screen.findByText('ok, 75% of 4 answers')).toBeInTheDocument();
    expect(screen.getByText('ok, 0% of 2 answers')).toBeInTheDocument();
    expect(screen.getByText('Closed')).toBeInTheDocument();
    expect(screen.getByText('Coming soon')).toBeInTheDocument();
    expect(screen.getByText('ok, 100% of 2 answers')).toBeInTheDocument();
    expect(screen.getByText('off')).toBeInTheDocument();
    expect(screen.getByText('No answer within 6 seconds.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Ask again' }));
    await waitFor(() => expect(api.to(`GET ${TECH}/portals`)).toHaveLength(2));
  });

  it('says when no package is recorded, and shows a failed grading', async () => {
    mockApi({
      [`GET ${TECH}/packages`]: { counts: {}, projects: [], drift: [], items: [] },
      [`POST ${TECH}/packages/refresh`]: { status: 500, body: { error: 'The registry did not answer.' } },
      [`GET ${M}/package-updates`]: emptyPage,
    });
    renderPage(<PackageUpdates title="Package updates" />, options());
    expect(await screen.findByText('No packages recorded yet.')).toBeInTheDocument();
    expect(screen.getByText('Everything is up to date.')).toBeInTheDocument();
    expect(screen.queryByText(/stored grade/)).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Ask the registries' }));
    expect(await screen.findByText('The registry did not answer.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('The registry did not answer.')).not.toBeInTheDocument();
  });

  it('counts several stale packages and projects with nothing major', async () => {
    const stale = (id: string, grade: string) => ({ ...record({ package: id, project: 'api', range: '^1.0.0', latest: '1.2.0' }, { id }), grade, stale: true });
    mockApi({
      [`GET ${TECH}/packages`]: { counts: { minor: 1, patch: 1 }, projects: [{ project: 'api', total: 2, outdated: 2, major: 0 }], drift: [], items: [stale('zod', 'minor'), stale('vite', 'patch')] },
      [`GET ${M}/package-updates`]: emptyPage,
    });
    renderPage(<PackageUpdates title="Package updates" />, options());
    expect(await screen.findByText(/2 packages have a stored grade/)).toBeInTheDocument();
    const projects = screen.getByRole('table', { name: 'By project' });
    expect(within(projects).getByText('2 behind')).toBeInTheDocument();
    expect(within(projects).queryByText(/major/)).not.toBeInTheDocument();
  });

  it('says when no key is recorded', async () => {
    mockApi({ [`GET ${TECH}/environments`]: { environments: [], services: [], missing: 0, rows: [] }, [`GET ${M}/env-keys`]: emptyPage });
    renderPage(<Environments title="Environments" />, options());
    expect(await screen.findByText('No keys recorded yet.')).toBeInTheDocument();
    expect(screen.queryByText(/no value set/)).not.toBeInTheDocument();
  });

  it('counts several missing keys, names unknown environments and optional keys', async () => {
    const matrix: EnvMatrix = {
      environments: ['qa'],
      services: ['api'],
      missing: 2,
      rows: [{ service: 'api', name: 'SENTRY_DSN', cells: { qa: { id: 'k1', present: false, required: false, secret: false, rotatedOn: null } } }],
    };
    mockApi({ [`GET ${TECH}/environments`]: matrix, [`GET ${M}/env-keys`]: emptyPage });
    renderPage(<Environments title="Environments" />, options());
    expect(await screen.findByText('2 required keys have no value set.')).toBeInTheDocument();
    const table = screen.getByText('SENTRY_DSN').closest('table')!;
    expect(within(table).getByText('qa')).toBeInTheDocument();
    expect(within(table).getByText('Not set')).toBeInTheDocument();
  });
});
