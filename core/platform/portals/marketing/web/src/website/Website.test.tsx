import { formatDateTime } from '@dashapp/platform-ui';
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { definition, member, owner } from '../fixtures.ts';
import { choose } from '../planner/fixtures.ts';
import { newVariant } from './api.ts';
import { datesText } from './CampaignPage.tsx';
import { web, webDetail, webLead } from './fixtures.ts';
import { ink } from './Preview.tsx';
import { daysOf, Website } from './Website.tsx';

vi.mock('react-chartjs-2', () => ({ Line: () => <div />, Bar: () => <div />, Doughnut: () => <div /> }));

const API = '/api/o/acme/web-campaigns';
const LEADS = '/api/o/acme/web-leads';
const SAFETY = '/api/o/acme/web-safety';
const VISIT = '/api/o/acme/web-visit';
const ISSUES = '/api/o/acme/web-issues';
const show = (session = owner, path = '/o/acme') => renderPage(<Website title="Website campaigns" />, { definition, session, path });
const tab = async (name: RegExp) => userEvent.click(await screen.findByRole('tab', { name }));
const press = async (name: string | RegExp) => userEvent.click(await screen.findByRole('button', { name }));
const look = web({ id: 'w2', kind: 'look', name: 'Festival', accent: '#f9a825', state: 'scheduled' });
const two = [{ ...newVariant(), id: 'a', title: 'Half price' }, { ...newVariant(), id: 'b', title: 'Last days' }];

