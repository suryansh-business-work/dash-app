import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { Shared } from './Shared.tsx';
import { API, click, clipboard, closed, connect, pick, share, shares, show, tool, tools, type } from './test/fixtures.ts';

const LIST = `GET ${API}/shares`;
const INFO = `GET ${API}/connect`;
const TOOLS = `GET ${API}/tools`;
const MAKE = `POST ${API}/shares`;
const last = (api: ReturnType<typeof mockApi>) => Object.fromEntries(api.to(LIST).at(-1)!.query);

test('owners see every shared connector, narrow them down and look at one', async () => {
  const items = [
    share({ lastUsedAt: '2026-12-10T10:00:00Z', access: 'write', tools: ['list_records', 'create_record'] }),
    share({ id: 's2', name: 'Old one', status: 'revoked', portal: 'gone', allowedAt: null, expiresAt: null, endedBy: 'asha@acme.com', endedWhy: 'Stopped here.' }),
  ];
  const api = mockApi({ [LIST]: shares(items, { total: 60 }), [INFO]: connect(), [TOOLS]: tools() });
  show(<Shared title="Shared connectors" />);
  expect(await screen.findByText('Orders for Acme')).toBeInTheDocument();
  expect(screen.getAllByText('asha@acme.com')).toHaveLength(2);
  expect(screen.getByText('When it is allowed')).toBeInTheDocument();
  expect(last(api)).toEqual({ page: '1', pageSize: '25' });
  expect(screen.queryByRole('button', { name: 'Stop Old one' })).toBeNull();
  click('Go to next page');
  await waitFor(() => expect(last(api)).toMatchObject({ page: '2' }));
  type('Search', ' ord ');
  click('Only mine', 'switch');
  await pick('Status', 'Working');
  await waitFor(() => expect(last(api)).toEqual({ q: 'ord', 'f.status': 'active', mine: '1', page: '1', pageSize: '25' }));
  click('Details of Old one');
  const dialog = within(await screen.findByRole('dialog'));
  for (const text of ['Not yet', 'Stopped here.', 'Stopped by', 'gone', '30 days']) expect(dialog.getByText(text)).toBeInTheDocument();
  expect(dialog.queryByRole('button', { name: 'Stop' })).toBeNull();
  fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  click('Details of Orders for Acme');
  expect(within(await screen.findByRole('dialog')).getByText('list_records, create_record')).toBeInTheDocument();
});

