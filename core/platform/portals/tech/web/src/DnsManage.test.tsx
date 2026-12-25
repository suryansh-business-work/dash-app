import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { DnsMovePlan, ManagedDomains, ProviderRecords } from './api.ts';
import { DnsManage } from './DnsManage.tsx';
import { fill, gone, options, pick, press, TECH } from './fixtures.ts';

const MANAGE = `${TECH}/dns/manage`;
const RECORDS = `${MANAGE}/d1/records`;
const PREVIEW = `${MANAGE}/d1/preview`;
const APPLY = `${MANAGE}/d1/apply`;
const HISTORY = `${MANAGE}/d1/history`;
const PLAN = `${TECH}/dns/move/d1/plan`;
const COPY = `${TECH}/dns/move/d1/apply`;

const domains: ManagedDomains = {
  connected: true, message: null,
  domains: [
    { id: 'd1', domain: 'example.com', reachable: true, allowed: true },
    { id: 'd2', domain: 'other.com', reachable: false, allowed: true },
    { id: 'd3', domain: 'taken.com', reachable: true, allowed: false },
  ],
};
const rec = (id: string, type: string, relative: string, content: string, more: object = {}) => ({ id, type, name: `${relative}.example.com`, relative, content, ttl: 300, proxied: null, priority: null, listed: false, ...more });
const there: ProviderRecords = {
  domain: 'example.com', nameservers: ['ada.ns.example.net'],
  records: [rec('r1', 'A', 'www', '1.1.1.1', { listed: true, proxied: true }), rec('r2', 'MX', '@', 'mail.example.com', { priority: 10 })],
};
const seenChange = { domain: 'example.com', action: 'update', before: { type: 'A', name: 'www', content: '1.1.1.1', priority: null }, after: { type: 'A', name: 'www', content: '2.2.2.2' }, warnings: ['Visitors and mail follow the new value as soon as the old one expires.'] };
const past = { items: [
  { id: 'h1', action: 'create', reason: 'New API', by: 'olga@acme.com', via: 'page', ok: true, error: null, at: '2026-12-22 10:00', before: null, after: null },
  { id: 'h2', action: 'delete', reason: 'Old', by: 'dev@acme.com', via: 'mcp', ok: false, error: 'Already gone.', at: '2026-12-22 09:00', before: null, after: null },
  { id: 'h3', action: 'update', reason: 'Why not', by: 'dev@acme.com', via: 'mcp', ok: false, error: null, at: '2026-12-22 08:00', before: null, after: null },
] };
const routes = { [`GET ${MANAGE}`]: domains, [`GET ${RECORDS}`]: there, [`GET ${HISTORY}`]: past };
const open = () => renderPage(<DnsManage />, options());
const pickDomain = async () => {
  await screen.findByLabelText('Domain');
  await pick(document.body, 'Domain', 'example.com');
};
const choose = async () => {
  await pickDomain();
  return screen.findByRole('table', { name: 'Records of example.com' });
};

