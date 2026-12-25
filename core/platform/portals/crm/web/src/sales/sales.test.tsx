import { answer, click, here, list, opener, rec, refused, type } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { CRM, definition, M } from '../fixtures.ts';
import { ConvertDialog } from './ConvertDialog.tsx';
import type { Business, BusinessKind, ConvertPreview, Kind, Line, SalesPageAnswer } from './api.ts';
import { salesPage } from './SalesPage.tsx';
import { DueBell } from '../shared/DueBell.tsx';
import { words } from './Timeline.tsx';

vi.setConfig({ testTimeout: 30_000 });

const sent = vi.hoisted(() => vi.fn());
vi.mock('@dashapp/platform-ui', async (real) => ({ ...await real<typeof import('@dashapp/platform-ui')>(), uploadFile: sent }));

const open = opener(definition, {});
const line = (kind: Kind, over: Partial<Line> = {}): Line => ({ kind, id: `${kind}:1`, at: '2026-12-01T10:00:00Z', title: `A ${kind}`, detail: '', status: '', by: 'sam@acme.com', link: '', ...over });
const blue = rec('c1', { name: 'Blue Ltd', status: 'client', industry: 'Food', city: 'Lucknow', website: 'https://blue.in', phone: '+919876543210', tags: ['vip'], revenue: 5 });
const asha = rec('p1', { name: 'Asha', type: 'customer', jobTitle: 'Owner', email: 'asha@blue.in', account: 'account1' }, { account: 'Blue Ltd' });
const deal = rec('d1', { name: 'Lunches', stage: 'proposal', value: 900, probability: 40, owner: 'sam', expectedClose: '2026-12-31', person: 'person1', account: 'account1' }, { account: 'Blue Ltd', person: 'Asha' });
const task = rec('a1', { title: 'Send offer', kind: 'task', status: 'open', dueAt: '2026-12-20T10:00:00Z', assignedTo: 'sam@acme.com' });
const note = rec('a2', { title: 'Likes blue', kind: 'note', status: 'done' });
const answerOf = (over: Partial<SalesPageAnswer> = {}): SalesPageAnswer => ({
  record: blue, companies: [], contacts: [asha], deals: [deal], leads: [{ id: 'l1', name: 'Blue Cafe', stage: 'converted' }], activities: [task, note],
  totals: { open: 900, won: 0, owed: 0, timeline: 4 }, business: [],
  timeline: [
    line('email', { title: 'Order', detail: '<p>Ten <b>please</b></p>', status: 'received' }), line('deal', { title: 'Deal: Lunches', link: '/deals/d1' }),
    line('ticket', { title: 'T-1 Broken', detail: 'It broke', link: 'https://support.example/o/acme/tickets' }),
  ],
  ...over,
});

