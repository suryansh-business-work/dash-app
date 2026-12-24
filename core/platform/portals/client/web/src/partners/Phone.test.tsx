import { mockApi } from '@dashapp/platform-ui/testing';
import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { PhoneProof } from './api.ts';
import { PhoneCard } from './Phone.tsx';

const at = '/api/partner/acme/rao';
const proof = (status: string, more: Partial<PhoneProof> = {}): PhoneProof => ({ phone: '+919876543210', status, page: '', problem: '', at: null, ...more });
const open = (start: PhoneProof | null) => render(<PhoneCard path={at} start={start} />);
const ask = () => userEvent.click(screen.getByRole('button', { name: 'Confirm by SMS' }));

afterEach(() => vi.useRealTimers());

describe('confirming a phone number', () => {
  it('asks for a code, waits for it and leads to the page where it is typed', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true, toFake: ['setTimeout', 'clearTimeout'] });
    const api = mockApi({ [`POST ${at}/phone`]: { status: 422, body: { error: 'Check the fields.', fields: { phone: 'Enter the number with its country code.' } } } });
    open(null);
    expect(screen.queryByRole('button')).toBeNull();
    await userEvent.type(screen.getByLabelText('Phone'), '0091 98765 43210');
    await ask();
    expect(await screen.findByText('Enter the number with its country code.')).toBeInTheDocument();
    api.set(`POST ${at}/phone`, { status: 429, body: { error: 'Wait a minute.' } });
    await ask();
    expect(await screen.findByText('Wait a minute.')).toBeInTheDocument();
    api.set(`POST ${at}/phone`, proof('asked'));
    await ask();
    expect(await screen.findByText('The code is on its way…')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Confirm by SMS' })).toBeNull();
    const later = () => act(() => vi.advanceTimersByTimeAsync(2100));
    await later(); // No answer yet: it is asked again.
    api.set(`GET ${at}/phone`, proof('sent', { page: 'https://code.test/1' }));
    await later();
    expect(await screen.findByRole('link', { name: 'Type the code' })).toHaveAttribute('href', 'https://code.test/1');
    api.set(`GET ${at}/phone`, proof('verified'));
    await later();
    expect(await screen.findByText('Confirmed by SMS')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Phone'), '9');
    expect(screen.queryByText('Confirmed by SMS')).toBeNull();
    expect(api.to(`POST ${at}/phone`).at(-1)!.body).toEqual({ phone: '0091 98765 43210' });
  });

  it('says why it failed and lets the person try again', () => {
    open(proof('failed', { problem: 'SMS is not set up here.' }));
    expect(screen.getByText('SMS is not set up here.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Confirm by SMS' })).toBeInTheDocument();
  });

  it('shows a code that was sent without a page to type it on', () => {
    open(proof('sent'));
    expect(screen.getByText(/We sent a code to \+919876543210/)).toBeInTheDocument();
    expect(screen.queryByRole('link')).toBeNull();
  });
});
