import { formatMoney } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, definition, member, owner } from '../fixtures.ts';
import { Campaigns } from './Campaigns.tsx';
import { change, datesProblem } from './Dashboard.tsx';
import { clock } from './CampaignSettings.tsx';

vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), TrendChart: ({ title }: { title: string }) => <h3>{title}</h3> }));

vi.setConfig({ testTimeout: 20_000 });
const C = `${API}/campaigns`;
const figures = { reached: 40, opened: 20, clicked: 8, unsubscribed: 1, failed: 2, openRate: 50, clickRate: 20, converted: 0, conversionRate: 0, revenue: 0 };
const none = { reached: 0, opened: 0, clicked: 0, unsubscribed: 0, failed: 0, openRate: 0, clickRate: 0, converted: 0, conversionRate: 0, revenue: 0 };
const card = (id: string, more: object = {}) => ({ id, name: `Campaign ${id}`, channel: 'email', status: 'active', scheduledAt: null, error: null, recipients: 4, ...more });
const heat = Array.from({ length: 7 }, (_, d) => Array.from({ length: 24 }, (__, h) => (d === 1 && h === 10 ? 9 : d === 2 && h === 3 ? 1 : 0)));
const board = {
  from: '2026-11-19', to: '2026-12-18', totals: figures, previous: { ...figures, reached: 30, openRate: 60.5 }, campaigns: 2,
  channels: [{ ...figures, channel: 'email' }], days: [{ ...figures, day: '2026-12-18' }], heat,
  best: [{ ...figures, revenue: 900, id: 'b1', name: 'Diwali', channel: 'whatsapp' }, { ...figures, id: 'b2', name: 'Holi', channel: 'email' }],
  running: [card('r1')], upcoming: [card('u1', { status: 'scheduled', scheduledAt: '2026-12-24T04:30:00.000Z' })],
  attention: [card('x1', { status: 'failed', error: 'The audience was deleted' })], drafts: [card('d1', { status: 'planned' })],
};
const page = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 25 });
/** What the cards of the dashboard ask for by themselves. */
const LAYOUT = `${API}/layouts/marketing-campaigns`;
const around = { [`GET ${LAYOUT}`]: { board: 'x', layout: null, updatedAt: null }, [`GET ${API}/workload`]: { people: [] }, [`GET ${API}/insights`]: { insights: [], pipeline: [], links: [] } };
const show = (tab: string, session = owner) => renderPage(<Campaigns title="Campaigns" />, { definition, session, path: `/o/acme/campaigns?selectedtab=${tab}` });

