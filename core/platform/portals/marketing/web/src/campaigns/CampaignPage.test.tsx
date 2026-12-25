import { formatMoney } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { API, definition, member, owner } from '../fixtures.ts';
import { moved } from './AudienceCheck.tsx';
import { CampaignPage } from './CampaignPage.tsx';

// The real chart needs a canvas and is tested in platform-ui.
vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), TrendChart: ({ title }: { title: string }) => <p>{title}</p> }));

const C = `${API}/campaigns/c1`;
const onBack = vi.fn();
const onEdit = vi.fn();
const onOpen = vi.fn();
beforeEach(() => { vi.clearAllMocks(); });
vi.setConfig({ testTimeout: 20_000 });

const counts = { all: 60, waiting: 5, reached: 50, delivered: 45, opened: 20, 'not-opened': 30, clicked: 8, replied: 6, converted: 2, unsubscribed: 1, failed: 3, skipped: 2, cancelled: 0 };
const zero = Object.fromEntries(Object.keys(counts).map((k) => [k, 0]));
const detail = (values: object, more: object = {}) => ({
  campaign: { ...record({ name: 'Winter', channel: 'email', status: 'planned', goal: 'Ten orders', audience: 'a1', ...values }, { id: 'c1' }), refs: { audience: { id: 'a1', title: 'Buyers', module: 'audiences' } } },
  counts: zero, leftOut: [], failures: [], links: [], buttons: [], facts: {}, days: [], hours: [], machineOpens: 0, quietNow: false, ...more,
});
const launched = { launchedAt: '2026-12-01T10:00:00.000Z', launchedBy: 'boss@acme.com' };
const preview = { contact: 'p1', name: 'Asha', to: 'asha@x.com', channel: 'email', subject: 'Hi Asha', preheader: 'New things', body: '<p>Hello Asha</p>', mediaUrl: null, problems: {}, checks: [], fields: [] };
const people = {
  reached: 1, leftOut: 2, reasons: [{ reason: 'In an excluded list', count: 1 }], items: [{ id: 'p1', name: 'Asha', email: 'asha@x.com', phone: null, company: 'Acme', reason: null, added: true }],
  total: 30, page: 1, pageSize: 25, hand: { exclude: [], include: ['p1'], leaveOut: [] },
};
const show = (session = owner, path = '/o/acme/campaigns?campaign=c1') => renderPage(<CampaignPage id="c1" onBack={onBack} onEdit={onEdit} onOpen={onOpen} />, { definition, session, path });
const press = (name: string | RegExp) => userEvent.click(screen.getByRole('button', { name }));