describe('DNS records at the provider', () => {
  it('lists only the domains the connection reaches, with the records and the changes made', async () => {
    mockApi(routes);
    open();
    await userEvent.click(await screen.findByLabelText('Domain'));
    expect(screen.getAllByRole('option')).toHaveLength(1);
    await userEvent.click(screen.getByRole('option', { name: 'example.com' }));
    const table = await screen.findByRole('table', { name: 'Records of example.com' });
    expect(within(table).getByText('10 mail.example.com')).toBeInTheDocument();
    expect(within(table).getByText('Yes')).toBeInTheDocument();
    expect(screen.getByText('Name servers: ada.ns.example.net')).toBeInTheDocument();
    const changes = await screen.findByRole('table', { name: 'Changes made here' });
    expect(within(changes).getByText('create: New API')).toBeInTheDocument();
    expect(within(changes).getByText('Already gone.')).toBeInTheDocument();
    expect(within(changes).getByText('Failed')).toBeInTheDocument();
  });

  it('says when there is no connection, no domain, or nothing at the provider', async () => {
    const api = mockApi({ ...routes, [`GET ${MANAGE}`]: { connected: false, message: 'No DNS connection is set up.', domains: [] } });
    const first = open();
    expect(await screen.findByText(/No DNS connection is set up\. Connect your DNS provider/)).toBeInTheDocument();
    first.unmount();
    api.set(`GET ${MANAGE}`, { connected: true, message: null, domains: [domains.domains[1]!] });
    const second = open();
    expect(await screen.findByText(/No domain on your list is at the connected provider/)).toBeInTheDocument();
    second.unmount();
    api.set(`GET ${MANAGE}`, domains);
    api.set(`GET ${RECORDS}`, { domain: 'example.com', records: [], nameservers: [] });
    api.set(`GET ${HISTORY}`, { items: [] });
    open();
    await pickDomain();
    expect(await screen.findByText('The provider has no record for this domain.')).toBeInTheDocument();
    expect(await screen.findByText('Nothing was changed from here yet.')).toBeInTheDocument();
    expect(screen.queryByText(/Name servers:/)).not.toBeInTheDocument();
  });

  it('shows what could not be read, and tries again', async () => {
    const api = mockApi({ ...routes, [`GET ${MANAGE}`]: { status: 500, body: { error: 'Something broke.' } } });
    open();
    expect(await screen.findByText('Something broke.')).toBeInTheDocument();
    api.set(`GET ${MANAGE}`, domains);
    await press(document.body, 'Try again');
    api.set(`GET ${RECORDS}`, { status: 502, body: { error: 'The provider did not answer.' } });
    await pickDomain();
    expect(await screen.findByText('The provider did not answer.')).toBeInTheDocument();
  });

  it('previews a changed record, asks why and writes it at the provider', async () => {
    const api = mockApi({ ...routes, [`POST ${PREVIEW}`]: seenChange, [`POST ${APPLY}`]: { done: true } });
    open();
    await choose();
    await userEvent.click(screen.getByRole('button', { name: 'Change A www' }));
    const form = await screen.findByRole('dialog', { name: 'Change a record' });
    expect(within(form).getByLabelText('Name')).toHaveValue('www');
    fill(form, 'Value', '2.2.2.2');
    await press(form, 'Look at the change');
    const confirm = await screen.findByRole('dialog', { name: 'Save this record?' });
    expect(await within(confirm).findByText('Now: A www 1.1.1.1')).toBeInTheDocument();
    expect(within(confirm).getByText('After: A www 2.2.2.2')).toBeInTheDocument();
    expect(within(confirm).getByText(/Visitors and mail follow the new value/)).toBeInTheDocument();
    expect(api.to(`POST ${PREVIEW}`)[0]?.body).toEqual({ action: 'save', record: { id: 'r1', proxied: true, type: 'A', name: 'www', content: '2.2.2.2', ttl: 300 } });
    await press(confirm, 'Save it');
    expect(await within(confirm).findByText('Say why, in a few words.')).toBeInTheDocument();
    expect(within(confirm).getByText('Tick the box to go on.')).toBeInTheDocument();
    fill(confirm, 'Why', 'The new server');
    await userEvent.click(within(confirm).getByRole('checkbox'));
    await press(confirm, 'Save it');
    expect(await screen.findByText('Done at the provider.')).toBeInTheDocument();
    expect(api.to(`POST ${APPLY}`)[0]?.body).toMatchObject({ action: 'save', confirm: true, reason: 'The new server', record: { id: 'r1' } });
    await gone();
    await waitFor(() => expect(api.to(`GET ${RECORDS}`).length).toBeGreaterThan(1));
  });

  it('adds a record, and checks it before asking the provider', async () => {
    const api = mockApi({ ...routes, [`POST ${PREVIEW}`]: { ...seenChange, action: 'create', before: null, warnings: [] }, [`POST ${APPLY}`]: { done: true } });
    open();
    await choose();
    await press(document.body, 'Add a record');
    const form = await screen.findByRole('dialog', { name: 'Add a record' });
    await press(form, 'Look at the change');
    expect(await within(form).findByText('Write a name such as @, www or api.')).toBeInTheDocument();
    expect(within(form).getByText('Write the value.')).toBeInTheDocument();
    await pick(form, 'Type', 'MX');
    fill(form, 'Name', '@');
    fill(form, 'Value', 'mail.example.com');
    fill(form, 'Time to live (seconds)', '10');
    await press(form, 'Look at the change');
    expect(await within(form).findByText('Use 1 (automatic) or 30 to 86400 seconds.')).toBeInTheDocument();
    expect(within(form).getByText('A mail record needs a priority.')).toBeInTheDocument();
    fill(form, 'Time to live (seconds)', '1');
    fill(form, 'Priority', '10');
    await press(form, 'Look at the change');
    const confirm = await screen.findByRole('dialog', { name: 'Save this record?' });
    expect(await within(confirm).findByText('Now: —')).toBeInTheDocument();
    expect(api.to(`POST ${PREVIEW}`)[0]?.body).toEqual({ action: 'save', record: { type: 'MX', name: '@', content: 'mail.example.com', ttl: 1, priority: 10 } });
  });

  it('previews a delete, and says what the provider refused', async () => {
    const api = mockApi({
      ...routes,
      [`POST ${PREVIEW}`]: { domain: 'example.com', action: 'delete', before: { type: 'MX', name: '@', content: 'mail.example.com', priority: 10 }, after: null, warnings: ['Email sent to this domain may stop arriving.'] },
      [`POST ${APPLY}`]: { status: 502, body: { error: 'That record is already gone.' } },
    });
    open();
    await choose();
    await userEvent.click(screen.getByRole('button', { name: 'Delete MX @' }));
    const confirm = await screen.findByRole('dialog', { name: 'Delete this record?' });
    expect(await within(confirm).findByText('Now: MX @ 10 mail.example.com')).toBeInTheDocument();
    expect(within(confirm).getByText('After: —')).toBeInTheDocument();
    expect(within(confirm).getByText('Email sent to this domain may stop arriving.')).toBeInTheDocument();
    expect(api.to(`POST ${PREVIEW}`)[0]?.body).toEqual({ action: 'delete', id: 'r2' });
    fill(confirm, 'Why', 'Not used any more');
    await userEvent.click(within(confirm).getByRole('checkbox'));
    await press(confirm, 'Delete it');
    expect(await screen.findByText('That record is already gone.')).toBeInTheDocument();
    await userEvent.click(within(confirm).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await gone();
  });

  it('closes the forms without doing anything', async () => {
    const api = mockApi(routes);
    open();
    await choose();
    await press(document.body, 'Add a record');
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Add a record' })).getByRole('button', { name: 'Cancel' }));
    await gone();
    await press(document.body, 'Move to another provider');
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await gone();
    expect(api.calls.filter((c) => c.method !== 'GET')).toHaveLength(0);
  });

  it('says why a change cannot be previewed', async () => {
    mockApi({ ...routes, [`POST ${PREVIEW}`]: { status: 502, body: { error: 'The provider says no.' } } });
    open();
    await choose();
    await userEvent.click(screen.getByRole('button', { name: 'Delete A www' }));
    const confirm = await screen.findByRole('dialog', { name: 'Delete this record?' });
    expect(await within(confirm).findByText('The provider says no.')).toBeInTheDocument();
  });

  it('shows the plan of a move, then copies the records', async () => {
    const plan: DnsMovePlan = {
      domain: 'example.com', copy: [{ type: 'A', relative: 'www', content: '1.1.1.1' }],
      left: [{ type: 'NS', name: '@', content: 'ns1', why: 'Name server records stay with the new provider.' }],
      nameservers: ['ada.ns.cloudflare.com'], steps: ['Copy 1 record to the new provider.', 'Change the name servers at the registrar.'],
    };
    const api = mockApi({ ...routes, [`POST ${PLAN}`]: plan, [`POST ${COPY}`]: { domain: 'example.com', copied: 1, failed: [], nameservers: [], steps: [] } });
    open();
    await choose();
    await press(document.body, 'Move to another provider');
    const ask = await screen.findByRole('dialog', { name: 'Move the records to another provider' });
    await press(ask, 'Show the plan');
    expect(await within(ask).findByText('Write the id of the connection the records are in now.')).toBeInTheDocument();
    expect(within(ask).getByText('Write the id of the connection they go to.')).toBeInTheDocument();
    fill(ask, 'Connection now', 'godaddy-1');
    fill(ask, 'Connection to move to', 'cloudflare-1');
    await press(ask, 'Show the plan');
    const copy = await screen.findByRole('dialog', { name: 'Copy 1 records' });
    expect(within(copy).getByText('Change the name servers at the registrar.')).toBeInTheDocument();
    expect(within(copy).getByText('Name servers of the new provider: ada.ns.cloudflare.com')).toBeInTheDocument();
    expect(within(copy).getByText(/NS @ \(Name server records stay with the new provider\.\)/)).toBeInTheDocument();
    expect(api.to(`POST ${PLAN}`)[0]?.body).toEqual({ from: 'godaddy-1', to: 'cloudflare-1' });
    fill(copy, 'Why', 'Moving to Cloudflare');
    await userEvent.click(within(copy).getByRole('checkbox'));
    await press(copy, 'Copy the records');
    expect(await screen.findByText('1 records copied. Now change the name servers.')).toBeInTheDocument();
    expect(api.to(`POST ${COPY}`)[0]?.body).toEqual({ from: 'godaddy-1', to: 'cloudflare-1', reason: 'Moving to Cloudflare', confirm: true });
    await gone();
  });

  it('names the records that were not copied, and a plan with nothing left over', async () => {
    const plan: DnsMovePlan = { domain: 'example.com', copy: [], left: [], nameservers: [], steps: ['Nothing to copy.'] };
    mockApi({ ...routes, [`POST ${PLAN}`]: plan, [`POST ${COPY}`]: { domain: 'example.com', copied: 0, failed: [{ type: 'TXT', name: '@', error: 'Bad value.' }], nameservers: [], steps: [] } });
    open();
    await choose();
    await press(document.body, 'Move to another provider');
    const ask = await screen.findByRole('dialog', { name: 'Move the records to another provider' });
    fill(ask, 'Connection now', 'a');
    fill(ask, 'Connection to move to', 'b');
    await press(ask, 'Show the plan');
    const copy = await screen.findByRole('dialog', { name: 'Copy 0 records' });
    expect(within(copy).queryByText(/Name servers of the new provider/)).not.toBeInTheDocument();
    fill(copy, 'Why', 'A test');
    await userEvent.click(within(copy).getByRole('checkbox'));
    fireEvent.click(within(copy).getByRole('button', { name: 'Copy the records' }));
    expect(await screen.findByText('Not copied: TXT @.')).toBeInTheDocument();
  });
});
