import { checkForm, mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { definition, member, owner } from '../fixtures.ts';
import { choose } from '../planner/fixtures.ts';
import { automationSchema } from '../schemas.ts';
import type { Account, AutomationView } from './api.ts';
import { Automation, hooksText } from './Automation.tsx';
import { account, action, AT, plain, rule, settings, SOCIAL } from './fixtures.ts';

vi.setConfig({ testTimeout: 40_000 });
const show = (tab: string, session = owner) => renderPage(<Automation title="Automatic replies" />, { definition, session, path: `/o/acme/social-automation?selectedtab=${tab}` });
const press = (name: string | RegExp) => userEvent.click(screen.getByRole('button', { name }));
const closed = () => waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
const down = { status: 500, body: { error: 'It is down' } };

describe('Answers', () => {
  const A = `${SOCIAL}/actions`;
  const counts = { waiting: 4, scheduled: 0, sent: 3, failed: 1, skipped: 0, rejected: 0 };
  it('sends or drops what waits for a yes', async () => {
    const api = mockApi({
      [`GET ${A}`]: {
        counts, actions: [
          action(), action({ id: 'a2', source: 'rule', ruleName: 'Prices', kind: 'message', state: 'scheduled', to: '', about: '' }), action({ id: 'a3', kind: 'hide', source: 'follow-up', text: '', to: 'Spammer' }),
        ],
      },
      [`POST ${A}/a1/decide`]: action(), [`POST ${A}/a2/decide`]: action(), [`POST ${A}/a3/decide`]: action(),
    });
    show('answers');
    const first = within(await screen.findByRole('article', { name: 'Answer a comment: Asha' }));
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
    expect(screen.getByText('Somebody wrote: no words')).toBeInTheDocument();
    expect(screen.getByText('Rule: Prices')).toBeInTheDocument();
    const text = first.getByRole('textbox', { name: 'Answer' });
    await userEvent.clear(text);
    expect(first.getByRole('button', { name: 'Send now' })).toBeDisabled();
    await userEvent.type(text, 'Yes!');
    await userEvent.click(first.getByRole('button', { name: 'Send now' }));
    expect(await screen.findByText('Sent on its way.')).toBeInTheDocument();
    expect(api.to(`POST ${A}/a1/decide`)[0]?.body).toEqual({ yes: true, text: 'Yes!' });
    await userEvent.click(within(screen.getByRole('article', { name: /^Answer a message/ })).getByRole('button', { name: 'Drop' }));
    expect(await screen.findByText('Dropped.')).toBeInTheDocument();
    expect(api.to(`POST ${A}/a2/decide`)[0]?.body).toEqual({ yes: false });
    await press('Hide it');
    await waitFor(() => expect(api.to(`POST ${A}/a3/decide`)[0]?.body).toEqual({ yes: true, text: '' }));
  });

  it('shows what went out and what did not, with the reason', async () => {
    const api = mockApi({ [`GET ${A}`]: down });
    show('answers', member);
    expect(await screen.findByText('It is down')).toBeInTheDocument();
    api.set(`GET ${A}`, { counts, actions: [] });
    await press('Try again');
    expect(await screen.findByText(/^Nothing here\./)).toBeInTheDocument();
    api.set(`GET ${A}`, { counts, actions: [action({ state: 'failed', error: 'The comment is gone' }), action({ id: 'a4', state: 'skipped', sent: AT, error: 'Enough for today', text: '', kind: 'hide' })] });
    await userEvent.click(screen.getByRole('combobox', { name: 'Show' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Failed (1)' }));
    expect(await screen.findByText('The comment is gone')).toBeInTheDocument();
    expect(screen.getByText('Enough for today')).toBeInTheDocument();
    expect(screen.getByText('Yes, from 9!')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Send now' })).toBeNull();
    expect(api.to(`GET ${A}`).at(-1)?.query.get('state')).toBe('failed');
  });
});

describe('Settings', () => {
  const S = `${SOCIAL}/automation`;
  const view = (more: Partial<AutomationView> = {}): AutomationView => ({ settings, accounts: [account(), plain], canManage: true, reading: { error: '', at: 0 }, ...more });
  it('asks for accounts before it switches on, and saves', async () => {
    const api = mockApi({ [`GET ${S}`]: view({ reading: { error: 'The key was refused', at: AT } }), [`PUT ${S}`]: view() });
    show('settings');
    expect(await screen.findByText(/The key was refused/)).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'Ask a person before an AI answer goes out' })).toBeDisabled();
    await userEvent.click(screen.getByRole('switch', { name: 'AI answers comments' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Positive' }));
    await press('Save settings');
    expect(await screen.findByText('Pick the accounts automatic answers are for')).toBeInTheDocument();
    expect(screen.getByText('Pick which comments AI answers')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('checkbox', { name: 'Acme Café (Instagram)' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Neutral' }));
    await userEvent.click(screen.getByRole('switch', { name: 'Send nothing at night; it goes out in the morning' }));
    await press('Save settings');
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${S}`)[0]?.body).toEqual({ ...settings, answer: true, quietOn: true, accounts: ['k1'], sentiments: ['neutral'] });
  });

  it('needs accounts for keyword rules too, and none while all is off', () => {
    expect(checkForm(automationSchema, settings).errors).toEqual({});
    expect(checkForm(automationSchema, { ...settings, rules: true }).errors).toEqual({ accounts: 'Pick the accounts automatic answers are for' });
  });

  it('follows up and answers messages, with words of its own', async () => {
    const api = mockApi({ [`GET ${S}`]: view({ settings: { ...settings, accounts: ['k1'] } }), [`PUT ${S}`]: view() });
    show('settings');
    expect(await screen.findByRole('switch', { name: 'Follow up when somebody goes quiet' })).toBeEnabled();
    expect(screen.queryByLabelText('What it says')).toBeNull();
    await userEvent.click(screen.getByRole('switch', { name: 'Follow up when somebody goes quiet' }));
    await userEvent.click(screen.getByRole('switch', { name: 'AI answers direct messages no rule fits' }));
    expect(screen.getByRole('switch', { name: 'Ask a person before an AI answer goes out' })).toBeEnabled();
    await userEvent.clear(await screen.findByLabelText('What it says'));
    await userEvent.clear(screen.getByLabelText('Hours of silence before it'));
    await userEvent.type(screen.getByLabelText('Hours of silence before it'), '24');
    await press('Save settings');
    expect(await screen.findByText('Write what it says')).toBeInTheDocument();
    expect(screen.getByText('Wait 1 to 20 hours')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('What it says'), 'Still there?');
    await userEvent.clear(screen.getByLabelText('Hours of silence before it'));
    await userEvent.type(screen.getByLabelText('Hours of silence before it'), '3');
    await press('Save settings');
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${S}`)[0]?.body).toEqual({ ...settings, accounts: ['k1'], answerChats: true, followUp: true, followAfter: 3, followText: 'Still there?' });
  });

  it('sets when and how AI answers messages', async () => {
    const api = mockApi({ [`GET ${S}`]: view({ settings: { ...settings, accounts: ['k1'] } }), [`PUT ${S}`]: view() });
    show('settings');
    await screen.findByRole('switch', { name: 'AI answers direct messages no rule fits' });
    expect(screen.queryByLabelText('How it sounds')).toBeNull();
    await userEvent.click(screen.getByRole('switch', { name: 'AI answers direct messages no rule fits' }));
    expect(screen.queryByLabelText('AI stops at')).toBeNull();
    await choose('When AI answers', 'Only outside these hours');
    await choose('AI stops at', '9:00');
    await choose('Language', 'Hindi');
    await userEvent.type(screen.getByLabelText('How it sounds'), 'Warm');
    await userEvent.type(screen.getByLabelText('What it knows'), 'Open 9 to 5');
    await userEvent.type(screen.getByLabelText('Line that says it is an assistant'), 'I am the assistant.');
    await press('Save settings');
    expect(await screen.findByText('Pick another hour than the first')).toBeInTheDocument();
    await choose('AI stops at', '17:00');
    await press('Save settings');
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${S}`)[0]?.body).toEqual({
      ...settings, accounts: ['k1'], answerChats: true, chatHours: 'outside', chatFrom: 9, chatTo: 17, language: 'Hindi', tone: 'Warm', knowledge: 'Open 9 to 5', assistantLine: 'I am the assistant.',
    });
  });

  it('only shows them to a member, and says when nothing is connected or it did not load', async () => {
    const api = mockApi({ [`GET ${S}`]: down });
    show('settings', member);
    expect(await screen.findByText('It is down')).toBeInTheDocument();
    api.set(`GET ${S}`, view({ canManage: false, accounts: [] }));
    await press('Try again');
    expect(await screen.findByText('Only managers change these settings.')).toBeInTheDocument();
    expect(screen.getByText('No account is connected yet. Connect one in the Integrations portal.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save settings' })).toBeNull();
    expect(screen.getByRole('switch', { name: 'AI answers comments' })).toBeDisabled();
  });
});

describe('Keyword rules', () => {
  const R = `${SOCIAL}/rules`;
  const tag = async (words: string) => userEvent.type(screen.getByRole('combobox', { name: 'Words' }), `${words}{Enter}`);
  it('adds one, checked under its fields', async () => {
    const api = mockApi({ [`GET ${R}`]: { rules: [] }, [`GET ${SOCIAL}/accounts`]: { accounts: [account(), plain], canManage: true }, [`POST ${R}`]: rule() });
    show('rules');
    expect(await screen.findByText(/^No rules yet\./)).toBeInTheDocument();
    await press('Add a rule');
    await press('Save');
    expect(await screen.findByText('Give the rule a name')).toBeInTheDocument();
    expect(screen.getByText('Write at least one word')).toBeInTheDocument();
    expect(screen.getByText('Write the answer')).toBeInTheDocument();
    await userEvent.type(screen.getByRole('textbox', { name: /^Name/ }), 'Prices');
    await tag('price');
    await userEvent.type(screen.getByRole('textbox', { name: /^Answer/ }), 'See our list');
    await press('More options');
    await userEvent.click(await screen.findByRole('checkbox', { name: 'acme.t (Threads)' }));
    await press('Save');
    await closed();
    const data = { name: 'Prices', on: true, trigger: 'comment', words: ['price'], any: false, posts: [], exact: false, action: 'reply', text: 'See our list', link: '', public: '', accounts: ['k2'], approve: false };
    expect(api.to(`POST ${R}`)[0]?.body).toEqual({ data });
    await press('Add a rule');
    await press('Cancel');
    await closed();
  });

  it('changes and removes one', async () => {
    const api = mockApi({
      [`GET ${R}`]: {
        rules: [
          rule(), rule({ id: 'r2', name: 'Hello', on: false, approve: true, trigger: 'message', action: 'message', words: ['hi'], sentThisWeek: 0 }),
          rule({ id: 'r3', name: 'First', trigger: 'welcome', action: 'message', words: [] }),
        ],
      },
      [`GET ${SOCIAL}/accounts`]: { accounts: [account()], canManage: true }, [`POST ${R}`]: rule(), [`DELETE ${R}/r1`]: {},
    });
    show('rules');
    expect(await screen.findByText('A comment has one of the words: price, cost')).toBeInTheDocument();
    expect(screen.getByText('Somebody writes their first direct message')).toBeInTheDocument();
    expect(screen.getByText('Asks first')).toBeInTheDocument();
    await press('Change Prices');
    await userEvent.click(await screen.findByRole('radio', { name: 'Somebody writes their first direct message' }));
    expect(screen.queryByRole('combobox', { name: 'Words' })).toBeNull();
    expect(screen.queryByText('Only for these accounts')).toBeNull();
    await press('Save');
    await closed();
    expect(api.to(`POST ${R}`)[0]?.body).toMatchObject({ id: 'r1', rev: 2, data: { trigger: 'welcome', action: 'message' } });
    expect((api.to(`POST ${R}`)[0]?.body as { data: object }).data).not.toHaveProperty('sentThisWeek');
    await press('Remove Prices');
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    await closed();
    await press('Remove Prices');
    await userEvent.click(await screen.findByRole('button', { name: 'Remove' }));
    expect(await screen.findByText('Rule removed.')).toBeInTheDocument();
    expect(api.to(`DELETE ${R}/r1`)).toHaveLength(1);
  });

  it('hands a file to every commenter under chosen posts', async () => {
    const post = { id: 'n1', network: 'instagram', post: 'p9', text: 'Comment GUIDE for the PDF', url: '', at: AT, likes: 3, comments: 1, shares: 0, views: 9 };
    const api = mockApi({
      [`GET ${R}`]: { rules: [rule({ id: 'r4', name: 'Guide', any: true, words: [], posts: ['p9'], action: 'message', link: 'https://x.test/g.pdf', public: 'Sent!' })] },
      [`GET ${SOCIAL}/accounts`]: { accounts: [account()], canManage: true },
      [`GET ${SOCIAL}/automation`]: { settings, accounts: [], canManage: true, reading: { error: '', at: 0 } },
      [`GET ${SOCIAL}/totals`]: { total: {}, followers: 0, accounts: [], newest: [post, { ...post, id: 'n2', post: 'p10', text: '' }], top: [] },
      ['GET /api/o/acme/media/library']: { files: [{ id: 'm1', used: 0, values: { file: { id: 'f', name: 'guide.pdf', mime: 'application/pdf' } } }] },
      ['POST /api/o/acme/media/m1/address']: { url: 'https://files.test/guide.pdf' }, [`POST ${R}`]: rule(),
    });
    show('rules');
    expect(await screen.findByText('Every comment · only under 1 post')).toBeInTheDocument();
    expect(screen.getByText('Sends: https://x.test/g.pdf')).toBeInTheDocument();
    expect(screen.getByText('Then under the post: Sent!')).toBeInTheDocument();
    expect(await screen.findByText(/^Keyword rules are switched off/)).toBeInTheDocument();
    await press('Add a rule');
    await userEvent.type(await screen.findByRole('textbox', { name: /^Name/ }), 'Free guide');
    await userEvent.click(screen.getByRole('switch', { name: 'Every comment counts, whatever it says' }));
    expect(screen.queryByRole('combobox', { name: 'Words' })).toBeNull();
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Instagram: Comment GUIDE for the PDF' }));
    await userEvent.click(screen.getByRole('radio', { name: 'Send a direct message' }));
    await userEvent.type(screen.getByRole('textbox', { name: /^Answer/ }), 'Here it is');
    await userEvent.click(await screen.findByRole('combobox', { name: /media library/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'guide.pdf' }));
    await waitFor(() => expect(screen.getByRole('textbox', { name: /^File or page to send/ })).toHaveValue('https://files.test/guide.pdf'));
    await userEvent.type(screen.getByRole('textbox', { name: /^Then say under the post/ }), 'Check your messages');
    await press('Save');
    await closed();
    expect(api.to(`POST ${R}`)[0]?.body).toMatchObject({
      data: { any: true, words: [], posts: ['p9'], action: 'message', link: 'https://files.test/guide.pdf', public: 'Check your messages' },
    });
  });

  it('only lists them for a member, also after a failure', async () => {
    const api = mockApi({ [`GET ${R}`]: down });
    show('rules', member);
    expect(await screen.findByText('It is down')).toBeInTheDocument();
    api.set(`GET ${R}`, { rules: [rule()] });
    await press('Try again');
    expect(await screen.findByText('1 answer this week')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add a rule' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Change Prices' })).toBeNull();
  });
});

describe('The Page of an account', () => {
  const P = `${SOCIAL}/accounts/k1/pages`;
  const linked = { [`GET ${SOCIAL}/accounts`]: { accounts: [account({ network: 'linkedin' })], canManage: true } };
  it('is picked by an owner', async () => {
    const api = mockApi({ ...linked, [`GET ${P}`]: down, [`POST ${P}`]: { status: 502, body: { error: 'LinkedIn said no' } } });
    show('accounts');
    const open = () => press('Choose the Page of Acme Café');
    await screen.findByRole('region', { name: 'Acme Café' });
    await open();
    expect(await screen.findByText('It is down')).toBeInTheDocument();
    api.set(`GET ${P}`, { pages: [] });
    await press('Try again');
    expect(await screen.findByText('This sign-in reaches no Page you may post to.')).toBeInTheDocument();
    await press('Close');
    await closed();
    api.set(`GET ${P}`, { pages: [{ id: '1', name: 'Acme', chosen: true }, { id: '2', name: 'Acme Labs', chosen: false }] });
    await open();
    expect(await screen.findByRole('button', { name: 'Acme (chosen)' })).toBeDisabled();
    await press('Acme Labs');
    expect(await screen.findByText('LinkedIn said no')).toBeInTheDocument();
    api.set(`POST ${P}`, account());
    await press('Acme Labs');
    expect(await screen.findByText(/^Posts as Acme Labs from now on/)).toBeInTheDocument();
    await closed();
    expect(api.to(`POST ${P}`).at(-1)?.body).toEqual({ page: '2' });
  });

  it('is not offered to a member', async () => {
    mockApi(linked);
    show('accounts', member);
    await screen.findByRole('region', { name: 'Acme Café' });
    expect(screen.queryByRole('button', { name: /Choose the Page/ })).toBeNull();
  });
});

describe('Accounts', () => {
  const L = `${SOCIAL}/accounts`;
  const all = (...accounts: Account[]) => ({ accounts, canManage: true });
  it('shows figures, what each can do, its webhooks and its newest posts', async () => {
    const post = { id: 'p1', post: 'n:1', text: 'Winter menu', url: 'https://x.y/p1', at: AT, likes: 10, comments: null, shares: 2, views: null };
    const api = mockApi({
      [`GET ${L}`]: all(account(), plain, account({ connection: 'k3', name: '', handle: '', status: 'new', error: 'Connect it again' })), [`POST ${L}/k1/sync`]: {},
      [`GET ${L}/k1/posts`]: { posts: [post, { ...post, id: 'p2', text: '', url: '' }, { ...post, id: 'p3', post: undefined, text: 'Old menu', url: '' }] }, [`GET ${L}/k1/posts/n%3A1/insights`]: { network: 'youtube', figures: [{ key: 'likes', value: 7 }], notes: [] }, [`GET ${L}/k2/posts`]: { posts: [] }, [`GET ${L}/k3/posts`]: down,
    });
    show('accounts');
    const main = within(await screen.findByRole('region', { name: 'Acme Café' }));
    expect(main.getByText('Instagram · 1,200 followers · 30 posts')).toBeInTheDocument();
    expect(main.getByText('Answer comments')).toBeInTheDocument();
    const other = within(screen.getByRole('region', { name: 'acme.t' }));
    expect(other.getByText('Answer comments: no')).toBeInTheDocument();
    expect(other.getByText('Not read yet')).toBeInTheDocument();
    expect(other.getByRole('button', { name: 'Read acme.t now' })).toBeDisabled();
    expect(screen.getByText('Connect it again')).toBeInTheDocument();
    await press('Read Acme Café now');
    expect(await screen.findByText(/^It is being read/)).toBeInTheDocument();
    expect(api.to(`POST ${L}/k1/sync`)).toHaveLength(1);
    await press('Posts of Acme Café');
    expect(await screen.findByText('Winter menu')).toBeInTheDocument();
    expect(screen.getByText('A post without words')).toBeInTheDocument();
    expect(screen.getAllByText(/10 likes · 2 shares$/)).toHaveLength(3);
    expect(screen.getAllByRole('link', { name: 'Open' })).toHaveLength(1);
    expect(screen.getAllByRole('button', { name: /^Detailed insights of/ })).toHaveLength(2);
    await press('Detailed insights of Winter menu');
    expect(await screen.findByRole('table', { name: 'Insights' })).toBeInTheDocument();
    await press('Posts of acme.t');
    expect(await screen.findByText('No posts were read yet.')).toBeInTheDocument();
    await press('Posts of Main page');
    expect(await screen.findByText('It is down')).toBeInTheDocument();
  });

  it('says where to connect one, and when it did not load', async () => {
    const api = mockApi({ [`GET ${L}`]: down });
    show('accounts');
    expect(await screen.findByText('It is down')).toBeInTheDocument();
    api.set(`GET ${L}`, all());
    await press('Try again');
    expect(await screen.findByText(/^No account is connected\./)).toBeInTheDocument();
  });

  it('says how webhooks do', () => {
    const w = { possible: true, address: true, signed: true, lastAt: null };
    expect(hooksText({ ...w, possible: false })[0]).toBe('neutral');
    expect(hooksText({ ...w, address: false })[1]).toMatch(/^No webhook address yet/);
    expect(hooksText({ ...w, signed: false })[1]).toMatch(/^Events are refused/);
    expect(hooksText(w)[1]).toMatch(/^The address is ready/);
    expect(hooksText({ ...w, lastAt: '2026-12-01T09:00:00Z' })[0]).toBe('good');
  });
});

describe('All accounts together', () => {
  it('adds up the figures and shows what boosting cost', async () => {
    mockApi({
      [`GET ${SOCIAL}/accounts`]: { accounts: [], canManage: true },
      [`GET ${SOCIAL}/totals`]: {
        total: { posts: 2, likes: 1200, comments: 30, shares: 4, views: 9000 }, followers: 500, accounts: [], newest: [], top: [],
        boost: {
          total: [{ currency: 'INR', spend: 1250.5, impressions: 900, clicks: 12, ads: 2 }],
          ads: [{ id: 'a1', name: 'Boosted menu', status: 'ACTIVE', currency: 'INR', spend: 1250.5, reach: 700, clicks: 12, url: 'https://x.y/p' }, { id: 'a2', name: '', status: 'PAUSED', currency: 'INR', spend: 0, reach: 0, clicks: 0, url: '' }],
        },
      },
    });
    show('accounts');
    const card = await screen.findByRole('region', { name: 'All accounts together' });
    expect(card).toHaveTextContent('1,200 likes');
    expect(card).toHaveTextContent('Spent on boosts and ads: INR 1,250.5');
    expect(card).toHaveTextContent('Boosted menu: INR 1,250.5, reached 700, active');
    expect(card).toHaveTextContent('An ad: INR 0');
    expect(within(card).getByRole('link', { name: 'Open' })).toHaveAttribute('href', 'https://x.y/p');
  });
});
