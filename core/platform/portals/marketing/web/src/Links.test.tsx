import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { LinkDetail, LinkPolicy } from './api.ts';
import { API, definition, member, owner } from './fixtures.ts';
import { Links } from './Links.tsx';

// Charts need a real canvas; the page tests check the figures around them.
vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), TrendChart: ({ title }: { title: string }) => <h3>{title}</h3> }));

const link = record({ label: 'Spring sale', code: 'spring-sale', destination: 'https://shop.example.com/sale', kind: 'short', channel: 'instagram', medium: 'organic-social', clicks: 12, active: true }, { id: 'l1' });
const page = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 100 });
const detail: LinkDetail = {
  link, shortUrl: 'https://marketing.example.com/api/r/acme/spring-sale', tagged: 'https://shop.example.com/sale?utm_source=instagram', recent: [],
  stats: { totalClicks: 12, uniqueVisitors: 9, countries: 2, minimised: 1, lastClick: 1_765_000_000_000, daily: [['2026-12-11', 4], ['2026-12-12', 8]], breakdowns: { platform: [['Instagram', 10], ['Direct', 2]], country: [['IN', 11]] } },
};
const policy: LinkPolicy = {
  ownDomains: ['example.com'], blockedDomains: [], retentionDays: 395, honourConsent: true, saltRotatedAt: null, lastPurgeAt: null, lastPurged: 0,
  stored: 40, pastRetention: 0, minimised: 3, limits: { min: 30, max: 1095 },
};

