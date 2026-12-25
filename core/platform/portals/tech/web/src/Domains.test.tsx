import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { Compare, Expiry, Live, Registration } from './api.ts';
import { Certificates, Domains, PortMapping, StagingHosts } from './Domains.tsx';
import { emptyPage, M, options, TECH } from './fixtures.ts';

const domains = [{ id: 'd1', domain: 'example.com' }];
const compare: Compare = {
  productionCount: 3, stagingCount: 1, matched: 0, missingStaging: 1, missingProduction: 0, differs: 1, inSync: false,
  pairedTypes: ['A', 'AAAA', 'CNAME'], types: [],
  pairs: [
    { id: 'A|api', type: 'A', name: 'api', host: 'api.example.com', stagingName: 'staging.api', stagingHost: 'staging.api.example.com', productionValues: ['10.0.0.3'], stagingValues: [], ttl: 600, state: 'missing-staging', fixable: true },
    { id: 'A|app', type: 'A', name: 'app', host: 'app.example.com', stagingName: 'staging.app', stagingHost: 'staging.app.example.com', productionValues: ['10.0.0.1'], stagingValues: ['10.9.9.9'], ttl: 600, state: 'value-differs', fixable: true },
  ],
};

describe('Staging hosts', () => {
  it('compares a domain and syncs one host', async () => {
    const api = mockApi({
      [`GET ${TECH}/dns/staging`]: (call: { query: URLSearchParams }) => (call.query.get('domain') ? { domains, domain: domains[0], compare } : { domains, compare: null }),
      [`POST ${TECH}/dns/staging/sync`]: { updated: 0, created: 1, removed: 0 },
      [`POST ${TECH}/dns/staging/sync-all`]: { hosts: 2 },
    });
    renderPage(<StagingHosts title="Staging hosts" />, options());
    await userEvent.click(await screen.findByLabelText('Domain'));
    await userEvent.click(await screen.findByRole('option', { name: 'example.com' }));
    const table = await screen.findByRole('table', { name: 'Hosts' });
    const api1 = within(table).getByText('api.example.com').closest('tr')!;
    expect(within(api1).getByText('No staging')).toBeInTheDocument();
    await userEvent.click(within(api1).getByRole('button', { name: 'Sync staging' }));
    expect(await screen.findByText(/staging\.api\.example\.com now matches production/)).toBeInTheDocument();
    expect(api.to(`POST ${TECH}/dns/staging/sync`)[0]?.body).toEqual({ domain: 'd1', type: 'A', name: 'api' });
    await userEvent.click(screen.getByRole('button', { name: 'Sync all 2' }));
    expect(await screen.findByText('2 hosts now match production.')).toBeInTheDocument();
    expect(api.to(`POST ${TECH}/dns/staging/sync-all`)[0]?.body).toEqual({ domain: 'd1' });
  });
});

describe('Port mapping', () => {
  it('lists each host with where it goes', async () => {
    mockApi({ [`GET ${TECH}/dns/routes`]: { routes: [{ id: 'r1', domain: 'api.example.com', location: '/', target: 'http://127.0.0.1:4000', host: '127.0.0.1', port: 4000, tls: true }] } });
    renderPage(<PortMapping title="Port mapping" />, options());
    expect(await screen.findByText('http://127.0.0.1:4000')).toBeInTheDocument();
    expect(screen.getByText('4000')).toBeInTheDocument();
  });

  it('says when nothing is mapped', async () => {
    mockApi({ [`GET ${TECH}/dns/routes`]: { routes: [] } });
    renderPage(<PortMapping title="Port mapping" />, options());
    expect(await screen.findByText('No DNS record has a proxy target yet.')).toBeInTheDocument();
  });
});

describe('Certificates', () => {
  it('flags what needs renewing now', async () => {
    const expiry: Expiry = {
      today: '2026-12-12',
      certificates: [{ id: 'c1', name: 'app.example.com', expiresOn: '2026-12-11', daysLeft: -1, level: 'expired', autoRenew: true, renewWarning: false }],
      domains: [{ id: 'd1', name: 'example.com', expiresOn: '2026-12-22', daysLeft: 10, level: 'critical', autoRenew: false, renewWarning: true }],
    };
    mockApi({ [`GET ${TECH}/expiry`]: expiry, [`GET ${M}/ssl-certificates`]: emptyPage });
    renderPage(<Certificates title="SSL certificates" />, options());
    expect(await screen.findByText('2 certificates or domains need renewing now.')).toBeInTheDocument();
    expect(screen.getByText('Expired 1 days ago')).toBeInTheDocument();
    expect(screen.getByText('10 days left')).toBeInTheDocument();
    expect(screen.getByText('Off: renew by hand')).toBeInTheDocument();
  });
});

