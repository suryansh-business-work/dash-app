/** The person behind a chat, links that say when they are opened, and looking back on some days. */
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { API, definition, member } from '../fixtures.ts';
import { choose } from '../planner/fixtures.ts';
import { periodSchema } from '../schemas.ts';
import type { ChatPerson, Judgement, Review } from './api.ts';
import { Chats } from './Chats.tsx';
import { account, action, AT, chat, plain, SOCIAL, thread } from './fixtures.ts';

vi.setConfig({ testTimeout: 40_000 });
const C = `${API}/chats`;
const judged: Judgement = { score: 82, mood: 'positive', reason: 'Asks for a table', need: 'A table for 20', name: 'Asha Rao', email: 'asha@home.example', phone: '+15550100', company: 'Rao Ltd', city: 'Springfield' };
const person = (more: Partial<ChatPerson> = {}): ChatPerson => ({ chat: chat(), contact: null, linked: false, account: 'Acme Café', messages: 1, links: [], files: [], tracked: [], ...more });
const open = async (d: unknown, routes: Record<string, unknown> = {}, with_: Parameters<typeof thread>[0] = {}) => {
  const api = mockApi({ [`GET ${C}`]: { chats: [chat()], total: 1, pageSize: 30 }, [`GET ${C}/c1`]: thread(with_), [`GET ${C}/c1/details`]: d, ...routes });
  renderPage(<Chats title="Direct messages" />, { definition, session: member, path: '/o/acme/chats?chat=c1' });
  await userEvent.click(await screen.findByRole('button', { name: /^Person/ }));
  return api;
};
const press = async (name: string | RegExp, scope?: HTMLElement) => userEvent.click(await (scope ? within(scope) : screen).findByRole('button', { name }));

