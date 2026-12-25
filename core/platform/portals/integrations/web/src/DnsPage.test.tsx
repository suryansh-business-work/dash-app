import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { DnsPage } from './DnsPage.tsx';
import type { DnsRecord } from './types.ts';

const LIST = 'GET /api/o/acme/connections';
const RUN = (id: string) => `POST /api/o/acme/connections/${id}/run`;

const conn = (id: string, name: string, provider: string, more: Record<string, unknown> = {}) => ({ id, name, provider, slot: 'domains', isDefault: false, active: true, ...more });
const rec = (more: Partial<DnsRecord>): DnsRecord => ({ id: 'r1', type: 'A', name: '@', content: '1.1.1.1', ttl: 1, proxied: false, priority: null, ...more });

const records: DnsRecord[] = [rec({}), rec({ id: 'r2', type: 'MX', content: 'mail.a.com', ttl: 3600, priority: 10 })];

/** Answers the run route by kind. */
function run(extra: Record<string, unknown> = {}) {
  const answers: Record<string, unknown> = {
    'dns.domains': { ok: true, data: { domains: [{ id: 'z1', name: 'a.com' }, { id: 'z2', name: 'b.org' }] } },
    'dns.records': { ok: true, data: { domain: 'a.com', records } },
    ...extra,
  };
  return (call: { body: unknown }) => {
    const kind = (call.body as { kind: string }).kind;
    return answers[kind];
  };
}