describe('Campaign dashboard', () => {
  it('shows the figures, what runs and needs a look, and opens a campaign', async () => {
    const api = mockApi({ ...around, [`GET ${C}/dashboard`]: board, [`GET ${C}/x1/detail`]: { status: 404, body: { error: 'Not found here' } } });
    show('overview');
    expect(await screen.findByText('+10 from the days before')).toBeInTheDocument();
    expect(screen.getByText('-10.5 points from the days before')).toBeInTheDocument();
    expect(screen.getByText('2 messages failed')).toBeInTheDocument();
    expect(screen.getByText('The audience was deleted')).toBeInTheDocument();
    expect(screen.getByText(`WhatsApp · 40 reached · 50% opened · 20% clicked · ${formatMoney(900)}`)).toBeInTheDocument();
    expect(screen.getByText('Busiest: Tuesday at 10:00.')).toBeInTheDocument();
    expect(screen.getByText('People reached, day by day')).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Period'));
    await userEvent.click(screen.getByRole('option', { name: 'Last 7 days' }));
    await waitFor(() => expect(api.to(`GET ${C}/dashboard`)).toHaveLength(2));
    await userEvent.click(screen.getByText('Campaign x1'));
    expect(await screen.findByText('Not found here')).toBeInTheDocument();
  });

  it('takes dates of one\'s own', async () => {
    const api = mockApi({ ...around, [`GET ${C}/dashboard`]: board });
    show('overview');
    await screen.findByText('Diwali');
    await userEvent.click(screen.getByLabelText('Period'));
    await userEvent.click(screen.getByRole('option', { name: 'Own dates' }));
    fireEvent.change(screen.getByLabelText('To'), { target: { value: '2026-02-01' } });
    fireEvent.change(screen.getByLabelText('From'), { target: { value: '2026-03-01' } });
    expect(await screen.findByText('The first date comes after the last one')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('From'), { target: { value: '2026-01-05' } });
    await waitFor(() => expect(Object.fromEntries(api.to(`GET ${C}/dashboard`).at(-1)!.query)).toMatchObject({ from: '2026-01-05', to: '2026-02-01' }));
    expect(datesProblem('', '2026-01-01')).toBe('Pick both dates');
    expect(datesProblem('2025-01-01', '2026-01-02')).toBe('Pick at most 366 days');
  });

  it('opens the best campaign', async () => {
    mockApi({ ...around, [`GET ${C}/dashboard`]: { ...board, heat: heat.map((r) => r.map(() => 0)) }, [`GET ${C}/b1/detail`]: { status: 404, body: { error: 'Gone' } } });
    show('overview');
    await userEvent.click(await screen.findByText('Diwali'));
    expect(await screen.findByText('Gone')).toBeInTheDocument();
    expect(screen.queryByText(/Busiest/)).toBeNull();
  });

  it('says when nothing happened, and when it cannot load', async () => {
    const api = mockApi({ ...around, [`GET ${C}/dashboard`]: { ...board, totals: none, previous: none, running: [], upcoming: [], attention: [], drafts: [], best: [], channels: [] } });
    show('overview');
    expect(await screen.findByText('No campaign reached anyone in these days.')).toBeInTheDocument();
    expect(screen.getByText('Nothing is scheduled.')).toBeInTheDocument();
    expect(screen.getAllByText('Same as the days before')).toHaveLength(3);
    api.set(`GET ${C}/dashboard`, { status: 500, body: { error: 'Figures are not available' } });
    await userEvent.click(screen.getByLabelText('Period'));
    await userEvent.click(screen.getByRole('option', { name: 'Last 90 days' }));
    expect(await screen.findByText('Figures are not available')).toBeInTheDocument();
  });

  it('says who has how much to do and which links are busy', async () => {
    const load = { tasks: 0, overdue: 0, approvals: 0, comments: 0, chats: 0, followUps: 0, all: 0 };
    const api = mockApi({
      ...around, [`GET ${C}/dashboard`]: board, [`GET ${API}/staff`]: { items: [{ email: 'Mo@acme.com', name: 'Mo Lee', role: 'member' }] },
      [`GET ${API}/workload`]: { people: [{ ...load, email: '', chats: 2, all: 2 }, { ...load, email: 'mo@acme.com', tasks: 3, overdue: 1, all: 3 }, { ...load, email: 'zoe@acme.com', comments: 1, all: 1 }] },
      [`GET ${API}/insights`]: { insights: [], pipeline: [], links: [{ id: 'l1', label: 'Menu', clicks: 12 }, { id: 'l2', label: null, clicks: 1 }] },
    });
    show('overview');
    const table = await screen.findByRole('table', { name: 'Team workload' });
    expect((await within(table).findByText('Mo Lee')).closest('tr')).toHaveTextContent('Mo Lee3 (1 late)00003');
    expect(within(table).getByText('Nobody yet').closest('tr')).toHaveTextContent('Nobody yet000202');
    expect(within(table).getByRole('rowheader', { name: 'zoe@acme.com' })).toBeInTheDocument();
    expect(api.to(`GET ${API}/staff`)[0]?.query.get('emails')).toBe('mo@acme.com,zoe@acme.com');
    const links = await screen.findByRole('table', { name: 'Most clicked links' });
    expect(within(links).getByText('Menu')).toBeInTheDocument();
    expect(within(links).getByText('Untitled link')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'All links' })).toHaveAttribute('href', '/o/acme/links');
  });

  it('keeps the cards where a person puts them, and says which card cannot load', async () => {
    const down = (error: string) => ({ status: 500, body: { error } });
    const api = mockApi({ ...around, [`GET ${C}/dashboard`]: board, [`GET ${API}/workload`]: down('No workload'), [`GET ${API}/insights`]: down('No links'), [`PUT ${LAYOUT}`]: { board: 'x', layout: null, updatedAt: null } });
    show('overview');
    expect(await screen.findByText('No workload')).toBeInTheDocument();
    expect(await screen.findByText('No links')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Customise' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save layout' }));
    await waitFor(() => expect(api.to(`PUT ${LAYOUT}`)).toHaveLength(1));
  });

  it('says how a figure moved', () => {
    expect(change(3, 5)).toBe('-2 from the days before');
  });
});

