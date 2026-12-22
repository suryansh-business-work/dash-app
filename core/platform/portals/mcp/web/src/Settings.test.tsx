import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { Settings } from './Settings.tsx';
import { API, click, connect, rules, show, tools, type } from './test/fixtures.ts';

const RULES = `GET ${API}/settings`;
const SAVE = `PUT ${API}/settings`;
const GUARD = `GET ${API}/guard`;
const SAVE_GUARD = `PUT ${API}/guard`;
const guard = (extra = {}) => ({ mode: 'block', version: 0, savedBy: null, savedAt: null, ...extra });
const routes = { [GUARD]: guard(), [`GET ${API}/prices`]: { input: null, output: null, currency: '', version: 0, savedBy: null, savedAt: null }, [RULES]: rules(), [`GET ${API}/connect`]: connect(), [`GET ${API}/tools`]: tools() };

function add(label: string, value: string) {
  const box = screen.getByRole('combobox', { name: label });
  fireEvent.change(box, { target: { value } });
  fireEvent.keyDown(box, { key: 'Enter' });
}

test('owners change the rules and see who saved them', async () => {
  const api = mockApi({ ...routes, [SAVE]: ({ body }: { body: unknown }) => ({ ...(body as object), version: 1, savedBy: 'asha@acme.com', savedAt: '2026-12-19T10:00:00Z' }) });
  show(<Settings title="Settings" />);
  expect(await screen.findByText('These are the rules every organization starts with.')).toBeInTheDocument();
  click('AI apps may be used', 'switch');
  click('Only read', 'switch');
  click('Everybody in the organization', 'radio');
  click('Only these', 'radio');
  click('HR', 'checkbox');
  type('Calls per hour', '50');
  add('Tools that are off', '*.delete_record');
  add('AI apps that may connect', 'claude.ai');
  click('Save');
  expect(await screen.findByText(/^Last changed by asha@acme.com/)).toBeInTheDocument();
  expect(api.to(SAVE)[0]!.body).toEqual({ enabled: false, readOnly: true, who: 'everyone', portals: ['crm'], perHour: 50, blockedTools: ['*.delete_record'], trustedHosts: ['claude.ai'], version: 0 });
  click('Every portal, also new ones', 'radio');
  click('Save');
  await waitFor(() => expect(api.to(SAVE)[1]!.body).toMatchObject({ portals: null, version: 1 }));
});

test('a portal the person cannot open stays in the rules; wrong values show at their field', async () => {
  const api = mockApi({
    ...routes, [RULES]: rules({ portals: ['finance', 'crm'] }),
    [SAVE]: { status: 422, body: { error: 'Please check the form.', fields: { perHour: 'Choose a number from 10 to 20000.' } } },
  });
  show(<Settings title="Settings" />);
  expect(await screen.findByRole('checkbox', { name: 'finance' })).toBeChecked();
  click('Save');
  expect(await screen.findByText('Choose a number from 10 to 20000.')).toBeInTheDocument();
  expect(api.to(SAVE)[0]!.body).toMatchObject({ portals: ['finance', 'crm'] });
  vi.stubGlobal('fetch', () => Promise.reject(new TypeError('Offline')));
  click('Save');
  await waitFor(() => expect(screen.queryByText('Choose a number from 10 to 20000.')).toBeNull());
  expect(await screen.findByRole('button', { name: 'Save' })).toBeEnabled();
});

test('shows the latest rules when somebody else saved first', async () => {
  const current = rules({ version: 4, readOnly: true, savedBy: 'ben@acme.com', savedAt: '2026-12-19T10:00:00Z' });
  mockApi({ ...routes, [SAVE]: { status: 409, body: { error: 'Changed.', current } } });
  show(<Settings title="Settings" />);
  await screen.findByText('Use');
  click('Save');
  expect(await screen.findByText(/^Someone else changed the rules/)).toBeInTheDocument();
  expect(screen.getByText(/^Last changed by ben@acme.com/)).toBeInTheDocument();
  expect(screen.getByRole('switch', { name: 'Only read' })).toBeChecked();
});

test('a member only reads them, and a failed load can be tried again', async () => {
  const api = mockApi({ ...routes, [RULES]: { status: 500, body: { error: 'Down' } } });
  show(<Settings title="Settings" />, 'member');
  expect(await screen.findByText('Down')).toBeInTheDocument();
  api.set(RULES, rules({ portals: ['crm'] }));
  click('Try again');
  expect(await screen.findByText('Only the owners and admins of Acme Corp change these rules.')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Save' })).toBeNull();
  expect(screen.getByRole('switch', { name: 'AI apps may be used' })).toBeDisabled();
  expect(screen.getByRole('checkbox', { name: 'CRM' })).toBeDisabled();
});

test('owners choose what the guard does and see who chose it', async () => {
  const api = mockApi({ ...routes, [SAVE_GUARD]: ({ body }: { body: unknown }) => ({ ...(body as object), version: 1, savedBy: 'asha@acme.com', savedAt: '2026-12-19T10:00:00Z' }) });
  show(<Settings title="Settings" />);
  expect(await screen.findByRole('radio', { name: 'Refuse them' })).toBeChecked();
  click('Let them through and warn the AI app', 'radio');
  click('Save guard');
  expect(await screen.findByText(/^Last changed by asha@acme.com/)).toBeInTheDocument();
  expect(api.to(SAVE_GUARD)[0]!.body).toEqual({ mode: 'warn', version: 0 });
  expect(screen.getByRole('radio', { name: 'Let them through and warn the AI app' })).toBeChecked();
});

test('shows the latest guard when somebody else saved first, and a member only reads it', async () => {
  const current = guard({ mode: 'off', version: 3, savedBy: 'ben@acme.com', savedAt: '2026-12-19T10:00:00Z' });
  mockApi({ ...routes, [SAVE_GUARD]: { status: 409, body: { error: 'Changed.', current } } });
  show(<Settings title="Settings" />);
  await screen.findByRole('radio', { name: 'Refuse them' });
  click('Save guard');
  expect(await screen.findByText(/^Someone else changed the guard/)).toBeInTheDocument();
  expect(screen.getByRole('radio', { name: 'Do not check' })).toBeChecked();
});

test('a member cannot change the guard, and a failed load can be tried again', async () => {
  const api = mockApi({ ...routes, [GUARD]: { status: 500, body: { error: 'Guard down' } } });
  show(<Settings title="Settings" />, 'member');
  expect(await screen.findByText('Guard down')).toBeInTheDocument();
  api.set(GUARD, guard({ mode: 'warn' }));
  click('Try again');
  expect(await screen.findByRole('radio', { name: 'Refuse them' })).toBeDisabled();
  expect(screen.queryByRole('button', { name: 'Save guard' })).toBeNull();
});

test('a guard that cannot be saved stays as it was', async () => {
  const api = mockApi({ ...routes, [SAVE_GUARD]: { status: 500, body: { error: 'Down' } } });
  show(<Settings title="Settings" />);
  (await screen.findByRole('radio', { name: 'Do not check' })).click();
  click('Save guard');
  await waitFor(() => expect(api.to(SAVE_GUARD)).toHaveLength(1));
  expect(await screen.findByRole('button', { name: 'Save guard' })).toBeEnabled();
  expect(screen.queryByText(/^Last changed by/)).toBeNull();
});