describe('a recording', () => {
  const at = `GET ${CRM}/companies/c1/page`;
  const off = vi.fn();
  class Recorder {
    static mime = 'audio/webm';
    mimeType = Recorder.mime;
    ondataavailable: (e: { data: Blob }) => void = () => undefined;
    onstop: () => void = () => undefined;
    constructor(readonly stream: unknown) {}
    start() { this.ondataavailable({ data: new Blob(['sound']) }); }
    stop() { this.onstop(); }
  }
  const ready = () => {
    vi.stubGlobal('MediaRecorder', Recorder);
    URL.createObjectURL = () => 'blob:1';
    URL.revokeObjectURL = () => undefined;
    const getUserMedia = vi.fn(async () => ({ getTracks: () => [{ stop: off }] }));
    Object.defineProperty(navigator, 'mediaDevices', { value: { getUserMedia }, configurable: true });
    const page = open(salesPage('companies'), 'companies/c1', { [at]: answerOf() });
    return { ...page, getUserMedia };
  };
  const dialog = async () => {
    await click('Add');
    await click('Recording', 'menuitem');
  };

  it('of a voice goes on a new activity', async () => {
    ready();
    sent.mockRejectedValueOnce(new Error('Too big')).mockResolvedValueOnce({ id: 'f1', name: 'voice-recording.webm', mime: 'video/webm', size: 5 });
    await dialog();
    expect(screen.getByRole('button', { name: 'Use recording' })).toBeDisabled();
    await click('Record voice');
    expect(await screen.findByRole('timer')).toHaveTextContent('Recording: 0 min 0 s');
    await waitFor(() => expect(screen.getByRole('timer')).toHaveTextContent('Recording: 0 min 1 s'), { timeout: 5000 });
    await click('Stop');
    expect(await screen.findByLabelText('Recording')).toHaveAttribute('src', 'blob:1');
    await waitFor(() => expect(off).toHaveBeenCalled());
    await click('Use recording');
    expect(await screen.findByText('Too big')).toBeInTheDocument();
    await click('Use recording');
    expect(await screen.findByDisplayValue('Voice recording')).toBeInTheDocument();
    expect(screen.getByText('voice-recording.webm')).toBeInTheDocument();
    expect(sent.mock.calls[0]![1]).toMatchObject({ name: 'voice-recording.webm', type: 'video/webm' });
  });

  it('of a video shows the camera and stops at the longest time', async () => {
    Recorder.mime = 'video/mp4';
    const { getUserMedia } = ready();
    sent.mockResolvedValueOnce({ id: 'f2', name: 'video-recording.mp4', mime: 'video/mp4', size: 5 });
    await dialog();
    getUserMedia.mockRejectedValueOnce(new Error('no'));
    await click('Record video');
    expect(await screen.findByText(/did not give the microphone or camera/)).toBeInTheDocument();
    const clock = vi.spyOn(Date, 'now');
    await click('Record video');
    expect(await screen.findByLabelText('Camera')).toBeInTheDocument();
    clock.mockReturnValue(new Date('2099-01-01').getTime());
    expect(await screen.findByLabelText('Recording', {}, { timeout: 5000 })).toBeInTheDocument();
    clock.mockRestore();
    await click('Use recording');
    expect(await screen.findByDisplayValue('Video recording')).toBeInTheDocument();
    await answer('Cancel');
    await dialog();
    await click('Cancel');
    await waitFor(() => expect(screen.queryByText('Record voice')).not.toBeInTheDocument());
  });
});

describe('the Google rating of a company', () => {
  it('is looked up and kept', async () => {
    const at = `GET ${CRM}/companies/c1/page`;
    const rate = `POST ${CRM}/companies/c1/google-rating`;
    const answers: unknown[] = [{ rating: 4.5, reviews: 90 }, { rating: 4, reviews: null }, { rating: null, reviews: null }, refused('Google shows no business')];
    const { api } = open(salesPage('companies'), 'companies/c1', { [at]: answerOf(), [rate]: () => answers.shift() });
    for (const said of ['4.5 out of 5 on Google, from 90 reviews.', '4 out of 5 on Google, from 0 reviews.', 'Found on Google, without a rating yet.', 'Google shows no business']) {
      await click('Google rating');
      expect(await screen.findByText(said)).toBeInTheDocument();
    }
    expect(api.to(at).length).toBeGreaterThan(1);
  });
});

describe('the lists', () => {
  it('open a page of the record', async () => {
    open(salesPage('companies'), 'companies', { [`GET ${M}/companies`]: list(blue) });
    fireEvent.click(await screen.findByText('Blue Ltd'));
    await waitFor(() => expect(here()).toBe('/companies/c1'));
  });
});