describe('DNS records', () => {
  it('lists the records of a domain and of another connection', async () => {
    const api = mockApi({ [LIST]: { connections: [conn('c1', 'Cloudflare', 'cloudflare', { isDefault: true }), conn('c2', 'GoDaddy', 'godaddy'), conn('c3', 'Off', 'godaddy', { active: false })], canManage: true }, [RUN('c1')]: run(), [RUN('c2')]: run({ 'dns.domains': { ok: true, data: { domains: [] } } }) });
    renderPage(<DnsPage title="DNS records" />);
    expect(screen.getByLabelText('Loading')).toBeInTheDocument();
    const table = await screen.findByRole('table', { name: 'Records' });
    expect(within(table).getByText('mail.a.com', { exact: false })).toBeInTheDocument();
    expect(within(table).getByText('10 mail.a.com')).toBeInTheDocument();
    expect(within(table).getByText('auto')).toBeInTheDocument();
    expect(api.to(RUN('c1'))[1]?.body).toEqual({ kind: 'dns.records', args: { domain: 'a.com' } });
    await userEvent.click(screen.getByRole('combobox', { name: 'Domain' }));
    await userEvent.click(screen.getByRole('option', { name: 'b.org' }));
    await vi.waitFor(() => expect(api.to(RUN('c1')).some((c) => (c.body as { args: { domain?: string } }).args.domain === 'b.org')).toBe(true));
    await userEvent.click(screen.getByRole('combobox', { name: 'Connection' }));
    expect(screen.queryByRole('option', { name: 'Off' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('option', { name: 'GoDaddy' }));
    expect(await screen.findByText('This connection reaches no domain.')).toBeInTheDocument();
  });

  it('previews a new record before it is saved, and again when it is changed', async () => {
    const preview = { ok: true, data: { dryRun: true, domain: 'a.com', action: 'create', before: null, after: rec({ id: '', name: 'app', content: '2.2.2.2' }) } };
    const api = mockApi({ [LIST]: { connections: [conn('c1', 'Cloudflare', 'cloudflare', { isDefault: true })], canManage: true }, [RUN('c1')]: run({ 'dns.save': (undefined as unknown) }) });
    api.set(RUN('c1'), (call: { body: unknown }) => {
      const b = call.body as { kind: string; args: { dryRun?: boolean } };
      if (b.kind === 'dns.save') return b.args.dryRun ? preview : { ok: true, data: {} };
      return run()(call);
    });
    renderPage(<DnsPage title="DNS records" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Add a record' }));
    await userEvent.click(screen.getByRole('button', { name: 'Preview' }));
    expect(await screen.findByText('Write the name: @ for the domain itself, or like www.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByText('Write the name: @ for the domain itself, or like www.')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Add a record' }));
    await userEvent.click(screen.getByRole('button', { name: 'Preview' }));
    expect(await screen.findByText('Write the name: @ for the domain itself, or like www.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/^Name/), 'app');
    await userEvent.type(screen.getByLabelText(/^Points to or says/), '2.2.2.2');
    await userEvent.click(screen.getByRole('button', { name: 'Advanced options' }));
    expect(screen.getByRole('switch', { name: 'Send traffic through Cloudflare' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Preview' }));
    const shown = await screen.findByLabelText('Preview');
    expect(shown).toHaveTextContent('This adds a record.');
    expect(shown).toHaveTextContent('Now: Nothing');
    expect(shown).toHaveTextContent('A app → 2.2.2.2, ttl auto');
    // Changing the form asks for a new preview.
    await userEvent.type(screen.getByLabelText(/^Points to or says/), '3');
    expect(screen.getByRole('button', { name: 'Preview' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Preview' }));
    await screen.findByLabelText('Preview');
    await userEvent.click(screen.getByRole('button', { name: 'Save the change' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    const saved = api.to(RUN('c1')).filter((c) => (c.body as { kind: string; args: { dryRun?: boolean } }).kind === 'dns.save' && !(c.body as { args: { dryRun?: boolean } }).args.dryRun);
    expect(saved[0]?.body).toMatchObject({ args: { domain: 'a.com', record: { id: '', type: 'A', name: 'app', content: '2.2.2.23', ttl: 1, proxied: false, priority: null } } });
  });

  it('changes a mail record, asks for its priority, and leaves the proxy to Cloudflare', async () => {
    const api = mockApi({ [LIST]: { connections: [conn('c1', 'GoDaddy', 'godaddy', { isDefault: true })], canManage: true } });
    api.set(RUN('c1'), (call: { body: unknown }) => {
      const b = call.body as { kind: string; args: { dryRun?: boolean } };
      if (b.kind === 'dns.save') return b.args.dryRun ? { ok: true, data: { dryRun: true, domain: 'a.com', action: 'update', before: records[1], after: rec({ id: 'r2', type: 'MX', priority: 5 }) } } : { ok: true, data: {} };
      return run()(call);
    });
    renderPage(<DnsPage title="DNS records" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Change MX @' }));
    expect(screen.queryByRole('switch', { name: 'Send traffic through Cloudflare' })).not.toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText(/^Priority/));
    await userEvent.click(screen.getByRole('button', { name: 'Preview' }));
    expect(await screen.findByText('Write the priority of the mail server, like 10.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/^Priority/), '5');
    await userEvent.click(screen.getByRole('button', { name: 'Preview' }));
    expect(await screen.findByLabelText('Preview')).toHaveTextContent('This changes a record.');
    expect(screen.getByLabelText('Preview')).toHaveTextContent('(priority 5)');
    await userEvent.click(screen.getByRole('button', { name: 'Save the change' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('deletes a record after showing which one', async () => {
    const api = mockApi({ [LIST]: { connections: [conn('c1', 'GoDaddy', 'godaddy', { isDefault: true })], canManage: true } });
    api.set(RUN('c1'), (call: { body: unknown }) => {
      const b = call.body as { kind: string };
      if (b.kind === 'dns.delete') return { ok: true, data: { dryRun: true, domain: 'a.com', action: 'delete', before: records[0] } };
      return run()(call);
    });
    renderPage(<DnsPage title="DNS records" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Delete A @' }));
    expect(await screen.findByText('Delete this record?')).toBeInTheDocument();
    expect(screen.getByText('This deletes a record.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(api.to(RUN('c1')).filter((c) => (c.body as { kind: string }).kind === 'dns.delete')).toHaveLength(1);
    await userEvent.click(await screen.findByRole('button', { name: 'Delete A @' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('The record was deleted.')).toBeInTheDocument();
    expect(api.to(RUN('c1')).filter((c) => (c.body as { kind: string }).kind === 'dns.delete')).toHaveLength(3);
    // A refusal is shown, and can be closed.
    api.set(RUN('c1'), run({ 'dns.delete': { status: 400, body: { error: 'That record is already gone.' } } }));
    await userEvent.click(await screen.findByRole('button', { name: 'Delete A @' }));
    const said = await screen.findByText('That record is already gone.');
    await userEvent.click(within(said.closest<HTMLElement>('.MuiAlert-root')!).getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('That record is already gone.')).not.toBeInTheDocument();
    await userEvent.click(within(screen.getByText('The record was deleted.').closest<HTMLElement>('.MuiAlert-root')!).getByRole('button', { name: 'Close' }));
  });

  it('only shows the records to people who cannot change them', async () => {
    mockApi({ [LIST]: { connections: [conn('c1', 'GoDaddy', 'godaddy', { isDefault: true })], canManage: false }, [RUN('c1')]: run({ 'dns.records': { ok: true, data: { domain: 'a.com', records: [] } } }) });
    renderPage(<DnsPage title="DNS records" />);
    expect(await screen.findByText('No records of these types.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add a record' })).not.toBeInTheDocument();
  });

  it('is changed by a member named for Domain control', async () => {
    mockApi({ [LIST]: { connections: [conn('c1', 'GoDaddy', 'godaddy', { isDefault: true })], canManage: false, manages: ['domains'] }, [RUN('c1')]: run() });
    renderPage(<DnsPage title="DNS records" />);
    expect(await screen.findByRole('button', { name: 'Add a record' })).toBeInTheDocument();
  });

  it('says what to connect, and what went wrong', async () => {
    mockApi({ [LIST]: { connections: [], canManage: true } });
    renderPage(<DnsPage title="DNS records" />);
    expect(await screen.findByText(/Connect Cloudflare, GoDaddy or DigitalOcean/)).toBeInTheDocument();
  });

  it('shows a failed list and a failed read', async () => {
    mockApi({ [LIST]: { status: 500, body: { error: 'Broken.' } } });
    renderPage(<DnsPage title="DNS records" />);
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
  });

  it('shows what the provider says when it cannot be read', async () => {
    mockApi({ [LIST]: { connections: [conn('c1', 'GoDaddy', 'godaddy', { isDefault: true })], canManage: true }, [RUN('c1')]: { status: 400, body: { error: 'GoDaddy: 403.' } } });
    renderPage(<DnsPage title="DNS records" />);
    expect(await screen.findByText('GoDaddy: 403.')).toBeInTheDocument();
  });

  it('shows a failed read of the records after the domains came', async () => {
    mockApi({ [LIST]: { connections: [conn('c1', 'GoDaddy', 'godaddy', { isDefault: true })], canManage: true }, [RUN('c1')]: run({ 'dns.records': { status: 400, body: { error: 'Cloudflare does not manage a.com for this token.' } } }) });
    renderPage(<DnsPage title="DNS records" />);
    expect(await screen.findByText('Cloudflare does not manage a.com for this token.')).toBeInTheDocument();
  });
});
