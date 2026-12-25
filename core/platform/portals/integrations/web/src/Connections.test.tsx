import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { creditText, primaryAction, receives } from './ConnectionRow.tsx';
import { AccessPage } from './AccessPage.tsx';
import { CallingPage } from './CallingPage.tsx';
import { Connections } from './Connections.tsx';
import { DnsPage } from './DnsPage.tsx';
import { custom } from './custom.tsx';
import { Guide } from './Guide.tsx';
import { ModelsPage } from './ModelsPage.tsx';
import { PortalsPage } from './PortalsPage.tsx';
import { ShipmentsPage } from './ShipmentsPage.tsx';
import type { AttentionItem, Connection, Provider, Registry } from './types.ts';

const REGISTRY = 'GET /api/integrations/providers';
const LIST = 'GET /api/o/acme/connections';
const MAPS = 'GET /api/o/acme/maps';
const ATTENTION = 'GET /api/o/acme/attention';
const one = (id: string, tail = '') => `/api/o/acme/connections/${id}${tail}`;

const provider = (p: Partial<Provider> & Pick<Provider, 'id' | 'name' | 'category'>): Provider => ({
  color: '#123456',
  icon: null,
  auth: 'key',
  summary: `${p.name} summary.`,
  docs: `https://docs.example.com/${p.id}`,
  fields: [],
  ...p,
});

const bunny = provider({ id: 'bunny-storage', name: 'Bunny Storage', category: 'storage', icon: 'bunnydotnet' });
const resend = provider({ id: 'resend', name: 'Resend', category: 'email', icon: 'resend' });
const gmail = provider({ id: 'gmail', name: 'Gmail', category: 'email', icon: 'gmail', auth: 'oauth' });
const msg91 = provider({ id: 'msg91', name: 'MSG91', category: 'sms', monogram: 'MSG' });
const webhook = provider({ id: 'webhook', name: 'Plain / webhook', category: 'chat', auth: 'none' });
const mapbox = provider({ id: 'mapbox', name: 'Mapbox', category: 'maps', icon: 'not-bundled' });
const github = provider({ id: 'github', name: 'GitHub', category: 'code', slot: 'code', icon: 'github' });
const anthropic = provider({ id: 'anthropic', name: 'Anthropic', category: 'ai', icon: 'claude' });

const registry: Registry = {
  redirectPath: '/oauth',
  redirectUri: 'https://integrations.dashapp.cloud/oauth',
  groups: [
    { id: 'storage', name: 'Storage', summary: 'Where files are kept.', slots: ['storage'] },
    { id: 'communications', name: 'Communications', summary: 'Email, SMS and team chat.', slots: ['email', 'sms', 'chat'] },
    { id: 'maps', name: 'Maps', summary: 'Maps and places.', slots: ['maps'] },
    { id: 'code', name: 'Code', summary: 'Repositories.', slots: ['code'] },
    { id: 'ai', name: 'AI', summary: 'Language models.', slots: ['ai'] },
  ],
  slots: [
    { id: 'storage', name: 'File storage', summary: 'Files.' },
    { id: 'email', name: 'Email', summary: 'Email.' },
    { id: 'sms', name: 'SMS', summary: 'Texts.' },
    { id: 'chat', name: 'Team chat', summary: 'Chat.' },
    { id: 'maps', name: 'Map tiles', summary: 'Tiles.' },
    { id: 'code', name: 'Code hosting', summary: 'Code.' },
    { id: 'ai', name: 'Models', summary: 'Models.' },
  ],
  providers: [bunny, resend, gmail, msg91, webhook, mapbox, github, anthropic],
};

const conn = (c: Partial<Connection> & Pick<Connection, 'id' | 'provider' | 'slot' | 'name'>): Connection => ({
  config: {},
  secretKeys: [],
  portals: [],
  isDefault: false,
  active: true,
  inUse: false,
  status: 'connected',
  statusMessage: null,
  account: null,
  tokenExpiresAt: null,
  lastTest: null,
  createdAt: null,
  version: 1,
  readable: true,
  ...c,
});

const files = conn({ id: 'c0', provider: 'bunny-storage', slot: 'storage', name: 'Bunny files', isDefault: true, inUse: true });
const ops = conn({ id: 'c1', provider: 'resend', slot: 'email', name: 'Ops mail', isDefault: true, inUse: true, account: { email: 'ops@acme.com' }, portals: ['crm'] });
const signIn = conn({ id: 'c2', provider: 'gmail', slot: 'email', name: 'Sales Gmail', status: 'needs-authorization', statusMessage: 'Sign in again', portals: ['crm', 'hr'] });
const maps = conn({ id: 'c3', provider: 'mapbox', slot: 'maps', name: 'Company map', isDefault: true, inUse: true, lastTest: { ok: true, message: 'Token works', at: 1 } });
const gone = conn({ id: 'c4', provider: 'retired', slot: 'email', name: 'Old provider' });
const support = conn({ id: 'c5', provider: 'gmail', slot: 'email', name: 'Support Gmail', account: { page_name: '', username: 'support' } });
const otp = conn({ id: 'c6', provider: 'msg91', slot: 'sms', name: 'OTP line', isDefault: true, status: 'paused' as Connection['status'], lastTest: { ok: false, message: 'Bad key', at: 1 } });
const hook = conn({ id: 'c7', provider: 'webhook', slot: 'chat', name: 'Alerts hook' });
const claude = conn({ id: 'c8', provider: 'anthropic', slot: 'ai', name: 'Claude', isDefault: true, active: false });

const all = [files, ops, signIn, maps, gone, support, otp, hook, claude];

function routes(extra: Record<string, unknown> = {}) {
  return mockApi({ [REGISTRY]: registry, [LIST]: { connections: all, canManage: true }, [MAPS]: { map: null }, [ATTENTION]: { items: [] }, ...extra });
}

const row = (name: string) => screen.getByText(name).closest<HTMLElement>('.MuiStack-root')!.parentElement!.parentElement!;
const groupTab = (name: RegExp) => screen.getByRole('tab', { name });

async function openGroup(name: RegExp, sub?: RegExp) {
  await userEvent.click(await screen.findByRole('tab', { name }));
  if (sub) await userEvent.click(screen.getByRole('tab', { name: sub }));
}

afterEach(() => {
  window.history.replaceState(null, '', '/');
});

