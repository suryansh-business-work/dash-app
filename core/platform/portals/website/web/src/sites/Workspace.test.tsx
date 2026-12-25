import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { DesignDocument, SearchEngines } from '../api.ts';
import { API, admin, M, member, page, R, site } from '../fixtures.ts';
import { usesText } from './ComponentsTab.tsx';
import { Sites } from './Sites.tsx';

vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), CodeEditor: (await import('../test/stubs.tsx')).CodeEditor }));
vi.setConfig({ testTimeout: 30_000 });

const home = record({ title: 'Home', path: '/', site: 's1', kind: 'page', status: 'published' }, { id: 'p1', version: 3 });
const about = record({ title: 'About', path: '/about', site: 's1', kind: 'page', status: 'draft', showHeader: false }, { id: 'p2', version: 2 });
const head = record({ name: 'Top bar', key: 'top-bar', kind: 'header', site: 's1', status: 'published' }, { id: 'f1', version: 1 });
const foot = record({ name: 'Bottom', key: 'bottom', kind: 'footer', site: 's1', status: 'draft', category: 'Bars' }, { id: 'f2', version: 1 });
const versions = [{ version: 2, publishedAt: '2026-12-09T10:00:00Z', publishedBy: 'asha@acme.com' }];
const doc = (rec = home): DesignDocument => ({
  record: rec, draft: { blocks: '[]', html: '', css: '', js: '' }, headHtml: '<meta name="a">', published: null, updatedAt: null, versions,
  site: { css: '', fontsHref: null, fontUrls: [] }, components: [], canEditCode: true,
});
const base = { [`GET ${M('sites')}`]: page([site]), [`GET ${M('pages')}`]: page([about, home]), [`GET ${M('fragments')}`]: page([head, foot]) };
const open = (path = '/o/acme', who = admin) => renderPage(<Sites title="Sites" />, { ...who, path });
const pick = async (name: string, action: string) => {
  await userEvent.click(await screen.findByRole('button', { name: `${name} actions` }));
  await userEvent.click(await screen.findByRole('menuitem', { name: action }));
};
const gone = () => vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
const answer = async (label: string) => {
  await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: label }));
  await gone();
};
const type = (box: HTMLElement, label: string | RegExp, value: string) => fireEvent.change(within(box).getByLabelText(label), { target: { value } });
const choose = async (box: HTMLElement, option: string) => {
  await userEvent.click(box);
  await userEvent.click(screen.getByRole('option', { name: option }));
};

