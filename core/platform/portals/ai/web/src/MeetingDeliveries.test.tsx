import { mockApi } from '@dashapp/platform-ui/testing';
import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { FAILED, show } from './fixtures.ts';
import { NotetakerDetail } from './NotetakerDetail.tsx';
import type { MeetingDetail } from './notetakerApi.ts';
import { delivery, detail, NT } from './notetakerFixtures.ts';

const ONE = `${NT}/meetings/m1`;
const LIST = `GET ${ONE}/deliveries`;
const CHANGE = `POST ${ONE}/deliveries`;

const open = (items: unknown, meeting: MeetingDetail = detail()) => {
  const api = mockApi({ [`GET ${ONE}`]: meeting, [LIST]: items });
  show(<NotetakerDetail id="m1" onOpen={() => {}} />, { query: '?selectedtab=sent' });
  return api;
};
const row = async (to: string) => (await screen.findByText(to)).closest('tr')!;

afterEach(() => vi.useRealTimers());

describe('where the notes of a meeting were sent', () => {
  it('lists every address with how it went', async () => {
    open({ items: [
      delivery(),
      delivery({ id: 'd2', channel: 'slack', to: '#team', link: 'https://acme.slack.com/p1' }),
      delivery({ id: 'd3', channel: 'whatsapp', to: '+919876543210', status: 'failed', sentAt: null, error: 'No such number.', canRetry: true }),
    ] });
    expect(within(await row('team@acme.com')).getByText('Email')).toBeInTheDocument();
    expect(within(await row('team@acme.com')).queryByRole('button')).not.toBeInTheDocument();
    expect(within(await row('#team')).getByRole('link', { name: 'Open the message' })).toHaveAttribute('href', 'https://acme.slack.com/p1');
    const failed = within(await row('+919876543210'));
    expect(failed.getByText('Not sent')).toBeInTheDocument();
    expect(failed.getByText('No such number.')).toBeInTheDocument();
  });

  it('sends one again and stops one that waits', async () => {
    const waiting = { items: [delivery({ status: 'waiting', sentAt: null, canCancel: true })] };
    const api = open({ items: [delivery({ status: 'failed', sentAt: null, canRetry: true })] });
    const again = await screen.findByRole('button', { name: 'Send again to team@acme.com' });
    api.set(CHANGE, waiting);
    api.set(LIST, waiting);
    await userEvent.click(again);
    await userEvent.click(await screen.findByRole('button', { name: 'Do not send to team@acme.com' }));
    await waitFor(() => expect(api.to(CHANGE).map((c) => c.body)).toEqual([{ delivery: 'd1', action: 'retry' }, { delivery: 'd1', action: 'cancel' }]));
    expect(await screen.findByText('The notes will not be sent.')).toBeInTheDocument();
  });

  it('looks again while something is on its way', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const api = open({ items: [delivery({ status: 'sending', sentAt: null })] });
    expect(await screen.findByText('Sending')).toBeInTheDocument();
    api.set(LIST, { items: [delivery({ status: 'delivered' })] });
    await act(async () => { await vi.advanceTimersByTimeAsync(11_000); });
    expect(await screen.findByText('Delivered')).toBeInTheDocument();
  });

  it('says when nobody got them, and when the list cannot be read', async () => {
    const api = open(FAILED);
    const retry = await screen.findByRole('button', { name: /try again/i });
    api.set(LIST, { items: [] });
    await userEvent.click(retry);
    expect(await screen.findByText(/were not sent to anybody/)).toBeInTheDocument();
  });

  it('is only there for whoever may change the meeting', async () => {
    open({ items: [] }, detail({ canChange: false }));
    expect(await screen.findByRole('tab', { name: 'Activity' })).toBeInTheDocument();
    expect(screen.queryByRole('tab', { name: 'Sent' })).not.toBeInTheDocument();
  });
});