describe('the list', () => {
  it('keeps seasonal looks apart and opens one', async () => {
    const api = mockApi({ [`GET ${API}`]: { status: 500, body: { error: 'Down' } } });
    show(member);
    expect(await screen.findByText('Down')).toBeInTheDocument();
    api.set(`GET ${API}`, { items: [web(), look] });
    await press('Try again');
    expect(await screen.findByText('Summer sale')).toBeInTheDocument();
    expect(screen.queryByText('Festival')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'New campaign' })).toBeInTheDocument();
    await tab(/Seasonal looks/);
    api.set(`GET ${API}/w2`, webDetail(look));
    await userEvent.click(await screen.findByText('Festival'));
    expect(await screen.findByRole('heading', { level: 1, name: 'Festival' })).toBeInTheDocument();
    await press('Back to the website campaigns');
    expect(await screen.findByRole('table', { name: 'Seasonal looks' })).toBeInTheDocument();
  }, 20_000);

  it('makes a new campaign and a new look', async () => {
    const api = mockApi({ [`GET ${API}`]: { items: [] }, [`POST ${API}`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { pages: 'Too many pages' } } } });
    show();
    await press('New campaign');
    const box = await screen.findByRole('dialog', { name: 'New website campaign' });
    const type = (label: string | RegExp, value: string) => fireEvent.change(within(box).getByLabelText(label), { target: { value } });
    await choose('When it shows', 'After some seconds', box);
    await userEvent.click(within(box).getByLabelText('Ask for an email address'));
    type('Seconds', '0');
    type('What people agree to', '');
    type('Show on these pages', 'sale');
    type('Button', 'Go');
    await userEvent.click(within(box).getByLabelText('The same days every year'));
    await press('Save');
    for (const text of ['Give it a name', 'A yearly one needs a start and an end within a year', /^Write up to 30 paths/, 'Enter a whole number from 1 to 600.', 'Each version needs a title or a text', 'Say what people agree to']) {
      expect(await within(box).findByText(text)).toBeInTheDocument();
    }
    expect(api.to(`POST ${API}`)).toHaveLength(0);
    type('Name', 'New one');
    type('Seconds', '9');
    await choose('When it shows', 'After some of the page was scrolled', box);
    type('Percent of the page', '40');
    await choose('Devices', 'Phones', box);
    type('Starts', '2026-12-20T10:00');
    type('Ends', '2026-12-19T10:00');
    await userEvent.click(within(box).getByLabelText('The same days every year'));
    await press('Add dates');
    type('From', '2027-11-02T10:00');
    type('Until', '2027-11-01T10:00');
    type('Times one visitor sees it', '3');
    await userEvent.click(within(box).getByLabelText('Not again for people who sent the form'));
    type('Show on these pages', '/shop/*\n/sale');
    type('Hours until it comes back', '24');
    type('What people agree to', 'Send me offers');
    type('Thanks', 'Thank you');
    await userEvent.click(within(box).getByLabelText('Ask for the name'));
    await userEvent.click(within(box).getByLabelText('Ask for the phone number'));
    await userEvent.click(within(box).getByLabelText('Offer a text box for a message'));
    type('Title', 'Half price');
    type('Text', 'Until Sunday');
    expect(within(box).queryByLabelText('Button goes to')).not.toBeInTheDocument();
    expect(within(box).getByRole('img', { name: 'Preview: Half price' })).toHaveTextContent('Your phoneYour message');
    await press('Add a version to test');
    fireEvent.change(within(box).getAllByLabelText('Share')[1]!, { target: { value: '30' } });
    await userEvent.click(within(box).getAllByLabelText('Own colours')[1]!);
    fireEvent.change(within(box).getByLabelText('Background'), { target: { value: '#0b3d2e' } });
    fireEvent.change(within(box).getByLabelText('Text colour'), { target: { value: '#ffffff' } });
    fireEvent.change(within(box).getAllByLabelText('Picture address')[1]!, { target: { value: 'https://x.example/a.png' } });
    await press('Save');
    expect(await within(box).findAllByText('It has to end after it starts')).toHaveLength(2);
    type('Until', '2027-11-05T10:00');
    expect(within(box).getByText('Each version needs a title or a text')).toBeInTheDocument();
    type('Ends', '2026-12-25T10:00');
    fireEvent.change(within(box).getAllByLabelText('Text')[1]!, { target: { value: 'Last days' } });
    await press('Save');
    expect(await within(box).findByText('Too many pages')).toBeInTheDocument();
    api.set(`POST ${API}`, web({ id: 'w9', state: 'draft' }));
    api.set(`GET ${API}/w9`, webDetail(web({ id: 'w9', state: 'draft', name: 'New one' })));
    await press('Save');
    expect(await screen.findByRole('heading', { level: 1, name: 'New one' })).toBeInTheDocument();
    const { campaign } = api.to(`POST ${API}`).at(-1)!.body as { campaign: Record<string, unknown> };
    expect(campaign).toMatchObject({
      kind: 'popup', device: 'mobile', trigger: 'scroll', triggerValue: 40, againHours: 24, yearly: false, maxViews: 3, onceDone: true, dates: [{ startsAt: new Date('2027-11-02T10:00').toISOString(), endsAt: new Date('2027-11-05T10:00').toISOString() }], pages: ['/shop/*', '/sale'],
      startsAt: new Date('2026-12-20T10:00').toISOString(), form: { on: true, askName: false, askPhone: true, askMessage: true, consent: 'Send me offers', thanks: 'Thank you' },
      variants: [{ title: 'Half price' }, { weight: 30, background: '#0b3d2e', color: '#ffffff', image: 'https://x.example/a.png' }],
    });

    await press('Back to the website campaigns');
    await press('New seasonal look');
    const form = await screen.findByRole('dialog', { name: 'New website campaign' });
    expect(within(form).queryByLabelText('When it shows')).not.toBeInTheDocument();
    fireEvent.change(within(form).getByLabelText('Accent colour'), { target: { value: '#f9a825' } });
    fireEvent.change(within(form).getByLabelText('Name'), { target: { value: 'Festival' } });
    await choose('What it is', 'Top bar', form);
    await userEvent.click(within(form).getByLabelText('Own colours'));
    await userEvent.click(within(form).getByLabelText('Own colours'));
    fireEvent.change(within(form).getByLabelText('Button'), { target: { value: 'Go' } });
    fireEvent.change(within(form).getByLabelText('Button goes to'), { target: { value: 'sale' } });
    fireEvent.change(within(form).getByLabelText('Picture address'), { target: { value: 'x' } });
    await press('Save');
    expect(await within(form).findByText('Use an https:// address or a path like /sale')).toBeInTheDocument();
    fireEvent.change(within(form).getByLabelText('Button goes to'), { target: { value: '' } });
    expect(await within(form).findByText('A button needs a label and a link')).toBeInTheDocument();
    fireEvent.change(within(form).getByLabelText('Button'), { target: { value: '' } });
    expect(within(form).getByLabelText('Name')).toHaveValue('Festival');
    expect(within(form).getByRole('img', { name: 'Preview: empty' })).toBeInTheDocument();
    for (const [start, name] of [['Newsletter sign-up', 'Newsletter sign-up'], ['Offer before they leave', 'Offer before they leave'], ['Announcement bar', 'Announcement'], ['Last days of an offer', 'Last days'], ['Call me back', 'Call me back'], ['Season of the year', 'Season'], ['Nothing', '']]) {
      await choose('Start from', start!, form);
      expect(within(form).getByLabelText('Name')).toHaveValue(name);
    }
    await press('Cancel');
    await press('Yes, close');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  }, 60_000);
});