describe('Site cards', () => {
  const lab = record({ name: 'Lab', key: 'lab', active: false }, { id: 's2', version: 5 });

  it('counts what each site holds, finds a site and opens it live', async () => {
    mockApi({
      [`GET ${M('sites')}`]: page([site, lab]),
      [`GET ${API}/sites-overview`]: { sites: {
        s1: { pages: 4, published: 3, components: 1, entries: 2, links: 0, lastPublishedAt: '2026-12-09T10:00:00Z' },
        s2: { pages: 1, published: 0, components: 0, entries: 1, links: 0, lastPublishedAt: null },
      } },
    });
    open();
    expect(await screen.findByText(/4 pages \(3 live\), 1 component, 2 entries/)).toBeInTheDocument();
    expect(screen.getByText('Last published 9 Dec 2026')).toBeInTheDocument();
    expect(screen.getByText(/1 page \(0 live\), 0 components, 1 entry/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Visit' })).toHaveAttribute('href', 'https://acme.com');
    await userEvent.type(screen.getByLabelText('Search sites'), 'lab');
    expect(screen.queryByRole('button', { name: 'Open Acme' })).not.toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Search sites'), 'x');
    expect(screen.getByText('No site matches.')).toBeInTheDocument();
  });

  it('deletes an empty site after asking, and says why a full one stays', async () => {
    const full = { status: 422, body: { error: 'Delete what this site holds first: 2 pages.' } };
    const api = mockApi({ [`GET ${M('sites')}`]: page([site]), [`DELETE ${R('sites', 's1')}`]: full });
    open();
    await pick('Acme', 'Delete');
    await answer('Delete');
    expect(await screen.findByText('Delete what this site holds first: 2 pages.')).toBeInTheDocument();
    api.set(`DELETE ${R('sites', 's1')}`, { status: 204 });
    api.set(`GET ${M('sites')}`, page([]));
    await pick('Acme', 'Delete');
    await answer('Delete');
    expect(await screen.findByText('No sites yet. Add one to start building pages.')).toBeInTheDocument();
  });
});

describe('Site settings', () => {
  it('sets the header and footer and how the site looks elsewhere', async () => {
    const api = mockApi({ ...base, [`PUT ${R('sites', 's1')}`]: site });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Settings' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Header and footer' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Search and shared links' }));
    await vi.waitFor(async () => {
      await userEvent.click(within(dialog).getByRole('combobox', { name: 'Header' }));
      await userEvent.click(screen.getByRole('option', { name: 'Top bar' }));
    }, { timeout: 10_000 });
    await choose(within(dialog).getByRole('combobox', { name: 'Footer' }), 'Bottom');
    await choose(within(dialog).getByRole('combobox', { name: /^Card on X/ }), 'Large picture');
    type(dialog, 'Structured data (JSON-LD)', '{oops');
    type(dialog, 'Paths search engines should skip', 'thanks');
    type(dialog, 'Share image', 'nope');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    for (const message of ['This is not valid JSON', 'Start each path with /, like /thank-you', 'Use an http(s) link']) expect(within(dialog).getByText(message)).toBeInTheDocument();
    type(dialog, 'Structured data (JSON-LD)', '{"@type":"Organization"}');
    type(dialog, 'Paths search engines should skip', '/thanks, /internal /thanks');
    type(dialog, 'Share image', 'https://acme.com/og.png');
    type(dialog, 'Written in', 'en');
    type(dialog, 'Also shown in', 'HI, de_AT');
    type(dialog, 'Share title', 'Acme');
    type(dialog, 'Share description', 'We make things');
    type(dialog, 'SEO title', 'Acme');
    type(dialog, 'SEO description', 'Things');
    type(dialog, 'Keywords', 'things');
    type(dialog, 'Favicon address', 'https://acme.com/i.png');
    await userEvent.click(within(dialog).getByLabelText('Site is live'));
    await userEvent.click(within(dialog).getByLabelText('Hide the whole site from search engines'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await gone();
    expect((api.to(`PUT ${R('sites', 's1')}`)[0]!.body as { values: unknown }).values).toMatchObject({
      headerFragment: 'f1', footerFragment: 'f2', twitterCard: 'summary-large-image', jsonLd: '{"@type":"Organization"}', blockedPaths: ['/thanks', '/internal'],
      ogImageUrl: 'https://acme.com/og.png', ogTitle: 'Acme', ogDescription: 'We make things', seoTitle: 'Acme', seoDescription: 'Things', keywords: 'things',
      faviconUrl: 'https://acme.com/i.png', active: false, hideFromSearch: true, language: 'en', markets: ['hi', 'de-at'],
    });
  });

  it('says when the components cannot load', async () => {
    mockApi({ ...base, [`GET ${M('fragments')}`]: { status: 500, body: { error: 'Components are unavailable' } } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Settings' }));
    expect(await screen.findByText('Components are unavailable')).toBeInTheDocument();
  });
});

describe('Pages', () => {
  it('finds pages by name, address and status', async () => {
    mockApi(base);
    open('/o/acme?site=s1');
    await userEvent.type(await screen.findByLabelText('Search pages'), '/abo');
    expect(screen.getByText('About')).toBeInTheDocument();
    expect(screen.queryByText('Home')).not.toBeInTheDocument();
    await choose(screen.getByRole('combobox', { name: 'Status' }), 'Published');
    expect(screen.getByText('No page matches.')).toBeInTheDocument();
  });

  it('publishes, unpublishes and deletes after asking', async () => {
    const D = `${API}/documents/pages`;
    const api = mockApi({ ...base, [`POST ${D}/p2/publish`]: {}, [`POST ${D}/p1/unpublish`]: {}, [`DELETE ${R('pages', 'p2')}`]: { status: 204 } });
    open('/o/acme?site=s1');
    await pick('About', 'Publish');
    await answer('Cancel');
    expect(api.to(`POST ${D}/p2/publish`)).toHaveLength(0);
    await pick('About', 'Publish');
    await answer('Publish');
    expect(await screen.findByText('About is live')).toBeInTheDocument();
    await pick('Home', 'Unpublish');
    await answer('Unpublish');
    expect(await screen.findByText('Home is off the site')).toBeInTheDocument();
    await pick('Home', 'Delete');
    expect(await screen.findByText('It is live: visitors stop seeing it.')).toBeInTheDocument();
    await answer('Cancel');
    await pick('About', 'Delete');
    await answer('Delete');
    expect(await screen.findByText('About is deleted')).toBeInTheDocument();
    expect(api.to(`DELETE ${R('pages', 'p2')}`)[0]!.query.get('version')).toBe('2');
  });

  it('changes a page’s settings and its head code', async () => {
    const P = `${API}/documents/pages/p2`;
    const api = mockApi({ ...base, [`GET ${P}`]: doc(about), [`PUT ${P}/head`]: {}, [`PUT ${R('pages', 'p2')}`]: about });
    open('/o/acme?site=s1');
    await pick('About', 'Settings');
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Search engines' }));
    const result = within(dialog).getByRole('region', { name: 'Search result' });
    expect(within(result).getByText('acme.com/about')).toBeInTheDocument();
    expect(within(result).getByText('No description: search engines pick a line from the page.')).toBeInTheDocument();
    type(dialog, /^Title/, '');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(within(dialog).getByText('Give the page a title')).toBeInTheDocument();
    type(dialog, /^Title/, 'About us');
    expect(within(result).getByText('About us')).toBeInTheDocument();
    type(dialog, 'SEO title', 'Who we are');
    type(dialog, 'SEO description', 'Meet the team');
    expect(within(result).getByText('Who we are')).toBeInTheDocument();
    expect(within(dialog).getByText('13 of 170 characters')).toBeInTheDocument();
    type(dialog, /^Address/, '/about-us');
    type(dialog, 'Canonical address', 'https://acme.com/about-us');
    type(dialog, 'Keywords', 'team');
    type(dialog, 'Share title', 'Us');
    type(dialog, 'Share description', 'The team');
    type(dialog, 'Share image', 'https://acme.com/us.png');
    type(dialog, 'Owner', 'Meera');
    type(dialog, 'Last reviewed', '2026-12-01');
    type(dialog, 'Structured data (JSON-LD)', '{}');
    for (const toggle of ['Show the header', 'Show the footer', 'In the navigation', 'Hide this page from search engines']) await userEvent.click(within(dialog).getByLabelText(toggle));
    await vi.waitFor(() => expect(within(dialog).getByLabelText('Code in the head')).toHaveValue('<meta name="a">'));
    type(dialog, 'Code in the head', '<meta name="b">');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await gone();
    expect(api.to(`PUT ${P}/head`)[0]!.body).toEqual({ headHtml: '<meta name="b">' });
    expect(api.to(`PUT ${R('pages', 'p2')}`)[0]!.body).toMatchObject({ version: 2, values: {
      title: 'About us', path: '/about-us', seoTitle: 'Who we are', metaDescription: 'Meet the team', canonicalUrl: 'https://acme.com/about-us', keywords: 'team', ogTitle: 'Us', ogDescription: 'The team',
      ogImageUrl: 'https://acme.com/us.png', owner: 'Meera', lastReviewed: '2026-12-01', jsonLd: '{}', showHeader: true, showFooter: false, inNavigation: true, noindex: true, status: 'draft',
    } });
  });

  it('keeps head code from members, and falls back to the site’s words', async () => {
    const bare = record({ name: 'Bare', key: 'bare', seoDescription: 'All about Bare' }, { id: 's1' });
    const api = mockApi({ ...base, [`GET ${M('sites')}`]: page([bare]), [`PUT ${R('pages', 'p2')}`]: about });
    open('/o/acme?site=s1', member);
    await pick('About', 'Settings');
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Search engines' }));
    expect(within(dialog).getByText(/Only the organization's owners and admins can change the page's head code/)).toBeInTheDocument();
    expect(within(dialog).getByText('example.com/about')).toBeInTheDocument();
    expect(within(dialog).getByText('All about Bare')).toBeInTheDocument();
    type(dialog, /^Title/, '');
    expect(within(within(dialog).getByRole('region', { name: 'Search result' })).getByText('Bare')).toBeInTheDocument();
    type(dialog, /^Title/, 'About');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await gone();
    expect(api.calls.some((c) => c.path.endsWith('/head') || c.path.includes('/documents/'))).toBe(false);
  });

  it('restores a version and shares a preview link from the list', async () => {
    const P = `${API}/documents/pages/p1`;
    const write = vi.fn(async () => {});
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: write } });
    const link = { id: 'h1', version: null, createdBy: 'asha@acme.com', createdAt: '2026-12-18T10:00:00Z', expiresAt: '2026-12-25T10:00:00Z' };
    const api = mockApi({
      ...base, [`GET ${P}`]: doc(), [`GET ${P}/versions/2`]: { ...versions[0], html: '<p>Two</p>', css: '' },
      [`POST ${P}/versions/2/restore`]: { draft: doc().draft, updatedAt: 'x' },
      [`GET ${P}/previews`]: { items: [link, { ...link, id: 'h2', version: 2, createdAt: '2026-12-17T10:00:00Z' }] },
      [`POST ${P}/previews`]: { status: 201, body: { ...link, id: 'h3', url: 'https://website.dashapp.cloud/p/abc' } },
      [`POST ${API}/previews/h2/revoke`]: {},
    });
    open('/o/acme?site=s1');
    await pick('Home', 'Versions');
    await vi.waitFor(() => expect(within(screen.getByRole('dialog')).getByRole('button', { name: 'Restore' })).toBeEnabled());
    await answer('Restore');
    expect(api.to(`POST ${P}/versions/2/restore`)).toHaveLength(1);

    await pick('Home', 'Share a preview');
    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findAllByText('Until 25 Dec 2026, made by asha@acme.com')).toHaveLength(2);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create link' }));
    expect(await within(dialog).findByLabelText('Preview link')).toHaveValue('https://website.dashapp.cloud/p/abc');
    expect(api.to(`POST ${P}/previews`)[0]!.body).toEqual({ hours: 168 });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Copy preview link' }));
    expect(write).toHaveBeenCalledWith('https://website.dashapp.cloud/p/abc');
    await choose(within(dialog).getByRole('combobox', { name: 'What to show' }), 'Version 2');
    await choose(within(dialog).getByRole('combobox', { name: 'Works for' }), '1 day');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create link' }));
    await vi.waitFor(() => expect(api.to(`POST ${P}/previews`)[1]?.body).toEqual({ hours: 24, version: 2 }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Stop the link made on 17 Dec 2026' }));
    await vi.waitFor(() => expect(api.to(`POST ${API}/previews/h2/revoke`)).toHaveLength(1));
    // Toasts come one after another: the one about the restored version may still be up.
    expect(await screen.findByText('The link no longer works', {}, { timeout: 12_000 })).toBeInTheDocument();
  });
});

describe('Components', () => {
  it('tells where a component is used', () => {
    const use = (kind: 'header' | 'footer' | 'page', title: string) => ({ kind, id: title, title, live: true });
    expect(usesText([])).toBe('Nowhere yet');
    expect(usesText([use('header', 'x'), use('footer', 'x'), use('page', 'About')])).toBe('Header of the site, Footer of the site, About');
    expect(usesText(['A', 'B', 'C', 'D', 'E'].map((t) => use('page', t)))).toBe('A, B, C and 2 more');
  });

  it('shows uses, edits the details and says why one in use stays', async () => {
    const F = `${API}/documents/fragments/f1`;
    const api = mockApi({
      ...base, [`GET ${API}/sites/s1/component-uses`]: { uses: { f1: [{ kind: 'header', id: 's1', title: 'Acme', live: true }] } },
      [`PUT ${R('fragments', 'f2')}`]: foot, [`GET ${F}`]: doc(head), [`GET ${F}/previews`]: { items: [] },
      [`DELETE ${R('fragments', 'f1')}`]: { status: 422, body: { error: 'This component is used by the header of the site. Take it out there first.' } },
    });
    open('/o/acme?site=s1&tab=components');
    expect(await screen.findByText('Header of the site')).toBeInTheDocument();
    expect(screen.getByText('Nowhere yet')).toBeInTheDocument();
    await pick('Bottom', 'Edit details');
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByLabelText('Group')).toHaveValue('Bars');
    type(dialog, /^Name/, 'Bottom bar');
    expect(within(dialog).getByLabelText(/^Key/)).toHaveValue('bottom');
    type(dialog, 'Group', '');
    type(dialog, 'What it is for', 'Every page');
    await choose(within(dialog).getByRole('combobox', { name: 'Kind' }), 'Section');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await gone();
    expect(api.to(`PUT ${R('fragments', 'f2')}`)[0]!.body).toMatchObject({ values: { name: 'Bottom bar', key: 'bottom', kind: 'section', category: null, description: 'Every page' } });
    await pick('Top bar', 'Delete');
    await answer('Delete');
    expect(await screen.findByText(/This component is used by the header of the site/)).toBeInTheDocument();
    await pick('Top bar', 'Versions');
    await answer('Cancel');
    await pick('Top bar', 'Share a preview');
    expect(await screen.findByText('Share Top bar')).toBeInTheDocument();
    await answer('Cancel');
  });
});

describe('Search engines', () => {
  const S = `GET ${API}/sites/s1/search-engines`;
  const answerOf = (over: Partial<SearchEngines> = {}): SearchEngines => ({
    origin: 'https://acme.com', hidden: false, sitemapUrl: 'https://website.dashapp.cloud/sitemap.xml', robotsUrl: 'https://website.dashapp.cloud/robots.txt', robots: 'User-agent: *',
    addresses: [{ path: '/', title: 'Home', kind: 'page', updatedAt: '2026-12-09T10:00:00Z' }], leftOut: [{ path: '/thanks', title: 'Thanks', reason: 'Hidden from search engines' }], ...over,
  });

  it('shows what is in the sitemap and what is left out', async () => {
    mockApi({ ...base, [S]: answerOf() });
    open('/o/acme?site=s1&tab=search');
    expect(await screen.findByLabelText('Sitemap address')).toHaveValue('https://website.dashapp.cloud/sitemap.xml');
    expect(within(screen.getByRole('table', { name: 'Addresses in the sitemap' })).getByText('9 Dec 2026')).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'Pages left out' })).getByText('Hidden from search engines')).toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('warns about a site without a domain or hidden as a whole', async () => {
    mockApi({ ...base, [S]: answerOf({ origin: null, hidden: true, addresses: [], leftOut: [] }) });
    open('/o/acme?site=s1&tab=search');
    expect(await screen.findByText(/This site has no domain/)).toBeInTheDocument();
    expect(screen.getByText(/asked to stay away from this whole site/)).toBeInTheDocument();
    expect(screen.getByText('Nothing yet. Publish a page to put it in the sitemap.')).toBeInTheDocument();
  });
});