describe('Connections: groups and slots', () => {
  it('opens on what is in use in every slot', async () => {
    routes();
    renderPage(<Connections title="Connections" />);
    expect(screen.getByRole('progressbar')).toBeInTheDocument();
    expect(await screen.findByRole('heading', { name: 'Connections' })).toBeInTheDocument();

    // Vertical group tabs count the slots in use.
    expect(screen.getByRole('tablist', { name: 'Integration groups' })).toHaveAttribute('aria-orientation', 'vertical');
    expect(groupTab(/^In use\s*3 of 7 in use$/)).toHaveAttribute('aria-selected', 'true');
    expect(groupTab(/^Storage\s*1 of 1 in use$/)).toBeInTheDocument();
    expect(groupTab(/^Communications\s*1 of 3 in use$/)).toBeInTheDocument();
    expect(groupTab(/^AI\s*0 of 1 in use$/)).toBeInTheDocument();

    // One line per slot: what it uses, or why nothing.
    expect(screen.getByText('3 of 7 set up. Portals use these unless a connection is kept for them; pick a line to change it.')).toBeInTheDocument();
    expect(screen.getByText('Bunny files · Bunny Storage')).toBeInTheDocument();
    expect(screen.getByText('Ops mail · Resend')).toBeInTheDocument();
    expect(screen.getByText('Company map · Mapbox')).toBeInTheDocument();
    expect(screen.getByText('OTP line is the default but is not working.')).toBeInTheDocument();
    expect(screen.getByText('No default: switch one on or make one the default.')).toBeInTheDocument();
    expect(screen.getByText('Nothing connected yet.')).toBeInTheDocument();
    expect(screen.getByText('Claude is the default but is switched off.')).toBeInTheDocument();
    // A connection to a provider the registry no longer lists is not shown.
    expect(screen.queryByText(/Old provider/)).not.toBeInTheDocument();

    // A line opens its group, on its slot.
    await userEvent.click(screen.getByText('OTP line is the default but is not working.'));
    expect(groupTab(/^Communications/)).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('tab', { name: 'SMS' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('region', { name: 'SMS' })).toBeInTheDocument();
    expect(screen.getByText('OTP line')).toBeInTheDocument();
  });

  it('keeps the open group and slot in the URL, and opens on them after a reload', async () => {
    routes();
    window.history.replaceState({ usr: null, key: 'k1', idx: 0 }, '', '/o/acme/connections?keep=1');
    const { unmount } = renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/, /^Team chat$/);
    expect(window.location.search).toBe('?keep=1&group=communications&slot=chat');
    // The router's history state survives.
    expect(window.history.state).toEqual({ usr: null, key: 'k1', idx: 0 });
    await openGroup(/^In use/);
    expect(window.location.search).toBe('?keep=1');
    unmount();

    window.history.replaceState(null, '', '/o/acme/connections?group=communications&slot=sms');
    renderPage(<Connections title="Connections" />);
    expect(await screen.findByRole('tab', { name: 'SMS' })).toHaveAttribute('aria-selected', 'true');
    expect(groupTab(/^Communications/)).toHaveAttribute('aria-selected', 'true');
  });

  it('falls back to the overview and first slot for ids it does not know', async () => {
    routes();
    window.history.replaceState(null, '', '/o/acme/connections?group=nope');
    const { unmount } = renderPage(<Connections title="Connections" />);
    expect(await screen.findByRole('tab', { name: /^In use\s*\d/ })).toHaveAttribute('aria-selected', 'true');
    unmount();
    window.history.replaceState(null, '', '/o/acme/connections?group=communications&slot=nope');
    renderPage(<Connections title="Connections" />);
    expect(await screen.findByRole('tab', { name: 'Email, in use' })).toHaveAttribute('aria-selected', 'true');
  });

  it('shows the slots of a group as tabs, and one slot without them', async () => {
    routes();
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/);
    expect(screen.getByRole('heading', { name: 'Communications' })).toBeInTheDocument();
    expect(screen.getByText('Email, SMS and team chat.')).toBeInTheDocument();
    expect(screen.getByRole('tablist', { name: 'Communications kinds' })).toBeInTheDocument();
    // The first slot opens; the one in use is marked.
    expect(screen.getByRole('tab', { name: 'Email, in use' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('tab', { name: 'Team chat' })).toBeInTheDocument();
    expect(screen.getByText('Portals use Ops mail.')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('tab', { name: 'Team chat' }));
    expect(screen.getByText('Alerts hook')).toBeInTheDocument();
    expect(screen.queryByText('Ops mail')).not.toBeInTheDocument();

    // Another group starts on its first slot again; a group of one slot has no slot tabs.
    await openGroup(/^Code/);
    expect(screen.queryByRole('tablist', { name: /kinds/ })).not.toBeInTheDocument();
    expect(screen.getByRole('region', { name: 'Code hosting' })).toBeInTheDocument();
    expect(screen.getByText('Nothing connected yet.')).toBeInTheDocument();
    await openGroup(/^Communications/);
    expect(screen.getByRole('tab', { name: 'Email, in use' })).toHaveAttribute('aria-selected', 'true');
  });

  it('describes each connection and offers what it can do', async () => {
    routes();
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/);

    // Account, portals and the problem of a connection that is not connected.
    expect(screen.getByText('Resend · ops@acme.com · 1 portal')).toBeInTheDocument();
    expect(screen.getByText('Gmail · 2 portals · Sign in again')).toBeInTheDocument();
    expect(screen.getByText('Gmail · support · every portal')).toBeInTheDocument();
    expect(within(row('Ops mail')).getByText('In use')).toBeInTheDocument();
    expect(within(row('Sales Gmail')).getByText('Needs authorization')).toBeInTheDocument();
    // Sign-in providers not yet signed in authorize; the others test.
    expect(within(row('Sales Gmail')).getByRole('button', { name: 'Authorize' })).toBeInTheDocument();
    expect(within(row('Sales Gmail')).queryByRole('button', { name: 'Send test' })).not.toBeInTheDocument();
    expect(within(row('Ops mail')).getByRole('button', { name: 'Test' })).toBeInTheDocument();
    expect(within(row('Ops mail')).getByRole('button', { name: 'Send test' })).toBeInTheDocument();
    // Only connections that are not the default can be made it.
    expect(within(row('Ops mail')).queryByRole('button', { name: 'Make default' })).not.toBeInTheDocument();
    expect(within(row('Support Gmail')).getByRole('button', { name: 'Make default' })).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'Ops mail switched on' })).toBeChecked();

    // Provider cards: connections, auth kind, docs.
    expect(screen.getByText('2 connected')).toBeInTheDocument();
    expect(screen.getByText('1 connected')).toBeInTheDocument();
    expect(screen.getByText(/^Sign in ·/)).toBeInTheDocument();
    expect(screen.getByText(/^API key ·/)).toBeInTheDocument();
    expect(screen.getAllByRole('link', { name: 'Docs' })[0]).toHaveAttribute('href', 'https://docs.example.com/resend');

    // A default that does not work, or is off, says so.
    await userEvent.click(screen.getByRole('tab', { name: 'SMS' }));
    expect(screen.getByText('MSG91 · every portal · Bad key')).toBeInTheDocument();
    expect(within(row('OTP line')).getByText('Error')).toBeInTheDocument();
    await userEvent.hover(within(row('OTP line')).getByText('Default'));
    expect(await screen.findByRole('tooltip')).toHaveTextContent('Default, but not working: test it or fix its keys.');
    // Monograms: the provider's own, or its initials.
    expect(screen.getAllByText('MSG')).toHaveLength(2);
    await userEvent.click(screen.getByRole('tab', { name: 'Team chat' }));
    expect(screen.getAllByText('PW')).toHaveLength(2);
    expect(screen.getByText(/^No key ·/)).toBeInTheDocument();

    await openGroup(/^AI/);
    expect(within(row('Claude')).getByText('Off')).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'Claude switched on' })).not.toBeChecked();
    await userEvent.hover(within(row('Claude')).getByText('Default'));
    expect(await screen.findByRole('tooltip')).toHaveTextContent('Default, but switched off: nothing in this slot sends.');
    expect(within(row('Claude')).getByRole('button', { name: 'Try a prompt' })).toBeInTheDocument();

    // Maps only test; a brand icon this page does not bundle falls back to the initials.
    await openGroup(/^Maps/);
    expect(screen.getByText('Mapbox · every portal')).toHaveAttribute('title', 'Token works');
    expect(within(row('Company map')).queryByRole('button', { name: /Send test|Upload|Try a prompt/ })).not.toBeInTheDocument();
    expect(screen.getAllByText('M')).toHaveLength(2);
  });

  it('shows a member the connections without any way to change them', async () => {
    routes({ [LIST]: { connections: [ops], canManage: false } });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/);
    expect(screen.getByText('Ops mail')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Connect/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('switch')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'More for Ops mail' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Upload' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Download all' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Request an integration' })).toBeInTheDocument();
  });

  it('shows why the providers could not load', async () => {
    mockApi({ [REGISTRY]: { status: 500, body: { error: 'Registry down' } }, [LIST]: { connections: [], canManage: true } });
    renderPage(<Connections title="Connections" />);
    expect(await screen.findByText('Registry down')).toBeInTheDocument();
  });

  it('shows why the connections could not load', async () => {
    mockApi({ [REGISTRY]: registry, [LIST]: { status: 403, body: { error: 'Not in this organization' } } });
    renderPage(<Connections title="Connections" />);
    expect(await screen.findByText('Not in this organization')).toBeInTheDocument();
  });
});

