import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, definition, member, owner } from './fixtures.ts';
import { Found } from './Found.tsx';
import type { FoundContact } from './foundApi.ts';
import { choose } from './planner/fixtures.ts';

// Long dialog flows: room for a slow machine running every test file at once.
vi.setConfig({ testTimeout: 30_000 });

const LIST = `${API}/found-contacts`;
const found = (more: Partial<FoundContact>): FoundContact => ({
  id: 'f1', name: 'Blue Lotus Yoga', email: '', phone: '+49 30 123', company: 'Blue Lotus', city: 'Berlin', handle: '', network: '', website: 'https://bluelotus.example', about: 'Yoga studio · Main St 1',
  url: 'https://maps.example/1', source: 'places', search: 'yoga studios Berlin', owner: '', status: 'new', note: '', contact: '', same: null, outreach: { fit: null, why: '', first: '', reminder: '', written: [], due: 0 }, ...more,
});
const blue = found({});
const red = found({
  id: 'f2', name: 'Red Studio', email: 'red@x.example', website: '', source: 'web', search: '', owner: 'owner@acme.com', same: { id: 'c9', name: 'Ria', email: '', phone: '', company: '' },
});
const mira = found({ id: 'f3', name: 'Mira', phone: '', company: '', city: '', website: '', about: 'How much is it?', source: 'comments', search: '' });
const odd = found({ id: 'f4', name: 'Odd one', source: 'import', search: '', website: '' });
const added = found({ id: 'f5', name: 'Sunrise Pilates', status: 'added', contact: 'c1' });
const gone = found({ id: 'f6', name: 'Moon Gym', status: 'left', note: 'A competitor' });
const BY: Record<string, FoundContact[]> = { new: [blue, red, mira, odd], added: [added], left: [gone] };
const counts = { new: 4, added: 1, left: 1 };
const page = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 100 });
const answered = (more: Record<string, unknown> = {}) => (c: { query: URLSearchParams }) => ({
  items: BY[c.query.get('status') ?? 'new'], total: 4, page: Number(c.query.get('page') ?? 1), pageSize: 25, counts, connected: ['places'], manager: true, ...more,
});
const done = (ids: string[]) => ({ done: ids.length, failed: 0, results: ids.map((id) => ({ id, ok: true, result: 'added' })) });

const open = (as = owner, routes: Record<string, unknown> = {}) => {
  const api = mockApi({ [`GET ${LIST}`]: answered({ manager: as === owner }), [`GET ${API}/m/audiences`]: page([record({ name: 'Regulars' }, { id: 'l1' })]), ...routes });
  renderPage(<Found title="Found contacts" />, { definition, session: as });
  return api;
};
const lastAsk = (api: ReturnType<typeof mockApi>) => api.to(`GET ${LIST}`).at(-1)!.query;

