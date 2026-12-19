import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { Calls } from './Calls.tsx';
import { Overview } from './Overview.tsx';
import { API, call, calls, click, closed, connect, connection, connections, OFF, pick, show, type, usage } from './test/fixtures.ts';

// jsdom has no canvas to draw on.
vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null, Doughnut: () => null, PolarArea: () => null }));

const LIST = `GET ${API}/calls`;
const INFO = `GET ${API}/connect`;
const USAGE = `GET ${API}/usage`;
const last = (api: ReturnType<typeof mockApi>) => Object.fromEntries(api.to(LIST).at(-1)!.query);

test('lists calls with their app and result, filters them and shows one', async () => {
  const items = [
    call({ error: 'No such stage.', ok: false, ms: 2400 }), call({ id: 'e2', client: null, operator: true, tool: 'whoami', kind: null }),
    call({ id: 'e3', client: null, tool: 'list_records', kind: 'read' }),
  ];
  const api = mockApi({ [LIST]: calls(items, { total: 60 }), [INFO]: connect() });
  show(<Calls title="Calls" />);
  const table = within(await screen.findByRole('table', { name: 'Calls' }));
  expect(table.getByText('2.4 s')).toBeInTheDocument();
  expect(table.getByText('DashApp’s own team')).toBeInTheDocument();
  expect(table.getByText('Unknown')).toBeInTheDocument();
  expect(screen.getByText('Calls are kept for 180 days.')).toBeInTheDocument();
  click('Details of move_lead');
  const dialog = within(await screen.findByRole('dialog'));
  for (const text of ['No such stage.', 'The client signed.', 'Failed', 'Changes data']) expect(dialog.getByText(text)).toBeInTheDocument();
  click('Close');
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  click('Details of whoami');
  expect(within(await screen.findByRole('dialog')).queryByText('Reads')).toBeNull();
  fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  click('Go to next page');
  await waitFor(() => expect(last(api)).toEqual({ page: '2', pageSize: '25' }));
  fireEvent.mouseDown(screen.getByRole('combobox', { name: /Rows per page/ }));
  fireEvent.click(await screen.findByRole('option', { name: '50' }));
  await pick('Portal', 'CRM');
  await pick('What it does', 'Reads');
  await pick('Result', 'Failed');
  type('Person’s email', ' Asha@acme.com');
  type('Tool', 'list_records');
  await waitFor(() => expect(last(api)).toEqual({ portal: 'crm', person: 'asha@acme.com', tool: 'list_records', kind: 'read', result: 'failed', page: '1', pageSize: '50' }));
});

test('a member sees only their own calls; nothing yet, nothing found and a failed load say so', async () => {
  const api = mockApi({ [LIST]: calls([call()], { all: false }) });
  const first = show(<Calls title="Calls" />, 'member');
  expect(await screen.findByText('Every time an AI app used a portal as you.')).toBeInTheDocument();
  expect(screen.queryByText('asha@acme.com')).toBeNull();
  expect(screen.queryByLabelText('Person’s email')).toBeNull();
  first.unmount();
  api.set(LIST, calls([]));
  const second = show(<Calls title="Calls" />);
  expect(await screen.findByText('No calls yet.')).toBeInTheDocument();
  await pick('Result', 'Failed');
  expect(await screen.findByText('Nothing matches.')).toBeInTheDocument();
  second.unmount();
  api.set(LIST, { status: 500, body: { error: 'Down' } });
  show(<Calls title="Calls" />);
  expect(await screen.findByText('Down')).toBeInTheDocument();
});

test('the overview counts calls, failures, people and tools over the chosen days', async () => {
  const api = mockApi({ [USAGE]: usage(), [INFO]: connect(), [`GET ${API}/connections`]: connections([connection()], { total: 7 }) });
  show(<Overview title="Overview" />);
  expect(await screen.findByText('10% of the calls')).toBeInTheDocument();
  expect(await screen.findByText('move_lead (CRM)')).toBeInTheDocument();
  expect(await screen.findByText('7')).toBeInTheDocument();
  expect(screen.getByRole('table', { name: 'People' })).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'See every call' })).toHaveAttribute('href', '/o/acme/calls');
  expect(screen.queryByText('Cost of the AI tokens')).toBeNull();
  api.set(USAGE, usage({ total: { calls: 40, failed: 4, ms: 1500, people: 2, measured: 30, read: 1200, written: 300, cost: 0.004 }, currency: 'USD' }));
  click('7 days');
  expect(await screen.findByText('Under $0.01')).toBeInTheDocument();
  expect(screen.getByText('An estimate: about 1,200 tokens read and 300 written')).toBeInTheDocument();
  api.set(USAGE, usage({ total: { calls: 40, failed: 4, ms: 1500, people: 2, measured: 30, read: 1200, written: 300, cost: 4.5 }, currency: 'USD' }));
  click('90 days');
  expect(await screen.findByText('$4.50')).toBeInTheDocument();
  click('7 days');
  await waitFor(() => expect(api.to(USAGE).at(-1)!.query.get('days')).toBe('7'));
  click('7 days');
  expect(screen.getByRole('button', { name: '7 days' })).toHaveAttribute('aria-pressed', 'true');
});

test('the overview of a member, of an organization with MCP off, and a failed load', async () => {
  const api = mockApi({ [USAGE]: usage({ total: { calls: 0, failed: 0, ms: 0, people: 0, measured: 0, read: 0, written: 0, cost: 0 }, all: false }), [INFO]: closed() });
  const first = show(<Overview title="Overview" />, 'member');
  expect(await screen.findByText(/No AI app has used a portal in this time/)).toBeInTheDocument();
  expect(screen.getByText('How your AI apps use the portals.')).toBeInTheDocument();
  expect(await screen.findByText(OFF)).toBeInTheDocument();
  expect(screen.getByText('—')).toBeInTheDocument();
  first.unmount();
  api.set(USAGE, usage({ all: false }));
  const second = show(<Overview title="Overview" />, 'member');
  expect(await screen.findByRole('table', { name: 'Most used tools' })).toBeInTheDocument();
  expect(screen.queryByRole('table', { name: 'People' })).toBeNull();
  second.unmount();
  api.set(USAGE, { status: 500, body: { error: 'Down' } });
  show(<Overview title="Overview" />);
  expect(await screen.findByText('Down')).toBeInTheDocument();
});