describe('Connections: search', () => {
  it('finds providers, slots and connections across every group', async () => {
    routes();
    renderPage(<Connections title="Connections" />);
    const search = await screen.findByRole('textbox', { name: 'Search providers and connections' });

    // By provider name: only the matching card, in its slot.
    await userEvent.type(search, 'gmail');
    expect(screen.getByRole('tablist', { name: 'Integration groups' }).querySelector('[aria-selected="true"]')).toBeNull();
    expect(screen.getByRole('region', { name: 'Email' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Connect Gmail' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Connect Resend' })).not.toBeInTheDocument();

    // By connection name: its slot, with no cards.
    await userEvent.clear(search);
    await userEvent.type(search, 'alerts');
    expect(screen.getByRole('region', { name: 'Team chat' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Connect/ })).not.toBeInTheDocument();

    // By slot name: every provider of the slot.
    await userEvent.clear(search);
    await userEvent.type(search, 'map tiles');
    expect(screen.getByRole('button', { name: 'Connect Mapbox' })).toBeInTheDocument();

    await userEvent.clear(search);
    await userEvent.type(search, 'zoho');
    expect(screen.getByText('Nothing matches “zoho”. Request it with the button above.')).toBeInTheDocument();

    // Picking a group ends the search.
    await openGroup(/^Storage/);
    expect(search).toHaveValue('');
    expect(screen.getByRole('region', { name: 'File storage' })).toBeInTheDocument();
  });
});

