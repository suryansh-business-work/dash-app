import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { SiteDesign } from '../api.ts';
import { API, admin, M, member, page, R, site } from '../fixtures.ts';
import { Sites } from './Sites.tsx';

vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), CodeEditor: (await import('../test/stubs.tsx')).CodeEditor }));
vi.setConfig({ testTimeout: 30_000 });

const home = record({ title: 'Home', path: '/', site: 's1', kind: 'page', status: 'published' }, { id: 'p1' });
const about = record({ title: 'About', path: '/about', site: 's1', kind: 'page', status: 'draft' }, { id: 'p2' });
const hero = record({ name: 'Hero', key: 'hero', kind: 'section', site: 's1', status: 'published' }, { id: 'f1' });
const post = record({ title: 'Launch', collection: 'blog', site: 's1', status: 'published', slug: 'launch' }, { id: 'e1' });
const design = (canEdit = true): SiteDesign => ({
  design: { tokens: [{ name: '--color-primary', value: '#4f46e5', group: 'color' }], fonts: [], fontUrls: [], baseCss: '' },
  code: { headHtml: '', bodyEndHtml: '', css: '', js: '' },
  fontsHref: null, css: '', canEdit,
  revisions: [{ revision: 2, section: 'design', restoredFrom: null, savedBy: 'asha@acme.com', savedAt: '2026-12-10T10:00:00Z' }, { revision: 1, section: 'design', restoredFrom: null, savedBy: 'asha@acme.com', savedAt: '2026-12-09T10:00:00Z' }],
});
/** Opens a row's menu and takes one of its actions. */
const pick = async (name: string, action: string) => {
  await userEvent.click(await screen.findByRole('button', { name: `${name} actions` }));
  await userEvent.click(await screen.findByRole('menuitem', { name: action }));
};
const open = (path = '/o/acme', who = admin) => renderPage(<Sites title="Sites" />, { ...who, path });

