import { formatDateTime } from '@dashapp/platform-ui';
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member } from '../../fixtures.ts';
import { FormResponsesTab, SocialChatsTab } from './SocialTabs.tsx';
import type { SocialThread } from './tabsApi.ts';

vi.setConfig({ testTimeout: 30_000 });

const L = `${CRM}/leads/l1`;

let toasts: string[] = [];
const onToast = (e: Event) => toasts.push((e as CustomEvent<{ message: string }>).detail.message);
beforeEach(() => { toasts = []; window.addEventListener('dashapp:notify', onToast); });
afterEach(() => window.removeEventListener('dashapp:notify', onToast));
const toasted = (message: string) => waitFor(() => expect(toasts).toContain(message));
const thread = (over: Partial<SocialThread> = {}): SocialThread => ({
  id: 't1', network: 'mastodon', account: 'acct', participant: '', participantHandle: '', lastMessage: 'Hello?', lastAt: null, messages: 1,
  label: 'HOT_LEAD', score: 88, matchedOn: ['PHONE', 'WHATSAPP'], ...over,
});

describe('Social chats', () => {
  it('shows threads from other networks, with a score, and opens one', async () => {
    mockApi({
      [`GET ${L}/social`]: { threads: [thread(), thread({ id: 't2', participant: '', participantHandle: '@blue', network: 'x', messages: 3, label: 'SPAM', score: null })] },
      [`GET ${L}/social/t1`]: { id: 't1', network: 'mastodon', account: 'acct', participant: '', participantHandle: '', label: 'HOT_LEAD', score: 88, messages: [
        { id: 'm1', fromUs: true, text: 'Thanks for writing', at: null, status: 'sent' },
      ] },
      [`GET ${L}/social/t2`]: { status: 500, body: { error: 'Inbox is down.' } },
    });
    renderPage(<SocialChatsTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('mastodon')).toBeInTheDocument();
    expect(screen.getByText('Score 88 · Hot lead')).toBeInTheDocument();
    expect(screen.getByText('1 message · Matched on phone, WHATSAPP')).toBeInTheDocument();
    expect(screen.getAllByText('@blue')).toHaveLength(2);
    expect(screen.getByText('X')).toBeInTheDocument();
    expect(screen.getByText('Spam')).toBeInTheDocument();
    expect(screen.getByText(/^3 messages · Matched on/)).toBeInTheDocument();

    await userEvent.click(screen.getAllByRole('button', { name: 'Open' })[0]!);
    let dialog = await screen.findByRole('dialog', { name: /· mastodon$/ });
    expect(await within(dialog).findByText('Thanks for writing')).toBeInTheDocument();
    expect(within(dialog).getByText('From us')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await userEvent.click(screen.getAllByRole('button', { name: 'Open' })[1]!);
    dialog = await screen.findByRole('dialog', { name: '@blue · X' });
    expect(await within(dialog).findByText('Inbox is down.')).toBeInTheDocument();
  });

  it('shows what the AI read, and asks it to score the chats', async () => {
    const api = mockApi({
      [`GET ${L}/social`]: { threads: [
        thread({ network: 'instagram', participant: 'Asha', label: 'NEW_LABEL' as SocialThread['label'], score: null, aiStatus: 'PENDING', aiFlagged: true, aiSeverity: 'high', aiReason: 'Wants a quote' }),
        thread({ id: 't2', network: 'facebook', participant: 'Ravi', aiFlagged: true, aiSeverity: null }),
      ] },
      [`POST ${L}/social/score`]: { threads: [], scored: 0 },
    });
    renderPage(<SocialChatsTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('Asha')).toBeInTheDocument();
    expect(screen.getByText('General')).toBeInTheDocument();
    expect(screen.getByText('AI not read yet')).toBeInTheDocument();
    expect(screen.getByText('Flagged · high')).toBeInTheDocument();
    expect(screen.getByText('Flagged')).toBeInTheDocument();
    expect(screen.getByText('AI: Wants a quote')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Score chats' }));
    expect(screen.getByRole('button', { name: 'Scoring…' })).toBeDisabled();
    await toasted('Every chat is already scored.');
    expect(await screen.findByRole('button', { name: 'Score chats' })).toBeEnabled();
    expect(api.to(`POST ${L}/social/score`)[0]!.body).toEqual({ force: false });
    await waitFor(() => expect(api.to(`GET ${L}/social`)).toHaveLength(2));

    api.set(`POST ${L}/social/score`, { threads: [], scored: 1 });
    fireEvent.click(screen.getByRole('button', { name: 'Score chats' }));
    await toasted('Scored 1 chat.');
    api.set(`POST ${L}/social/score`, { threads: [], scored: 3 });
    await waitFor(() => expect(screen.getByRole('button', { name: 'Score chats' })).toBeEnabled());
    fireEvent.click(screen.getByRole('button', { name: 'Score chats' }));
    await toasted('Scored 3 chats.');
    api.set(`POST ${L}/social/score`, { status: 503, body: { error: 'The AI is busy.' } });
    await waitFor(() => expect(screen.getByRole('button', { name: 'Score chats' })).toBeEnabled());
    fireEvent.click(screen.getByRole('button', { name: 'Score chats' }));
    await toasted('The AI is busy.');
    expect(await screen.findByRole('button', { name: 'Score chats' })).toBeEnabled();
  });

  it('offers no scoring when no chat matches', async () => {
    mockApi({ [`GET ${L}/social`]: { threads: [] } });
    renderPage(<SocialChatsTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('No social chats match this person’s handle, phone or email.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Score chats' })).not.toBeInTheDocument();
  });

  it('shows what Marketing said about the chats it passed on', async () => {
    const chat = { network: 'instagram', handle: 'asha.eats', name: 'Asha', need: '40 lunches', score: 82, interest: 'hot', by: 'mo@acme.com', at: '2026-12-19T10:00:00Z' };
    mockApi({ [`GET ${L}/social`]: { threads: [], passedOn: [
      chat, { ...chat, network: 'mastodon', handle: 'm', need: '', score: 12, interest: '', by: '' }, { ...chat, network: '', handle: '', score: null, interest: 'cold' }, { ...chat, handle: 'nobody-read', score: null, interest: '' },
    ] } });
    renderPage(<SocialChatsTab leadId="l1" />, { session: member, definition });
    expect(await screen.findAllByRole('heading', { name: 'Passed on from Marketing' })).toHaveLength(4);
    expect(screen.getByText('@asha.eats')).toBeInTheDocument();
    expect(screen.getByText('Score 82 · Hot')).toBeInTheDocument();
    expect(screen.getByText('Score 12')).toBeInTheDocument();
    expect(screen.getByText('mastodon')).toBeInTheDocument();
    expect(screen.getByText('Cold')).toBeInTheDocument();
    expect(screen.getAllByText('40 lunches')).toHaveLength(3);
    expect(screen.getAllByText(`mo@acme.com · ${formatDateTime(chat.at)}`)).toHaveLength(3);
    expect(screen.queryByText(/^No social chats match/)).not.toBeInTheDocument();
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${L}/social`]: { status: 500, body: { error: 'Social is down.' } } });
    renderPage(<SocialChatsTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('Social is down.')).toBeInTheDocument();
  });
});

describe('Form responses', () => {
  it('says when no response matches the lead’s emails', async () => {
    mockApi({ [`GET ${L}/form-responses`]: { emails: ['a@blue.in', 'b@blue.in'], responses: [] } });
    renderPage(<FormResponsesTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('No form responses match this lead’s emails.')).toBeInTheDocument();
    expect(screen.getByText(/matched by email \(a@blue.in, b@blue.in\)/)).toBeInTheDocument();
  });

  it('names a response without a subject by its form, or generically', async () => {
    const base = { name: '', email: 'a@blue.in', phone: '', company: '', message: 'Hi', pageUrl: '', status: '', receivedAt: null };
    mockApi({ [`GET ${L}/form-responses`]: { emails: ['a@blue.in'], responses: [
      { ...base, id: 'r1', subject: '', formType: 'newsletter' },
      { ...base, id: 'r2', subject: '', formType: '' },
    ] } });
    renderPage(<FormResponsesTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByRole('heading', { name: 'newsletter' })).toBeInTheDocument();
    expect(screen.getByText('Form: newsletter')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Form response' })).toBeInTheDocument();
    expect(screen.getAllByText('a@blue.in')).toHaveLength(2);
    expect(screen.queryByRole('link')).not.toBeInTheDocument();
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${L}/form-responses`]: { status: 500, body: { error: 'Forms are down.' } } });
    renderPage(<FormResponsesTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('Forms are down.')).toBeInTheDocument();
  });
});
