import { formatDate, type PortalRecord, type Session } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, brief, bug, choices, comparison, definition, failing, history, M, member, owner, page, PROJECTS, row, runDetail, runRecord, same, STAFF, tests } from './fixtures.ts';
import { Runs } from './Runs.tsx';

const open = (path = '/o/acme/runs', session: Session = member) => renderPage(<Runs title="Test runs" />, { definition, session, path });
const pick = async (label: string, option: string) => {
  fireEvent.mouseDown(await screen.findByRole('combobox', { name: label }));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};
const RUN = `GET ${API}/runs/r1`;

vi.mock('react-chartjs-2', () => import('./test/charts.tsx'));

describe('Test runs', () => {
  it('lists runs, of one project when chosen, and opens one', async () => {
    const api = mockApi({ ...PROJECTS, [`GET ${M('test-runs')}`]: page([runRecord]), [RUN]: runDetail(), [`${RUN}/tests`]: tests([]) });
    open();
    const line = (await screen.findByText('Unit tests on main')).closest('tr')!;
    expect(within(line).getByText('88.9%')).toBeInTheDocument();
    expect(within(line).getByText('3 min 5 s')).toBeInTheDocument();
    expect(within(line).getByText('abcdef1234')).toBeInTheDocument();
    await pick('Project', 'Website');
    await waitFor(() => expect(api.to(`GET ${M('test-runs')}`).at(-1)?.query.get('f.project')).toBe('p2'));
    await userEvent.click(await screen.findByText('Unit tests on main'));
    expect(await screen.findByText('No tests here.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete' })).not.toBeInTheDocument();
  });

  it('draws the trend of one kind and branch', async () => {
    const sent = { id: 'r1', title: 'Load', at: '2026-12-10T10:00:00Z', status: 'passed' };
    const api = mockApi({
      ...PROJECTS, [`GET ${API}/run-choices`]: choices, [`GET ${API}/trend`]: { items: [brief(), brief({ id: 'r2', passRate: null, lineCoverage: null })] },
      [`GET ${API}/figures`]: { items: [{ ...sent, metrics: { p95Ms: 320, errorRate: 0.4 } }, { ...sent, id: 'r2', metrics: { p95Ms: 300 } }] },
    });
    open('/o/acme/runs?selectedtab=trend');
    expect(await screen.findByText('Duration in seconds')).toBeInTheDocument();
    expect(await screen.findByText(`[["${formatDate('2026-12-10')}"],[0.815]]`)).toBeInTheDocument();
    expect(await screen.findByText(`[["${formatDate('2026-12-10')}","${formatDate('2026-12-10')}"],[320,300]]`)).toBeInTheDocument();
    await pick('Kind', 'End to end');
    await pick('Branch', 'All branches');
    await pick('Period', '90 days');
    await waitFor(() => expect(Object.fromEntries(api.to(`GET ${API}/trend`).at(-1)!.query)).toEqual({ project: 'p1', kind: 'e2e', branch: '', days: '90' }));
    await pick('Project', 'Website');
    await waitFor(() => expect(api.to(`GET ${API}/run-choices`).at(-1)?.query.get('project')).toBe('p2'));
  });

  it('says when the trend or its choices cannot be read', async () => {
    const api = mockApi({ ...PROJECTS, [`GET ${API}/run-choices`]: { status: 500, body: { error: 'No choices.' } }, [`GET ${API}/trend`]: { status: 500, body: { error: 'No trend.' } }, [`GET ${API}/figures`]: { items: [] } });
    open('/o/acme/runs?selectedtab=trend');
    expect(await screen.findByText('No choices.')).toBeInTheDocument();
    api.set(`GET ${API}/run-choices`, { mainBranch: 'main', branches: [], kinds: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('No trend.')).toBeInTheDocument();
    expect(await screen.findByText(/sent figures of its own/)).toBeInTheDocument();
  });
});