describe('the page of a company', () => {
  const at = `GET ${CRM}/companies/c1/page`;
  it('shows one timeline, by kind when asked', async () => {
    open(salesPage('companies'), 'companies/c1', { [at]: answerOf() });
    expect(await screen.findByRole('heading', { name: 'Blue Ltd' })).toBeInTheDocument();
    const lines = screen.getByRole('list', { name: 'Timeline' });
    expect(within(lines).getAllByRole('listitem')).toHaveLength(3);
    expect(within(lines).getByText('Ten please')).toBeInTheDocument();
    expect(within(lines).getByRole('link', { name: 'Deal: Lunches' })).toHaveAttribute('href', '/o/acme/deals/d1');
    expect(within(lines).getByRole('link', { name: 'T-1 Broken' })).toHaveAttribute('href', 'https://support.example/o/acme/tickets');
    expect(screen.getByText('The newest 3 of 4 are shown.')).toBeInTheDocument();
    await click('Support tickets 1');
    expect(within(lines).getAllByRole('listitem')).toHaveLength(1);
    await click('Support tickets 1');
    expect(within(lines).getAllByRole('listitem')).toHaveLength(3);
    await click('Emails 1');
    await click('Everything 3');
    expect(within(lines).getAllByRole('listitem')).toHaveLength(3);
    expect(screen.getByRole('link', { name: 'Call' })).toHaveAttribute('href', 'tel:+919876543210');
    expect(words('<p>a</p>\n b')).toBe('a b');
  });

  it('lists contacts, deals, activities and leads, each a way on', async () => {
    const { api } = open(salesPage('companies'), 'companies/c1?selectedtab=contacts', {
      [at]: answerOf(), [`POST ${M}/contacts`]: rec('p2', { name: 'Ravi' }), [`PUT ${M}/activities/a1`]: task,
    });
    await click('New contact');
    const dialog = await screen.findByRole('dialog');
    await click(/^Other details/);
    expect(within(dialog).getByRole('combobox', { name: /^Company/ })).toHaveValue('Blue Ltd');
    type(/^Name/, 'Ravi');
    await answer('Save');
    await waitFor(() => expect(api.to(`POST ${M}/contacts`)[0]?.body).toMatchObject({ values: { name: 'Ravi', account: 'c1' } }));
    await waitFor(() => expect(api.to(at).length).toBeGreaterThan(1));
    await click(/^Activities/, 'tab');
    expect(await screen.findByText('Likes blue')).toBeInTheDocument();
    await click('Mark done');
    await waitFor(() => expect(api.to(`PUT ${M}/activities/a1`)[0]?.body).toMatchObject({ version: 1, values: { status: 'done' } }));
    fireEvent.click(screen.getByText('Send offer'));
    await answer('Cancel');
    await click(/^Details/, 'tab');
    expect(await screen.findByText('Food')).toBeInTheDocument();
    await click(/^Leads/, 'tab');
    fireEvent.click(await screen.findByText('Blue Cafe'));
    await waitFor(() => expect(here()).toBe('/leads/l1'));
  });

  it('shows what other portals have of them, each a way there', async () => {
    const one = (kind: BusinessKind, over: Partial<Business>): Business => ({ kind, id: '1', at: '2026-12-01T10:00:00Z', title: `A ${kind}`, status: '', amount: null, owed: null, due: '', link: `https://other.example/${kind}`, ...over });
    const business = [one('invoice', { status: 'partially-paid', amount: 500, owed: 200, due: '2026-12-31' }), one('payment', { amount: 300 }), one('project', { status: 'open' })];
    open(salesPage('companies'), 'companies/c1?selectedtab=business', { [at]: answerOf({ business, totals: { open: 0, won: 0, owed: 200, timeline: 0 } }) });
    const opened = vi.spyOn(window, 'open').mockReturnValue(null);
    expect(await screen.findByText('On invoices that are not paid yet')).toBeInTheDocument();
    expect(screen.getByText('A invoice').closest('tr')).toHaveTextContent(/partially paid.*500.*200/);
    expect(screen.queryByText('Contracts and papers')).not.toBeInTheDocument();
    fireEvent.click(screen.getByText('A project'));
    expect(opened).toHaveBeenCalledWith('https://other.example/project', '_blank', 'noopener');
    opened.mockRestore();
  });

  it.each([['contacts', 'Asha', '/contacts/p1'], ['deals', 'Lunches', '/deals/d1']])('opens one of its %s', async (tab, name, where) => {
    open(salesPage('companies'), `companies/c1?selectedtab=${tab}`, { [at]: answerOf(), [`GET ${CRM}/${tab}/${where.split('/')[2]}/page`]: answerOf() });
    fireEvent.click(await screen.findByText(name));
    await waitFor(() => expect(here()).toBe(where));
  });

  it('shows a deal without a value', async () => {
    open(salesPage('companies'), 'companies/c1?selectedtab=deals', { [at]: answerOf({ deals: [deal, rec('d2', { name: 'Bare' })] }) });
    expect((await screen.findByText('Bare')).closest('tr')).toHaveTextContent('0');
  });

  it('adds an activity and edits the company', async () => {
    const { api } = open(salesPage('companies'), 'companies/c1', { [at]: answerOf({ timeline: [], totals: { open: 0, won: 0, owed: 0, timeline: 0 } }), [`POST ${M}/activities`]: task });
    expect(await screen.findByText(/Nothing happened yet/)).toBeInTheDocument();
    await click('Add');
    await click('Meeting', 'menuitem');
    type(/^Title/, 'Lunch');
    await answer('Save');
    await waitFor(() => expect(api.to(`POST ${M}/activities`)[0]?.body).toMatchObject({ values: { title: 'Lunch', kind: 'meeting', account: 'c1' } }));
    await click('Edit');
    await answer('Cancel');
    await click('Add');
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
  });

  it('says why a status could not be changed, and that a page is gone', async () => {
    open(salesPage('companies'), 'companies/c1?selectedtab=activities', {
      [at]: answerOf({ activities: [rec('a1', { ...task.values, status: 'done' })] }), [`PUT ${M}/activities/a1`]: refused('Somebody else changed it.'),
    });
    await click('Done');
    expect(await screen.findByText('Somebody else changed it.')).toBeInTheDocument();
  });
  it('says that a page is gone', async () => {
    open(salesPage('companies'), 'companies/c1', { [at]: refused('Not found. It may have been deleted.', 404) });
    expect(await screen.findByText(/It may have been deleted/)).toBeInTheDocument();
  });
});