describe('Campaigns', () => {
  it('lists every campaign and opens one, then goes back', async () => {
    mockApi({ [`GET ${API}/m/campaigns`]: page([record({ name: 'Winter', channel: 'email', status: 'planned' }, { id: 'c1' })]), [`GET ${API}/views/marketing-campaigns`]: { items: [] }, [`GET ${C}/c1/detail`]: { campaign: record({ name: 'Winter', channel: 'events', status: 'planned' }, { id: 'c1' }), counts: {}, leftOut: [], failures: [], links: [], buttons: [], devices: [], machineOpens: 0, quietNow: false } });
    show('all');
    await userEvent.click(await screen.findByText('Winter'));
    expect(await screen.findByText(/runs outside this portal/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Back to campaigns' }));
    expect(await screen.findByRole('tab', { name: 'All campaigns', selected: true })).toBeInTheDocument();
  });

  it('starts a new campaign and comes back', async () => {
    mockApi({ [`GET ${C}/dashboard`]: board, [`GET ${API}/m/audiences`]: page([]) });
    show('overview');
    await userEvent.click(screen.getByRole('button', { name: 'New campaign' }));
    expect(await screen.findByRole('heading', { name: 'New campaign' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(await screen.findByRole('tab', { name: 'Overview' })).toBeInTheDocument();
  });

  it('edits a campaign and comes back to it', async () => {
    const winter = record({ name: 'Winter', channel: 'email', status: 'planned' }, { id: 'c1' });
    mockApi({
      [`GET ${C}/c1/detail`]: { campaign: winter, counts: {}, leftOut: [], failures: [], links: [], buttons: [], devices: [], machineOpens: 0, quietNow: false }, [`GET ${C}/c1/preview`]: { contact: null, subject: '', preheader: '', body: '', problems: {}, fields: [] },
      [`GET ${API}/m/audiences`]: page([]), [`GET ${API}/m/campaigns/c1`]: winter, [`GET ${C}/c1/people`]: { reached: 0, leftOut: 0, reasons: [], items: [], total: 0, page: 1, pageSize: 25, hand: { exclude: [], include: [], leaveOut: [] } },
    });
    renderPage(<Campaigns title="Campaigns" />, { definition, session: owner, path: '/o/acme/campaigns?campaign=c1' });
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    expect(await screen.findByRole('heading', { name: 'Edit Winter' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(await screen.findByRole('button', { name: 'Back to campaigns' })).toBeInTheDocument();
  });

  it('finds a person and shows what they got', async () => {
    const asha = record({ name: 'Asha', email: 'asha@x.com' }, { id: 'p1' });
    const ben = record({ name: 'Ben', phone: '+919800000000' }, { id: 'p2' });
    const base = { email: 'asha@x.com', phone: null, reason: null, openedAt: null, clickedAt: null, unsubscribedAt: null, conversions: 0, revenue: 0, sentAt: null, at: '2026-12-01T10:00:00.000Z' };
    const api = mockApi({
      [`GET ${API}/m/contacts`]: page([asha, ben]),
      [`GET ${API}/contacts/p1/campaigns`]: {
        reached: 2, opened: 1, clicked: 1,
        items: [
          { ...base, id: 'r1', campaign: 'c1', campaignName: 'Winter', channel: 'email', status: 'sent', sentAt: '2026-12-01T10:05:00.000Z', openedAt: 'x' },
          { ...base, id: 'r2', campaign: 'c2', campaignName: 'Spring', channel: 'whatsapp', status: 'failed', reason: 'No such number' },
          { ...base, id: 'r3', campaign: 'c3', campaignName: 'Summer', channel: 'email', status: 'sent', clickedAt: 'x' },
          { ...base, id: 'r4', campaign: 'c4', campaignName: 'Autumn', channel: 'email', status: 'sent', unsubscribedAt: 'x' },
          { ...base, id: 'r5', campaign: 'c5', campaignName: 'Diwali', channel: 'email', status: 'sent', conversions: 1 },
        ],
      },
      [`GET ${API}/contacts/p2/campaigns`]: { status: 500, body: { error: 'History is not available' } },
      [`GET ${C}/c2/detail`]: { status: 404, body: { error: 'Gone' } },
    });
    show('person');
    const find = await screen.findByLabelText('Find a contact by name, email or phone');
    await userEvent.type(find, 'a');
    await userEvent.click(await screen.findByText('+919800000000'));
    expect(await screen.findByText('History is not available')).toBeInTheDocument();
    await userEvent.type(find, 's');
    await userEvent.click(await screen.findByText('asha@x.com'));
    expect(await screen.findByText('2 sent, 1 opened, 1 clicked')).toBeInTheDocument();
    for (const state of ['Opened', 'Failed', 'Clicked', 'Unsubscribed', 'Result']) expect(screen.getByText(state)).toBeInTheDocument();
    expect(screen.getByText(/No such number/)).toBeInTheDocument();
    await userEvent.click(screen.getByText('Spring'));
    expect(await screen.findByText('Gone')).toBeInTheDocument();
    expect(api.to(`GET ${API}/m/contacts`).length).toBeGreaterThan(0);
  });

  it('says when nobody matches, nothing was sent, or the search fails', async () => {
    const api = mockApi({ [`GET ${API}/m/contacts`]: page([]) });
    show('person');
    const find = await screen.findByLabelText('Find a contact by name, email or phone');
    await userEvent.type(find, 'zed');
    expect(await screen.findByText('No contact matches.')).toBeInTheDocument();
    api.set(`GET ${API}/m/contacts`, page([record({ name: 'New', email: 'new@x.com' }, { id: 'p3' })]));
    api.set(`GET ${API}/contacts/p3/campaigns`, { reached: 0, opened: 0, clicked: 0, items: [] });
    await userEvent.type(find, 'a');
    await userEvent.click(await screen.findByText('new@x.com'));
    expect(await screen.findByText('No campaign was sent to this person.')).toBeInTheDocument();
    api.set(`GET ${API}/m/contacts`, { status: 500, body: { error: 'Search is not available' } });
    await userEvent.type(find, 'b');
    expect(await screen.findByText('Search is not available')).toBeInTheDocument();
  });
});

describe('Sending rules', () => {
  const rules = { quietOn: true, quietFrom: 21, quietTo: 9, offset: 330, emailPerMinute: 60, whatsappPerMinute: 30, cap: 3, capDays: 7, testAddresses: ['qa@acme.com'], utm: true, attributionDays: 7, conversionSources: ['orders', 'leads'], version: 2 };
  const media = { image: '', video: '', document: 'https://acme.com/menu.pdf' };
  const M = `${API}/whatsapp/media`;
  const looks = { [`GET ${API}/contact-fields`]: { items: [] }, [`GET ${API}/email-theme`]: { status: 500, body: { error: 'No look' } } };

  it('lets a manager change them', async () => {
    const api = mockApi({ [`GET ${C}/settings`]: rules, [`PUT ${C}/settings`]: { ...rules, version: 3 }, [`GET ${M}`]: media, [`PUT ${M}`]: media, ...looks });
    show('rules');
    await userEvent.click(await screen.findByLabelText(/Add the campaign's name to links/));
    await userEvent.clear(screen.getByLabelText('Emails a minute'));
    await userEvent.type(screen.getByLabelText('Emails a minute'), '90');
    await userEvent.type(screen.getByLabelText('Test emails go to'), '\nboss@acme.com');
    await userEvent.click(screen.getByLabelText('From'));
    await userEvent.click(screen.getByRole('option', { name: '22:00' }));
    await userEvent.click(screen.getByLabelText('Clock'));
    await userEvent.click(screen.getByRole('option', { name: 'UTC+4:00' }));
    await userEvent.click(screen.getByLabelText('Payments'));
    await userEvent.click(screen.getByLabelText('Orders'));
    await userEvent.click(screen.getByLabelText(/Hold campaign messages at night/));
    await userEvent.click(screen.getByRole('button', { name: 'Save rules' }));
    expect(await screen.findByText('Sending rules saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${C}/settings`)[0]?.body).toEqual({ ...rules, conversionSources: ['leads', 'payments'], utm: false, quietOn: false, emailPerMinute: 90, quietFrom: 22, offset: 240, testAddresses: ['qa@acme.com', 'boss@acme.com'] });
    await userEvent.type(await screen.findByLabelText('Picture address'), 'http://acme.com/a.jpg');
    await userEvent.click(screen.getByRole('button', { name: 'Save media' }));
    expect(await screen.findByText('Use an address that starts with https://')).toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText('Picture address'));
    await userEvent.type(screen.getByLabelText('Picture address'), 'https://acme.com/a.jpg');
    await userEvent.click(screen.getByRole('button', { name: 'Save media' }));
    expect(await screen.findByText('Usual media saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${M}`).map((c) => c.body)).toEqual([{ ...media, image: 'https://acme.com/a.jpg' }]);
  });

  it('shows what is wrong, and an odd clock', async () => {
    const api = mockApi({ [`GET ${C}/settings`]: { ...rules, offset: 765 }, [`GET ${M}`]: media, ...looks, [`PUT ${C}/settings`]: { status: 422, body: { error: 'Check the form', fields: { cap: 'Use 0 for no limit, or up to 100' } } } });
    show('rules');
    expect(await screen.findByText('UTC+12:45')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Save rules' }));
    expect(await screen.findByText('Use 0 for no limit, or up to 100')).toBeInTheDocument();
    expect(screen.getByText('Check the form')).toBeInTheDocument();
    api.set(`PUT ${C}/settings`, () => { throw new Error('No connection'); });
    await userEvent.click(screen.getByRole('button', { name: 'Save rules' }));
    await waitFor(() => expect(screen.queryByText('Check the form')).toBeNull());
    expect(clock(-570)).toBe('UTC-9:30');
  });

  it('only shows them to a member, and an error', async () => {
    const api = mockApi({ [`GET ${C}/settings`]: rules, [`GET ${M}`]: media, ...looks });
    const { unmount } = show('rules', member);
    expect(await screen.findByText('Only managers change these rules.')).toBeInTheDocument();
    expect(await screen.findByLabelText('Document address')).toBeDisabled();
    expect(screen.queryByRole('button', { name: /Save/ })).toBeNull();
    unmount();
    api.set(`GET ${C}/settings`, { status: 500, body: { error: 'Rules are not available' } });
    show('rules');
    const alert = (await screen.findByText('Rules are not available')).closest('[role="alert"]') as HTMLElement;
    expect(within(alert).getByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });
});
