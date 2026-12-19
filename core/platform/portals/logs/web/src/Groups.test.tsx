import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { ErrorDetail, ErrorGroup, ErrorList } from './api.ts';
import { API, asMember, definition } from './fixtures.ts';
import { ErrorGroups, OwnErrors } from './Groups.tsx';

// jsdom draws no canvas; the chart's data stays readable in its table.
vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null, Doughnut: () => null, PolarArea: () => null }));

const LIST = `GET ${API}/error-groups`;
const ONE = `${API}/error-groups/g1`;
const OPEN = { ...asMember, path: '/o/acme/error-groups?error=g1' };
const group = (more: Partial<ErrorGroup> = {}): ErrorGroup => ({
  id: 'g1', title: 'TypeError: x is undefined', errorName: 'TypeError', message: 'x is undefined', app: 'shop', platform: 'web', page: '/pay', component: 'Pay',
  status: 'open', note: null, count: 1200, people: 34, returns: 0, releases: ['1.0', '1.1'], environments: ['production'], firstSeenAt: '2026-12-01T10:00:00Z',
  lastSeenAt: '2026-12-12T10:00:00Z', statusAt: null, statusBy: null, againAt: null, bugAt: null, bugBy: null, ...more,
});
const list = (items: ErrorGroup[], more: Partial<ErrorList> = {}): ErrorList => ({
  items, total: items.length, page: 1, pageSize: 25, states: { open: 2, resolved: 1, ignored: 0 }, apps: ['shop', 'admin'], ...more,
});
const detail = (more: Partial<ErrorDetail> = {}): ErrorDetail => ({
  ...group(), stack: 'at pay (pay.ts:3)', days: [{ day: '2026-12-11', count: 3 }, { day: '2026-12-12', count: 5 }],
  logs: [{ id: 'log1', at: '2026-12-12T10:00:00Z', page: '/pay', environment: 'production', release: '1.1' }], ...more,
});
const pick = async (label: string, choice: string) => {
  await userEvent.click(screen.getByLabelText(label));
  await userEvent.click(await screen.findByRole('option', { name: choice }));
};