describe('the pages of a contact and a deal', () => {
  it('starts a deal with the contact and the company they are at', async () => {
    const { api } = open(salesPage('contacts'), 'contacts/p1?selectedtab=deals', { [`GET ${CRM}/contacts/p1/page`]: answerOf({ record: asha }), [`POST ${M}/deals`]: deal });
    await click('New deal');
    fireEvent.change(screen.getByRole('textbox', { name: /^Deal/ }), { target: { value: 'Dinner' } });
    type(/^Value/, '10');
    await answer('Save');
    await waitFor(() => expect(api.to(`POST ${M}/deals`)[0]?.body).toMatchObject({ values: { name: 'Dinner', person: 'p1', account: 'account1' } }));
    expect(screen.getByRole('button', { name: 'SMS' })).toBeDisabled();
    await click('Blue Ltd');
    await waitFor(() => expect(here()).toBe('/companies/account1'));
  });

  it('sends an SMS to a contact with a number', async () => {
    open(salesPage('contacts'), 'contacts/p1', { [`GET ${CRM}/contacts/p1/page`]: answerOf({ record: rec('p1', { name: 'Asha', phone: '+91 1' }) }) });
    expect(await screen.findByRole('button', { name: 'SMS' })).toBeEnabled();
  });

  it('shows what a deal is worth and who it is with', async () => {
    open(salesPage('deals'), 'deals/d1', { [`GET ${CRM}/deals/d1/page`]: answerOf({ record: deal }) });
    expect(await screen.findByText('40 % likely')).toBeInTheDocument();
    expect(screen.queryByRole('tab', { name: /^Deals/ })).not.toBeInTheDocument();
    await click('Asha');
    await waitFor(() => expect(here()).toBe('/contacts/person1'));
  });

  it('shows a bare deal too', async () => {
    open(salesPage('deals'), 'deals/d1', { [`GET ${CRM}/deals/d1/page`]: answerOf({ record: rec('d1', { name: 'Bare', stage: 'new' }) }) });
    expect(await screen.findByRole('heading', { name: 'Bare' })).toBeInTheDocument();
  });
});