describe('Connections: actions', () => {
  it('tests a connection and shows the result, then closes the notice', async () => {
    const api = routes({ [`POST ${one('c1', '/test')}`]: { ok: true, message: 'Resend accepted the key.', connection: ops } });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/);
    await userEvent.click(within(row('Ops mail')).getByRole('button', { name: 'Test' }));
    expect(await screen.findByText('Resend accepted the key.')).toBeInTheDocument();
    expect(api.to(`POST ${one('c1', '/test')}`)).toHaveLength(1);
    // The list and the map preview reload.
    await vi.waitFor(() => expect(api.to(LIST).length).toBeGreaterThan(1));
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await vi.waitFor(() => expect(screen.queryByText('Resend accepted the key.')).not.toBeInTheDocument());
  });

  it('shows a failed test as an error, and Escape closes it', async () => {
    routes({ [`POST ${one('c1', '/test')}`]: { status: 502, body: { error: 'Resend refused the key.' } } });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/);
    await userEvent.click(within(row('Ops mail')).getByRole('button', { name: 'Test' }));
    const alert = await screen.findByText('Resend refused the key.');
    expect(alert.closest('.MuiAlert-root')).toHaveClass('MuiAlert-colorError');
    fireEvent.keyDown(document.body, { key: 'Escape' });
    await vi.waitFor(() => expect(screen.queryByText('Resend refused the key.')).not.toBeInTheDocument());
  });

  it('makes a connection the default of its slot', async () => {
    const api = routes({ [`PUT ${one('c5', '/default')}`]: { connections: all, canManage: true } });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/);
    await userEvent.click(within(row('Support Gmail')).getByRole('button', { name: 'Make default' }));
    expect(await screen.findByText('Support Gmail is now the default for Email.')).toBeInTheDocument();
    expect(api.to(`PUT ${one('c5', '/default')}`)).toHaveLength(1);
  });

  it('switches connections off and on', async () => {
    const api = routes({ [`PUT ${one('c1', '/active')}`]: { connections: all, canManage: true }, [`PUT ${one('c8', '/active')}`]: { connections: all, canManage: true } });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/);
    await userEvent.click(screen.getByRole('switch', { name: 'Ops mail switched on' }));
    expect(await screen.findByText('Ops mail switched off: nothing sends through it.')).toBeInTheDocument();
    expect(api.to(`PUT ${one('c1', '/active')}`)[0]?.body).toEqual({ active: false });

    await openGroup(/^AI/);
    await userEvent.click(screen.getByRole('switch', { name: 'Claude switched on' }));
    expect(await screen.findByText('Claude switched on.')).toBeInTheDocument();
    expect(api.to(`PUT ${one('c8', '/active')}`)[0]?.body).toEqual({ active: true });
  });

  it('sends a sign-in provider to its consent screen', async () => {
    const assign = vi.fn();
    vi.stubGlobal('location', { ...window.location, search: '', pathname: '/', assign });
    routes({ [`POST ${one('c2', '/authorize')}`]: { url: 'https://accounts.google.com/consent' } });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/);
    await userEvent.click(within(row('Sales Gmail')).getByRole('button', { name: 'Authorize' }));
    await vi.waitFor(() => expect(assign).toHaveBeenCalledWith('https://accounts.google.com/consent'));
  });

  it('uploads through a storage connection and asks an AI one', async () => {
    routes();
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Storage/);
    await userEvent.click(within(row('Bunny files')).getByRole('button', { name: 'Upload' }));
    expect(screen.getByRole('heading', { name: 'Upload · Bunny files' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await vi.waitFor(() => expect(screen.queryByRole('heading', { name: /Upload ·/ })).not.toBeInTheDocument());

    await openGroup(/^AI/);
    await userEvent.click(within(row('Claude')).getByRole('button', { name: 'Try a prompt' }));
    expect(screen.getByRole('heading', { name: 'Try a prompt · Claude' })).toBeInTheDocument();
  });

  it('offers edit, make default, send test, authorize again, test log, download and remove in the menu', async () => {
    const assign = vi.fn();
    vi.stubGlobal('location', { ...window.location, search: '', pathname: '/', assign });
    const api = routes({
      [`POST ${one('c5', '/authorize')}`]: { url: 'https://accounts.google.com/again' },
      [`PUT ${one('c5')}`]: support,
      [`POST ${one('c5', '/test')}`]: { ok: true, message: 'Gmail works.', connection: support },
      [`POST ${one('c5', '/send')}`]: { ok: true, message: 'Sent.' },
      [`PUT ${one('c5', '/default')}`]: { connections: all, canManage: true },
      [`DELETE ${one('c5')}`]: { status: 204 },
      'GET /api/o/acme/tests': { tests: [] },
    });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/);
    const more = () => screen.getByRole('button', { name: 'More for Support Gmail' });

    // Escape closes the menu.
    await userEvent.click(more());
    expect(screen.getByRole('menuitem', { name: 'Edit' })).toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
    await vi.waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());

    // Authorize again.
    await userEvent.click(more());
    await userEvent.click(screen.getByRole('menuitem', { name: 'Authorize again' }));
    await vi.waitFor(() => expect(assign).toHaveBeenCalledWith('https://accounts.google.com/again'));

    // Make default.
    await userEvent.click(more());
    await userEvent.click(screen.getByRole('menuitem', { name: 'Make default' }));
    expect(await screen.findByText('Support Gmail is now the default for Email.')).toBeInTheDocument();
    expect(api.to(`PUT ${one('c5', '/default')}`)).toHaveLength(1);

    // Edit, cancel; edit, save: a connected sign-in connection is tested after saving.
    await userEvent.click(more());
    await userEvent.click(screen.getByRole('menuitem', { name: 'Edit' }));
    expect(screen.getByRole('heading', { name: 'Edit Support Gmail' })).toBeInTheDocument();
    expect(screen.getByLabelText(/Redirect URI/)).toHaveValue('https://integrations.dashapp.cloud/oauth');
    expect(screen.getByText(/Default for Email/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByRole('heading', { name: 'Edit Support Gmail' })).not.toBeInTheDocument());
    await userEvent.click(more());
    await userEvent.click(screen.getByRole('menuitem', { name: 'Edit' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Gmail works.')).toBeInTheDocument();
    expect(api.to(`PUT ${one('c5')}`)).toHaveLength(1);

    // Send test from the menu, then from the row; sending reloads the list.
    await userEvent.click(more());
    await userEvent.click(screen.getByRole('menuitem', { name: 'Send test' }));
    expect(screen.getByRole('heading', { name: 'Send a test · Support Gmail' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await vi.waitFor(() => expect(screen.queryByRole('heading', { name: /Send a test/ })).not.toBeInTheDocument());
    await userEvent.click(within(row('Support Gmail')).getByRole('button', { name: 'Send test' }));
    const lists = api.to(LIST).length;
    fireEvent.change(screen.getByLabelText(/To \(email\)/), { target: { value: 'a@acme.com' } });
    fireEvent.change(screen.getByLabelText(/Subject/), { target: { value: 'Hi' } });
    fireEvent.change(screen.getByLabelText(/Message/), { target: { value: 'Body' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText(/^Sent\./)).toBeInTheDocument();
    await vi.waitFor(() => expect(api.to(LIST).length).toBeGreaterThan(lists));
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));

    // Test log.
    await userEvent.click(more());
    await userEvent.click(screen.getByRole('menuitem', { name: 'Test log' }));
    expect(await screen.findByText('Not tested yet.')).toBeInTheDocument();
    expect(api.to('GET /api/o/acme/tests')[0]?.query.get('connection')).toBe('c5');
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await vi.waitFor(() => expect(screen.queryByText('Not tested yet.')).not.toBeInTheDocument());

    // Download one.
    await userEvent.click(more());
    await userEvent.click(screen.getByRole('menuitem', { name: 'Download' }));
    expect(screen.getByRole('heading', { name: 'Download Support Gmail' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByRole('heading', { name: 'Download Support Gmail' })).not.toBeInTheDocument());

    // Remove: cancel, Escape, then confirm.
    await userEvent.click(more());
    await userEvent.click(screen.getByRole('menuitem', { name: 'Remove' }));
    expect(screen.getByRole('heading', { name: 'Remove Support Gmail?' })).toBeInTheDocument();
    expect(screen.getByText(/the oldest switched-on connection in Email takes over/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByRole('heading', { name: 'Remove Support Gmail?' })).not.toBeInTheDocument());
    await userEvent.click(more());
    await userEvent.click(screen.getByRole('menuitem', { name: 'Remove' }));
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
    await vi.waitFor(() => expect(screen.queryByRole('heading', { name: 'Remove Support Gmail?' })).not.toBeInTheDocument());
    await userEvent.click(more());
    await userEvent.click(screen.getByRole('menuitem', { name: 'Remove' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Remove' }));
    expect(await screen.findByText('Support Gmail removed.')).toBeInTheDocument();
    expect(api.to(`DELETE ${one('c5')}`)).toHaveLength(1);
  });

  it('shows where a WhatsApp provider posts incoming messages', async () => {
    const wati = provider({ id: 'wati', name: 'WATI', category: 'whatsapp', slot: 'sms', can: ['messages', 'reports', 'templates'] });
    const line = conn({ id: 'c9', provider: 'wati', slot: 'sms', name: 'Main line' });
    routes({
      [REGISTRY]: { ...registry, providers: [...registry.providers, wati] },
      [LIST]: { connections: [line], canManage: true },
      [`POST ${one('c9', '/inbound')}`]: { url: 'https://x.example/in', verifyToken: null, signed: null, lastAt: null, messages: true, reports: true, automatic: false },
    });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/, /^SMS/);
    await userEvent.click(within(row('Main line')).getByRole('button', { name: /^More/ }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Receive messages and reports' }));
    expect(await screen.findByLabelText('Address')).toHaveValue('https://x.example/in');
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await vi.waitFor(() => expect(screen.queryByLabelText('Address')).not.toBeInTheDocument());
  });

  it('authorizes a new sign-in connection right after it is saved', async () => {
    const assign = vi.fn();
    vi.stubGlobal('location', { ...window.location, search: '', pathname: '/', assign });
    const created = conn({ id: 'c9', provider: 'gmail', slot: 'email', name: 'Gmail', status: 'needs-authorization' });
    routes({ 'POST /api/o/acme/connections': created, [`POST ${one('c9', '/authorize')}`]: { url: 'https://accounts.google.com/new' } });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/);
    await userEvent.click(screen.getByRole('button', { name: 'Connect Gmail' }));
    expect(screen.getByRole('heading', { name: 'Connect Gmail' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Save and authorize' }));
    await vi.waitFor(() => expect(assign).toHaveBeenCalledWith('https://accounts.google.com/new'));
  });

  it('tests a new key connection right after it is saved', async () => {
    const created = conn({ id: 'c9', provider: 'msg91', slot: 'sms', name: 'MSG91', status: 'needs-authorization' });
    const api = routes({ 'POST /api/o/acme/connections': created, [`POST ${one('c9', '/test')}`]: { ok: false, message: 'MSG91 refused the key.', connection: created } });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/, /^SMS/);
    await userEvent.click(screen.getByRole('button', { name: 'Connect MSG91' }));
    expect(screen.getByText(/Default for SMS/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Connect' }));
    expect(await screen.findByText('MSG91 refused the key.')).toBeInTheDocument();
    expect(api.to(`POST ${one('c9', '/test')}`)).toHaveLength(1);
  });
});

describe('Connections: what a provider can do', () => {
  const wati = provider({ id: 'wati', name: 'WATI', category: 'whatsapp', slot: 'sms', can: ['messages', 'reports', 'templates', 'slack', 'number', 'costs', 'models'] });
  const twilio = provider({ id: 'twilio-voice', name: 'Twilio', category: 'voice', slot: 'sms', can: ['reports', 'balance', 'records', 'status'] });
  const line = conn({ id: 'w1', provider: 'wati', slot: 'sms', name: 'Main line', portals: ['crm', 'hr'], templates: { count: 1, at: 1, error: null }, notes: 'Asha owns it' });
  const calls = conn({ id: 't1', provider: 'twilio-voice', slot: 'sms', name: 'Phone', balance: { amount: 2.5, currency: 'USD', low: true, at: 1 } });
  const setup = (extra: Record<string, unknown> = {}) => routes({ [REGISTRY]: { ...registry, providers: [...registry.providers, wati, twilio] }, [LIST]: { connections: [line, calls], canManage: true }, ...extra });

  async function choose(name: string, item: string) {
    await userEvent.click(screen.getByRole('button', { name: `More for ${name}` }));
    await userEvent.click(screen.getByRole('menuitem', { name: item }));
  }

  it('shows notes, templates, credit and the portals a connection is kept for', async () => {
    setup();
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/, /^SMS/);
    expect(screen.getByText('WATI · 2 portals · 1 template')).toBeInTheDocument();
    expect(screen.getByText('In use by 2 portals')).toBeInTheDocument();
    expect(screen.getByText('Asha owns it')).toBeInTheDocument();
    expect(screen.getByText(/^Twilio · every portal · .*2\.50 left$/)).toBeInTheDocument();
    expect(screen.getByText('Low credit')).toBeInTheDocument();
    // Each menu offers only what the provider can do.
    await userEvent.click(screen.getByRole('button', { name: 'More for Phone' }));
    expect(screen.getByRole('menuitem', { name: 'Receive reports' })).toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: 'Call records' })).toBeInTheDocument();
    expect(screen.queryByRole('menuitem', { name: 'Read templates now' })).not.toBeInTheDocument();
  });

  it('counts credits that are not money', () => {
    expect(creditText({ amount: 120, currency: '' })).toBe('120 credits');
  });

  it('reads the templates and the credit now', async () => {
    const api = setup({ [`POST ${one('w1', '/templates/sync')}`]: { count: 12, busy: false }, [`GET ${one('t1', '/balance')}`]: { balance: { amount: 2, currency: '' }, low: true } });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/, /^SMS/);
    await choose('Main line', 'Read templates now');
    expect(await screen.findByText('12 templates read from WATI.')).toBeInTheDocument();
    api.set(`POST ${one('w1', '/templates/sync')}`, { count: 1, busy: false });
    await choose('Main line', 'Read templates now');
    expect(await screen.findByText('1 template read from WATI.')).toBeInTheDocument();
    api.set(`POST ${one('w1', '/templates/sync')}`, { count: null, busy: true });
    await choose('Main line', 'Read templates now');
    expect(await screen.findByText('The templates are being read already.')).toBeInTheDocument();

    await choose('Phone', 'Check credit');
    expect((await screen.findByText('Phone has 2 credits left: top it up before sends fail.')).closest('.MuiAlert-root')).toHaveClass('MuiAlert-colorError');
    api.set(`GET ${one('t1', '/balance')}`, { balance: { amount: 900, currency: '' }, low: false });
    await choose('Phone', 'Check credit');
    expect(await screen.findByText('Phone has 900 credits left.')).toBeInTheDocument();
  });

  it('reads an inbox now, when reading is on', async () => {
    const gmail = provider({ id: 'gmail', name: 'Gmail', category: 'email', slot: 'sms', can: ['mail'] });
    const mail = { at: 1, told: 0, error: '' };
    const on = conn({ id: 'g1', provider: 'gmail', slot: 'sms', name: 'Help desk', config: { read_mail: 'yes' }, mail });
    const bad = conn({ id: 'g2', provider: 'gmail', slot: 'sms', name: 'Broken', config: { read_mail: 'yes' }, mail: { ...mail, error: '403' } });
    const off = conn({ id: 'g3', provider: 'gmail', slot: 'sms', name: 'Sales', config: {} });
    const READ = `POST ${one('g1', '/mail')}`;
    const api = setup({ ['GET /api/integrations/providers']: { ...registry, providers: [...registry.providers, gmail] }, [LIST]: { connections: [on, bad, off], canManage: true }, [READ]: { told: null, busy: false, started: true } });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/, /^SMS/);
    expect(screen.getByText(/inbox read every 2 minutes/)).toBeInTheDocument();
    expect(screen.getByText(/inbox not read/)).toBeInTheDocument();
    for (const [answer, said] of [
      [null, 'From now on new mails are told to the portals.'],
      [{ told: 1, busy: false, started: false }, '1 new mail.'],
      [{ told: 3, busy: false, started: false }, '3 new mails.'],
      [{ told: null, busy: true, started: false }, 'The inbox is being read already.'],
    ] as const) {
      if (answer) api.set(READ, answer);
      await choose('Help desk', 'Read new mail now');
      expect(await screen.findByText(said)).toBeInTheDocument();
    }
    await userEvent.click(screen.getByRole('button', { name: 'More for Sales' }));
    expect(screen.queryByRole('menuitem', { name: 'Read new mail now' })).not.toBeInTheDocument();
  });

  it('reads a social account now, when something is switched on in it', async () => {
    const insta = provider({ id: 'instagram', name: 'Instagram', category: 'email', slot: 'sms', can: ['social', 'hooks'] });
    const social = { at: 1, told: 0, error: '' };
    const on = conn({ id: 's1', provider: 'instagram', slot: 'sms', name: 'Cafe', config: { direct_messages: 'yes' }, social });
    const bad = conn({ id: 's2', provider: 'instagram', slot: 'sms', name: 'Shop', config: { read_social: 'yes' }, social: { ...social, error: 'Mentions: 403' } });
    const off = conn({ id: 's3', provider: 'instagram', slot: 'sms', name: 'Quiet', config: {} });
    const READ = `POST ${one('s1', '/social')}`;
    const api = setup({ ['GET /api/integrations/providers']: { ...registry, providers: [...registry.providers, insta] }, [LIST]: { connections: [on, bad, off], canManage: true }, [READ]: { told: 4, busy: false } });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/, /^SMS/);
    expect(screen.getByText(/read by itself/)).toBeInTheDocument();
    expect(screen.getByText(/not fully read: Mentions: 403/)).toBeInTheDocument();
    await choose('Cafe', 'Read the account now');
    expect(await screen.findByText('Read. New comments, chats and mentions: 4.')).toBeInTheDocument();
    api.set(READ, { told: null, busy: true });
    await choose('Cafe', 'Read the account now');
    expect(await screen.findByText('The account is being read already.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'More for Quiet' }));
    expect(screen.queryByRole('menuitem', { name: 'Read the account now' })).not.toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: 'Receive comments and chats' })).toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: 'Webhook log' })).toBeInTheDocument();
  });

  it('lets a person choose the Page, but not for a LinkedIn member', async () => {
    const linkedin = provider({ id: 'linkedin', name: 'LinkedIn', category: 'email', slot: 'sms', can: ['pages'] });
    const page = conn({ id: 'p1', provider: 'linkedin', slot: 'sms', name: 'Company', config: { post_as: 'page' } });
    const member = conn({ id: 'p2', provider: 'linkedin', slot: 'sms', name: 'Asha', config: { post_as: 'member' } });
    setup({ ['GET /api/integrations/providers']: { ...registry, providers: [...registry.providers, linkedin] }, [LIST]: { connections: [page, member], canManage: true }, [`POST ${one('p1', '/run')}`]: { ok: true, data: { pages: [{ id: '7', name: 'Acme', chosen: true }] } } });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/, /^SMS/);
    await choose('Company', 'Choose the Page');
    expect(await screen.findByText('Choose the Page · Company')).toBeInTheDocument();
    await userEvent.click(await screen.findByRole('button', { name: 'Close' }));
    await userEvent.click(screen.getByRole('button', { name: 'More for Asha' }));
    expect(screen.queryByRole('menuitem', { name: 'Choose the Page' })).not.toBeInTheDocument();
  });

  it('asks the provider what became of messages', async () => {
    const ASK = `POST ${one('t1', '/reconcile')}`;
    const api = setup({ [ASK]: { asked: 3, news: 2 } });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/, /^SMS/);
    await choose('Phone', 'Ask what was delivered');
    expect(await screen.findByText('Asked about 3: 2 with news.')).toBeInTheDocument();
    api.set(ASK, { asked: 0, news: 0 });
    await choose('Phone', 'Ask what was delivered');
    expect(await screen.findByText('Nothing is waiting for news.')).toBeInTheDocument();
  });

  it('opens the diagnostics, the logs, the call records and what the account has', async () => {
    setup({
      [`GET ${one('w1', '/slack')}`]: { team: 'Acme', bot: 'b', permissions: [], channels: [], more: false, defaultChannel: '' },
      [`GET ${one('w1', '/number')}`]: { checks: [] },
      [`GET ${one('w1', '/models')}`]: { models: [], current: '', known: false },
      'GET /api/o/acme/whatsapp-cost': { price: 1, count: 1000, total: 1000, currency: 'INR', rate: 'All', category: 'marketing' },
      [`GET ${one('w1', '/diagnostics')}`]: { checks: [] },
      'GET /api/o/acme/webhooks': { webhooks: [] },
      'GET /api/o/acme/calls': { calls: [] },
      [`GET ${one('t1', '/call-records')}`]: { records: [], page: 0, more: false },
    });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/, /^SMS/);
    for (const [name, item, title] of [
      ['Main line', 'Diagnostics', 'Diagnostics · Main line'],
      ['Main line', 'Webhook log', 'Webhook log · Main line'],
      ['Main line', 'Provider calls', 'Provider calls · Main line'],
      ['Phone', 'Call records', 'Call records · Phone'],
      ['Main line', 'Channels and permissions', 'Channels and permissions · Main line'],
      ['Main line', 'Check the number', 'WhatsApp number · Main line'],
      ['Main line', 'What messages cost', 'What messages cost · Main line'],
      ['Main line', 'Models', 'Models · Main line'],
    ] as const) {
      await choose(name, item);
      expect(await screen.findByRole('heading', { name: title })).toBeInTheDocument();
      await userEvent.click(screen.getByRole('button', { name: 'Close' }));
      await vi.waitFor(() => expect(screen.queryByRole('heading', { name: title })).not.toBeInTheDocument());
    }
  });
});