describe('Found contacts', () => {
  it('lists who was found, with what is known, where from and who looks after them', async () => {
    open();
    expect(await screen.findByText('Blue Lotus Yoga')).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Waiting (4)' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Added (1)' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Left out (1)' })).toBeInTheDocument();
    expect(screen.getByText('Businesses on the map: yoga studios Berlin')).toBeInTheDocument();
    expect(screen.getByText('Pages of the web')).toBeInTheDocument();
    expect(screen.getByText('People who commented on your posts')).toBeInTheDocument();
    expect(screen.getByText('import')).toBeInTheDocument();
    expect(screen.getByText('owner@acme.com')).toBeInTheDocument();
    expect(screen.getAllByText('Nobody').length).toBeGreaterThan(0);
    expect(screen.getByText('red@x.example')).toBeInTheDocument();
    expect(screen.getByText('Ria is a contact already. Saying yes ties this person to them, so nobody is added twice.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Look on their website' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Find people' })).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Add as contact' })).toHaveLength(4);
  });

  it('has no search for somebody who does not manage, and the decisions stay', async () => {
    open(member);
    expect(await screen.findByText('Blue Lotus Yoga')).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Find people' })).toBeNull();
    expect(screen.getAllByRole('button', { name: 'Leave out' })).toHaveLength(4);
  });

  it('shows who was added and who was left out, with nothing to decide on the first', async () => {
    const api = open();
    await screen.findByText('Blue Lotus Yoga');
    await userEvent.click(screen.getByRole('tab', { name: /^Added/ }));
    expect(await screen.findByText('Sunrise Pilates')).toBeInTheDocument();
    expect(lastAsk(api).get('status')).toBe('added');
    expect(screen.queryByRole('checkbox')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Add as contact' })).toBeNull();
    await userEvent.click(screen.getByRole('tab', { name: /^Left out/ }));
    expect(await screen.findByText('Moon Gym')).toBeInTheDocument();
    expect(screen.getByText('A competitor')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Edit' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Bring back' })).toBeInTheDocument();
  });

  it('says what an empty list means', async () => {
    open(owner, { [`GET ${LIST}`]: { items: [], total: 0, page: 1, pageSize: 25, counts: { new: 0, added: 0, left: 0 }, connected: [], manager: true } });
    expect(await screen.findByText('Nobody waits for a decision. Search above to find people and businesses.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /^Added/ }));
    expect(await screen.findByText('Nobody was added yet. People you say yes to appear here.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /^Left out/ }));
    expect(await screen.findByText('Nobody was left out.')).toBeInTheDocument();
  });

  it('narrows the list by source, by who looks after it and by a word, and turns the pages', async () => {
    const api = open(owner, { [`GET ${LIST}`]: answered({ total: 60 }) });
    await screen.findByText('Blue Lotus Yoga');
    expect(screen.getByText('Page 1 of 3')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Previous' })).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    await waitFor(() => expect(lastAsk(api).get('page')).toBe('2'));
    expect(await screen.findByText('Page 2 of 3')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Previous' }));
    await waitFor(() => expect(lastAsk(api).get('page')).toBe('1'));
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    await choose('Found by', 'Pages of the web');
    await waitFor(() => expect(lastAsk(api).get('source')).toBe('web'));
    expect(lastAsk(api).get('page')).toBe('1');
    await choose('Looked after by', 'Nobody');
    await waitFor(() => expect(lastAsk(api).get('owner')).toBe('none'));
    await choose('Looked after by', 'Me');
    await waitFor(() => expect(lastAsk(api).get('owner')).toBe('owner@acme.com'));
    await userEvent.type(screen.getByLabelText('Search'), 'lotus');
    await waitFor(() => expect(lastAsk(api).get('q')).toBe('lotus'));
  });

  it('says when the list cannot load', async () => {
    const api = open(owner, { [`GET ${LIST}`]: { status: 500, body: { error: 'The list is away' } } });
    expect(await screen.findByText('The list is away')).toBeInTheDocument();
    api.set(`GET ${LIST}`, answered());
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Blue Lotus Yoga')).toBeInTheDocument();
  });

  it('adds several at once, to a list, with tags, and says who could not be added', async () => {
    const api = open(owner, {
      [`POST ${LIST}/decide`]: { done: 1, failed: 1, results: [{ id: 'f1', ok: true, result: 'added' }, { id: 'f3', ok: false, error: 'The CRM needs an email or a phone number.' }] },
    });
    await screen.findByText('Blue Lotus Yoga');
    expect(screen.queryByRole('button', { name: /^Add \d+/ })).toBeNull();
    await userEvent.click(screen.getByRole('checkbox', { name: 'Choose everybody on this page' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Choose Red Studio' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Choose Odd one' }));
    await userEvent.click(screen.getByRole('button', { name: 'Add 2 people' }));
    const dialog = await screen.findByRole('dialog', { name: 'Add as contacts' });
    expect(within(dialog).getByText(/^2 people chosen\./)).toBeInTheDocument();
    await choose('Also put them on a list', 'Regulars', dialog);
    await userEvent.type(within(dialog).getByLabelText('Tags'), 'yoga{Enter}');
    await userEvent.click(within(dialog).getByLabelText('Also pass them on as leads'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    expect(await screen.findByText('Done for 1 person. 1 could not be changed. The CRM needs an email or a phone number.')).toBeInTheDocument();
    expect(api.to(`POST ${LIST}/decide`)[0]?.body).toEqual({ ids: ['f1', 'f3'], action: 'add', audience: 'l1', tags: ['yoga'], passOn: true, note: '', owner: '' });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(screen.getByRole('checkbox', { name: 'Choose everybody on this page' })).not.toBeChecked();
  });

  it('adds one person, and everybody at once', async () => {
    const api = open(owner, { [`POST ${LIST}/decide`]: done(['f1']) });
    await userEvent.click((await screen.findAllByRole('button', { name: 'Add as contact' }))[0]!);
    const dialog = await screen.findByRole('dialog', { name: 'Add as contacts' });
    expect(within(dialog).getByText(/^1 person chosen\./)).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    expect(await screen.findByText('Done for 1 person.')).toBeInTheDocument();
    expect(api.to(`POST ${LIST}/decide`)[0]?.body).toMatchObject({ ids: ['f1'], action: 'add', audience: '', tags: [], passOn: false });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getByRole('checkbox', { name: 'Choose everybody on this page' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Choose everybody on this page' }));
    expect(screen.queryByRole('button', { name: /^Add \d+/ })).toBeNull();
  });

  it('leaves people out with a reason, and gives them to somebody', async () => {
    const api = open(owner, { [`POST ${LIST}/decide`]: done(['f1', 'f2']) });
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Choose Blue Lotus Yoga' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Choose Red Studio' }));
    await userEvent.click(screen.getAllByRole('button', { name: 'Leave out' })[0]!);
    const leave = await screen.findByRole('dialog', { name: 'Leave out' });
    await userEvent.type(within(leave).getByLabelText('Why'), 'Competitors');
    await userEvent.click(within(leave).getByRole('button', { name: 'Leave out' }));
    expect(await screen.findByText('Done for 2 people.')).toBeInTheDocument();
    expect(api.to(`POST ${LIST}/decide`)[0]?.body).toMatchObject({ ids: ['f1', 'f2'], action: 'leave', note: 'Competitors' });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    await userEvent.click(screen.getByRole('checkbox', { name: 'Choose Mira' }));
    await userEvent.click(screen.getByRole('button', { name: 'Give to someone' }));
    const give = await screen.findByRole('dialog', { name: 'Give to someone' });
    await userEvent.type(within(give).getByLabelText('Email address of who looks after them'), 'mia');
    await userEvent.click(within(give).getByRole('button', { name: 'Give' }));
    expect(await within(give).findByText('Enter a valid email address')).toBeInTheDocument();
    await userEvent.clear(within(give).getByLabelText('Email address of who looks after them'));
    await userEvent.type(within(give).getByLabelText('Email address of who looks after them'), 'mia@acme.com');
    await userEvent.click(within(give).getByRole('button', { name: 'Give' }));
    await waitFor(() => expect(api.to(`POST ${LIST}/decide`)).toHaveLength(2));
    expect(api.to(`POST ${LIST}/decide`)[1]?.body).toMatchObject({ ids: ['f3'], action: 'owner', owner: 'mia@acme.com' });
  });

  it('leaves one person out from their own row, and says when it fails', async () => {
    open(owner, { [`POST ${LIST}/decide`]: { status: 409, body: { error: 'Somebody decided on this person already.' } } });
    await userEvent.click((await screen.findAllByRole('button', { name: 'Leave out' }))[0]!);
    const dialog = await screen.findByRole('dialog', { name: 'Leave out' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Leave out' }));
    expect(await within(dialog).findByText('Somebody decided on this person already.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('brings people back who were left out, one by one or several', async () => {
    const api = open(owner, { [`POST ${LIST}/decide`]: { done: 1, failed: 0, results: [{ id: 'f6', ok: true, result: 'restored' }] } });
    await screen.findByText('Blue Lotus Yoga');
    await userEvent.click(screen.getByRole('tab', { name: /^Left out/ }));
    await userEvent.click(await screen.findByRole('button', { name: 'Bring back' }));
    expect(await screen.findByText('Done for 1 person.')).toBeInTheDocument();
    expect(api.to(`POST ${LIST}/decide`)[0]?.body).toEqual({ ids: ['f6'], action: 'restore' });
    await userEvent.click(screen.getByRole('checkbox', { name: 'Choose Moon Gym' }));
    await userEvent.click(screen.getByRole('button', { name: 'Bring 1 person back' }));
    await waitFor(() => expect(api.to(`POST ${LIST}/decide`)).toHaveLength(2));
    api.set(`POST ${LIST}/decide`, { status: 500, body: { error: 'Nobody could be brought back' } });
    await userEvent.click(await screen.findByRole('button', { name: 'Bring back' }));
    expect(await screen.findByText('Nobody could be brought back')).toBeInTheDocument();
  });

  it('fills in what is known about somebody', async () => {
    const api = open(owner, { [`PUT ${LIST}/f1`]: { status: 422, body: { error: 'Check the form', fields: { website: 'Write a web address' } } } });
    await userEvent.click((await screen.findAllByRole('button', { name: 'Edit' }))[0]!);
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Edit Blue Lotus Yoga' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getAllByRole('button', { name: 'Edit' })[0]!);
    const dialog = await screen.findByRole('dialog', { name: 'Edit Blue Lotus Yoga' });
    expect(within(dialog).getByLabelText('Phone')).toHaveValue('+49 30 123');
    await userEvent.clear(within(dialog).getByLabelText('Name'));
    await userEvent.type(within(dialog).getByLabelText('Email'), 'hello');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Write a name')).toBeInTheDocument();
    expect(within(dialog).getByText('Enter a valid email address')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Name'), 'Blue Lotus');
    await userEvent.clear(within(dialog).getByLabelText('Email'));
    await userEvent.type(within(dialog).getByLabelText('Email'), 'hello@bluelotus.example');
    await userEvent.type(within(dialog).getByLabelText('Looked after by'), 'mia@acme.com');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Write a web address')).toBeInTheDocument();
    api.set(`PUT ${LIST}/f1`, blue);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.to(`PUT ${LIST}/f1`).at(-1)?.body).toEqual({
      name: 'Blue Lotus', email: 'hello@bluelotus.example', phone: '+49 30 123', company: 'Blue Lotus', city: 'Berlin', website: 'https://bluelotus.example', owner: 'mia@acme.com',
    });
  });

  it('looks on their website, and says what it found or that it found nothing', async () => {
    const api = open(owner, { [`POST ${LIST}/f1/read`]: { ...blue, learned: ['email', 'phone'] } });
    expect(await screen.findAllByRole('button', { name: 'Look on their website' })).toHaveLength(1);
    await userEvent.click(screen.getAllByRole('button', { name: 'Look on their website' })[0]!);
    expect(await screen.findByText('Found email and phone on their website.')).toBeInTheDocument();
    api.set(`POST ${LIST}/f1/read`, { ...blue, learned: [] });
    await waitFor(() => expect(screen.getAllByRole('button', { name: 'Look on their website' })[0]).toBeEnabled());
    await userEvent.click(screen.getAllByRole('button', { name: 'Look on their website' })[0]!);
    expect(await screen.findByText('Nothing new was found on their website.')).toBeInTheDocument();
    api.set(`POST ${LIST}/f1/read`, { status: 409, body: { error: 'No website is known. Write it down first.' } });
    await waitFor(() => expect(screen.getAllByRole('button', { name: 'Look on their website' })[0]).toBeEnabled());
    await userEvent.click(screen.getAllByRole('button', { name: 'Look on their website' })[0]!);
    expect(await screen.findByText('No website is known. Write it down first.')).toBeInTheDocument();
    expect(api.to(`POST ${LIST}/f1/read`).length).toBe(3);
  });

  it('searches, with only what each place needs, and says what came of it', async () => {
    const api = open(owner, { [`POST ${LIST}/search`]: { added: 2, again: 1 } });
    const card = (await screen.findByRole('heading', { name: 'Find people' })).closest('div')!.parentElement!;
    const source = within(card).getByLabelText('Where to look');
    await userEvent.click(source);
    expect(await screen.findByRole('option', { name: 'Pages of the web' })).toHaveAttribute('aria-disabled', 'true');
    expect(screen.getByRole('option', { name: 'Businesses on the map' })).not.toHaveAttribute('aria-disabled', 'true');
    await userEvent.keyboard('{Escape}');
    await userEvent.click(within(card).getByRole('button', { name: 'Search' }));
    expect(await within(card).findByText('Say what to look for, in a few words')).toBeInTheDocument();
    await userEvent.type(within(card).getByLabelText('What to look for'), 'yoga studios');
    await userEvent.type(within(card).getByLabelText('City or area'), 'Berlin');
    await userEvent.click(within(card).getByRole('button', { name: 'Search' }));
    expect(await screen.findByText('2 new people found, 1 known already.')).toBeInTheDocument();
    expect(api.to(`POST ${LIST}/search`)[0]?.body).toEqual({ source: 'places', what: 'yoga studios', area: 'Berlin', owner: '' });
    await choose('Where to look', 'People who commented on your posts', card);
    expect(within(card).queryByLabelText('What to look for')).toBeNull();
    await userEvent.type(within(card).getByLabelText('Who looks after what is found'), 'mia@acme.com');
    api.set(`POST ${LIST}/search`, { status: 422, body: { error: 'Check the form', fields: { owner: 'Give an email address' } } });
    await userEvent.click(within(card).getByRole('button', { name: 'Search' }));
    expect(await within(card).findByText('Give an email address')).toBeInTheDocument();
  });

  it('has AI judge people, and keeps who wrote to them and when a reminder is due', async () => {
    const at = Date.parse('2026-12-20T10:00:00Z');
    const judged = { fit: 82, why: 'They teach yoga.', first: 'Hello Blue Lotus', reminder: 'Did you see it?', written: [], due: 0 };
    const by = 'sam@acme.com';
    const once = { ...judged, written: [{ at, by }], due: at };
    const people = [
      found({ outreach: judged }), found({ id: 'f7', name: 'Wrote once', outreach: once }),
      found({ id: 'f8', name: 'Wrote thrice', url: '', outreach: { ...once, written: [{ at, by }, { at, by }, { at, by }], due: 0 } }),
      found({ id: 'f9', name: 'Wrote enough', outreach: { ...once, written: [{ at, by }, { at, by }, { at, by }], due: 0 } }),
    ];
    const api = open(owner, { [`GET ${LIST}`]: answered({ items: people }), [`POST ${LIST}/judge`]: { done: 1 }, [`POST ${LIST}/f1/written`]: { status: 422, body: { error: 'You wrote to 20 people' } } });
    const write = vi.fn(() => Promise.resolve());
    vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText: write } });
    expect(await screen.findAllByText('Fits 82 of 100.')).toHaveLength(4);
    expect(screen.getByText(/^sam@acme.com wrote 1 time, last .* Reminder due /)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'I wrote to Wrote enough' })).toBeNull();
    expect(screen.queryByRole('link', { name: 'Open where Wrote thrice was found' })).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Copy the first message' }));
    await waitFor(() => expect(write).toHaveBeenCalledWith('Hello Blue Lotus'));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Copy the reminder' })).toBeEnabled());
    await userEvent.click(screen.getByRole('button', { name: 'I wrote to Blue Lotus Yoga' }));
    expect(await screen.findByText('You wrote to 20 people')).toBeInTheDocument();
    api.set(`POST ${LIST}/f1/written`, people[1]);
    await waitFor(() => expect(screen.getByRole('button', { name: 'I wrote to Blue Lotus Yoga' })).toBeEnabled());
    await userEvent.click(screen.getByRole('button', { name: 'I wrote to Blue Lotus Yoga' }));
    expect(await screen.findByText('Noted that you wrote to Blue Lotus Yoga.')).toBeInTheDocument();

    await userEvent.click(await screen.findByRole('checkbox', { name: 'Choose Blue Lotus Yoga' }));
    await userEvent.click(screen.getByRole('button', { name: 'Judge with AI' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Judge with AI' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getByRole('button', { name: 'Judge with AI' }));
    const dialog = await screen.findByRole('dialog', { name: 'Judge with AI' });
    await userEvent.type(within(dialog).getByLabelText('Who you look for, and why you write'), 'Studios');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Judge' }));
    expect(await screen.findByText('AI looked at 1 person.')).toBeInTheDocument();
    expect(api.to(`POST ${LIST}/judge`)[0]?.body).toEqual({ ids: ['f1'], about: 'Studios' });
    // The best fits come first now.
    await waitFor(() => expect(lastAsk(api).get('sort')).toBe('fit'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getByRole('tab', { name: /^Reminder due/ }));
    await waitFor(() => expect(lastAsk(api).get('view')).toBe('due'));
    expect(lastAsk(api).get('status')).toBeNull();
    await choose('Order', 'Newest first');
    await waitFor(() => expect(lastAsk(api).get('sort')).toBeNull());
    vi.unstubAllGlobals();
  });

  it('judges ten people at most', async () => {
    open(owner, { [`GET ${LIST}`]: answered({ items: Array.from({ length: 11 }, (_, n) => found({ id: `n${n}`, name: `Studio ${n}` })) }) });
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Choose everybody on this page' }));
    expect(screen.getByRole('button', { name: 'Judge with AI' })).toBeDisabled();
  });

  it('starts with the comments when no search is connected', async () => {
    open(owner, { [`GET ${LIST}`]: answered({ connected: [] }) });
    const card = (await screen.findByRole('heading', { name: 'Find people' })).closest('div')!.parentElement!;
    expect(within(card).queryByLabelText('What to look for')).toBeNull();
    expect(within(card).getByLabelText('Where to look')).toHaveTextContent('People who commented on your posts');
  });
});