test('stops a connector after a yes, and says when that fails', async () => {
  const api = mockApi({ [LIST]: shares([share()]), [INFO]: connect(), [TOOLS]: tools(), [`POST ${API}/shares/s1/revoke`]: share({ status: 'revoked' }) });
  show(<Shared title="Shared connectors" />);
  await screen.findByText('Orders for Acme');
  click('Stop Orders for Acme');
  expect(await screen.findByText('Stop “Orders for Acme”?')).toBeInTheDocument();
  click('Cancel');
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  expect(api.calls.filter((c) => c.method === 'POST')).toEqual([]);
  api.set(`POST ${API}/shares/s1/revoke`, { status: 404, body: { error: 'No such connector.' } });
  click('Details of Orders for Acme');
  click('Stop');
  fireEvent.click(await screen.findByRole('button', { name: 'Stop it' }));
  expect(await screen.findByText('No such connector.')).toBeInTheDocument();
  fireEvent.click(await screen.findByRole('button', { name: 'Close' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  api.set(`POST ${API}/shares/s1/revoke`, share({ status: 'revoked' }));
  api.set(LIST, shares([]));
  click('Stop Orders for Acme');
  fireEvent.click(await screen.findByRole('button', { name: 'Stop it' }));
  expect(await screen.findByText('“Orders for Acme” was stopped.')).toBeInTheDocument();
  expect(await screen.findByText('Nothing is shared yet.')).toBeInTheDocument();
});

test('a member sees their own, and reads why a load failed or nothing matches', async () => {
  const api = mockApi({ [LIST]: shares([share({ status: 'waiting', expiresAt: null })], { all: false }), [INFO]: connect(), [TOOLS]: { status: 500 } });
  const page = show(<Shared title="Shared connectors" />, 'member');
  expect(await screen.findByText('Waiting for an answer', { selector: 'span' })).toBeInTheDocument();
  expect(screen.queryByRole('switch', { name: 'Only mine' })).toBeNull();
  page.unmount();
  api.set(LIST, { status: 500, body: { error: 'Down' } });
  show(<Shared title="Shared connectors" />);
  expect(await screen.findByText('Down')).toBeInTheDocument();
  api.set(LIST, shares([]));
  click('Try again');
  expect(await screen.findByText('Nothing is shared yet.')).toBeInTheDocument();
  await pick('Status', 'Over');
  expect(await screen.findByText('Nothing matches.')).toBeInTheDocument();
});

test('makes a connector link, shows it once and forgets it', async () => {
  const copied = clipboard();
  const api = mockApi({
    [LIST]: shares([]), [INFO]: connect(), [TOOLS]: tools(),
    [MAKE]: { status: 422, body: { error: 'Please check the form.', fields: { days: 'Choose how long it works.', tools: 'Not this one.' } } },
  });
  show(<Shared title="Shared connectors" />);
  expect(await screen.findByText('Nothing is shared yet.')).toBeInTheDocument();
  await waitFor(() => expect(screen.getByRole('button', { name: 'Share a connector' })).toBeEnabled());
  click('Share a connector');
  click('Make link');
  expect(await screen.findAllByText('Say what it is for.')).not.toHaveLength(0);
  expect(screen.getByText('Say who it is for.')).toBeInTheDocument();
  expect(screen.getByText('Choose at least one tool.')).toBeInTheDocument();
  expect(api.to(MAKE)).toEqual([]);
  type(/^Name/, 'Orders for Acme');
  type(/^Shared with/, 'Mia at Acme');
  // The portal is chosen already (only CRM may be used); asks never offer a tool that asks first.
  expect(screen.queryByRole('checkbox', { name: 'delete_record' })).toBeNull();
  click('list_records', 'checkbox');
  click('list_records', 'checkbox');
  click('list_records', 'checkbox');
  click('move_lead', 'checkbox');
  await pick('Works for', '7 days');
  click('Make link');
  expect(await screen.findByText('Not this one.')).toBeInTheDocument();
  expect(api.to(MAKE)[0]!.body).toEqual({ name: 'Orders for Acme', partner: 'Mia at Acme', portal: 'crm', tools: ['list_records', 'move_lead'], days: 7 });
  api.set(MAKE, { status: 201, body: { share: share(), link: 'https://mcp.example.com/share/abc' } });
  api.set(LIST, shares([share()]));
  click('Make link');
  expect(await screen.findByText('Copy it now. It is shown only this once.')).toBeInTheDocument();
  click('Copy Link');
  await waitFor(() => expect(copied).toHaveBeenCalledWith('https://mcp.example.com/share/abc'));
  click('I have copied it');
  await waitFor(() => expect(screen.queryByText(/share\/abc/)).toBeNull());
  expect(await screen.findByText('Mia at Acme')).toBeInTheDocument();
});

test('with two portals the tools wait for a choice, and changing the portal clears the tools', async () => {
  const open = connect({ portals: connect().portals.map((p) => ({ ...p, problem: null })) });
  const list = tools();
  list.portals.push({ id: 'hr', name: 'HR', at: null, tools: [tool({ name: 'list_people', kind: 'read', managers: false })] });
  mockApi({ [LIST]: shares([]), [INFO]: open, [TOOLS]: list });
  show(<Shared title="Shared connectors" />);
  await waitFor(() => expect(screen.getByRole('button', { name: 'Share a connector' })).toBeEnabled());
  click('Share a connector');
  expect(screen.getByText('Choose a portal to see its tools.')).toBeInTheDocument();
  await pick('Portal', 'CRM');
  click('move_lead', 'checkbox');
  expect(screen.getByRole('checkbox', { name: 'move_lead' })).toBeChecked();
  await pick('Portal', 'HR');
  expect(screen.queryByRole('checkbox', { name: 'move_lead' })).toBeNull();
  expect(screen.getByRole('checkbox', { name: 'list_people' })).not.toBeChecked();
});

test('nothing can be shared where AI apps are off', async () => {
  mockApi({ [LIST]: shares([]), [INFO]: closed(), [TOOLS]: tools() });
  show(<Shared title="Shared connectors" />);
  expect(await screen.findByText('Acme Corp has turned AI apps (MCP) off.')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Share a connector' })).toBeDisabled();
});

test('a portal the tool list does not know still offers the tools every portal has', async () => {
  const open = connect({ portals: connect().portals.map((p) => ({ ...p, problem: null })) });
  mockApi({ [LIST]: shares([]), [INFO]: open, [TOOLS]: tools() });
  show(<Shared title="Shared connectors" />);
  await waitFor(() => expect(screen.getByRole('button', { name: 'Share a connector' })).toBeEnabled());
  click('Share a connector');
  await pick('Portal', 'HR');
  expect(screen.getByRole('checkbox', { name: 'list_records' })).not.toBeChecked();
  expect(screen.queryByRole('checkbox', { name: 'delete_record' })).toBeNull();
});

test('when the tools cannot be read, a chosen portal offers none', async () => {
  const open = connect({ portals: connect().portals.map((p) => ({ ...p, problem: null })) });
  mockApi({ [LIST]: shares([]), [INFO]: open, [TOOLS]: { status: 500, body: { error: 'Not now' } } });
  show(<Shared title="Shared connectors" />);
  await waitFor(() => expect(screen.getByRole('button', { name: 'Share a connector' })).toBeEnabled());
  click('Share a connector');
  await pick('Portal', 'CRM');
  expect(screen.queryByRole('checkbox')).toBeNull();
  click('Cancel');
  fireEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
});