describe('the bell', () => {
  it('leads to what is due and is seen up to the newest', async () => {
    const at = '2026-12-20T10:00:00Z';
    const items = [{ id: 'r1', title: 'Send offer', detail: 'Due', at, unread: true, path: '/companies/c1' }];
    const { api } = open(DueBell, 'home', { [`GET ${CRM}/due`]: { items, unread: 1 }, [`PUT ${CRM}/due`]: { items: [], unread: 0 } });
    await click('Reminders, 1 new');
    expect(await screen.findByRole('link', { name: /Send offer/ })).toHaveAttribute('href', '/o/acme/companies/c1');
    await click('Mark all as seen');
    await waitFor(() => expect(api.to(`PUT ${CRM}/due`)[0]?.body).toEqual({ at }));
  });
});

describe('Convert', () => {
  const at = `${CRM}/leads/l1/convert`;
  const preview: ConvertPreview = { company: 'Blue Ltd', contact: 'Asha', email: 'asha@blue.in', phone: '', deal: 'Blue Cafe', value: 50, found: { company: null, contact: null, deal: null }, converted: false };
  const dialog = (found: Partial<ConvertPreview>, routes = {}) => {
    const onDone = vi.fn();
    const Page = () => <ConvertDialog lead="l1" onClose={vi.fn()} onDone={onDone} />;
    return { ...open(Page, 'leads/l1', { [`GET ${at}`]: { ...preview, ...found }, ...routes }), onDone };
  };

  it('makes all three and opens the deal', async () => {
    const { api, onDone } = dialog({}, { [`POST ${at}`]: { company: { id: 'c1', name: 'Blue' }, contact: { id: 'p1', name: 'Asha' }, deal: { id: 'd1', name: 'Blue Cafe' } } });
    expect(await screen.findByText('asha@blue.in')).toBeInTheDocument();
    type('Deal', 'Lunches');
    type('Value', '');
    type('Value', '70');
    type('Expected close', '2027-01-31');
    type('Company', 'Blue');
    await click('Convert');
    await waitFor(() => expect(here()).toBe('/deals/d1'));
    expect(api.to(`POST ${at}`)[0]!.body).toEqual({ company: 'Blue', contact: 'Asha', withDeal: true, deal: 'Lunches', value: 70, expectedClose: '2027-01-31' });
    expect(onDone).toHaveBeenCalled();
  });

  it('opens the contact without a deal, and says why it was refused', async () => {
    const { api } = dialog({ company: null, email: '', value: null }, { [`POST ${at}`]: refused('Try again.') });
    fireEvent.click(await screen.findByRole('switch', { name: 'Open a deal' }));
    type(/^Contact/, '');
    fireEvent.submit(screen.getByRole('dialog').querySelector('form')!);
    expect(api.to(`POST ${at}`)).toHaveLength(0);
    type(/^Contact/, 'Asha B');
    await click('Convert');
    expect(await screen.findByText('Try again.')).toBeInTheDocument();
    api.set(`POST ${at}`, { company: null, contact: { id: 'p1', name: 'Asha' }, deal: null });
    await click('Convert');
    await waitFor(() => expect(here()).toBe('/contacts/p1'));
  });

  it('links what is there', async () => {
    dialog({ converted: true, found: { company: { id: 'c1', name: 'Blue Ltd' }, contact: { id: 'p1', name: 'Asha' }, deal: { id: 'd1', name: 'Blue Cafe' } } });
    expect(await screen.findByText(/already won/)).toBeInTheDocument();
    expect(screen.getAllByText('Already in the CRM: it is linked, not made again.')).toHaveLength(2);
    expect(screen.getByText('The deal “Blue Cafe” came from this lead.')).toBeInTheDocument();
  });
});

