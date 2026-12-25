import { ApiError } from '@dashapp/platform-ui';
import { mockApi, record } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { Refusal } from './api.ts';
import { API, allowance, member, show } from './fixtures.ts';
import { LimitDialog, limitOf } from './LimitDialog.tsx';

const refusal = (over: Partial<Refusal> = {}): Refusal => ({
  scope: 'person', key: 'asha@acme.com', reason: 'usd', limitUsd: 5, limitTokens: null, usedUsd: 5.1, usedTokens: 90000, period: 'month', resetsAt: '2026-12-31T18:30:00Z',
  message: 'You have used your AI allowance.', ...over,
});
const mine = (requests: unknown[]) => ({ allowance: allowance(), usedText: '$5.10', limitText: '$5.00', period: '2026-12', resetsAt: '2026-12-31T18:30:00Z', enabled: true, requests });
const open = (r: Refusal, requests: unknown[] = []) => {
  const onClose = vi.fn();
  const api = mockApi({ [`GET ${API}/limits/me`]: mine(requests), [`POST ${API}/limit-requests`]: record({ status: 'pending' }) });
  show(<LimitDialog refusal={r} onClose={onClose} />, { session: member });
  return { api, onClose, dialog: within(screen.getByRole('dialog')) };
};

describe('The limit in an error', () => {
  it('is read only from an answer that has one', () => {
    expect(limitOf(new ApiError(422, 'No more.', {}, { limit: refusal() }))).toEqual(refusal());
    expect(limitOf(new ApiError(500, 'Broken.', {}, null))).toBeNull();
    expect(limitOf(new ApiError(422, 'Wrong.', {}, {}))).toBeNull();
    expect(limitOf(new Error('offline'))).toBeNull();
  });
});

describe('A limit that stopped a call', () => {
  it('says what is used, and asks for more right there', async () => {
    const { api, onClose, dialog } = open(refusal());
    expect(dialog.getByText('The AI limit is reached')).toBeInTheDocument();
    expect(dialog.getByText('You have used your AI allowance.')).toBeInTheDocument();
    expect(dialog.getByText('Your own allowance')).toBeInTheDocument();
    expect(dialog.getByText('$5.10 of $5.00')).toBeInTheDocument();
    expect(dialog.getByText('Used this month')).toBeInTheDocument();
    await userEvent.click(await dialog.findByRole('button', { name: 'Ask for more' }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Ask for more' }));
    await userEvent.type(screen.getByLabelText(/Extra USD/), '3');
    await userEvent.type(screen.getByLabelText(/What it is for/), 'The monthly report');
    await userEvent.click(screen.getByRole('button', { name: 'Send request' }));
    expect(await screen.findByText('Sent. You get an email when an admin answers.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/limit-requests`)[0]?.body).toEqual({ amountUsd: 3, reason: 'The monthly report' });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('does not ask twice', async () => {
    const { onClose, dialog } = open(refusal({ reason: 'tokens', limitTokens: 90000, period: 'day' }), [record({ status: 'pending' })]);
    expect(await dialog.findByText('You already asked for more. An admin has not answered yet.')).toBeInTheDocument();
    expect(dialog.getByText('90,000 of 90,000 tokens')).toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Close' }));
    expect(onClose).toHaveBeenCalled();
  });

  it('names the app or the channel, and one that is switched off', () => {
    open(refusal({ scope: 'app', key: 'crm', reason: 'blocked' }));
    expect(screen.getByText('AI is switched off here')).toBeInTheDocument();
    expect(screen.getByText('The crm portal')).toBeInTheDocument();
    expect(screen.queryByText('Starts again')).not.toBeInTheDocument();
  });

  it('names every channel, also an unknown one', () => {
    open(refusal({ scope: 'channel', key: 'web' }));
    expect(screen.getByText(/^All calls from: (?!web$)/)).toBeInTheDocument();
  });

  it('names the budget of the organization, which nobody asks more of here', () => {
    open(refusal({ scope: 'organization', key: 'organization' }));
    expect(screen.getByText('The budget of your organization')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Ask for more' })).not.toBeInTheDocument();
  });

  it('shows a channel it does not know as it is', () => {
    open(refusal({ scope: 'channel', key: 'fax' }));
    expect(screen.getByText('All calls from: fax')).toBeInTheDocument();
  });
});