describe('A campaign before it goes out', () => {
  it('shows the message, sends a test and launches after asking', async () => {
    const api = mockApi({
      [`GET ${C}/detail`]: detail({}), [`GET ${C}/preview`]: preview,
      [`POST ${C}/test`]: { status: 422, body: { error: 'Check the form', fields: { to: 'Say where the test goes' } } },
      [`POST ${C}/do/launch`]: {},
    });
    show();
    expect(await screen.findByText('As Asha gets it.')).toBeInTheDocument();
    expect(screen.getByText('Hi Asha')).toBeInTheDocument();
    expect(screen.getByText('Ten orders')).toBeInTheDocument();
    await press('Edit');
    expect(onEdit).toHaveBeenCalled();
    await press('Back to campaigns');
    expect(onBack).toHaveBeenCalled();

    await press('Send a test');
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send test' }));
    expect(await within(dialog).findByText('Say where the test goes')).toBeInTheDocument();
    api.set(`POST ${C}/test`, { sent: ['qa@acme.com', 'b@acme.com'] });
    await userEvent.type(within(dialog).getByLabelText('Email addresses'), 'qa@acme.com, b@acme.com');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send test' }));
    expect(await screen.findByText('Test sent to qa@acme.com, b@acme.com.')).toBeInTheDocument();
    expect(api.to(`POST ${C}/test`).at(-1)?.body).toEqual({ to: ['qa@acme.com', 'b@acme.com'], contact: '' });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    await press('Launch');
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    expect(api.to(`POST ${C}/do/launch`)).toHaveLength(0);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await press('Launch');
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Launch' }));
    expect(await screen.findByText('Campaign launched.')).toBeInTheDocument();
    expect(api.to(`POST ${C}/do/launch`)).toHaveLength(1);
  });

  it('says what is missing and why a launch was refused', async () => {
    const api = mockApi({ [`GET ${C}/detail`]: detail({}), [`GET ${C}/preview`]: { ...preview, contact: null, name: null, to: null, problems: { subject: 'Write a subject', body: 'Write the message' }, checks: [{ level: 'error', field: 'body', text: 'A link is broken' }, { level: 'warning', field: 'subject', text: 'The subject is long' }] } });
    const { unmount } = show();
    expect(await screen.findByText('Before it can go out: Write a subject. Write the message. A link is broken.')).toBeInTheDocument();
    expect(screen.getByText('The subject is long')).toBeInTheDocument();
    expect(screen.getByText('Nobody is in the audience yet, so personal fields are empty.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Launch' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Ask for approval' })).toBeDisabled();
    unmount();
    api.set(`GET ${C}/preview`, preview);
    api.set(`POST ${C}/do/launch`, { status: 422, body: { error: 'Check the form', fields: { audience: 'Pick the audience', subject: 'Write a subject' } } });
    show();
    await screen.findByText('Hi Asha');
    await press('Launch');
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Launch' }));
    expect(await screen.findByText('Pick the audience. Write a subject.')).toBeInTheDocument();
  });

  it('lets a member ask for approval, and take it back', async () => {
    const api = mockApi({ [`GET ${C}/detail`]: detail({}), [`GET ${C}/preview`]: preview, [`POST ${C}/submit`]: {}, [`GET ${API}/staff`]: { items: [{ email: 'boss@acme.com', name: 'Bo Boss', role: 'owner' }] }, [`POST ${C}/do/withdraw`]: {} });
    show(member);
    await screen.findByText('Hi Asha');
    expect(screen.queryByRole('button', { name: 'Launch' })).toBeNull();
    await press('Ask for approval');
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await press('Ask for approval');
    await userEvent.click(screen.getByLabelText('Reviewer (optional)'));
    await userEvent.click(await screen.findByRole('option', { name: /Bo Boss/ }));
    await userEvent.type(screen.getByLabelText('Note (optional)'), 'For Friday');
    api.set(`GET ${C}/detail`, detail({ status: 'pending-approval' }));
    await press('Ask');
    expect(await screen.findByText('Waiting for approval.')).toBeInTheDocument();
    expect(api.to(`POST ${C}/submit`)[0]?.body).toEqual({ reviewer: 'boss@acme.com', note: 'For Friday' });
    await userEvent.click(await screen.findByRole('button', { name: 'Take back' }));
    await waitFor(() => expect(api.to(`POST ${C}/do/withdraw`)).toHaveLength(1));
    expect(screen.queryByRole('button', { name: 'Edit' })).toBeNull();
  });

  it('shows a WhatsApp message, and errors', async () => {
    const api = mockApi({ [`GET ${C}/detail`]: detail({ channel: 'whatsapp', status: 'scheduled', scheduledAt: '2026-12-24T04:30:00.000Z', ...launched }), [`GET ${C}/preview`]: { ...preview, name: null, to: '+9198', subject: 'winter_offer', body: '' }, [`POST ${C}/test`]: { sent: ['+91 98'] } });
    const first = show(owner, '/o/acme/campaigns?campaign=c1&view=message');
    expect(await screen.findByText('winter_offer')).toBeInTheDocument();
    expect(screen.getByText('As +9198 gets it.')).toBeInTheDocument();
    expect(screen.getByText('None')).toBeInTheDocument();
    expect(screen.getByText(/^Goes out /)).toBeInTheDocument();
    await press('Send a test');
    await userEvent.type(screen.getByLabelText('Phone numbers'), '+91 98');
    await press('Send test');
    await waitFor(() => expect(api.to(`POST ${C}/test`)[0]?.body).toEqual({ to: ['+91 98'], contact: '' }));
    first.unmount();
    api.set(`GET ${C}/preview`, { status: 500, body: { error: 'No preview now' } });
    show(owner, '/o/acme/campaigns?campaign=c1&view=message');
    expect(await screen.findByText('No preview now')).toBeInTheDocument();
  });
});

describe('The message', () => {
  it('reads as another person, and tells when a step had no connection', async () => {
    const one = people.items[0]!;
    const api = mockApi({
      [`GET ${C}/detail`]: detail({}), [`GET ${C}/preview`]: preview, [`POST ${C}/duplicate`]: () => { throw new Error('No connection'); },
      [`GET ${C}/people`]: { ...people, items: [one, { ...one, id: 'p2', name: null }, { ...one, id: 'p3', name: null, email: null, phone: '+9198' }] },
    });
    show();
    await userEvent.click(await screen.findByLabelText('Read it as'));
    expect(screen.getByRole('option', { name: '+9198' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('option', { name: 'asha@x.com' }));
    await waitFor(() => expect(api.to(`GET ${C}/preview`).at(-1)?.query.get('contact')).toBe('p2'));
    await press('Duplicate');
    expect(await screen.findByText(/connection/i)).toBeInTheDocument();
    expect(onOpen).not.toHaveBeenCalled();
  });
});

describe('Who gets it', () => {
  const path = '/o/acme/campaigns?campaign=c1&view=audience';

  it('moves people between the sides', () => {
    const hand = { exclude: ['l1'], include: ['a'], leaveOut: ['b'] };
    expect(moved(hand, { id: 'a', reason: null })).toEqual({ exclude: ['l1'], include: [], leaveOut: ['b', 'a'] });
    expect(moved(hand, { id: 'b', reason: 'Left out by hand' })).toEqual({ exclude: ['l1'], include: ['a'], leaveOut: [] });
    expect(moved(hand, { id: 'c', reason: 'In an excluded list' })).toEqual({ exclude: ['l1'], include: ['a', 'c'], leaveOut: ['b'] });
  });

  it('takes somebody out, looks at who is left out, pages and searches', async () => {
    const out = { ...people, total: 2, items: [{ id: 'p2', name: null, email: null, phone: '+9198', company: null, reason: 'In an excluded list', added: false }, { id: 'p3', name: 'Cat', email: null, phone: null, company: null, reason: 'No email address', added: false }] };
    const api = mockApi({ [`GET ${C}/detail`]: detail({}), [`GET ${C}/preview`]: preview, [`GET ${C}/people`]: people, [`PUT ${C}/people`]: people });
    show(owner, path);
    expect(await screen.findByText('Added by hand')).toBeInTheDocument();
    expect(screen.getByText('1 added by hand')).toBeInTheDocument();
    expect(screen.getByText('1–25 of 30')).toBeInTheDocument();
    await press('Leave out');
    await waitFor(() => expect(api.to(`PUT ${C}/people`)[0]?.body).toEqual({ exclude: [], include: [], leaveOut: ['p1'] }));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Next' })).toBeEnabled());
    api.set(`GET ${C}/people`, { ...people, page: 2 });
    await press('Next');
    expect(await screen.findByText('26–30 of 30')).toBeInTheDocument();
    api.set(`GET ${C}/people`, people);
    await press('Previous');
    expect(await screen.findByText('1–25 of 30')).toBeInTheDocument();

    api.set(`GET ${C}/people`, out);
    api.set(`PUT ${C}/people`, { status: 409, body: { error: 'It was launched meanwhile' } });
    await press('Who is left out');
    expect(await screen.findByText('No email address')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Send it anyway' })).toHaveLength(1);
    await press('Send it anyway');
    expect(await screen.findByText('It was launched meanwhile')).toBeInTheDocument();
    api.set(`GET ${C}/people`, { ...people, items: [], total: 0 });
    await userEvent.type(screen.getByLabelText('Search people'), 'zed');
    expect(await screen.findByText('Nobody here.')).toBeInTheDocument();
    expect(api.to(`GET ${C}/people`).at(-1)?.query.get('q')).toBe('zed');
    await press('Who gets it');
    await waitFor(() => expect(api.to(`GET ${C}/people`).at(-1)?.query.get('show')).toBe('reached'));
  });

  it('shows why it cannot load, and is read-only while it waits for approval', async () => {
    const api = mockApi({ [`GET ${C}/detail`]: detail({ status: 'pending-approval' }), [`GET ${C}/preview`]: preview, [`GET ${C}/people`]: { status: 500, body: { error: 'People are not available' } } });
    const first = show(owner, path);
    expect(await screen.findByText('People are not available')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Approve and launch' })).toBeInTheDocument();
    first.unmount();
    api.set(`GET ${C}/people`, people);
    show(owner, path);
    expect(await screen.findByText('Asha')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Leave out' })).toBeNull();
  });
});

describe('A launched campaign', () => {
  const done = detail({ status: 'completed', sentAt: '2026-12-01T11:00:00.000Z', recipients: 60, unsubscribes: 1, ...launched }, {
    counts, leftOut: [{ reason: 'Opted out of marketing email', count: 2 }], failures: [{ reason: 'Mailbox full', count: 3 }],
    links: [{ url: 'https://shop.example/', clicks: 9, people: 1 }], buttons: [{ text: 'Book', url: 'https://m.example/r/a', clicks: 1 }, { text: 'Help', url: 'https://help.example/', clicks: null }], facts: { device: [{ value: 'phone', count: 12 }], os: [{ value: 'unknown', count: 3 }], browser: [], country: [{ value: 'India', count: 9 }] },
    days: [{ day: '2026-12-01', opens: 12, clicks: 9 }], hours: Array.from({ length: 24 }, (_, h) => ({ opens: h === 23 ? 12 : 0, clicks: h === 9 ? 9 : 0 })), machineOpens: 4,
  });

  it('shows the results and tries the failed ones again', async () => {
    const api = mockApi({ [`GET ${C}/detail`]: done, [`GET ${C}/preview`]: preview, [`POST ${C}/do/retry`]: {} });
    show();
    expect(await screen.findByText('https://shop.example/: 9 clicks by 1 person')).toBeInTheDocument();
    expect(screen.getByText('Button “Book”, https://m.example/r/a: 1 click')).toBeInTheDocument();
    expect(screen.getByText(/^Button “Help”, .*not counted/)).toBeInTheDocument();
    for (const text of ['phone: 12', 'Not known: 3', 'India: 9', 'Most of them between 23:00 and 00:00.', 'Opens and clicks by day']) expect(screen.getAllByText(text)[0]).toBeInTheDocument();
    expect(screen.getByText('Replied').parentElement).toHaveTextContent('6');
    expect(screen.getByText('Opted out of marketing email: 2')).toBeInTheDocument();
    expect(screen.getByText('Mailbox full: 3')).toBeInTheDocument();
    expect(screen.getByText('Buyers')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Edit' })).toBeNull();
    await press('Retry 3 failed');
    await userEvent.click(await screen.findByRole('button', { name: 'Send again' }));
    expect(await screen.findByText('Sending the failed messages again.')).toBeInTheDocument();
    expect(api.to(`POST ${C}/do/retry`)).toHaveLength(1);
  });

  it('pauses, resumes, cancels and copies', async () => {
    const api = mockApi({
      [`GET ${C}/detail`]: detail({ status: 'active', error: 'Two messages were too long', ...launched }, { quietNow: true }), [`GET ${C}/preview`]: preview,
      [`POST ${C}/do/pause`]: {}, [`POST ${C}/do/resume`]: { status: 409, body: { error: 'This campaign is not paused.' } }, [`POST ${C}/do/cancel`]: {}, [`POST ${C}/duplicate`]: { campaign: record({}, { id: 'c9' }) },
    });
    show();
    expect(await screen.findByText('Two messages were too long')).toBeInTheDocument();
    expect(screen.getByText(/These are quiet hours/)).toBeInTheDocument();
    expect(screen.getByText('The message has no links.')).toBeInTheDocument();
    expect(screen.getByText('Nobody opened it yet.')).toBeInTheDocument();
    api.set(`GET ${C}/detail`, detail({ status: 'paused', ...launched }));
    await press('Pause');
    expect(await screen.findByText('Campaign paused.')).toBeInTheDocument();
    await userEvent.click(await screen.findByRole('button', { name: 'Resume' }));
    await waitFor(() => expect(api.to(`POST ${C}/do/resume`)).toHaveLength(1));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Duplicate' })).toBeEnabled());
    await press('Duplicate');
    await waitFor(() => expect(onOpen).toHaveBeenCalledWith('c9'));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Cancel' })).toBeEnabled());
    await press('Cancel');
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel campaign' }));
    await waitFor(() => expect(api.to(`POST ${C}/do/cancel`)).toHaveLength(1));
  });

  it('only shows a campaign of another channel', async () => {
    mockApi({ [`GET ${C}/detail`]: detail({ channel: 'events', status: 'active', goal: null }) });
    show();
    expect(await screen.findByText(/runs outside this portal/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Pause' })).toBeNull();
    expect(screen.getByText('About')).toBeInTheDocument();
  });

  it('lists the people by what they did, with one story, a file and a new audience', async () => {
    const asha = { id: 'r1', contact: 'p1', name: 'Asha', email: 'asha@x.com', phone: null, status: 'delivered', reason: null, sentAt: '2026-12-01T10:05:00.000Z', deliveredAt: null, openedAt: null, clickedAt: null, unsubscribedAt: null, repliedAt: null, opens: 2, clicks: 1, conversions: 1, revenue: 450 };
    const ben = { ...asha, id: 'r2', name: 'Ben', email: null, phone: '+9198', status: 'skipped', reason: 'No email address', sentAt: null, conversions: 0 };
    const api = mockApi({
      [`GET ${C}/detail`]: done, [`GET ${C}/preview`]: preview, [`GET ${C}/recipients`]: { items: [asha, ben, { ...ben, id: 'r3', name: 'Cem', status: 'delivered', reason: null, repliedAt: '2026-12-01T11:00:00.000Z' }], total: 60, page: 1, pageSize: 25 },
      [`GET ${API}/campaign-people/r1/events`]: { items: [{ kind: 'sent', detail: null, device: null, at: '2026-12-01T10:05:00.000Z' }, { kind: 'click', detail: 'https://shop.example/', device: 'phone, Chrome', at: '2026-12-01T10:06:00.000Z' }] },
      [`GET ${API}/campaign-people/r2/events`]: { status: 500, body: { error: 'The story is not available' } },
      [`GET ${API}/contacts/p1/campaigns`]: { items: [], reached: 0, opened: 0, clicked: 0 },
      [`POST ${C}/audience`]: { status: 422, body: { error: 'Check the form', fields: { name: 'There is a list with this name' } } },
    });
    show(owner, '/o/acme/campaigns?campaign=c1&view=people');
    expect(await screen.findByText('No email address')).toBeInTheDocument();
    expect(screen.getByText('Left out')).toBeInTheDocument();
    expect(screen.getByText('Replied')).toBeInTheDocument();
    expect(screen.getByText(formatMoney(450))).toBeInTheDocument();
    await userEvent.click(screen.getAllByRole('button', { name: 'Story' })[0]!);
    expect(await screen.findByText(/Pressed a link: https:\/\/shop.example\/ \(phone, Chrome\)/)).toBeInTheDocument();
    await press(/close/i);
    await waitFor(() => expect(screen.queryByText(/Pressed a link/)).toBeNull());
    await userEvent.click(screen.getAllByRole('button', { name: 'Story' })[1]!);
    expect(await screen.findByText('The story is not available')).toBeInTheDocument();
    await press(/close/i);
    await waitFor(() => expect(screen.queryByText('The story is not available')).toBeNull());

    await press('Next');
    await waitFor(() => expect(api.to(`GET ${C}/recipients`).at(-1)?.query.get('page')).toBe('2'));
    await userEvent.click(screen.getByLabelText('Show'));
    await userEvent.click(screen.getByRole('option', { name: 'Did not open (30)' }));
    await waitFor(() => expect(api.to(`GET ${C}/recipients`).at(-1)?.query.get('which')).toBe('not-opened'));
    expect(screen.getByRole('link', { name: 'Download CSV' })).toHaveAttribute('href', `${C}/recipients.csv?which=not-opened`);

    await press('Keep as audience');
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByLabelText('Name')).toHaveValue('Winter: Did not open');
    await userEvent.clear(within(dialog).getByLabelText('Name'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Make the audience' }));
    expect(await within(dialog).findByText('Give the list a name')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Name'), 'Buyers');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Make the audience' }));
    expect(await within(dialog).findByText('There is a list with this name')).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText('Name'));
    api.set(`POST ${C}/audience`, { list: record({}), people: 30 });
    await userEvent.type(within(dialog).getByLabelText('Name'), 'Remind');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Make the audience' }));
    expect(await screen.findByText('Audience made with 30 people.')).toBeInTheDocument();
    expect(api.to(`POST ${C}/audience`).at(-1)?.body).toEqual({ name: 'Remind', which: 'not-opened' });

    api.set(`GET ${C}/recipients`, { items: [], total: 0, page: 1, pageSize: 25 });
    await userEvent.type(screen.getByLabelText('Search people'), 'zed');
    expect(await screen.findByText('Nobody here.')).toBeInTheDocument();
  });

  it('shows what it brought', async () => {
    const path = '/o/acme/campaigns?campaign=c1&view=brought';
    const one = { id: 'o1', contact: 'p1', name: 'Asha', source: 'orders', label: 'ORD-7', amount: 450, at: '2026-12-02T10:00:00.000Z' };
    const api = mockApi({ [`GET ${C}/detail`]: done, [`GET ${C}/preview`]: preview, [`GET ${C}/conversions`]: { items: [one], total: 1, revenue: 450, days: 7, sources: ['orders', 'leads'], perPerson: 9, perBudget: 1.5 } });
    const first = show(owner, path);
    expect(await screen.findByText('Order: ORD-7')).toBeInTheDocument();
    expect(screen.getByText(/^Orders, Converted leads within 7 days after/)).toBeInTheDocument();
    expect(screen.getByText('For each 1 spent')).toBeInTheDocument();
    first.unmount();
    api.set(`GET ${C}/conversions`, { items: [], total: 0, revenue: 0, days: 7, sources: [], perPerson: null, perBudget: null });
    const second = show(owner, path);
    expect(await screen.findByText(/^Nothing counts as a result/)).toBeInTheDocument();
    expect(screen.queryByText('For each 1 spent')).toBeNull();
    second.unmount();
    api.set(`GET ${C}/conversions`, { status: 500, body: { error: 'Results are away' } });
    show(owner, path);
    expect(await screen.findByText('Results are away')).toBeInTheDocument();
  });

  it('says when the people cannot load', async () => {
    mockApi({ [`GET ${C}/detail`]: done, [`GET ${C}/preview`]: preview, [`GET ${C}/recipients`]: { status: 500, body: { error: 'People are not available' } } });
    show(owner, '/o/acme/campaigns?campaign=c1&view=people');
    expect(await screen.findByText('People are not available')).toBeInTheDocument();
  });
});