describe('Error groups', () => {
  it('lists open errors first and narrows them', async () => {
    const items = [
      group(), group({ id: 'g2', title: null, errorName: null, returns: 1 }), group({ id: 'g3', title: null, status: 'ignored', returns: 2 }),
      group({ id: 'g4', title: null, errorName: null, message: null }),
    ];
    const api = mockApi({ [LIST]: list(items, { total: 60 }) });
    renderPage(<ErrorGroups title="Error groups" />, asMember);
    const table = await screen.findByRole('table', { name: 'Errors' });
    const row = (name: string) => within(table).getByRole('row', { name });
    expect(row('TypeError: x is undefined')).toHaveTextContent('1,200');
    expect(row('x is undefined')).toHaveTextContent('Came back');
    expect(row('TypeError')).not.toHaveTextContent('Came back');
    expect(row('Error')).toBeInTheDocument();
    const last = () => Object.fromEntries(api.to(LIST).at(-1)!.query);
    expect(last()).toEqual({ status: 'open', q: '', app: '', environment: '', sort: 'last', page: '1' });
    await userEvent.click(screen.getByRole('button', { name: 'Go to page 2' }));
    await waitFor(() => expect(last().page).toBe('2'));
    await pick('State', 'Resolved (1)');
    await pick('App', 'admin');
    await pick('Environment', 'Staging');
    await pick('Order', 'Most people');
    api.set(LIST, list([]));
    await userEvent.type(screen.getByLabelText('Search'), 'cart');
    await waitFor(() => expect(last()).toEqual({ status: 'resolved', q: 'cart', app: 'admin', environment: 'staging', sort: 'people', page: '1' }));
    expect(await screen.findByText('No errors here. Good.')).toBeInTheDocument();
    const calls = api.to(LIST).length;
    await userEvent.click(screen.getByRole('button', { name: 'Refresh' }));
    await waitFor(() => expect(api.to(LIST)).toHaveLength(calls + 1));
  }, 30_000);

  it('says when the errors cannot be read', async () => {
    mockApi({ [LIST]: { status: 500, body: { error: 'Not now' } } });
    renderPage(<ErrorGroups title="Error groups" />, asMember);
    expect(await screen.findByText('Not now')).toBeInTheDocument();
    expect(screen.getByLabelText('State')).toHaveTextContent('Open');
  });

  it('opens one error and resolves it with a note', async () => {
    const api = mockApi({ [LIST]: list([group()]), [`GET ${ONE}`]: detail(), [`PUT ${ONE}`]: { status: 422, body: { error: 'Check the form', fields: { note: 'Too long' } } } });
    renderPage(<ErrorGroups title="Error groups" />, asMember);
    await userEvent.click(await screen.findByRole('row', { name: 'TypeError: x is undefined' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'TypeError: x is undefined' })).toBeInTheDocument();
    expect(screen.getByLabelText('Stack trace')).toHaveTextContent('at pay (pay.ts:3)');
    const logs = screen.getByRole('list', { name: 'Newest logs' });
    expect(logs).toHaveTextContent('/pay · production · 1.1');
    expect(within(logs).getByRole('link')).toHaveAttribute('href', '/o/acme/explorer?log=log1');
    expect(screen.getByText('1.0, 1.1')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Resolve' }));
    const ask = await screen.findByRole('dialog', { name: 'Resolve this error?' });
    await userEvent.type(within(ask).getByLabelText('Note (optional)'), 'Fixed in 1.2');
    await userEvent.click(within(ask).getByRole('button', { name: 'Resolve' }));
    expect(await within(ask).findByText('Too long')).toBeInTheDocument();
    const done = { status: 'resolved' as const, note: 'Fixed in 1.2', statusBy: 'max@acme.com', statusAt: '2026-12-13T10:00:00Z', returns: 1, againAt: '2026-12-12T10:00:00Z' };
    api.set(`PUT ${ONE}`, group(done));
    api.set(`GET ${ONE}`, detail(done));
    await userEvent.click(within(ask).getByRole('button', { name: 'Resolve' }));
    expect((await screen.findByText(/Resolved by max@acme.com/)).closest('[role=alert]')).toHaveTextContent('Fixed in 1.2');
    expect(api.to(`PUT ${ONE}`).at(-1)?.body).toEqual({ status: 'resolved', note: 'Fixed in 1.2' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(screen.getByRole('button', { name: 'Open again' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Ignore' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'All errors' }));
    expect(await screen.findByRole('table', { name: 'Errors' })).toBeInTheDocument();
  }, 30_000);

  it('opens a bug once', async () => {
    const api = mockApi({
      [`GET ${ONE}`]: detail({ stack: null, message: null, logs: [], note: 'Known' }),
      [`POST ${ONE}/bug`]: { status: 422, body: { error: 'Check the form', fields: { title: 'Shorter', description: 'Less' } } },
    });
    renderPage(<ErrorGroups title="Error groups" />, OPEN);
    expect(await screen.findByText('Known')).toBeInTheDocument();
    expect(screen.queryByLabelText('Stack trace')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Open a bug' }));
    const form = await screen.findByRole('dialog', { name: 'Open a bug' });
    const title = within(form).getByLabelText('Title');
    expect(title).toHaveValue('TypeError: x is undefined');
    await userEvent.clear(title);
    await userEvent.type(title, 'Pay breaks');
    await pick('Severity', 'High');
    await userEvent.type(within(form).getByLabelText('What happens (optional)'), 'Nobody can pay');
    await userEvent.click(within(form).getByRole('button', { name: 'Open bug' }));
    expect(await within(form).findByText('Shorter')).toBeInTheDocument();
    api.set(`POST ${ONE}/bug`, group());
    api.set(`GET ${ONE}`, detail({ bugAt: '2026-12-13T10:00:00Z', bugBy: 'max@acme.com' }));
    await userEvent.click(within(form).getByRole('button', { name: 'Open bug' }));
    expect(await screen.findByText(/Opened by max@acme.com/)).toBeInTheDocument();
    expect(api.to(`POST ${ONE}/bug`).at(-1)?.body).toEqual({ title: 'Pay breaks', severity: 'high', description: 'Nobody can pay' });
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Open a bug' })).not.toBeInTheDocument());
  }, 30_000);

  it('says when an error is gone', async () => {
    mockApi({ [`GET ${ONE}`]: { status: 404, body: { error: 'There is no error like that any more.' } } });
    renderPage(<ErrorGroups title="Error groups" />, OPEN);
    expect(await screen.findByText('There is no error like that any more.')).toBeInTheDocument();
  });

  it("shows DashApp's own errors from their own address", async () => {
    const api = mockApi({ [`GET ${API}/own-errors`]: list([group({ app: 'tests' })]) });
    renderPage(<OwnErrors title="DashApp's own errors" />, { definition, session: sessionAs('logs', 'owner', 'root@dashapp.cloud', true) });
    expect(await screen.findByRole('row', { name: 'TypeError: x is undefined' })).toHaveTextContent('tests');
    expect(api.calls).toHaveLength(1);
  });
});