describe('The person', () => {
  it.each([['negative', 'The mood got worse. Let a person answer soon.'], ['neutral', 'The mood stayed the same.']] as const)('shows where the mood goes: %s', async (mood, text) => {
    await open(person({ chat: chat({ judged, judgedAt: AT, moods: [{ at: 1, mood: 'neutral', score: 40 }, { at: AT, mood, score: 20 }] }) }));
    expect(await screen.findByText(text)).toBeInTheDocument();
  });

  it('is judged by AI and becomes a contact and a lead', async () => {
    const api = await open({ status: 500, body: { error: 'Not now' } }, {
      [`POST ${C}/c1/judge`]: person(), [`POST ${C}/c1/contact`]: { status: 422, body: { error: 'Check', fields: { email: 'Give an email or a phone number' } } },
    });
    expect(await screen.findByText('Not now')).toBeInTheDocument();
    api.set(`GET ${C}/c1/details`, person());
    await press('Try again');
    expect(await screen.findByText(/^AI has not judged this chat yet/)).toBeInTheDocument();
    expect(screen.getByText('Acme Café · 1 message')).toBeInTheDocument();
    for (const text of ['No links were sent.', 'No files were sent.', 'This person is not a contact yet.']) expect(screen.getByText(text)).toBeInTheDocument();
    await press('Make a contact');
    let d = await screen.findByRole('dialog', { name: 'Make a contact' });
    expect(within(d).getByLabelText('Name')).toHaveValue('Asha');
    await press('Cancel', d);
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Make a contact' })).toBeNull());
    api.set(`GET ${C}/c1/details`, person({ chat: chat({ judged, judgedAt: AT, moods: [{ at: AT - 1000, mood: 'neutral', score: 40 }, { at: AT, mood: 'positive', score: 82 }] }) }));
    await press('Read the chat');
    expect(await screen.findByText('AI read the chat.')).toBeInTheDocument();
    expect(await screen.findByText('Asks for a table')).toBeInTheDocument();
    expect(screen.getByText('Happy')).toBeInTheDocument();
    expect(screen.getByText('The mood got better.')).toBeInTheDocument();
    expect(screen.getByText(/Neutral, score 40$/)).toBeInTheDocument();
    await press('Make a contact');
    d = await screen.findByRole('dialog', { name: 'Make a contact' });
    await userEvent.clear(within(d).getByLabelText('Name'));
    await press('Save contact', d);
    expect(await within(d).findByText('Write their name')).toBeInTheDocument();
    await press('Pass on as a lead', d);
    await userEvent.type(within(d).getByLabelText('Name'), 'Asha Rao');
    await userEvent.click(within(d).getByRole('switch', { name: 'Pass them on as a lead' }));
    await press('Save contact', d);
    expect(await within(d).findByText('Give an email or a phone number')).toBeInTheDocument();
    api.set(`POST ${C}/c1/contact`, person());
    await press('Save contact', d);
    expect(await screen.findByText('Asha Rao is a contact now.')).toBeInTheDocument();
    expect(api.to(`POST ${C}/c1/contact`).at(-1)?.body).toEqual({ name: 'Asha Rao', email: 'asha@home.example', phone: '+15550100', company: 'Rao Ltd', city: 'Springfield', need: 'A table for 20', pass_on: true });
  });

  it('is tied to a contact, once as a lead, with everything that was sent', async () => {
    const opened = [{ at: AT, device: 'mobile', browser: 'Safari', country: 'CA', city: 'Toronto' }, { at: AT - 1, device: null, browser: null, country: null, city: null }];
    const contact = { id: 'p1', name: 'Asha Rao', email: 'asha@home.example', phone: null, company: null };
    const link = { link: 'l1', url: 'https://a.example/menu', sentAt: AT, by: 'sam@acme.com', clicks: 30, opened };
    const api = await open(person({
      chat: chat({ passedOn: AT }), contact, account: null, messages: 4, links: [{ url: 'https://a.example/map', out: false, at: AT }, { url: 'https://a.example/menu', out: true, at: AT }],
      files: [{ kind: 'image', url: 'https://cdn.example/1.png', out: false, at: AT }, { kind: '', url: 'https://cdn.example/2', out: true, at: AT }],
      tracked: [link, { ...link, link: 'l2', url: 'https://a.example/new', clicks: 0, opened: [] }, { ...link, link: 'l3', url: 'https://a.example/two', clicks: 2 }],
    }), { [`GET ${API}/m/contacts`]: { items: [record({ name: 'Asha Rao' }, { id: 'p1' }), record({ name: 'Ben' }, { id: 'p2' })], total: 2, page: 1, pageSize: 100 }, [`POST ${C}/c1/contact`]: person() });
    expect(await screen.findByText(/^This contact has the same handle/)).toBeInTheDocument();
    expect(screen.getByText(/^Passed on as a lead on /)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the image' })).toHaveAttribute('href', 'https://cdn.example/1.png');
    expect(screen.getByRole('link', { name: 'Open the file' })).toBeInTheDocument();
    expect(screen.getByText('Not opened')).toBeInTheDocument();
    await press('When https://a.example/menu was opened');
    const table = screen.getByRole('table', { name: 'Opens of https://a.example/menu' });
    expect(within(table).getByText('mobile, Safari')).toBeInTheDocument();
    expect(within(table).getByText('Toronto, CA')).toBeInTheDocument();
    expect(screen.getByText('The newest 2 of 30.')).toBeInTheDocument();
    await press('When https://a.example/menu was opened');
    expect(screen.queryByRole('table')).toBeNull();
    await press('When https://a.example/two was opened');
    expect(screen.queryByText(/^The newest/)).toBeNull();
    await press('Tie or pass on');
    const d = await screen.findByRole('dialog', { name: 'Tie to a contact' });
    expect(within(d).getByText('This person was passed on as a lead already.')).toBeInTheDocument();
    await waitFor(() => expect(within(d).getByLabelText('Contact')).toHaveTextContent('Asha Rao'));
    await choose('Contact', 'Ben', d);
    await press('Save', d);
    expect(await screen.findByText('The chat is tied to the contact.')).toBeInTheDocument();
    expect(api.to(`POST ${C}/c1/contact`)[0]?.body).toEqual({ contact: 'p2', need: '', pass_on: false });
  });

  it('can be tied when nobody fits yet', async () => {
    await open(person({ chat: chat({ name: '', handle: 'ravi', judged: { ...judged, mood: 'negative', name: '', need: 'Hours' } }) }), { [`GET ${API}/m/contacts`]: { items: [], total: 0, page: 1, pageSize: 100 } }, { chat: chat({ judged }) });
    expect(screen.getByRole('button', { name: 'Person (82)', hidden: true })).toBeInTheDocument();
    expect(await screen.findByText('Unhappy')).toBeInTheDocument();
    await press('Make a contact');
    const made = await screen.findByRole('dialog', { name: 'Make a contact' });
    expect(within(made).getByLabelText('Name')).toHaveValue('ravi');
    await press('Cancel', made);
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Make a contact' })).toBeNull());
    await press('Tie to a contact');
    const d = await screen.findByRole('dialog', { name: 'Tie to a contact' });
    expect(within(d).getByLabelText('What they want')).toHaveValue('Hours');
    await press('Save', d);
    expect(await within(d).findByText('Pick the contact')).toBeInTheDocument();
    await press('Cancel', d);
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Tie to a contact' })).toBeNull());
    await press('Close');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });
});

it('sends a link that says when it is opened', async () => {
  const api = mockApi({ [`GET ${C}`]: { chats: [chat()], total: 1, pageSize: 30 }, [`GET ${C}/c1`]: thread(), [`POST ${C}/c1/send`]: action() });
  renderPage(<Chats title="Direct messages" />, { definition, session: member, path: '/o/acme/chats?chat=c1' });
  const box = await screen.findByRole('textbox', { name: 'Your message' });
  expect(screen.queryByRole('switch', { name: 'Say when links are opened' })).toBeNull();
  await userEvent.type(box, 'See https://a.example/menu');
  await userEvent.click(screen.getByRole('switch', { name: 'Say when links are opened' }));
  await press('Send');
  await waitFor(() => expect(api.to(`POST ${C}/c1/send`)[0]?.body).toEqual({ text: 'See https://a.example/menu', picture: '', track: true }));
});

describe('Reviews', () => {
  const remark = { chat: 'c1', person: 'Asha', text: 'Wants a table' };
  const review = (more: Partial<Review> = {}): Review => ({
    id: 'r1', from: new Date('2026-12-01T00:00:00').getTime(), to: new Date('2026-12-07T23:59:59').getTime(), accountName: 'Acme Café', chats: 80, read: 60, messages: 300, overview: 'A busy week.',
    hot: [remark], missed: [{ ...remark, text: 'Asked twice' }], complaints: [], questions: ['Do you open on Sunday?'], next: [], createdAt: '2026-12-08T10:00:00Z', ...more,
  });
  const show = () => renderPage(<Chats title="Direct messages" />, { definition, session: member, path: '/o/acme/chats?selectedtab=reviews' });
  beforeEach(() => { URL.createObjectURL = vi.fn(() => 'blob:x'); URL.revokeObjectURL = vi.fn(); });
  afterEach(() => vi.restoreAllMocks());

  it('are written by AI, read and removed', async () => {
    const R = `${C}/reviews`;
    const api = mockApi({ [`GET ${R}`]: { status: 500, body: { error: 'No reviews now' } }, [`GET ${SOCIAL}/accounts`]: { accounts: [account(), plain], canManage: false }, [`POST ${R}`]: review(), [`DELETE ${R}/r1`]: {} });
    show();
    expect(await screen.findByText('No reviews now')).toBeInTheDocument();
    api.set(`GET ${R}`, { reviews: [] });
    await press('Try again');
    expect(await screen.findByText(/^No reviews yet\./)).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Account'));
    expect(screen.queryByRole('option', { name: /Threads/ })).toBeNull();
    await userEvent.click(await screen.findByRole('option', { name: 'Acme Café (Instagram)' }));
    api.set(`GET ${R}`, { reviews: [review(), review({ id: 'r2', accountName: '', chats: 1, read: 1, messages: 3, hot: [], missed: [], questions: [], next: ['Post the hours'] })] });
    await press('Review with AI');
    expect(await screen.findByText('The review is ready.')).toBeInTheDocument();
    const sent = api.to(`POST ${R}`)[0]!.body as { from: number; to: number; account: string };
    expect(sent.account).toBe('k1');
    expect(Math.round((sent.to - sent.from) / 864e5)).toBe(7);
    expect(await screen.findByText(/^300 messages in 80 chats, of which AI read the newest 60 · /)).toBeInTheDocument();
    expect(screen.getByText(/^3 messages in 1 chat · /)).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Ready to buy or book' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Complaints' })).toBeNull();
    expect(screen.getByText('Post the hours')).toBeInTheDocument();
    expect(screen.getAllByRole('link', { name: 'Asha' })[0]).toHaveAttribute('href', expect.stringMatching(/\?chat=c1$/));
    const remove = () => userEvent.click(screen.getAllByRole('button', { name: /^Remove the review of / })[0]!);
    await remove();
    await press('Cancel', await screen.findByRole('dialog', { name: 'Remove this review?' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await remove();
    await press('Remove', await screen.findByRole('dialog', { name: 'Remove this review?' }));
    expect(await screen.findByText('Review removed.')).toBeInTheDocument();
    expect(api.to(`DELETE ${R}/r1`)).toHaveLength(1);
  });

  it('give the messages of the days as a file', async () => {
    const saved = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);
    const api = mockApi({ [`GET ${C}/reviews`]: { reviews: [] }, [`GET ${C}/messages.csv`]: () => new Response('at,text'), [`GET ${C}/messages.txt`]: () => new Response('text'), [`GET ${C}/messages.json`]: () => new Response('{}') });
    show();
    await press('Download the messages');
    await waitFor(() => expect(saved).toHaveBeenCalledTimes(1));
    expect(Object.keys(Object.fromEntries(api.to(`GET ${C}/messages.csv`)[0]!.query))).toEqual(['from', 'to', 'account']);
    await press('As text');
    await waitFor(() => expect(saved).toHaveBeenCalledTimes(2));
    await press('As JSON');
    await waitFor(() => expect(saved).toHaveBeenCalledTimes(3));
  });

  it('are of at most three months, in the right order', async () => {
    const why = (from: string, to: string) => periodSchema.validate({ from, to, account: '' }, { abortEarly: false }).then(() => [], (e: { errors: string[] }) => e.errors);
    expect(await why('2026-12-01', '2026-12-01')).toEqual([]);
    expect(await why('2026-12-02', '2026-12-01')).toEqual(['The last day cannot be before the first']);
    expect(await why('2026-01-01', '2026-12-01')).toEqual(['Pick at most three months']);
    expect(await why('', '2026-12-01')).toEqual(['Pick the first day']);
  });
});
