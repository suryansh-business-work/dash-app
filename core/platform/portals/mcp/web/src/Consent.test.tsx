import { mockApi } from '@dashapp/platform-ui/testing';
import { render, screen, waitFor } from '@testing-library/react';
import portal from '../../portal.json';
import { Consent, requestOf } from './Consent.tsx';
import { custom } from './custom.tsx';
import { asking, click } from './test/fixtures.ts';

const ASK = 'GET /api/oauth/request';
const DECIDE = 'POST /api/oauth/decision';
const QUERY = '?response_type=code&client_id=c1&redirect_uri=https%3A%2F%2Fclaude.ai%2Fcb&code_challenge=abc&code_challenge_method=S256&state=s1&resource=https%3A%2F%2Fcrm.example.com%2Fmcp&extra=1';
const REQUEST = { response_type: 'code', client_id: 'c1', redirect_uri: 'https://claude.ai/cb', code_challenge: 'abc', code_challenge_method: 'S256', state: 's1', resource: 'https://crm.example.com/mcp' };

function setup(routes = {}) {
  const api = mockApi({ [ASK]: asking(), [DECIDE]: { redirect: 'https://claude.ai/cb?code=x' }, ...routes });
  const go = vi.fn();
  render(<Consent query={QUERY} go={go} />);
  return { api, go };
}

test('names the app, where it goes, the portal and the person, and allows only reading by default', async () => {
  const { api, go } = setup();
  expect(await screen.findByRole('heading', { name: 'Let “Claude” work in CRM?' })).toBeInTheDocument();
  expect(screen.getByText('claude.ai')).toBeInTheDocument();
  expect(screen.getByText('Asha Rao (asha@acme.com)')).toBeInTheDocument();
  expect(Object.fromEntries(api.to(ASK)[0]!.query)).toMatchObject({ client_id: 'c1', extra: '1' });
  expect(screen.getByRole('radio', { name: 'Acme Corp' })).toBeChecked();
  expect(screen.getByRole('radio', { name: 'Beta Ltd' })).toBeDisabled();
  expect(screen.getByText('Beta Ltd has turned AI apps (MCP) off.')).toBeInTheDocument();
  expect(screen.getByText('Not change anything.')).toBeInTheDocument();
  click('Allow');
  await waitFor(() => expect(go).toHaveBeenCalledWith('https://claude.ai/cb?code=x'));
  expect(api.to(DECIDE)[0]!.body).toEqual({ request: REQUEST, allow: true, org: 'acme', write: false });
});

test('a person with two organizations chooses one, and changing data only counts where it is allowed', async () => {
  const orgs = [{ slug: 'acme', name: 'Acme Corp', role: 'admin', problem: null, readOnly: false }, { slug: 'beta', name: 'Beta Ltd', role: 'owner', problem: null, readOnly: true }];
  const { api, go } = setup({ [ASK]: asking({ orgs, person: { email: 'asha@acme.com', name: '' } }) });
  expect(await screen.findByText('asha@acme.com')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Allow' })).toBeDisabled();
  click('Also let it change data', 'switch');
  expect(screen.getByText(/^Add and change what you may add and change there/)).toBeInTheDocument();
  click('Beta Ltd', 'radio');
  expect(screen.getByText('Beta Ltd lets AI apps only read.')).toBeInTheDocument();
  expect(screen.getByRole('switch', { name: 'Also let it change data' })).not.toBeChecked();
  click('Allow');
  await waitFor(() => expect(go).toHaveBeenCalled());
  expect(api.to(DECIDE)[0]!.body).toMatchObject({ org: 'beta', write: false });
});

test('sends the choice to change data, and stays on the page when the server refuses', async () => {
  const { api, go } = setup({ [DECIDE]: { status: 403, body: { error: 'This organization lets AI apps only read.' } } });
  await screen.findByRole('button', { name: 'Allow' });
  click('Also let it change data', 'switch');
  click('Allow');
  expect(await screen.findByText('This organization lets AI apps only read.')).toBeInTheDocument();
  expect(api.to(DECIDE)[0]!.body).toMatchObject({ org: 'acme', write: true });
  expect(go).not.toHaveBeenCalled();
  api.set(DECIDE, { redirect: 'https://claude.ai/cb?error=access_denied' });
  click('Do not allow');
  await waitFor(() => expect(go).toHaveBeenCalledWith('https://claude.ai/cb?error=access_denied'));
  expect(api.to(DECIDE)[1]!.body).toMatchObject({ allow: false, write: false });
});

test('an app that only reads gets no switch, and a person without an organization can only say no', async () => {
  setup({ [ASK]: asking({ write: false, orgs: [] }) });
  expect(await screen.findByText('You are in no organization with CRM, so there is nothing to connect.')).toBeInTheDocument();
  expect(screen.queryByRole('switch')).toBeNull();
  expect(screen.getByRole('button', { name: 'Allow' })).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Do not allow' })).toBeEnabled();
});

test('a wrong request says why, with a way back when the app is known', async () => {
  const { go } = setup({ [ASK]: { status: 400, body: { error: 'The AI app did not protect this sign-in (PKCE with S256 is needed).', back: 'https://claude.ai/cb?error=invalid_request' } } });
  expect(await screen.findByText(/PKCE with S256 is needed/)).toBeInTheDocument();
  click('Back to the app');
  expect(go).toHaveBeenCalledWith('https://claude.ai/cb?error=invalid_request');
});

test('an unknown app gets no way back', async () => {
  setup({ [ASK]: { status: 400, body: { error: 'This AI app is not known here any more.' } } });
  expect(await screen.findByText('This AI app is not known here any more.')).toBeInTheDocument();
  expect(screen.queryByRole('button')).toBeNull();
});

test('says so when the server cannot be reached', async () => {
  vi.stubGlobal('fetch', () => Promise.reject(new TypeError('Offline')));
  render(<Consent query="" go={vi.fn()} />);
  expect(await screen.findByText('Offline')).toBeInTheDocument();
  expect(screen.queryByRole('button')).toBeNull();
});

test('someone who is not signed in only sees it load while the sign-in opens', async () => {
  const { api } = setup({ [ASK]: { status: 401, body: { error: 'Sign in first.' } } });
  await waitFor(() => expect(api.calls).toHaveLength(1));
  expect(await screen.findByRole('progressbar')).toBeInTheDocument();
  expect(screen.queryByText('Sign in first.')).toBeNull();
});

test('sends back only the known parts of the address, and every section has a page', () => {
  expect(requestOf(QUERY)).toEqual(REQUEST);
  expect(Object.keys(custom).sort()).toEqual(portal.sections.filter((s) => s.kind !== 'module').map((s) => s.id).sort());
});