describe('Connections: email warm-up', () => {
  const g = (id: string, name: string, warmup: Connection['warmup'], status: Connection['status'] = 'connected') => conn({ id, provider: 'gmail', slot: 'email', name, warmup, status });
  const ready = g('w1', 'Warm ready', { on: true, granted: true });
  const again = g('w2', 'Warm again', { on: true, granted: false });
  const off = g('w3', 'Warm off', { on: false, granted: false });
  const lost = g('w4', 'Warm lost', { on: true, granted: false }, 'needs-authorization');
  const REVOKE = `POST ${one('w1', '/warmup/revoke')}`;
  const setup = (extra: Record<string, unknown> = {}) => routes({ [LIST]: { connections: [ready, again, off, lost], canManage: true }, ...extra });
  const more = (name: string) => screen.getByRole('button', { name: `More for ${name}` });

  it('says which mailboxes are ready for warm-up and which must be authorized again', async () => {
    const assign = vi.fn();
    vi.stubGlobal('location', { ...window.location, search: '', pathname: '/', assign });
    setup({ [`POST ${one('w2', '/authorize')}`]: { url: 'https://accounts.google.com/warm' } });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/);
    expect(within(row('Warm ready')).getByText('Warm-up ready')).toBeInTheDocument();
    expect(within(row('Warm again')).getByText('Warm-up: authorize again')).toBeInTheDocument();
    expect(within(row('Warm off')).queryByText(/Warm-up/)).not.toBeInTheDocument();
    // Signed out already: the status chip says it, not a second warm-up chip.
    expect(within(row('Warm lost')).queryByText('Warm-up: authorize again')).not.toBeInTheDocument();
    // The main button asks for the permission again.
    await userEvent.click(within(row('Warm again')).getByRole('button', { name: 'Authorize' }));
    await vi.waitFor(() => expect(assign).toHaveBeenCalledWith('https://accounts.google.com/warm'));
  });

  it('offers Revoke Google access only where Google gave the permission', async () => {
    setup();
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/);
    await userEvent.click(more('Warm again'));
    expect(screen.queryByRole('menuitem', { name: 'Revoke Google access' })).not.toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
    await vi.waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
    await userEvent.click(more('Warm ready'));
    expect(screen.getByRole('menuitem', { name: 'Revoke Google access' })).toBeInTheDocument();
  });

  it('asks first, then revokes and tells what became of the mailbox', async () => {
    const api = setup({ [REVOKE]: { removed: false, note: '' } });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/);
    const open = async () => {
      await userEvent.click(more('Warm ready'));
      await userEvent.click(screen.getByRole('menuitem', { name: 'Revoke Google access' }));
    };
    await open();
    expect(screen.getByRole('heading', { name: 'Revoke Google access for Warm ready?' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByRole('heading', { name: /Revoke Google access/ })).not.toBeInTheDocument());
    expect(api.to(REVOKE)).toHaveLength(0);
    await open();
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
    await vi.waitFor(() => expect(screen.queryByRole('heading', { name: /Revoke Google access/ })).not.toBeInTheDocument());
    expect(api.to(REVOKE)).toHaveLength(0);

    await open();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Revoke' }));
    expect(await screen.findByText('Warm ready: access revoked.')).toBeInTheDocument();
    expect(api.to(REVOKE)).toHaveLength(1);

    api.set(REVOKE, { removed: true, note: '' });
    await open();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Revoke' }));
    expect(await screen.findByText('Warm ready: access revoked and the mailbox removed.')).toBeInTheDocument();

    api.set(REVOKE, { removed: false, note: 'Google could not be reached, so the permission may still stand there.' });
    await open();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Revoke' }));
    const note = await screen.findByText(/Google could not be reached/);
    expect(note.closest('.MuiAlert-root')).toHaveClass('MuiAlert-colorError');
  });

  it('shows why the revoke failed', async () => {
    setup({ [REVOKE]: { status: 403, body: { error: 'Only a manager may do this.' } } });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Communications/);
    await userEvent.click(more('Warm ready'));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Revoke Google access' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Revoke' }));
    expect(await screen.findByText('Only a manager may do this.')).toBeInTheDocument();
  });
});