describe('One run', () => {
  const base = { [RUN]: runDetail(), [`${RUN}/tests`]: tests([failing, row({ flaky: true }), row({ key: 'k4', name: 'known failure', status: 'failed', bug })]) };
  const path = (tab = 'tests') => `/o/acme/runs?run=r1&selectedtab=${tab}`;

  it('shows its tests with messages, filters them and opens a history', async () => {
    const api = mockApi({ ...base, [`GET ${API}/history/k2`]: history });
    open(path());
    const line = await screen.findByRole('listitem', { name: 'empties the cart' });
    expect(within(line).getByText('expected 0, got 1')).toBeInTheDocument();
    await userEvent.click(within(line).getByRole('button', { name: 'Show details' }));
    expect(within(line).getByText('at cart.test.ts:21')).toBeInTheDocument();
    await userEvent.click(within(line).getByRole('button', { name: 'Hide details' }));
    expect(within(line).queryByText('at cart.test.ts:21')).not.toBeInTheDocument();
    expect(screen.getByText('cart · Passed only on a retry')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Tax is wrong' })).toHaveAttribute('href', '/o/acme/bugs?bug=b1');
    expect(screen.getByRole('link', { name: 'Open in CI' })).toHaveAttribute('href', 'https://ci.example.com/77');
    await userEvent.type(screen.getByLabelText('Search'), 'cart');
    await pick('Result', 'Failed');
    await pick('Order', 'Slowest first');
    await waitFor(() => expect(Object.fromEntries(api.to(`${RUN}/tests`).at(-1)!.query)).toEqual({ status: 'failed', q: 'cart', sort: 'slowest', page: '1' }));
    await userEvent.click(screen.getByRole('button', { name: 'empties the cart' }));
    const drawer = await screen.findByRole('dialog');
    expect(await within(drawer).findByText('On a retry')).toBeInTheDocument();
    expect(within(drawer).getByRole('link', { name: 'Older run' })).toHaveAttribute('href', '/o/acme/runs?run=r0');
    await userEvent.click(within(drawer).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('pages through many tests', async () => {
    const api = mockApi({ ...base, [`${RUN}/tests`]: tests([row()], { total: 120 }) });
    open(path());
    await userEvent.click(await screen.findByRole('button', { name: 'Go to page 2' }));
    await waitFor(() => expect(api.to(`${RUN}/tests`).at(-1)?.query.get('page')).toBe('2'));
  });

  it('raises a bug for a failed test', async () => {
    const api = mockApi({ ...base, ...STAFF, [`POST ${API}/runs/r1/bugs`]: { status: 422, body: { error: 'Check the form.', fields: { title: 'Say what is wrong.', severity: 'Choose one.', assignee: 'Not a colleague.' } } } });
    open(path());
    await userEvent.click(within(await screen.findByRole('listitem', { name: 'empties the cart' })).getByRole('button', { name: 'Raise bug' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.clear(within(dialog).getByLabelText('Title'));
    await userEvent.type(within(dialog).getByLabelText('Title'), 'Cart stays full');
    await userEvent.type(within(dialog).getByLabelText('What happens (optional)'), 'One item stays.');
    fireEvent.mouseDown(within(dialog).getByRole('combobox', { name: 'Severity' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Critical' }));
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Assignee (optional)' }));
    await userEvent.click(await screen.findByRole('option', { name: /Ravi/ }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Raise bug' }));
    expect(await within(dialog).findByText('Say what is wrong.')).toBeInTheDocument();
    expect(within(dialog).getByText('Not a colleague.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByLabelText('Clear'));
    api.set(`POST ${API}/runs/r1/bugs`, { bug: record({}), created: true });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Raise bug' }));
    expect(await screen.findByText('Bug raised.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/runs/r1/bugs`)[0]?.body).toEqual({ test: 'k2', title: 'Cart stays full', severity: 'critical', assignee: 'ravi@acme.com', description: 'One item stays.' });
    expect((api.to(`POST ${API}/runs/r1/bugs`)[1]?.body as PortalRecord['values']).assignee).toBe('');
    expect(api.to(`${RUN}/tests`)).toHaveLength(2);
  });

  it('says when the failure already has a bug', async () => {
    mockApi({ ...base, [`POST ${API}/runs/r1/bugs`]: { bug: record({}), created: false } });
    open(path());
    await userEvent.click(within(await screen.findByRole('listitem', { name: 'empties the cart' })).getByRole('button', { name: 'Raise bug' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Raise bug' }));
    expect(await screen.findByText('This failure already has an open bug.')).toBeInTheDocument();
  });

  it('closes the bug form without sending it', async () => {
    const api = mockApi(base);
    open(path());
    await userEvent.click(within(await screen.findByRole('listitem', { name: 'empties the cart' })).getByRole('button', { name: 'Raise bug' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${API}/runs/r1/bugs`)).toHaveLength(0);
  });

  it('compares with the run before or with any other', async () => {
    const api = mockApi({ ...base, [`${RUN}/compare`]: comparison, [`GET ${API}/trend`]: { items: [brief({ id: 'r5', title: 'Release 4', commit: '' }), brief()] } });
    open(path('compare'));
    expect(await screen.findByText('Newly failing (3)')).toBeInTheDocument();
    expect(screen.getByText('2 more')).toBeInTheDocument();
    expect(screen.getByText('1 s to 4 s')).toBeInTheDocument();
    expect(screen.getByText('+2')).toBeInTheDocument();
    expect(screen.getByText('−11.1%')).toBeInTheDocument();
    expect(screen.getByText('No change')).toBeInTheDocument();
    expect(screen.queryByText(/Still failing/)).not.toBeInTheDocument();
    api.set(`${RUN}/compare`, same);
    fireEvent.mouseDown(await screen.findByRole('combobox', { name: 'Compare with' }));
    await waitFor(() => expect(screen.getAllByRole('option')).toHaveLength(2));
    await userEvent.click(screen.getByRole('option', { name: /Release 4/ }));
    expect(await screen.findByText('Every test did the same in both runs.')).toBeInTheDocument();
    expect(api.to(`${RUN}/compare`).at(-1)?.query.get('with')).toBe('r5');
  });

  it('says when there is nothing to compare with, or comparing fails', async () => {
    const api = mockApi({ ...base, [`${RUN}/compare`]: { status: 500, body: { error: 'No comparison.' } } });
    open(path('compare'));
    expect(await screen.findByText('No comparison.')).toBeInTheDocument();
    api.set(`${RUN}/compare`, { head: brief(), base: null });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText(/nothing to compare it with/)).toBeInTheDocument();
  });

  it('shows suites, coverage per file and metrics', async () => {
    mockApi(base);
    open(path('suites'));
    expect(await screen.findByText('No suite')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Coverage' }));
    expect(await screen.findByText('src/cart.ts')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /Metrics/ }));
    expect(await screen.findByText('p95Ms')).toBeInTheDocument();
    expect(screen.getByText('320')).toBeInTheDocument();
  });

  it('draws how a load test went, and lists its addresses', async () => {
    const line = (part: string, more: object = {}) => ({ part, seconds: [0, 30, 125], series: { users: [10, 50, 100], ...more } });
    mockApi({
      ...base, [RUN]: runDetail({
        metrics: null, timelines: [line('first', { p95Ms: [1, 2, 3] }), line('second')], endpoints: [{ name: 'GET /orders', count: 200, errors: 1, p50Ms: 40, p95Ms: 320, p99Ms: null }],
      }),
    });
    open(path('metrics'));
    const first = await screen.findByRole('region', { name: 'During the run: first' });
    expect(await within(first).findByText('[["0 s","30 s","2 min 5 s"],[10,50,100]]')).toBeInTheDocument();
    expect(screen.getByRole('region', { name: 'During the run: second' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /Addresses/ }));
    const table = await screen.findByRole('table', { name: 'Addresses' });
    expect(within(table).getByText('0.5%')).toBeInTheDocument();
  });

  it('shows the steps and the video of a test', async () => {
    const steps = [{ name: 'Open the cart', status: 'passed' }];
    mockApi({ ...base, [`${RUN}/tests`]: tests([row({ steps, links: [{ label: 'Video', url: 'https://ci.example.com/v/1' }] })]) });
    open(path());
    const line = await screen.findByRole('listitem', { name: 'adds the tax' });
    expect(within(line).getByRole('link', { name: 'Video' })).toHaveAttribute('href', 'https://ci.example.com/v/1');
    await userEvent.click(within(line).getByRole('button', { name: 'Show details' }));
    expect(within(line).getByText('Open the cart')).toBeInTheDocument();
  });

  it('says what a bare run lacks', async () => {
    const bare = record({ title: 'Bare run', project: 'p1', kind: 'unit', status: 'no-results', total: 0 }, { id: 'r1' });
    mockApi({ [RUN]: runDetail({ run: bare, projectName: null, metrics: null, files: null, previous: null, suites: [] }) });
    open(path('metrics'));
    expect(await screen.findByText(/No figures were sent/)).toBeInTheDocument();
    expect(screen.getByText('No results')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Open in CI' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Coverage' }));
    expect(await screen.findByText(/no coverage per file/)).toBeInTheDocument();
  });

  it('is deleted by an owner, after asking', async () => {
    const api = mockApi({ ...base, ...PROJECTS, [`GET ${M('test-runs')}`]: page([]), [`DELETE ${API}/runs/r1`]: { status: 500, body: { error: 'Not now.' } } });
    open(path(), owner);
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Delete run' }));
    expect(await screen.findByText('Not now.')).toBeInTheDocument();
    api.set(`DELETE ${API}/runs/r1`, { deleted: true });
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Delete run' }));
    expect(await screen.findByText(/No runs here yet/)).toBeInTheDocument();
  });

  it('says when the run or its tests cannot be read', async () => {
    const api = mockApi({ [RUN]: { status: 404, body: { error: 'This run is gone.' } }, [`${RUN}/tests`]: { status: 500, body: { error: 'No tests now.' } } });
    open(path());
    expect(await screen.findByText('This run is gone.')).toBeInTheDocument();
    api.set(RUN, runDetail());
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('No tests now.')).toBeInTheDocument();
  });
});