describe('one campaign', () => {
  it('shows its results, pages, setup and history', async () => {
    const api = mockApi({ [`GET ${API}/w1`]: { status: 404, body: { error: 'Gone' } }, [`GET ${LEADS}`]: { items: [webLead()] } });
    show(member, '/o/acme?web=w1');
    expect(await screen.findByText('Gone')).toBeInTheDocument();
    const all = web({ variants: two, exceptPages: ['/checkout*'], trigger: 'delay', triggerValue: 9, meets: [{ id: 'w3', name: 'Other', priority: 70 }] });
    api.set(`GET ${API}/w1`, webDetail(all, { leader: 'b', sure: false }));
    await press('Try again');
    expect(await screen.findByText(/Other \(priority 70\)/)).toBeInTheDocument();
    expect(screen.getByText(/Version B is ahead, but it may be luck. Wait until every version was seen by at least 100 people/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Pause' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /to everybody/ })).not.toBeInTheDocument();
    await choose('Period', 'Last 7 days');
    await waitFor(() => expect(api.to(`GET ${API}/w1`).at(-1)!.query.get('days')).toBe('7'));
    await tab(/^Pages/);
    expect(await screen.findByText('/shop')).toBeInTheDocument();
    await tab(/^Leads/);
    expect(await screen.findByText('asha@example.com')).toBeInTheDocument();
    expect(api.to(`GET ${LEADS}`).at(-1)!.query.get('campaign')).toBe('w1');
    await tab(/^Setup/);
    expect(await screen.findByText('After some seconds: 9 seconds')).toBeInTheDocument();
    expect(screen.getByText('Never on: /checkout*')).toBeInTheDocument();
    expect(screen.getByText('Again 168 hours after it was closed')).toBeInTheDocument();
    await tab(/^History/);
    expect(await screen.findByText(`Spring sale, until owner@acme.com changed it on ${formatDateTime('2026-12-10T10:00:00Z')}`)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Put this back' })).not.toBeInTheDocument();
  }, 20_000);

  it('lets an admin run it, pick a version and put an older one back', async () => {
    const at = (state: string, more = {}) => webDetail(web({ state, variants: two, ...more }), { leader: 'a', sure: true });
    const api = mockApi({ [`GET ${API}`]: { items: [] }, [`GET ${API}/w1`]: at('live'), [`POST ${API}/w1/pause`]: web(), [`POST ${API}/w1/winner/b`]: web(), [`POST ${API}/w1/versions/v1`]: web() });
    show(owner, '/o/acme?web=w1');
    expect(await screen.findByText('Version A does better, and that is more than luck.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete' })).not.toBeInTheDocument();
    api.set(`GET ${API}/w1`, at('live', { winner: 'b' }));
    await press('Show B to everybody');
    expect(await screen.findByText('Everybody sees version B.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Show B to everybody' })).not.toBeInTheDocument();
    api.set(`POST ${API}/w1/test`, { status: 409, body: { error: 'Try later' } });
    await press('Go on testing');
    await waitFor(() => expect(api.to(`POST ${API}/w1/test`)).toHaveLength(1));
    await tab(/^History/);
    await press('Put this back');
    await waitFor(() => expect(api.to(`POST ${API}/w1/versions/v1`)).toHaveLength(1));
    api.set(`GET ${API}/w1`, at('paused'));
    await press('Pause');
    api.set(`POST ${API}/w1/stop`, web());
    api.set(`GET ${API}/w1`, at('ended'));
    await screen.findByRole('button', { name: 'Start' });
    await press('Stop');
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Stop' })).not.toBeInTheDocument());

    api.set(`PUT ${API}/w1`, web());
    await press('Edit');
    await press('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await press('Edit');
    await press('Save');
    await waitFor(() => expect(api.to(`PUT ${API}/w1`).at(-1)!.body).toMatchObject({ rev: 3, campaign: { name: 'Summer sale' } }));
    expect((api.to(`PUT ${API}/w1`)[0]!.body as { campaign: object }).campaign).not.toHaveProperty('id');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await press('Delete');
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete Summer sale?' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    api.set(`POST ${API}/w1/copy`, web({ id: 'w5' }));
    api.set(`GET ${API}/w5`, webDetail(web({ id: 'w5', name: 'Summer sale (copy)', state: 'draft' }), { versions: [], total: webDetail().total }));
    await press('Copy');
    expect(await screen.findByRole('heading', { level: 1, name: 'Summer sale (copy)' })).toBeInTheDocument();
    await tab(/^History/);
    expect(await screen.findByText(/Nothing was changed yet/)).toBeInTheDocument();
    api.set(`POST ${API}/w5/start`, web({ id: 'w5' }));
    await press('Start');
    await waitFor(() => expect(api.to(`POST ${API}/w5/start`)).toHaveLength(1));
    const remove = async () => {
      await press('Delete');
      await userEvent.click(within(await screen.findByRole('dialog', { name: /^Delete/ })).getByRole('button', { name: 'Delete' }));
    };
    api.set(`POST ${API}/w5/remove`, { status: 409, body: { error: 'It is on the website now.' } });
    await remove();
    await waitFor(() => expect(api.to(`POST ${API}/w5/remove`)).toHaveLength(1));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Delete' })).toBeEnabled());
    api.set(`POST ${API}/w5/remove`, {});
    await remove();
    expect(await screen.findByRole('tab', { name: /Seasonal looks/ })).toBeInTheDocument();
  }, 60_000);

  it('changes the times of a campaign that has several', async () => {
    const times = { startsAt: '2027-11-02T10:00:00.000Z', endsAt: '2027-11-05T10:00:00.000Z' };
    const c = web({ state: 'draft', status: 'draft', startsAt: '2026-12-20T10:00:00.000Z', endsAt: '2026-12-26T10:00:00.000Z', dates: [times] });
    const api = mockApi({ [`GET ${API}/w1`]: webDetail(c), [`PUT ${API}/w1`]: c });
    show(owner, '/o/acme?web=w1');
    const sent = async () => {
      await press('Save');
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
      return (api.to(`PUT ${API}/w1`).at(-1)!.body as { campaign: Record<string, unknown> }).campaign;
    };
    await press('Edit');
    expect(within(await screen.findByRole('dialog')).getByLabelText('Until')).not.toHaveValue('');
    expect((await sent()).dates).toEqual([times]);
    await press('Edit');
    await userEvent.click(await screen.findByLabelText('The same days every year'));
    // A yearly one has no more dates of its own.
    expect((await sent()).dates).toEqual([]);
  }, 20_000);

  it('writes a banner with a video and the time that is left', async () => {
    const api = mockApi({ [`GET ${API}`]: { items: [] }, [`GET ${API}/w9`]: webDetail(web({ id: 'w9' })), [`POST ${API}`]: web({ id: 'w9' }) });
    show(owner);
    await press('New campaign');
    const box = await screen.findByRole('dialog', { name: 'New website campaign' });
    await choose('What it is', 'Banner inside a page', box);
    const type = (label: string, value: string) => fireEvent.change(within(box).getByLabelText(label), { target: { value } });
    type('Name', 'Diwali');
    type('Title', 'Festival prices');
    type('Video address', 'https://x.example/a.mp4');
    type('Where it goes', '');
    await userEvent.click(within(box).getByLabelText('Show the time that is left until it ends'));
    await press('Save');
    expect(await within(box).findByText('Say where it goes')).toBeInTheDocument();
    expect(within(box).getByText('A countdown needs the day it ends')).toBeInTheDocument();
    expect(within(box).getByRole('img', { name: 'Preview: Festival prices' })).toHaveTextContent('▶ VideoFestival prices2 days 03:04:05');
    type('Where it goes', 'top-of-shop');
    expect(await within(box).findByText(/<div id="top-of-shop">/)).toBeInTheDocument();
    type('Ends', '2027-12-19T10:00');
    await press('Save');
    await waitFor(() => expect(api.to(`POST ${API}`)).toHaveLength(1));
    expect((api.to(`POST ${API}`)[0]!.body as { campaign: object }).campaign).toMatchObject({ kind: 'banner', place: 'top-of-shop', countdown: true, variants: [{ video: 'https://x.example/a.mp4' }] });
  }, 20_000);

  it('tells where a banner goes, and what a look does on the page', async () => {
    const api = mockApi({ [`GET ${API}/w1`]: webDetail(web({ kind: 'banner', place: 'dash-banner', countdown: true })) });
    const first = show(owner, '/o/acme?web=w1&selectedtab=setup');
    expect(await screen.findByText('In the element dash-banner of the page')).toBeInTheDocument();
    expect(screen.getByText('It shows the time that is left')).toBeInTheDocument();
    first.unmount();
    api.set(`GET ${API}/w1`, webDetail(web({ kind: 'look', accent: '#f9a825', effect: 'lights', countdown: true })));
    show(owner, '/o/acme?web=w1&selectedtab=setup');
    expect(await screen.findByText('Lights along the top')).toBeInTheDocument();
  }, 20_000);

  it('says when nothing is ahead, and how a form and a look appear', async () => {
    const form = { on: true, askName: true, askPhone: false, askMessage: false, consent: 'Send me offers', thanks: '' };
    const c = web({ variants: two, form, againHours: 0, maxViews: 1, onceDone: true, dates: [{ startsAt: '2027-11-02T10:00:00Z', endsAt: '2027-11-05T10:00:00Z' }], pages: ['/a'], trigger: 'scroll', triggerValue: 50 });
    const api = mockApi({ [`GET ${API}/w1`]: webDetail(c), [`GET ${API}/w2`]: webDetail(look) });
    const first = show(owner, '/o/acme?web=w1&selectedtab=setup');
    expect(await screen.findByText('Never again after it was closed')).toBeInTheDocument();
    for (const text of ['At most 1 time for one visitor', 'Not again for people who did what it asks', /^Also from /]) expect(screen.getByText(text)).toBeInTheDocument();
    expect(screen.getAllByText('Your name')).toHaveLength(2);
    expect(screen.getByText('After some of the page was scrolled: 50%')).toBeInTheDocument();
    await tab(/^Results/);
    expect(await screen.findByText('No version does better than the others yet.')).toBeInTheDocument();
    first.unmount();
    api.set(`GET ${API}/w2`, webDetail({ ...look, variants: [{ ...newVariant(), id: 'a', text: 'Happy days', buttonLabel: 'Go', buttonLink: '/x', image: 'https://x.example/a.png' }] }));
    show(owner, '/o/acme?web=w2&selectedtab=setup');
    expect(await screen.findByRole('img', { name: 'Preview: Happy days' })).toHaveStyle({ color: 'rgb(17, 17, 17)' });
  }, 20_000);

  it('lets a member write a draft and ask for a yes, and only an owner approve it', async () => {
    const asked = web({ state: 'waiting', status: 'waiting' });
    const api = mockApi({ [`GET ${API}`]: { items: [asked] }, [`GET ${API}/w1`]: webDetail(web({ state: 'draft', status: 'draft' })), [`GET /api/o/acme/staff`]: { items: [] }, [`POST ${API}/w1/ask`]: {} });
    const first = show(member, '/o/acme?web=w1');
    expect(await screen.findByRole('button', { name: 'Edit' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Start' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete' })).not.toBeInTheDocument();
    await press('Ask for approval');
    await press('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await press('Ask for approval');
    expect(await screen.findByText('It cannot change while it waits. Approving it puts it on the website.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Note (optional)'), 'For Monday');
    api.set(`GET ${API}/w1`, webDetail(asked));
    await press('Ask');
    expect(await screen.findByText(/It waits for an owner or admin/)).toBeInTheDocument();
    expect(api.to(`POST ${API}/w1/ask`)[0]!.body).toEqual({ reviewer: '', note: 'For Monday' });
    expect(screen.getByRole('link', { name: 'Open the approvals' })).toHaveAttribute('href', '/o/acme/approvals');
    expect(screen.queryByRole('button', { name: 'Edit' })).not.toBeInTheDocument();
    await press('Back to the website campaigns');
    expect(await screen.findByText('Waiting for approval')).toBeInTheDocument();
    first.unmount();

    api.set(`POST ${API}/w1/start`, web());
    show(owner, '/o/acme?web=w1');
    api.set(`GET ${API}/w1`, webDetail(web()));
    await press('Approve and start');
    expect(await screen.findByRole('button', { name: 'Pause' })).toBeInTheDocument();
  }, 20_000);

  it('asks before it starts one that meets another', async () => {
    const c = web({ state: 'draft', meets: [{ id: 'w3', name: 'Other', priority: 70 }] });
    const api = mockApi({ [`GET ${API}/w1`]: webDetail(c), [`POST ${API}/w1/start`]: c });
    show(owner, '/o/acme?web=w1');
    await press('Start');
    const ask = await screen.findByRole('dialog', { name: 'Start Summer sale?' });
    expect(ask).toHaveTextContent('Other (priority 70)');
    await userEvent.click(within(ask).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${API}/w1/start`)).toHaveLength(0);
    await press('Start');
    await press('Start anyway');
    await waitFor(() => expect(api.to(`POST ${API}/w1/start`)).toHaveLength(1));
  }, 20_000);

  it('writes its days in words', () => {
    const from = '2026-12-01T00:00:00Z';
    const until = '2026-12-05T00:00:00Z';
    expect(datesText(web({ from: null, until: null }))).toBe('Since it was started, with no end');
    expect(datesText(web({ from, until, yearly: true }))).toBe(`From ${formatDateTime(from)} to ${formatDateTime(until)}, every year`);
    expect([ink('#f9a825'), ink('#0b3d2e')]).toEqual(['#111111', '#ffffff']);
  });
});

describe('before anybody sees it', () => {
  it('shows its days in a calendar', async () => {
    const now = new Date().toISOString();
    expect(daysOf([look, web({ from: null }), web({ from: '2026-12-01T00:00:00Z', until: '2026-12-02T00:00:00Z', state: 'ended' })]).map((e) => [e.title, e.done])).toEqual([['Festival starts', false], ['Summer sale starts', true], ['Summer sale ends', true]]);
    mockApi({ [`GET ${API}`]: { items: [web({ from: now })] }, [`GET ${API}/w1`]: webDetail() });
    show(owner, '/o/acme?selectedtab=calendar');
    await press(/Summer sale starts/);
    expect(await screen.findByRole('heading', { level: 1, name: 'Summer sale' })).toBeInTheDocument();
  }, 20_000);

  it('tries a visit', async () => {
    const at = '2026-12-24T10:00:00Z';
    const one = { id: 'w1', name: 'Summer sale', kind: 'popup', state: 'live', priority: 50, when: 'After 5 seconds', campaign: web({ variants: two, winner: 'b' }) };
    const api = mockApi({
      [`GET ${API}`]: { items: [web(), look] }, [`GET ${API}/w2`]: webDetail({ ...look, pages: ['/shop/*'] }),
      [`POST ${VISIT}`]: { at, page: '/sale', device: 'mobile', off: false, shows: [one, { ...one, id: 'w4', name: 'Plain', campaign: web() }], away: [{ ...one, id: 'w2', name: 'Festival', why: 'It shows on other pages' }] },
    });
    show(member, '/o/acme?selectedtab=try');
    const page = await screen.findByLabelText('Page');
    await userEvent.clear(page);
    await userEvent.type(page, 'sale');
    await press('See what shows');
    expect(await screen.findByText('Write a path like / or /sale')).toBeInTheDocument();
    await userEvent.clear(page);
    await userEvent.type(page, '/sale');
    await press('See what shows');
    expect(await screen.findByRole('img', { name: 'Preview: Last days' })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Preview: Half price' })).toBeInTheDocument();
    expect(screen.getByText('It shows on other pages.')).toBeInTheDocument();
    expect(api.to(`POST ${VISIT}`)[0]!.body).toEqual({ page: '/sale', device: 'mobile', at: '', closed: [], started: '' });
    await press('Festival');
    expect(await screen.findByRole('heading', { level: 1, name: 'Festival' })).toBeInTheDocument();
    api.set(`POST ${VISIT}`, { at, page: '/shop/', device: 'mobile', off: true, shows: [], away: [] });
    await tab(/^Try it/);
    expect(await screen.findByText(/^As if this campaign were started/)).toBeInTheDocument();
    await press('See what shows');
    expect(await screen.findByText('Nothing shows.')).toBeInTheDocument();
    expect(screen.getByText(/^Everything is switched off/)).toBeInTheDocument();
    expect(api.to(`POST ${VISIT}`).at(-1)!.body).toMatchObject({ page: '/shop/', started: 'w2' });
  }, 30_000);

  it('lists what needs a look', async () => {
    const api = mockApi({ [`GET ${API}`]: { items: [] }, [`GET ${ISSUES}`]: { status: 500, body: { error: 'No list now' } }, [`GET ${API}/w1`]: webDetail() });
    show(member, '/o/acme?selectedtab=fix');
    expect(await screen.findByText('No list now')).toBeInTheDocument();
    api.set(`GET ${ISSUES}`, { items: [] });
    await press('Try again');
    expect(await screen.findByText('Nothing needs a look.')).toBeInTheDocument();
    api.set(`GET ${ISSUES}`, { items: [{ level: 'error', campaign: '', name: '', text: 'The script is away.' }, { level: 'warning', campaign: 'w1', name: 'Summer sale', text: 'Nobody has seen it.' }] });
    await tab(/^Leads/);
    await tab(/^To fix/);
    expect(await screen.findByText('The script is away.')).toBeInTheDocument();
    await press('Open Summer sale');
    expect(await screen.findByRole('heading', { level: 1, name: 'Summer sale' })).toBeInTheDocument();
  }, 20_000);
});

describe('leads and safety', () => {
  it('marks leads as done, open again, and deletes them', async () => {
    const api = mockApi({ [`GET ${API}`]: { items: [] }, [`GET ${LEADS}`]: { status: 500, body: { error: 'No leads now' } }, [`POST ${LEADS}/l1/done`]: webLead(), [`POST ${LEADS}/l1/remove`]: {} });
    show(owner, '/o/acme?selectedtab=leads');
    expect(await screen.findByText('No leads now')).toBeInTheDocument();
    api.set(`GET ${LEADS}`, { items: [webLead(), webLead({ id: 'l2', email: 'b@example.com', handled: true })] });
    await press('Try again');
    await userEvent.click(await screen.findByRole('checkbox', { name: /asha@example.com/ }));
    await press('Mark as done');
    await waitFor(() => expect(api.to(`POST ${LEADS}/l1/done`)).toHaveLength(1));
    await userEvent.click(await screen.findByRole('checkbox', { name: /asha@example.com/ }));
    await press('Delete');
    await userEvent.click(within(await screen.findByRole('dialog')).getAllByRole('button').at(-1)!);
    await waitFor(() => expect(api.to(`POST ${LEADS}/l1/remove`)).toHaveLength(1));
  }, 20_000);

  it('takes everything off the website and shows the script', async () => {
    const health = { off: false, reason: '', maxPerVisit: 1, errors: 2, seenAt: '2026-12-18T10:00:00Z', seenOn: 'shop.example.com', live: 3 };
    const api = mockApi({ [`GET ${API}`]: { items: [] }, [`GET ${SAFETY}`]: { status: 500, body: { error: 'Not now' } }, [`PUT ${SAFETY}`]: { status: 422, body: { error: 'Say why' } } });
    const first = show(owner, '/o/acme?selectedtab=setup');
    expect(await screen.findByText('Not now')).toBeInTheDocument();
    api.set(`GET ${SAFETY}`, health);
    await press('Try again');
    expect(await screen.findByText('shop.example.com')).toBeInTheDocument();
    expect(screen.getByText(/api\/p\/acme\/site\.js/)).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Take everything off the website'));
    await press('Save safety');
    expect(await screen.findByText('Say why, so your team knows')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Why'), { target: { value: 'Because' } });
    await press('Save safety');
    expect(await screen.findByText('Say why')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Why'), { target: { value: 'It covers the menu' } });
    fireEvent.change(screen.getByLabelText('Pop-ups and corner cards in one visit'), { target: { value: '2' } });
    const off = { off: true, reason: 'It covers the menu', maxPerVisit: 2 };
    api.set(`PUT ${SAFETY}`, off);
    api.set(`GET ${SAFETY}`, { ...health, ...off, seenAt: null, seenOn: null });
    await press('Save safety');
    expect(await screen.findByText('Nothing shows on the website. It covers the menu')).toBeInTheDocument();
    expect(screen.getByText('Never')).toBeInTheDocument();
    expect(api.to(`PUT ${SAFETY}`).at(-1)!.body).toEqual(off);
    first.unmount();
    show(member, '/o/acme?selectedtab=setup');
    await screen.findByText('Never');
    expect(screen.queryByRole('button', { name: 'Save safety' })).not.toBeInTheDocument();
  }, 20_000);
});