describe('Connections: needs attention', () => {
  const item = (a: Partial<AttentionItem> & Pick<AttentionItem, 'connection' | 'name' | 'text' | 'action'>): AttentionItem => ({ provider: 'resend', slot: 'email', reason: a.action, level: 'warning', isDefault: true, ...a });
  const items = [
    item({ connection: 'c8', name: 'Claude', text: 'It is the default for Models, but switched off: nothing is sent.', action: 'on', level: 'error' }),
    item({ connection: 'c5', name: 'Support Gmail', text: 'Its sign-in ends on 2026-12-24.', action: 'authorize' }),
    item({ connection: 'c4', name: 'Old provider', text: 'It was never tested.', action: 'test' }),
  ];

  it('lists what stopped working first, each with the button that helps', async () => {
    const api = routes({ [ATTENTION]: { items }, [`PUT ${one('c8', '/active')}`]: { connections: all, canManage: true } });
    renderPage(<Connections title="Connections" />);
    const box = await screen.findByRole('region', { name: 'Needs attention' });
    expect(within(box).getByText('Its sign-in ends on 2026-12-24.')).toBeInTheDocument();
    expect(within(box).getByTitle('Not working')).toBeInTheDocument();
    expect(within(box).getByRole('button', { name: 'Authorize: Support Gmail' })).toBeInTheDocument();
    // A connection this page does not show has no button.
    expect(within(box).queryByRole('button', { name: 'Test: Old provider' })).not.toBeInTheDocument();
    api.set(ATTENTION, { items: [] });
    await userEvent.click(within(box).getByRole('button', { name: 'Switch on: Claude' }));
    expect(await screen.findByText('Claude switched on.')).toBeInTheDocument();
    await vi.waitFor(() => expect(screen.queryByRole('region', { name: 'Needs attention' })).not.toBeInTheDocument());
  });

  it('shows a member the list without buttons', async () => {
    routes({ [ATTENTION]: { items }, [LIST]: { connections: all, canManage: false } });
    renderPage(<Connections title="Connections" />);
    const box = await screen.findByRole('region', { name: 'Needs attention' });
    expect(within(box).queryByRole('button')).not.toBeInTheDocument();
  });

  it('says when the list could not be read, and still shows the rest', async () => {
    routes({ [ATTENTION]: { status: 500, body: { error: 'Down' } } });
    renderPage(<Connections title="Connections" />);
    expect(await screen.findByText('What needs attention could not be read: Down')).toBeInTheDocument();
    expect(screen.getByText('Ops mail · Resend')).toBeInTheDocument();
  });
});