describe('Links', () => {
  it('says when there are no links', async () => {
    mockApi({ [`GET ${API}/m/links`]: page([]) });
    renderPage(<Links title="Links" />, { definition, session: member });
    expect(await screen.findByText('No short links yet. Create one to start tracking a channel.')).toBeInTheDocument();
  });

  it('checks a new link and sends it', async () => {
    const api = mockApi({ [`GET ${API}/m/links`]: page([]), [`POST ${API}/links/new`]: { link, shortUrl: 'https://m.example.com/api/r/acme/abcd1234' } });
    renderPage(<Links title="Links" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('button', { name: 'New short link' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create link' }));
    expect(await within(dialog).findByText('Label must be at least 3 characters')).toBeInTheDocument();
    expect(within(dialog).getByText('Destination is required')).toBeInTheDocument();
    expect(within(dialog).getByText('Pick where this link is going')).toBeInTheDocument();
    expect(within(dialog).getByText('Pick a medium')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Label'), 'Bio link');
    await userEvent.type(within(dialog).getByLabelText('Destination'), 'https://shop.example.com');
    await userEvent.click(within(dialog).getByLabelText('Created for'));
    await userEvent.click(screen.getByRole('option', { name: 'Instagram' }));
    await userEvent.click(within(dialog).getByLabelText('Medium'));
    await userEvent.click(screen.getByRole('option', { name: 'Organic social' }));
    await userEvent.type(within(dialog).getByLabelText('Custom path (optional)'), 'Bad Path');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create link' }));
    expect(await within(dialog).findByText('Use 3 to 40 lowercase letters, digits and single hyphens for the link path')).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText('Custom path (optional)'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create link' }));
    expect(await screen.findByText(/Link ready: https:\/\/m.example.com\/api\/r\/acme\/abcd1234/)).toBeInTheDocument();
    expect(api.to(`POST ${API}/links/new`)[0]?.body).toEqual({ label: 'Bio link', destination: 'https://shop.example.com', channel: 'instagram', medium: 'organic-social' });
  });

  it('opens a link with its statistics, and only a manager erases clicks', async () => {
    mockApi({ [`GET ${API}/m/links`]: page([link]), [`GET ${API}/links/l1/stats`]: detail });
    renderPage(<Links title="Links" />, { definition, session: member });
    await userEvent.click(await screen.findByText('Spring sale'));
    expect(await screen.findByText('Unique visitors')).toBeInTheDocument();
    expect(screen.getByText('Came from')).toBeInTheDocument();
    expect(screen.getByText('Instagram')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Erase click data' })).not.toBeInTheDocument();
  });

  it('erases clicks after asking', async () => {
    const api = mockApi({ [`GET ${API}/m/links`]: page([link]), [`GET ${API}/links/l1/stats`]: detail, [`POST ${API}/links/l1/erase`]: { erased: 12 } });
    renderPage(<Links title="Links" />, { definition, session: owner });
    await userEvent.click(await screen.findByText('Spring sale'));
    await userEvent.click(await screen.findByRole('button', { name: 'Erase click data' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('Erase every click on this link?')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Erase clicks' }));
    expect(await screen.findByText('12 clicks erased')).toBeInTheDocument();
    expect(api.to(`POST ${API}/links/l1/erase`)).toHaveLength(1);
  });

  it('checks the privacy settings before saving', async () => {
    const api = mockApi({ [`GET ${API}/m/links`]: page([]), [`GET ${API}/links/policy`]: policy, [`PUT ${API}/links/policy`]: policy });
    renderPage(<Links title="Links" />, { definition, session: owner });
    await userEvent.click(await screen.findByRole('tab', { name: 'Privacy' }));
    const days = await screen.findByLabelText('Keep clicks for (days)');
    await userEvent.clear(days);
    await userEvent.type(days, '10');
    await userEvent.click(screen.getByRole('button', { name: 'Save privacy settings' }));
    expect(await screen.findByText('Enter a whole number from 30 to 1,095.')).toBeInTheDocument();
    await userEvent.clear(days);
    await userEvent.type(days, '90');
    await userEvent.click(screen.getByRole('button', { name: 'Save privacy settings' }));
    expect(await screen.findByText('Privacy settings saved')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/links/policy`)[0]?.body).toEqual({ retentionDays: 90, honourConsent: true, blockedDomains: '', ownDomains: 'example.com' });
  });

  it('shows the settings read-only to a member', async () => {
    mockApi({ [`GET ${API}/m/links`]: page([]), [`GET ${API}/links/policy`]: policy });
    renderPage(<Links title="Links" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('tab', { name: 'Privacy' }));
    expect(await screen.findByText('Only an owner or admin can change these settings.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save privacy settings' })).not.toBeInTheDocument();
  });
});

const choose = async (scope: HTMLElement, label: string, option: string) => {
  await userEvent.click(within(scope).getByLabelText(label));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};

describe('Links, more', () => {
  it('lists every kind of row and searches', async () => {
    const other = record({ label: 'Zine', code: 'zine', destination: 'https://z.example.com', channel: 'other', channelOther: 'Print zine', medium: 'other', mediumOther: 'Paper', utmCampaign: 'spring', lastClickAt: '2026-12-01T10:00:00Z', active: false }, { id: 'l2' });
    const odd = record({ label: 'Odd', code: 'odd', channel: 'pigeon', medium: 'feather' }, { id: 'l3' });
    const api = mockApi({ [`GET ${API}/m/links`]: page([other, odd]) });
    renderPage(<Links title="Links" />, { definition, session: member });
    expect(await screen.findByText('Print zine')).toBeInTheDocument();
    expect(screen.getByText('Paper')).toBeInTheDocument();
    expect(screen.getByText('spring')).toBeInTheDocument();
    expect(screen.getByText('Retired')).toBeInTheDocument();
    expect(screen.getByText('pigeon')).toBeInTheDocument();
    expect(screen.getByText('feather')).toBeInTheDocument();
    expect(screen.getAllByText('—')).toHaveLength(2);
    await userEvent.type(screen.getByLabelText('Search by label, code or destination'), 'zi');
    await waitFor(() => expect(api.calls.some((c) => c.query.toString().includes('zi'))).toBe(true));
  });

  it('shows an error loading the links', async () => {
    mockApi({ [`GET ${API}/m/links`]: { status: 500, body: { error: 'Links are down' } } });
    renderPage(<Links title="Links" />, { definition, session: member });
    expect(await screen.findByText('Links are down')).toBeInTheDocument();
  });

  it('says when there are no external links', async () => {
    mockApi({ [`GET ${API}/m/links`]: page([]) });
    renderPage(<Links title="Links" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('tab', { name: 'External links' }));
    expect(await screen.findByText('No external links yet. Links that lead to other sites appear here.')).toBeInTheDocument();
  });

  it('sends the other channel, medium and a custom path, and closes the note and the dialog', async () => {
    const api = mockApi({ [`GET ${API}/m/campaigns`]: page([]), [`GET ${API}/m/links`]: page([]), [`POST ${API}/links/new`]: { link, shortUrl: 'https://m.example.com/api/r/acme/zine' } });
    renderPage(<Links title="Links" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('button', { name: 'New short link' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getByRole('button', { name: 'New short link' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Label'), 'Zine link');
    await userEvent.type(within(dialog).getByLabelText('Destination'), 'https://z.example.com');
    await choose(dialog, 'Created for', 'Other');
    await choose(dialog, 'Medium', 'Other');
    await userEvent.type(within(dialog).getByLabelText('Which channel'), 'Print zine');
    await userEvent.type(within(dialog).getByLabelText('Which medium'), 'Paper');
    await userEvent.click(within(dialog).getByRole('button', { name: 'More options' }));
    await userEvent.type(within(dialog).getByLabelText('Custom path (optional)'), 'zine');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create link' }));
    expect(await screen.findByText(/Link ready/)).toBeInTheDocument();
    expect(api.to(`POST ${API}/links/new`)[0]?.body).toEqual({ label: 'Zine link', destination: 'https://z.example.com', channel: 'other', channelOther: 'Print zine', medium: 'other', mediumOther: 'Paper', code: 'zine' });
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText(/Link ready/)).toBeNull();
  });

  it('shows a link that failed to load, or nothing when the answer is empty', async () => {
    let answer: unknown = { status: 500, body: { error: 'Stats are down' } };
    mockApi({ [`GET ${API}/m/links`]: page([link]), [`GET ${API}/links/l1/stats`]: () => answer });
    renderPage(<Links title="Links" />, { definition, session: member });
    await userEvent.click(await screen.findByText('Spring sale'));
    expect(await screen.findByText('Stats are down')).toBeInTheDocument();
    answer = null;
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(screen.queryByText('Stats are down')).toBeNull());
    expect(screen.queryByRole('button', { name: 'Back to links' })).toBeNull();
  });

  it('retires and reactivates a link, changes the period and goes back', async () => {
    const retired = record({ ...link.values, active: false }, { id: 'l1' });
    let current = link;
    let fail = true;
    const api = mockApi({
      [`GET ${API}/m/links`]: page([link]),
      [`GET ${API}/links/l1/stats`]: () => ({ ...detail, link: current, stats: { ...detail.stats, totalClicks: 0, lastClick: null } }),
      [`PUT ${API}/m/links/l1`]: () => { if (fail) return { status: 409, body: { error: 'Changed by someone else' } }; current = retired; return retired; },
    });
    renderPage(<Links title="Links" />, { definition, session: member });
    await userEvent.click(await screen.findByText('Spring sale'));
    expect(await screen.findByText('No clicks recorded yet.')).toBeInTheDocument();
    expect(screen.getByText('—')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Retire' }));
    expect(await screen.findByText('Changed by someone else')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    fail = false;
    await userEvent.click(screen.getByRole('button', { name: 'Retire' }));
    expect(await screen.findByRole('button', { name: 'Reactivate' })).toBeInTheDocument();
    expect(api.to(`PUT ${API}/m/links/l1`).at(-1)?.body).toMatchObject({ values: { active: false } });
    await userEvent.click(screen.getByRole('button', { name: 'Reactivate' }));
    await waitFor(() => expect(api.to(`PUT ${API}/m/links/l1`).at(-1)?.body).toMatchObject({ values: { active: true } }));
    await userEvent.click(screen.getByLabelText('Period'));
    await userEvent.click(await screen.findByRole('option', { name: 'Last 30 days' }));
    await waitFor(() => expect(api.to(`GET ${API}/links/l1/stats`).at(-1)?.query.get('days')).toBe('30'));
    await userEvent.click(screen.getByRole('button', { name: 'Back to links' }));
    expect(await screen.findByRole('tab', { name: 'Short links' })).toBeInTheDocument();
  });

  it('lets a manager cancel the erase and close the note', async () => {
    mockApi({ [`GET ${API}/m/links`]: page([link]), [`GET ${API}/links/l1/stats`]: detail, [`POST ${API}/links/l1/erase`]: { erased: 3 } });
    renderPage(<Links title="Links" />, { definition, session: owner });
    await userEvent.click(await screen.findByText('Spring sale'));
    await userEvent.click(await screen.findByRole('button', { name: 'Erase click data' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getByRole('button', { name: 'Erase click data' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Erase clicks' }));
    expect(await screen.findByText('3 clicks erased')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('3 clicks erased')).toBeNull();
  });

  it('shows a privacy error, then the settings once they load', async () => {
    let answer: unknown = { status: 500, body: { error: 'Policy is down' } };
    mockApi({ [`GET ${API}/m/links`]: page([]), [`GET ${API}/links/policy`]: () => answer });
    renderPage(<Links title="Links" />, { definition, session: owner });
    await userEvent.click(await screen.findByRole('tab', { name: 'Privacy' }));
    expect(await screen.findByText('Policy is down')).toBeInTheDocument();
    answer = policy;
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByLabelText('Keep clicks for (days)')).toHaveValue(policy.retentionDays);
    expect(screen.getByText('Clicks stored')).toBeInTheDocument();
  });

  it('sweeps, rotates, checks every field and reports failures', async () => {
    let sweepFails = true;
    const api = mockApi({
      [`GET ${API}/m/links`]: page([]),
      [`GET ${API}/links/policy`]: { ...policy, saltRotatedAt: '2026-12-01T10:00:00Z' },
      [`POST ${API}/links/policy/sweep`]: () => (sweepFails ? { status: 500, body: { error: 'Sweep failed' } } : { deleted: 7 }),
      [`POST ${API}/links/policy/rotate`]: policy,
      [`PUT ${API}/links/policy`]: policy,
    });
    renderPage(<Links title="Links" />, { definition, session: owner });
    await userEvent.click(await screen.findByRole('tab', { name: 'Privacy' }));
    expect(await screen.findByText('Address salt rotated')).toBeInTheDocument();
    expect(screen.queryByText('—')).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Run retention sweep now' }));
    expect(await screen.findByText('Sweep failed')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByText('Sweep failed')).toBeNull());
    sweepFails = false;
    await userEvent.click(screen.getByRole('button', { name: 'Run retention sweep now' }));
    expect(await screen.findByText('7 clicks deleted')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByText('7 clicks deleted')).toBeNull());
    await userEvent.click(screen.getByRole('button', { name: 'Rotate address salt' }));
    await waitFor(() => expect(api.to(`POST ${API}/links/policy/rotate`)).toHaveLength(1));
    expect(await screen.findAllByText('Address salt rotated')).toHaveLength(2);
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));

    await userEvent.clear(screen.getByLabelText('Keep clicks for (days)'));
    await userEvent.type(screen.getByLabelText('Blocked domains'), 'bad site.com');
    await userEvent.type(screen.getByLabelText('Own domains'), '{Enter}my site.com');
    await userEvent.click(screen.getByRole('switch', { name: 'Honour Do Not Track and Global Privacy Control' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save privacy settings' }));
    expect(await screen.findByText('Enter a whole number from 30 to 1,095.')).toBeInTheDocument();
    expect(screen.getAllByText('One domain per line, with no spaces')).toHaveLength(2);
    expect(api.to(`PUT ${API}/links/policy`)).toHaveLength(0);
  });
});

describe('Links that are in use', () => {
  const L = `${API}/links/l1`;
  const routes = { [`GET ${API}/m/links`]: page([link]), [`GET ${L}/stats`]: detail, [`GET ${API}/m/campaigns`]: page([record({ name: 'Spring' }, { id: 'c1' })]) };
  const open = async () => {
    renderPage(<Links title="Links" />, { definition, session: owner });
    await userEvent.click(await screen.findByText('Spring sale'));
    await screen.findByRole('button', { name: 'Copy link' });
  };
  const press = (name: string, scope: HTMLElement = document.body) => userEvent.click(within(scope).getByRole('button', { name }));

  it('changes where a link leads, with its campaign', async () => {
    const api = mockApi({ ...routes, [`PUT ${L}`]: { link } });
    await open();
    await press('Edit');
    await press('Cancel', screen.getByRole('dialog'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await press('Edit');
    const dialog = screen.getByRole('dialog', { name: 'Change link' });
    expect(within(dialog).queryByLabelText('Custom path (optional)')).toBeNull();
    await userEvent.click(within(dialog).getByRole('button', { name: 'How it looks when shared' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'More options' }));
    await userEvent.clear(within(dialog).getByLabelText('Destination'));
    await userEvent.type(within(dialog).getByLabelText('Destination'), 'https://shop.example.com/new');
    await choose(dialog, 'Campaign', 'Spring');
    await userEvent.type(within(dialog).getByLabelText('Title on the card (optional)'), 'Summer is here');
    await userEvent.type(within(dialog).getByLabelText('Text on the card (optional)'), 'All week');
    expect(within(dialog).getByRole('group', { name: 'Card preview' })).toHaveTextContent('Summer is hereAll weekshop.example.com');
    await press('Save link', dialog);
    expect(await screen.findByText('Link saved')).toBeInTheDocument();
    expect(api.to(`PUT ${L}`)[0]?.body).toEqual({ label: 'Spring sale', destination: 'https://shop.example.com/new', channel: 'instagram', medium: 'organic-social', campaign: 'c1', previewTitle: 'Summer is here', previewDescription: 'All week' });
  });

  it('shows the card of the page it leads to, which a person can change', async () => {
    const P = `POST ${API}/links/page`;
    const shop = { title: 'Our shop', description: 'Everything we make', image: 'https://shop.example.com/a.png', site: 'Shop' };
    const api = mockApi({ ...routes, [P]: shop });
    await open();
    await press('Edit');
    const dialog = screen.getByRole('dialog', { name: 'Change link' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'How it looks when shared' }));
    const card = within(dialog).getByRole('group', { name: 'Card preview' });
    await waitFor(() => expect(card).toHaveTextContent('Our shopEverything we make'));
    expect(card.querySelector('img')).toHaveAttribute('src', shop.image);
    expect(api.to(P).at(-1)?.body).toEqual({ url: link.values.destination });
    await press("Change the page's title and picture", dialog);
    expect(within(dialog).getByLabelText('Title on the card (optional)')).toHaveValue('Our shop');
    expect(within(dialog).getByLabelText('Picture on the card (optional)')).toHaveValue(shop.image);
    expect(within(dialog).queryByRole('button', { name: "Change the page's title and picture" })).toBeNull();

    let answer: (page: unknown) => void = () => {};
    api.set(P, () => new Promise((done) => { answer = done; }));
    const to = within(dialog).getByLabelText('Destination');
    await userEvent.clear(to);
    await userEvent.type(to, 'https://plain.example.com');
    expect(await within(dialog).findByText('Reading the page…')).toBeInTheDocument();
    answer({ title: '', description: '', image: '', site: '' });
    expect(await within(dialog).findByText(/shows no title or picture of its own/)).toBeInTheDocument();
    api.set(P, { status: 422, body: { error: 'Not reachable' } });
    await userEvent.type(to, '/away');
    await waitFor(() => expect(api.to(P).at(-1)?.body).toEqual({ url: 'https://plain.example.com/away' }));
    expect(await within(dialog).findByText(/shows no title or picture of its own/)).toBeInTheDocument();
  });

  it('copies the address and shows it as a QR code', async () => {
    mockApi(routes);
    const user = userEvent.setup();
    await open();
    await user.click(screen.getByRole('button', { name: 'Copy link' }));
    expect(await screen.findByText('Link copied')).toBeInTheDocument();
    expect(await navigator.clipboard.readText()).toBe(detail.shortUrl);
    await press('QR code');
    const dialog = screen.getByRole('dialog', { name: 'QR code' });
    expect(within(dialog).getByRole('img', { name: `QR code for ${detail.shortUrl}` })).toHaveAttribute('src', expect.stringContaining('data:image/svg+xml'));
    expect(within(dialog).getByRole('link', { name: 'Download' })).toHaveAttribute('download', 'spring-sale.svg');
    await press('Close', dialog);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('deletes a link after asking', async () => {
    const api = mockApi({ ...routes, [`DELETE ${API}/m/links/l1`]: { status: 403, body: { error: 'Ask an admin' } } });
    await open();
    await press('Delete link');
    await press('Cancel', await screen.findByRole('dialog'));
    expect(api.to(`DELETE ${API}/m/links/l1`)).toHaveLength(0);
    const yes = async () => {
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
      await press('Delete link');
      await press('Delete', await screen.findByRole('dialog'));
    };
    await yes();
    expect(await screen.findByText('Ask an admin')).toBeInTheDocument();
    api.set(`DELETE ${API}/m/links/l1`, {});
    await yes();
    expect(await screen.findByRole('button', { name: 'New short link' })).toBeInTheDocument();
  });
});