describe('Sites', () => {
  it('lists the sites with their domains and collections', async () => {
    mockApi({ [`GET ${M('sites')}`]: page([site]) });
    open();
    expect(await screen.findByText('acme.com')).toBeInTheDocument();
    expect(screen.getByText('Blog')).toBeInTheDocument();
    expect(screen.getByText('Careers')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Open Acme' })).toBeInTheDocument();
  });

  it('says when there are no sites', async () => {
    mockApi({ [`GET ${M('sites')}`]: page([]) });
    open();
    expect(await screen.findByText('No sites yet. Add one to start building pages.')).toBeInTheDocument();
  });

  it('checks a new site and creates it with its collections', async () => {
    const api = mockApi({ [`GET ${M('sites')}`]: page([]), [`POST ${M('sites')}`]: site });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'New site' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(within(dialog).getByText('Name the site')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/^Name/), 'Acme Store');
    expect(within(dialog).getByLabelText(/^Key( |$)/)).toHaveValue('acme-store');
    await userEvent.type(within(dialog).getByLabelText(/^Domains/), 'store.acme.com');
    await userEvent.click(within(dialog).getByLabelText('Newsroom'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await vi.waitFor(() => expect(api.to(`POST ${M('sites')}`)).toHaveLength(1));
    expect(api.to(`POST ${M('sites')}`)[0]!.body).toEqual({ values: {
      name: 'Acme Store', key: 'acme-store', active: true, domains: ['store.acme.com'], faviconUrl: null, seoTitle: null, seoDescription: null,
      ogImageUrl: null, ogTitle: null, ogDescription: null, twitterCard: null, keywords: null, jsonLd: null,
      headerFragment: null, footerFragment: null, hideFromSearch: false, blockedPaths: [], language: null, markets: [], autoTranslate: false,
      collections: ['newsroom'], newsroomPath: '/newsroom',
    } });
  });

  it('opens a site on its pages and duplicates one', async () => {
    const copy = record({ title: 'About (copy)', path: '/about-copy', status: 'draft' }, { id: 'p3' });
    const api = mockApi({
      [`GET ${M('sites')}`]: page([site]), [`GET ${M('pages')}`]: page([about, home]),
      [`POST ${API}/pages/p2/duplicate`]: { status: 201, body: { page: copy } },
      [`GET ${API}/documents/pages/p3`]: { status: 500, body: { error: 'Designer stub' } },
    });
    open('/o/acme?site=s1');
    const rows = await screen.findAllByRole('row');
    expect(within(rows[1]!).getByText('Home')).toBeInTheDocument();
    expect(within(rows[2]!).getByText('Draft')).toBeInTheDocument();
    await pick('About', 'Duplicate');
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByLabelText(/^Address/)).toHaveValue('/about-copy');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Duplicate' }));
    await vi.waitFor(() => expect(api.to(`POST ${API}/pages/p2/duplicate`)).toHaveLength(1));
    expect(api.to(`POST ${API}/pages/p2/duplicate`)[0]!.body).toEqual({ title: 'About (copy)', path: '/about-copy' });
    expect(await screen.findByText('Designer stub')).toBeInTheDocument();
  });

  it('checks a new page’s address', async () => {
    const api = mockApi({ [`GET ${M('sites')}`]: page([site]), [`GET ${M('pages')}`]: page([]), [`POST ${M('pages')}`]: about, [`GET ${API}/documents/pages/p2`]: { status: 500, body: { error: 'Designer stub' } } });
    open('/o/acme?site=s1');
    await userEvent.click(await screen.findByRole('button', { name: 'New page' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/^Title/), 'About');
    await userEvent.type(within(dialog).getByLabelText(/^Address/), 'about/');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create page' }));
    expect(within(dialog).getByText(/A path looks like \/about/)).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText(/^Address/));
    await userEvent.type(within(dialog).getByLabelText(/^Address/), '/About');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create page' }));
    await vi.waitFor(() => expect(api.to(`POST ${M('pages')}`)).toHaveLength(1));
    expect(api.to(`POST ${M('pages')}`)[0]!.body).toEqual({ values: { title: 'About', path: '/about', site: 's1', kind: 'page', status: 'draft', showHeader: true, showFooter: true } });
  });

  it('creates a component with a key', async () => {
    const api = mockApi({ [`GET ${M('sites')}`]: page([site]), [`GET ${M('fragments')}`]: page([hero]), [`POST ${M('fragments')}`]: hero, [`GET ${API}/documents/fragments/f1`]: { status: 500, body: { error: 'Designer stub' } } });
    open('/o/acme?site=s1&tab=components');
    expect(await screen.findByText('Hero')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New component' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/^Name/), 'Site footer');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create component' }));
    await vi.waitFor(() => expect(api.to(`POST ${M('fragments')}`)).toHaveLength(1));
    expect(api.to(`POST ${M('fragments')}`)[0]!.body).toEqual({ values: { name: 'Site footer', key: 'site-footer', kind: 'section', category: null, description: null, site: 's1', status: 'draft' } });
    expect(await screen.findByText('Designer stub')).toBeInTheDocument();
  });

  it('counts each collection’s entries', async () => {
    mockApi({ [`GET ${M('sites')}`]: page([site]), [`GET ${M('pages')}`]: page([]), [`GET ${M('entries')}`]: page([post]) });
    open('/o/acme?site=s1&tab=collections');
    expect(await screen.findByText('1 entry, 1 published')).toBeInTheDocument();
    expect(screen.getByText('At /blog')).toBeInTheDocument();
    expect(screen.getByText('0 entries, 0 published')).toBeInTheDocument();
  });

  it('saves the design system after checking it', async () => {
    const api = mockApi({ [`GET ${M('sites')}`]: page([site]), [`GET ${API}/sites/s1/design`]: design(), [`PUT ${API}/sites/s1/design`]: { design: design().design, revision: 3 } });
    open('/o/acme?site=s1&tab=design');
    expect(await screen.findByDisplayValue('--color-primary')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Add token' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save design system' }));
    expect(screen.getByText('A token is a CSS variable like --color-primary')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/sites/s1/design`)).toHaveLength(0);
    await userEvent.click(screen.getByRole('button', { name: 'Remove token 2' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save design system' }));
    await vi.waitFor(() => expect(api.to(`PUT ${API}/sites/s1/design`)).toHaveLength(1));
    expect(api.to(`PUT ${API}/sites/s1/design`)[0]!.body).toEqual(design().design);
  });

  it('restores an earlier revision', async () => {
    const api = mockApi({ [`GET ${M('sites')}`]: page([site]), [`GET ${API}/sites/s1/design`]: design(), [`POST ${API}/sites/s1/revisions/1/restore`]: {} });
    open('/o/acme?site=s1&tab=design');
    expect(await screen.findByText('Revision 2 (current)')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Restore' }));
    await vi.waitFor(() => expect(api.to(`POST ${API}/sites/s1/revisions/1/restore`)).toHaveLength(1));
  });

  it('shows a member the design system without saving', async () => {
    mockApi({ [`GET ${M('sites')}`]: page([site]), [`GET ${API}/sites/s1/design`]: design(false) });
    open('/o/acme?site=s1&tab=code', member);
    expect(await screen.findByText(/Only the organization's owners and admins can change the site's code/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save code' })).not.toBeInTheDocument();
    expect(screen.getByLabelText('Script')).toBeDisabled();
  });

  it('saves the site code', async () => {
    const api = mockApi({ [`GET ${M('sites')}`]: page([site]), [`GET ${API}/sites/s1/design`]: design(), [`PUT ${API}/sites/s1/code`]: { code: {}, revision: 3 } });
    open('/o/acme?site=s1&tab=code');
    await userEvent.type(await screen.findByLabelText('In the head'), '<meta name="x">');
    await userEvent.click(screen.getByRole('button', { name: 'Save code' }));
    await vi.waitFor(() => expect(api.to(`PUT ${API}/sites/s1/code`)).toHaveLength(1));
    expect(api.to(`PUT ${API}/sites/s1/code`)[0]!.body).toEqual({ headHtml: '<meta name="x">', bodyEndHtml: '', css: '', js: '' });
    expect(await screen.findByText('Saved. Pages pick it up straight away.')).toBeInTheDocument();
  });

  it('shows the error when the sites cannot load', async () => {
    mockApi({ [`GET ${M('sites')}`]: { status: 500, body: { error: 'Sites are unavailable' } } });
    open();
    expect(await screen.findByText('Sites are unavailable')).toBeInTheDocument();
  });

  it('edits a site’s settings', async () => {
    const api = mockApi({ [`GET ${M('sites')}`]: page([site]), [`PUT ${R('sites', 's1')}`]: site });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Settings' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByLabelText(/^Key( |$)/)).toBeDisabled();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await vi.waitFor(() => expect(api.to(`PUT ${R('sites', 's1')}`)).toHaveLength(1));
    expect((api.to(`PUT ${R('sites', 's1')}`)[0]!.body as { values: Record<string, unknown> }).values).toMatchObject({ collections: ['blog', 'careers'], blogPath: '/blog', careersPath: '/careers' });
  });

  const lab = record({ name: 'Lab', key: 'lab', active: false, collections: ['podcast'] }, { id: 's2', version: 5 });
  const designDoc = (rec = home) => ({
    record: rec, draft: { blocks: '[]', html: '', css: '', js: '' }, headHtml: '', published: null, updatedAt: null, versions: [],
    site: { css: '', fontsHref: null, fontUrls: [] }, components: [], canEditCode: true,
  });

  it('says when the site asked for is gone, and goes back to the list', async () => {
    mockApi({ [`GET ${M('sites')}`]: page([site]) });
    open('/o/acme?site=s9');
    expect(await screen.findByText(/This site no longer exists/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Back to sites' }));
    expect(await screen.findByRole('button', { name: 'Open Acme' })).toBeInTheDocument();
  });

  it('shows a site that is off, without domains, and its own collections', async () => {
    mockApi({ [`GET ${M('sites')}`]: page([lab]), [`GET ${M('pages')}`]: page([]) });
    open();
    expect(await screen.findByText('Off')).toBeInTheDocument();
    expect(screen.getByText('Key lab')).toBeInTheDocument();
    expect(screen.getByText('podcast')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Open Lab' }));
    expect(await screen.findByText('No pages yet.')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Lab' }).nextSibling).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'All sites' }));
    expect(await screen.findByRole('button', { name: 'Open Lab' })).toBeInTheDocument();
  });

  it('changes a site’s name and collections without touching its key', async () => {
    const api = mockApi({ [`GET ${M('sites')}`]: page([lab]), [`PUT ${R('sites', 's2')}`]: lab });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Settings' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('Lab settings')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/^Name/), 's');
    expect(within(dialog).getByLabelText(/^Key( |$)/)).toHaveValue('lab');
    await userEvent.click(within(dialog).getByLabelText('Blog'));
    fireEvent.change(within(dialog).getByLabelText('Blog address'), { target: { value: ' ' } });
    await userEvent.click(within(dialog).getByLabelText('Careers'));
    expect(within(dialog).getByLabelText('Careers address')).toHaveValue('/careers');
    await userEvent.click(within(dialog).getByLabelText('Careers'));
    expect(within(dialog).queryByLabelText('Careers address')).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await vi.waitFor(() => expect(api.to(`PUT ${R('sites', 's2')}`)).toHaveLength(1));
    expect(api.to(`PUT ${R('sites', 's2')}`)[0]!.body).toMatchObject({
      values: { name: 'Labs', key: 'lab', active: false, collections: ['podcast', 'blog'], blogPath: null }, version: 5,
    });
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('keeps a key typed by hand for a new site, and cancels', async () => {
    mockApi({ [`GET ${M('sites')}`]: page([]) });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'New site' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/^Key( |$)/), 'shop');
    await userEvent.type(within(dialog).getByLabelText(/^Name/), 'Acme');
    expect(within(dialog).getByLabelText(/^Key( |$)/)).toHaveValue('shop');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('opens the settings from inside a site', async () => {
    mockApi({ [`GET ${M('sites')}`]: page([site]), [`GET ${M('pages')}`]: page([]) });
    open('/o/acme?site=s1');
    await userEvent.click(await screen.findByRole('button', { name: 'Settings' }));
    expect(within(screen.getByRole('dialog')).getByText('Acme settings')).toBeInTheDocument();
  });

  it('designs a page from the list and comes back, and copies the home page', async () => {
    const odd = record({ title: 'Review', path: '/review', site: 's1', kind: 'page', status: 'in-review' }, { id: 'p4' });
    mockApi({ [`GET ${M('sites')}`]: page([site]), [`GET ${M('pages')}`]: page([home, odd]), [`GET ${API}/documents/pages/p1`]: designDoc() });
    open('/o/acme?site=s1');
    const rows = await screen.findAllByRole('row');
    expect(within(rows[2]!).getByText('Draft')).toBeInTheDocument();
    await pick('Home', 'Duplicate');
    expect(within(screen.getByRole('dialog')).getByLabelText(/^Address/)).toHaveValue('/home-copy');
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(within(rows[1]!).getByRole('button', { name: 'Design' }));
    expect(await screen.findByRole('button', { name: '← Back' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: '← Back' }));
    expect(await screen.findByRole('button', { name: 'New page' })).toBeInTheDocument();
  });

  it('moves between tabs, checks a new component and designs one', async () => {
    const banner = record({ name: 'Banner', key: 'banner', kind: 'banner', site: 's1', status: 'draft' }, { id: 'f2' });
    const api = mockApi({
      [`GET ${M('sites')}`]: page([site]), [`GET ${M('pages')}`]: page([]),
      [`GET ${M('fragments')}`]: page([]), [`GET ${API}/documents/fragments/f2`]: designDoc(banner),
    });
    open('/o/acme?site=s1');
    await screen.findByText('No pages yet.');
    await userEvent.click(screen.getByRole('tab', { name: 'Components' }));
    expect(await screen.findByText(/No components yet/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New component' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create component' }));
    expect(within(dialog).getByText('Name the component')).toBeInTheDocument();
    expect(within(dialog).getByText('A key is lowercase letters, digits and hyphens')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/^Key( |$)/), 'ft');
    await userEvent.type(within(dialog).getByLabelText(/^Name/), 'Footer');
    expect(within(dialog).getByLabelText(/^Key( |$)/)).toHaveValue('ft');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.calls.filter((c) => c.method === 'POST')).toHaveLength(0);

    api.set(`GET ${M('fragments')}`, page([banner]));
    await userEvent.click(screen.getByRole('tab', { name: 'Pages' }));
    await userEvent.click(screen.getByRole('tab', { name: 'Components' }));
    const rows = await screen.findAllByRole('row');
    expect(within(rows[1]!).getByText('banner', { selector: 'td' })).toBeInTheDocument();
    expect(within(rows[1]!).getByText('Draft')).toBeInTheDocument();
    await userEvent.click(within(rows[1]!).getByRole('button', { name: 'Design' }));
    expect(await screen.findByRole('heading', { name: 'Banner' })).toBeInTheDocument();
    expect(api.to(`GET ${API}/documents/fragments/f2`)).toHaveLength(1);
  });

  it('says when a site has no collections, whatever design is in the address', async () => {
    const bare = record({ name: 'Bare', key: 'bare' }, { id: 's3' });
    mockApi({ [`GET ${M('sites')}`]: page([bare]), [`GET ${M('entries')}`]: page([]) });
    open('/o/acme?site=s3&tab=collections&doc=p1');
    expect(await screen.findByText("This site has no collections. Turn them on in the site's settings.")).toBeInTheDocument();
  });
});

describe('Site design system and code', () => {
  const D = `${API}/sites/s1/design`;
  const full = (): SiteDesign => ({
    ...design(),
    design: {
      tokens: [{ name: '--a', value: '1px', group: '' }, { name: '--b', value: '2px', group: '' }],
      fonts: [
        { family: 'Inter', source: 'google', weights: [400], italic: false, role: 'body', fallback: 'sans-serif', url: '' },
        { family: 'Mono', source: 'google', weights: [400], italic: false, role: 'none', fallback: 'monospace', url: '' },
      ],
      fontUrls: [], baseCss: '',
    },
    revisions: [
      { revision: 4, section: 'design', restoredFrom: 2, savedBy: 'asha@acme.com', savedAt: '2026-12-10T10:00:00Z' },
      { revision: 3, section: 'design', restoredFrom: null, savedBy: 'asha@acme.com', savedAt: '2026-12-09T10:00:00Z' },
    ],
  });
  const change = (el: HTMLElement, value: string) => fireEvent.change(el, { target: { value } });

  it('tells a member the design system is for owners and admins', async () => {
    mockApi({ [`GET ${M('sites')}`]: page([site]), [`GET ${D}`]: { ...design(false), design: { tokens: [], fonts: [], fontUrls: [], baseCss: '' }, revisions: [] } });
    open('/o/acme?site=s1&tab=design', member);
    expect(await screen.findByText(/can change the site's design system/)).toBeInTheDocument();
    expect(screen.getByText(/No tokens\./)).toBeInTheDocument();
    expect(screen.getByText(/No fonts\./)).toBeInTheDocument();
    expect(screen.getByText('Nothing saved yet.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add token' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Restore' })).not.toBeInTheDocument();
  });

  it('edits tokens, fonts, links and base CSS and saves them', async () => {
    const api = mockApi({ [`GET ${M('sites')}`]: page([site]), [`GET ${D}`]: full(), [`PUT ${D}`]: {} });
    open('/o/acme?site=s1&tab=design');
    expect(await screen.findByText('Revision 4 (current), restored from 2')).toBeInTheDocument();
    change(screen.getAllByLabelText('Name')[1]!, '--gap');
    change(screen.getAllByLabelText('Value')[1]!, '8px');
    change(screen.getAllByLabelText('Group')[1]!, 'space');
    change(screen.getAllByLabelText('Family')[0]!, 'Inter T');
    await userEvent.click(screen.getAllByRole('combobox', { name: 'From' })[0]!);
    await userEvent.click(screen.getByRole('option', { name: 'Own file' }));
    change(screen.getAllByLabelText('Family')[0]!, 'Inter Tight');
    change(screen.getByLabelText('File address'), 'https://cdn.acme.com/inter.woff2');
    await userEvent.click(screen.getAllByRole('combobox', { name: 'Used for' })[0]!);
    await userEvent.click(screen.getByRole('option', { name: 'Headings' }));
    change(screen.getAllByLabelText(/^Weights/)[0]!, '300, 500, bold');
    change(screen.getAllByLabelText('Fallback')[0]!, 'serif');
    await userEvent.click(screen.getAllByLabelText('Italic')[0]!);
    await userEvent.click(screen.getByRole('button', { name: 'Remove font 2' }));
    await userEvent.click(screen.getByRole('button', { name: 'Add font' }));
    change(screen.getAllByLabelText('Family')[1]!, 'Lora');
    change(screen.getByLabelText(/^Stylesheet links/), 'https://fonts.example.com/a.css\n\n');
    change(screen.getByLabelText('Base CSS'), 'body{margin:0}');
    await userEvent.click(screen.getByRole('button', { name: 'Save design system' }));
    await vi.waitFor(() => expect(api.to(`PUT ${D}`)).toHaveLength(1));
    expect(api.to(`PUT ${D}`)[0]!.body).toEqual({
      tokens: [{ name: '--a', value: '1px', group: '' }, { name: '--gap', value: '8px', group: 'space' }],
      fonts: [
        { family: 'Inter Tight', source: 'custom', weights: [300, 500], italic: true, role: 'heading', fallback: 'serif', url: 'https://cdn.acme.com/inter.woff2' },
        { family: 'Lora', source: 'google', weights: [400, 700], italic: false, role: 'body', fallback: 'serif', url: '' },
      ],
      fontUrls: ['https://fonts.example.com/a.css'], baseCss: 'body{margin:0}',
    });
    expect(await screen.findByText('Saved. Pages pick it up straight away.')).toBeInTheDocument();
  });

  it('shows the server’s field errors and a save that never arrived', async () => {
    const api = mockApi({ [`GET ${M('sites')}`]: page([site]), [`GET ${D}`]: full(), [`PUT ${D}`]: { status: 422, body: { error: 'Check the design', fields: { 'tokens.0.value': 'This value is not allowed' } } } });
    open('/o/acme?site=s1&tab=design');
    await userEvent.click(await screen.findByRole('button', { name: 'Save design system' }));
    expect(await screen.findByText('This value is not allowed')).toBeInTheDocument();
    expect(screen.getByText('Check the design')).toBeInTheDocument();
    api.set(`PUT ${D}`, () => { throw new TypeError('Network is down'); });
    await userEvent.click(screen.getByRole('button', { name: 'Save design system' }));
    expect(await screen.findByText('Network is down')).toBeInTheDocument();
  });

  it('shows why the code was not saved', async () => {
    const api = mockApi({ [`GET ${M('sites')}`]: page([site]), [`GET ${D}`]: design(), [`PUT ${API}/sites/s1/code`]: { status: 422, body: { error: 'Check the code', fields: { css: 'CSS is too long' } } } });
    open('/o/acme?site=s1&tab=code');
    await userEvent.click(await screen.findByRole('button', { name: 'Save code' }));
    expect(await screen.findByText('CSS is too long')).toBeInTheDocument();
    api.set(`PUT ${API}/sites/s1/code`, () => { throw new TypeError('Network is down'); });
    await userEvent.click(screen.getByRole('button', { name: 'Save code' }));
    expect(await screen.findByText('Network is down')).toBeInTheDocument();
  });

  it('shows why a revision could not be restored', async () => {
    mockApi({ [`GET ${M('sites')}`]: page([site]), [`GET ${D}`]: full(), [`POST ${API}/sites/s1/revisions/3/restore`]: { status: 409, body: { error: 'Revision 3 is gone' } } });
    open('/o/acme?site=s1&tab=design');
    await userEvent.click(await screen.findByRole('button', { name: 'Restore' }));
    expect(await screen.findByText('Revision 3 is gone')).toBeInTheDocument();
  });
});