describe('Connections: toolbar', () => {
  it('requests an integration for the open group, or for no group', async () => {
    routes();
    renderPage(<Connections title="Connections" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Request an integration' }));
    expect(screen.getByRole('combobox', { name: 'Kind' })).toHaveTextContent('Something else');
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByRole('heading', { name: 'Request an integration' })).not.toBeInTheDocument());

    await openGroup(/^AI/);
    await userEvent.click(screen.getByRole('button', { name: 'Request an integration' }));
    expect(screen.getByRole('combobox', { name: 'Kind' })).toHaveTextContent('AI');
  });

  it('downloads all connections and uploads a file', async () => {
    routes();
    renderPage(<Connections title="Connections" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Download all' }));
    expect(screen.getByRole('heading', { name: 'Download all 8 connections' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByRole('heading', { name: /Download all/ })).not.toBeInTheDocument());

    await userEvent.click(screen.getByRole('button', { name: 'Upload' }));
    expect(screen.getByRole('heading', { name: 'Upload connections' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByRole('heading', { name: 'Upload connections' })).not.toBeInTheDocument());
  });

  it('has nothing to download without connections', async () => {
    routes({ [LIST]: { connections: [], canManage: true } });
    renderPage(<Connections title="Connections" />);
    expect(await screen.findByRole('button', { name: 'Download all' })).toBeDisabled();
  });
});

describe('Connections: coming back from a sign-in', () => {
  it('shows the result and cleans the address', async () => {
    window.history.replaceState(null, '', '/o/acme?connected=c2');
    routes();
    renderPage(<Connections title="Connections" />);
    expect(await screen.findByText('Authorized. The connection is ready.')).toBeInTheDocument();
    expect(window.location.search).toBe('');
  });

  it('shows the error', async () => {
    window.history.replaceState(null, '', '/o/acme?error=The+person+declined');
    routes();
    renderPage(<Connections title="Connections" />);
    expect(await screen.findByText('The person declined')).toBeInTheDocument();
    expect(window.location.search).toBe('');
  });

  it('says authorization failed when the callback gives no reason', async () => {
    window.history.replaceState(null, '', '/o/acme?error=');
    routes();
    renderPage(<Connections title="Connections" />);
    expect(await screen.findByText('Authorization failed.')).toBeInTheDocument();
  });
});

describe('Map preview', () => {
  async function preview(map: unknown) {
    const api = routes({ [MAPS]: { map } });
    renderPage(<Connections title="Connections" />);
    await openGroup(/^Maps/);
    await screen.findByText('Map preview');
    return api;
  }

  it('shows the Google static map, with the map ID when set, and reloads after a test', async () => {
    const api = await preview({ kind: 'google', key: 'AIza1', mapId: 'm1' });
    expect(screen.getByText(/Google Maps · default map for every portal/)).toBeInTheDocument();
    const src = new URL(screen.getByRole('img', { name: /Map preview\. If it is blank/ }).getAttribute('src')!);
    expect(src.origin + src.pathname).toBe('https://maps.googleapis.com/maps/api/staticmap');
    expect(src.searchParams.get('key')).toBe('AIza1');
    expect(src.searchParams.get('map_id')).toBe('m1');
    api.set(`POST ${one('c3', '/test')}`, { ok: true, message: 'Works.', connection: maps });
    await userEvent.click(within(row('Company map')).getByRole('button', { name: 'Test' }));
    await vi.waitFor(() => expect(api.to(MAPS).some((c) => c.query.get('v') === '1')).toBe(true));
  });

  it('leaves the map ID out when there is none', async () => {
    await preview({ kind: 'google', key: 'AIza1', mapId: '' });
    const src = new URL(screen.getByRole('img', { name: /Map preview\. If it is blank/ }).getAttribute('src')!);
    expect(src.searchParams.has('map_id')).toBe(false);
  });

  it('shows a Mapbox static map in its style', async () => {
    await preview({ kind: 'mapbox', token: 'pk.a b', style: 'mapbox://styles/acme/dark' });
    expect(screen.getByText(/Mapbox · default map/)).toBeInTheDocument();
    const src = screen.getByRole('img', { name: /Map preview\. If it is blank/ }).getAttribute('src')!;
    expect(src).toMatch(/^https:\/\/api\.mapbox\.com\/styles\/v1\/acme\/dark\/static\//);
    expect(src).toMatch(/access_token=pk\.a%20b$/);
  });

  it('uses the Mapbox streets style when none is set', async () => {
    await preview({ kind: 'mapbox', token: 'pk.x', style: '' });
    expect(screen.getByRole('img', { name: /Map preview\. If it is blank/ }).getAttribute('src')).toMatch(/styles\/v1\/mapbox\/streets-v12\/static/);
  });

  it('draws a Leaflet map with its tiles and plain-text attribution', async () => {
    await preview({ kind: 'leaflet', tileUrl: 'https://tiles.acme.com/{z}/{x}/{y}.png', attribution: '<b>Acme</b> tiles' });
    expect(screen.getByText(/Leaflet · default map/)).toBeInTheDocument();
    const box = screen.getByRole('img', { name: 'Map preview' });
    expect(box).toHaveClass('leaflet-container');
    expect(box.querySelector('.leaflet-control-attribution')).toHaveTextContent('<b>Acme</b> tiles');
    await vi.waitFor(() => expect(box.querySelector('img.leaflet-tile')?.getAttribute('src')).toMatch(/^https:\/\/tiles\.acme\.com\//));
  });

  it('uses OpenStreetMap tiles when Leaflet has no tile URL, and removes the map when hidden', async () => {
    await preview({ kind: 'leaflet', tileUrl: '', attribution: 'OSM' });
    const box = screen.getByRole('img', { name: 'Map preview' });
    await vi.waitFor(() => expect(box.querySelector('img.leaflet-tile')?.getAttribute('src')).toMatch(/^https:\/\/tile\.openstreetmap\.org\//));
    await openGroup(/^Storage/);
    expect(screen.queryByText('Map preview')).not.toBeInTheDocument();
  });
});

describe('receives', () => {
  it('says what a provider posts', () => {
    expect(receives({ ...github, category: 'payments', can: ['reports'] })).toBe('Receive payment news');
    expect(receives(github)).toBe('Receive reports');
  });
});

describe('primaryAction', () => {
  it('uploads to storage, prompts AI, only tests the rest of the kinds without sends, and sends otherwise', () => {
    expect(primaryAction(bunny)).toEqual({ action: 'upload', label: 'Upload' });
    expect(primaryAction(anthropic)).toEqual({ action: 'send', label: 'Try a prompt' });
    for (const category of ['maps', 'store', 'code', 'domains', 'analytics', 'search', 'verify', 'payments'] as const) expect(primaryAction({ ...github, category })).toBeNull();
    expect(primaryAction(resend)).toEqual({ action: 'send', label: 'Send test' });
  });
});

describe('Guide', () => {
  it('explains how the other portals use the connections', () => {
    renderPage(<Guide title="How it works" />);
    expect(screen.getByRole('heading', { name: 'How it works' })).toBeInTheDocument();
    for (const step of ['Connect', 'Test', 'Choose', 'Receive', 'Watch', 'Move', 'Ask']) expect(screen.getByText(step)).toBeInTheDocument();
    expect(screen.getByText('Social posts')).toBeInTheDocument();
    expect(screen.getByText('Email warm-up')).toBeInTheDocument();
    expect(screen.getByText(/Every send, upload and prompt is logged under Deliveries/)).toBeInTheDocument();
  });

  it('is one of the custom pages, with Connections', () => {
    expect(custom).toEqual({ access: AccessPage, 'ai-models': ModelsPage, calling: CallingPage, connections: Connections, dns: DnsPage, guide: Guide, portals: PortalsPage, shipments: ShipmentsPage });
  });
});