describe('Domains overview', () => {
  it('shows what the internet says about each domain, and looks again', async () => {
    const base = { level: 'healthy' as const, autoRenew: true, renewWarning: false };
    const live: Live = { checkedAt: '2026-12-19T10:00:00Z', status: 200, error: null, certificate: { issuer: 'Example CA', validTo: '2027-03-01T00:00:00Z', daysLeft: 72 }, registryEnds: '2027-05-01', registrar: 'Example Names', registryError: null };
    const expiry: Expiry = {
      today: '2026-12-19', certificates: [],
      domains: [
        { ...base, id: 'd1', name: 'example.com', expiresOn: '2027-05-01', daysLeft: 133, live },
        { ...base, id: 'd2', name: 'old.example', expiresOn: null, daysLeft: null, live: { ...live, status: null, error: 'It could not be found.', certificate: null, registryEnds: null, registrar: null, registryError: 'The registry does not answer.' } },
        { ...base, id: 'd3', name: 'new.example', expiresOn: null, daysLeft: null },
      ],
    };
    const api = mockApi({ [`GET ${TECH}/expiry`]: expiry, [`GET ${M}/domains`]: emptyPage, [`POST ${TECH}/domains/check`]: { checked: 3 } });
    renderPage(<Domains title="Domains" />, options());
    const row = async (name: string) => within((await screen.findByText(name)).closest('tr')!);
    expect((await row('example.com')).getByText('Answers 200')).toBeInTheDocument();
    expect((await row('example.com')).getByText('72 days left')).toBeInTheDocument();
    expect((await row('old.example')).getByText('It could not be found.')).toBeInTheDocument();
    expect((await row('old.example')).getByText('The registry does not answer.')).toBeInTheDocument();
    expect((await row('old.example')).getByText('None seen')).toBeInTheDocument();
    expect((await row('new.example')).getByText('Not checked yet')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Check now' }));
    expect(await screen.findByText('Checked.')).toBeInTheDocument();
    expect(api.to(`GET ${TECH}/expiry`)).toHaveLength(2);
  });
});

describe('The registration of a domain', () => {
  const base = { level: 'healthy' as const, autoRenew: true, renewWarning: false, expiresOn: '2027-05-01', daysLeft: 133 };
  const registration: Registration = {
    states: ['client transfer prohibited'], locked: true, transferProtected: true, deleteProtected: false, private: true, after: null, signed: false, nameservers: ['ns1.example.net'], registeredOn: '2020-01-01', changedOn: null,
    contacts: [{ role: 'Registrant', name: null, company: 'Acme', email: null, phone: null, address: null, hidden: true }, { role: 'Admin', name: null, company: null, email: null, phone: null, address: null, hidden: true }],
  };
  const live: Live = { checkedAt: '2026-12-19T10:00:00Z', status: 200, error: null, certificate: null, registryEnds: '2027-05-01', registrar: 'Example Names', registryError: null };

  it('shows its lock, its dates and who it names', async () => {
    const open = { ...registration, states: [], locked: false, transferProtected: false, private: null, signed: null, contacts: [], after: 'It has run out.' };
    mockApi({
      [`GET ${TECH}/expiry`]: { today: '2026-12-19', certificates: [], domains: [{ ...base, id: 'd1', name: 'safe.example', live: { ...live, registration } }, { ...base, id: 'd2', name: 'open.example', live: { ...live, registrar: null, registration: open } }] },
      [`GET ${M}/domains`]: emptyPage,
    });
    renderPage(<Domains title="Domains" />, options());
    await userEvent.click(await screen.findByRole('button', { name: 'Registration of safe.example' }));
    const safe = within(await screen.findByRole('dialog', { name: 'safe.example' }));
    expect(safe.getByText('2027-05-01 (133 days left)')).toBeInTheDocument();
    expect(safe.getByText('Acme')).toBeInTheDocument();
    expect(safe.getByText('Hidden from the public.')).toBeInTheDocument();
    await userEvent.click(safe.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Registration of open.example' }));
    const free = within(await screen.findByRole('dialog', { name: 'open.example' }));
    expect(free.getByText('It has run out.')).toBeInTheDocument();
    expect(free.getByText(/Nothing stops a move/)).toBeInTheDocument();
    expect(free.getByText('The registry names nobody')).toBeInTheDocument();
    expect(free.getByText(/registry does not name them/)).toBeInTheDocument();
  });
});

describe('Domains: every state', () => {
  const fail = { status: 500, body: { error: 'DNS service down' } };

  it('shows each page’s load failure', async () => {
    mockApi({ [`GET ${TECH}/dns/staging`]: fail, [`GET ${TECH}/dns/routes`]: fail, [`GET ${TECH}/expiry`]: fail });
    for (const page of [<StagingHosts key="s" title="Staging hosts" />, <PortMapping key="p" title="Port mapping" />, <Certificates key="c" title="SSL certificates" />]) {
      const { unmount } = renderPage(page, options());
      expect(await screen.findByText('DNS service down')).toBeInTheDocument();
      unmount();
    }
  });

  it('asks for a domain first when there is none', async () => {
    mockApi({ [`GET ${TECH}/dns/staging`]: { domains: [], compare: null } });
    renderPage(<StagingHosts title="Staging hosts" />, options());
    expect(await screen.findByText('Add a domain and its DNS records first.')).toBeInTheDocument();
  });

  it('says when staging matches, lists hosts with no values, and shows a failed sync', async () => {
    const synced: Compare = {
      ...compare, matched: 1, missingStaging: 0, differs: 0, inSync: true,
      pairs: [
        { ...compare.pairs[0]!, id: 'A|www', host: 'www.example.com', stagingHost: 'staging.www.example.com', productionValues: [], stagingValues: ['10.0.0.5'], state: 'missing-production', fixable: true },
        { ...compare.pairs[1]!, state: 'matched', stagingValues: ['10.0.0.1'] },
      ],
    };
    mockApi({
      [`GET ${TECH}/dns/staging`]: (call: { query: URLSearchParams }) => ({ domains, compare: call.query.get('domain') ? synced : null }),
      [`POST ${TECH}/dns/staging/sync`]: { status: 502, body: { error: 'The DNS provider refused the change.' } },
    });
    renderPage(<StagingHosts title="Staging hosts" />, options());
    await userEvent.click(await screen.findByLabelText('Domain'));
    await userEvent.click(await screen.findByRole('option', { name: 'example.com' }));
    expect(await screen.findByText('Staging matches production for every A, AAAA, CNAME host.')).toBeInTheDocument();
    const table = screen.getByRole('table', { name: 'Hosts' });
    const www = within(table).getByText('www.example.com').closest('tr')!;
    expect(within(www).getByText('—')).toBeInTheDocument();
    const app = within(table).getByText('app.example.com').closest('tr')!;
    expect(within(app).queryByRole('button', { name: 'Sync staging' })).not.toBeInTheDocument();
    await userEvent.click(within(www).getByRole('button', { name: 'Sync staging' }));
    const alert = await screen.findByText('The DNS provider refused the change.');
    await userEvent.click(within(alert.closest('[role="alert"]') as HTMLElement).getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('The DNS provider refused the change.')).not.toBeInTheDocument();
  });

  it('says when a domain has no records to pair', async () => {
    mockApi({ [`GET ${TECH}/dns/staging`]: (call: { query: URLSearchParams }) => ({ domains, compare: call.query.get('domain') ? { ...compare, pairs: [], pairedTypes: ['A'] } : null }) });
    renderPage(<StagingHosts title="Staging hosts" />, options());
    await userEvent.click(await screen.findByLabelText('Domain'));
    await userEvent.click(await screen.findByRole('option', { name: 'example.com' }));
    expect(await screen.findByText('This domain has no A records.')).toBeInTheDocument();
  });

  it('shows a mapping without a port or TLS', async () => {
    mockApi({ [`GET ${TECH}/dns/routes`]: { routes: [{ id: 'r1', domain: 'old.example.com', location: '/', target: 'http://legacy', host: null, port: null, tls: false }] } });
    renderPage(<PortMapping title="Port mapping" />, options());
    const row = (await screen.findByText('http://legacy')).closest('tr')!;
    expect(within(row).getByText('—')).toBeInTheDocument();
    expect(within(row).getByText('Plain')).toBeInTheDocument();
  });

  it('words one urgent item, today, no date and auto-renew', async () => {
    const expiry: Expiry = {
      today: '2026-12-12',
      certificates: [
        { id: 'c1', name: 'app.example.com', expiresOn: '2026-12-12', daysLeft: 0, level: 'critical', autoRenew: true, renewWarning: false },
        { id: 'c2', name: 'new.example.com', expiresOn: null, daysLeft: null, level: 'unknown', autoRenew: false, renewWarning: false },
      ],
      domains: [],
    };
    mockApi({ [`GET ${TECH}/expiry`]: expiry, [`GET ${M}/ssl-certificates`]: emptyPage });
    renderPage(<Certificates title="SSL certificates" />, options());
    expect(await screen.findByText('1 certificate or domain needs renewing now.')).toBeInTheDocument();
    expect(screen.getByText('Expires today')).toBeInTheDocument();
    const undated = screen.getByText('new.example.com').closest('tr')!;
    expect(within(undated).getByText('No date', { selector: 'td' })).toBeInTheDocument();
    expect(within(undated).getByText('—')).toBeInTheDocument();
    expect(within(undated).getByText('Off')).toBeInTheDocument();
    expect(within(screen.getByText('app.example.com').closest('tr')!).getByText('On')).toBeInTheDocument();
    expect(screen.getByText('Nothing to track yet.')).toBeInTheDocument();
  });

  it('shows no alarm when nothing is urgent', async () => {
    mockApi({ [`GET ${TECH}/expiry`]: { today: '2026-12-12', certificates: [], domains: [] }, [`GET ${M}/ssl-certificates`]: emptyPage });
    renderPage(<Certificates title="SSL certificates" />, options());
    expect(await screen.findAllByText('Nothing to track yet.')).toHaveLength(2);
    expect(screen.queryByText(/renewing now/)).not.toBeInTheDocument();
  });
});
