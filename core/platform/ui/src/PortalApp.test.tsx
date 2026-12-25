import { render, screen, within, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { PortalApp } from './PortalApp.tsx';
import { definition, jsonResponse, record, session } from './test/fixtures.ts';
import type { Brand, PortalDefinition, SectionKind, Session } from './types.ts';

type Call = { url: string; init: RequestInit };

function mockServer(current: Session = session) {
  const calls: Call[] = [];
  const fetchMock = vi.fn(async (url: string, init: RequestInit = {}) => {
    calls.push({ url, init });
    const path = url.split('?')[0];
    if (path === '/api/session') return jsonResponse(current);
    if (path === '/api/o/acme/summary') {
      return jsonResponse({
        kpis: [{ id: 'open', label: 'Open deals', value: 12, format: 'number', hint: 'Not won yet' }, { id: 'rate', label: 'Win rate', value: 0.25, format: 'percent', hint: 'Won of all' }],
        charts: [{ id: 'by-stage', title: 'Deals by stage', description: 'Count per stage', type: 'bar', axis: 'category', labels: ['New', 'Won'], series: [{ key: 'count', label: 'Deals', data: [3, 1] }], format: 'number' }],
      });
    }
    if (path === '/api/o/acme/m/deals' && (init.method ?? 'GET') === 'GET') {
      return jsonResponse({ items: [record({ name: 'Big deal', stage: 'won', value: 5000, hot: true }, { source: 'hr.people:9' })], total: 1, page: 1, pageSize: 25 });
    }
    if (path === '/api/o/acme/m/deals' && init.method === 'POST') return jsonResponse(record({ name: 'New one', stage: 'new' }), 201);
    if (path === '/api/o/acme/m/deals/r1' && init.method === 'DELETE') return new Response(null, { status: 204 });
    if (path === '/api/o/acme/m/deals/r1/restore') return jsonResponse(record({ name: 'Big deal' }));
    if (path === '/api/o/acme/lists') return jsonResponse({ items: [] });
    return jsonResponse({ error: 'Not found' }, 404);
  });
  vi.stubGlobal('fetch', fetchMock);
  return calls;
}

const goTo = (path: string) => window.history.pushState({}, '', path);

describe('PortalApp', () => {
  beforeEach(() => goTo('/'));

  it('redirects / to the first organization and shows the overview', async () => {
    mockServer();
    render(<PortalApp definition={definition} />);
    expect(await screen.findByText('Open deals')).toBeInTheDocument();
    expect(window.location.pathname).toBe('/o/acme');
    expect(screen.getByText('Deals by stage')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Acme Corp' })).toHaveAccessibleDescription('Switch organization');
    expect(screen.getByRole('link', { name: 'dashapp.cloud website' })).toHaveAttribute('href', 'https://dashapp.cloud/');
  });

  it('shows the results of the header search on a page of every organization, and opens the record a result names', async () => {
    mockServer();
    const fetchMock = vi.mocked(fetch);
    const before = fetchMock.getMockImplementation()!;
    fetchMock.mockImplementation(async (url, init) => {
      const path = String(url).split('?')[0]!;
      if (path.endsWith('/search')) return jsonResponse({ portal: { id: 'crm', name: 'CRM' }, query: 'big', pages: [], records: [], modules: [], truncated: false });
      if (path === '/api/o/acme/m/deals/r1') return jsonResponse(record({ name: 'Big deal', stage: 'won' }));
      return before(url, init);
    });
    goTo('/o/acme/global-search?q=big');
    const { unmount } = render(<PortalApp definition={definition} />);
    expect(await screen.findByRole('heading', { name: 'Search results' })).toBeInTheDocument();
    await waitFor(() => expect(document.title).toBe('Search results · Acme Corp · CRM · DashApp'));
    expect(fetchMock.mock.calls.some(([url]) => String(url).startsWith('/api/o/acme/search?q=big'))).toBe(true);
    unmount();
    goTo('/o/acme/deals?openRecord=deals%3Ar1');
    render(<PortalApp definition={definition} />);
    expect(await screen.findByDisplayValue('Big deal')).toBeInTheDocument();
  });

  it('says when the plan of an organization keeps the portal closed, and shows the way to whoever can change it', async () => {
    const stopped = { slug: 'shut', name: 'Shut Ltd', plan: 'Start', ended: true, role: 'owner' };
    mockServer({ ...session, orgs: [], stopped: [stopped] });
    const { unmount } = render(<PortalApp definition={definition} />);
    expect(await screen.findByRole('heading', { name: 'The plan has ended' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the plan' })).toHaveAttribute('href', expect.stringMatching(/\/my-organizations\/shut\/plan$/));
    unmount();
    goTo('/o/shut');
    mockServer({ ...session, stopped: [{ ...stopped, ended: false, role: 'member' }] });
    render(<PortalApp definition={definition} />);
    expect(await screen.findByText(/CRM is not in the Start plan of Shut Ltd\. Ask an owner or admin/)).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Open the plan' })).toBeNull();
  });

  it('shows the organization as its brand says', async () => {
    const brand: Brand = {
      name: 'Acme Studio', tagline: '', emailFooter: '', supportEmail: '', supportPhone: '', primary: '#0b5cad', accent: '', primaryDark: '', accentDark: '',
      website: '', termsUrl: 'https://acme.com/terms', privacyUrl: '', colorMode: 'system', tokens: { light: {}, dark: {} }, logo: '/brand/l', logoDark: null, favicon: null, emailLogo: null,
    };
    mockServer({ ...session, orgs: session.orgs.map((org) => ({ ...org, brand })) });
    goTo('/o/acme');
    render(<PortalApp definition={definition} />);
    expect(await screen.findByRole('button', { name: 'Acme Studio' })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Acme Studio logo' })).toHaveAttribute('src', '/brand/l');
    expect(screen.getByRole('link', { name: 'Terms' })).toHaveAttribute('href', 'https://acme.com/terms');
    await waitFor(() => expect(document.title).toBe('Acme Studio · CRM · DashApp'));
    expect(document.head.textContent).toContain('--dash-button:#0b5cad');
  });

  it('puts the portal’s own part in the header of every page of an organization', async () => {
    mockServer();
    goTo('/o/acme/deals');
    const { unmount } = render(<PortalApp definition={definition} custom={{ header: ({ title }) => <button type="button">Bell of {title}</button> }} />);
    expect(within(await screen.findByRole('banner')).getByRole('button', { name: 'Bell of CRM' })).toBeInTheDocument();
    unmount();
    goTo('/o/umbrella/deals');
    render(<PortalApp definition={definition} custom={{ header: () => <p>Never</p> }} />);
    expect(await screen.findByText('Organization not found')).toBeInTheDocument();
    expect(screen.queryByText('Never')).not.toBeInTheDocument();
  });

  it('says so when the user has no organization', async () => {
    mockServer({ ...session, orgs: [] });
    render(<PortalApp definition={definition} />);
    expect(await screen.findByText('No organization yet')).toBeInTheDocument();
  });

  it('shows a not-found panel for an unknown organization', async () => {
    mockServer();
    goTo('/o/umbrella/deals');
    render(<PortalApp definition={definition} />);
    expect(await screen.findByText('Organization not found')).toBeInTheDocument();
  });

  it('opens the lists for owners and admins only', async () => {
    const withLists: PortalDefinition = { ...definition, sections: [...definition.sections, { id: 'lists', label: 'Lists', kind: 'lists' }] };
    mockServer();
    goTo('/o/acme/lists');
    const { unmount } = render(<PortalApp definition={withLists} />);
    expect(await screen.findByText(/The choices Acme Corp uses/)).toBeInTheDocument();
    unmount();
    goTo('/o/globex/lists');
    render(<PortalApp definition={withLists} />);
    expect(await screen.findByRole('button', { name: 'Globex' })).toBeInTheDocument();
    expect(screen.queryByText('Lists')).not.toBeInTheDocument();
  });

  it('lists records, creates one and deletes with undo', async () => {
    const calls = mockServer();
    const user = userEvent.setup();
    goTo('/o/acme/deals');
    render(<PortalApp definition={definition} />);
    const table = await screen.findByRole('table', { name: 'Deals' });
    expect(within(table).getByText('Big deal')).toBeInTheDocument();
    expect(within(table).getByText('from HR')).toBeInTheDocument();
    expect(calls.some((c) => c.url === '/api/o/acme/m/deals?sort=updatedAt&dir=desc&page=1&pageSize=25')).toBe(true);

    await user.click(screen.getByRole('button', { name: 'New deal' }));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Name is required')).toBeInTheDocument();
    await user.type(screen.getByRole('textbox', { name: /^Name/ }), 'New one');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Saved “New one”.')).toBeInTheDocument();
    const post = calls.find((c) => c.init.method === 'POST');
    expect(JSON.parse(String(post?.init.body))).toEqual({ values: { name: 'New one', stage: 'new', value: null, hot: false } });

    await user.click(within(table).getByRole('button', { name: 'Delete deal' }));
    expect(calls.some((c) => c.init.method === 'DELETE' && c.url === '/api/o/acme/m/deals/r1?version=1')).toBe(true);
    await user.click(await screen.findByRole('button', { name: 'Undo' }));
    expect(await screen.findByText('Restored “Big deal”.')).toBeInTheDocument();
  });
});

describe('PortalApp sections and loading states', () => {
  beforeEach(() => goTo('/'));

  const wide: PortalDefinition = {
    ...definition,
    sections: [
      { id: 'overview', label: 'Overview', kind: 'overview' },
      { id: 'deals', label: 'Deals', kind: 'module', module: 'deals' },
      { id: 'report', label: 'Report', kind: 'custom' },
      { id: 'missing', label: 'Missing page', kind: 'custom' },
      { id: 'broken', label: 'Broken', kind: 'module', module: 'nope' },
      { id: 'members', label: 'Members', kind: 'members' },
      { id: 'logs', label: 'Logs', kind: 'events' },
      { id: 'activity', label: 'Activity', kind: 'activity' },
      { id: 'future', label: 'Future', kind: 'later' as SectionKind },
    ],
  };
  const custom = {
    report: ({ title }: { title: string }) => <h2>{`Custom ${title}`}</h2>,
  };

  it.each([
    ['/o/acme/report', 'Custom Report'],
    // A section owns everything under it (detail pages and their tabs).
    ['/o/acme/report/r42/notes', 'Custom Report'],
    ['/o/acme/missing', 'This portal has no page for “Missing page”.'],
    ['/o/acme/broken', 'This section points at a module that does not exist.'],
  ])('opens %s', async (path, text) => {
    mockServer();
    goTo(path);
    render(<PortalApp definition={wide} custom={custom} />);
    expect(await screen.findByText(text)).toBeInTheDocument();
  });

  it.each([['/o/acme/members', 'Members'], ['/o/acme/logs', 'Logs'], ['/o/acme/activity', 'Activity']])('opens the built-in page %s', async (path, title) => {
    mockServer();
    goTo(path);
    render(<PortalApp definition={wide} />);
    expect(await screen.findByRole('heading', { level: 1, name: title })).toBeInTheDocument();
    await waitFor(() => expect(document.title).toBe(`${title} · Acme Corp · CRM · DashApp`));
  });

  it('shows nothing for a section kind it does not know', async () => {
    mockServer();
    goTo('/o/acme/future');
    render(<PortalApp definition={wide} />);
    await screen.findByRole('button', { name: 'Acme Corp' });
    await waitFor(() => expect(document.title).toBe('Future · Acme Corp · CRM · DashApp'));
    expect(screen.queryByRole('heading', { level: 1 })).not.toBeInTheDocument();
  });

  it('keeps the menu when a page breaks, so people can go on', async () => {
    mockServer();
    vi.spyOn(console, 'error').mockImplementation(() => undefined);
    goTo('/o/acme/report');
    render(<PortalApp definition={wide} custom={{ report: () => { throw new Error('odd data'); } }} />);
    expect(await screen.findByText('This panel could not be shown: odd data')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('link', { name: 'Missing page' }));
    expect(await screen.findByText('This portal has no page for “Missing page”.')).toBeInTheDocument();
  });

  it('lets a portal draw its own overview', async () => {
    mockServer();
    render(<PortalApp definition={wide} custom={{ overview: ({ title }) => <h2>{`Own ${title}`}</h2> }} />);
    expect(await screen.findByText('Own Overview')).toBeInTheDocument();
    await waitFor(() => expect(document.title).toBe('Acme Corp · CRM · DashApp'));
  });

  it('goes to the overview for a section it does not have, and home for other paths', async () => {
    mockServer();
    goTo('/o/acme/nowhere');
    render(<PortalApp definition={definition} />);
    expect(await screen.findByText('Open deals')).toBeInTheDocument();
    expect(window.location.pathname).toBe('/o/acme');
  });

  it('sends unknown paths home', async () => {
    mockServer();
    goTo('/somewhere/else');
    render(<PortalApp definition={definition} />);
    expect(await screen.findByText('Open deals')).toBeInTheDocument();
    expect(window.location.pathname).toBe('/o/acme');
  });

  it('asks a user with no organizations to be invited when the address names one', async () => {
    mockServer({ ...session, orgs: [] });
    goTo('/o/acme');
    render(<PortalApp definition={definition} />);
    expect(await screen.findByText('You have no organizations yet. Ask your administrator to invite you.')).toBeInTheDocument();
  });

  it('says it is going to sign in on 401', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => jsonResponse({ error: 'Sign in' }, 401)));
    render(<PortalApp definition={definition} />);
    expect(await screen.findByText('Taking you to sign in…')).toBeInTheDocument();
  });

  it('shows a loading spinner, then an error that can be retried', async () => {
    let fail = true;
    vi.stubGlobal('fetch', vi.fn(async (url: string) => {
      if (url === '/api/session') return fail ? jsonResponse({ error: 'Down for maintenance' }, 503) : jsonResponse(session);
      return jsonResponse({ kpis: [], charts: [] });
    }));
    render(<PortalApp definition={definition} />);
    expect(screen.getByRole('progressbar', { name: 'Loading CRM' })).toBeInTheDocument();
    expect(await screen.findByText('Could not open CRM: Down for maintenance')).toBeInTheDocument();
    fail = false;
    await userEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await screen.findByRole('button', { name: 'Acme Corp' })).toBeInTheDocument();
  });
});
