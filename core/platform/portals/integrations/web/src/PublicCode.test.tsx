import { mockApi } from '@dashapp/platform-ui/testing';
import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { clock, codeToken, INVALID, PublicCode, type CodePage } from './PublicCode.tsx';

const PATH = '/api/t/tok_1';
const open: CodePage = { state: 'open', to: '•••• 5800', channel: 'sms', purpose: 'Confirm your booking', length: 6, seconds: 600, wait: 0, triesLeft: 5, sendsLeft: 3, ways: [], back: null };
const answer = (page: Partial<CodePage> = {}, logo: string | null = null) => ({ kind: 'code', org: { name: 'Acme', logo }, page: { ...open, ...page } });
const show = () => render(<PublicCode token="tok_1" />);
const button = (name: string | RegExp) => screen.getByRole('button', { name });

afterEach(() => { vi.useRealTimers(); });

describe('the page for a one-time code', () => {
  it('reads the token of its address, and a clock', () => {
    expect(codeToken('/s/tok_1')).toBe('tok_1');
    expect(codeToken('/s/tok_1/')).toBe('tok_1');
    expect(codeToken('/o/acme')).toBeNull();
    expect(clock(245)).toBe('4:05');
  });

  it('takes the right code and leads back', async () => {
    const back = 'https://bookings.dashapp.cloud/b/1';
    const api = mockApi({ [`GET ${PATH}`]: answer({ back }), [`POST ${PATH}`]: { ...open, state: 'verified', back } });
    show();
    expect(await screen.findByRole('heading', { name: 'Confirm your booking' })).toBeInTheDocument();
    expect(screen.getByRole('main')).toHaveTextContent('We sent a code to •••• 5800 by SMS. Type it here within 10:00.');
    expect(screen.getByRole('link', { name: 'Go back' })).toHaveAttribute('href', back);
    await userEvent.type(screen.getByLabelText(/Code/, { selector: 'input' }), '123 456');
    await userEvent.click(button('Confirm'));
    expect(await screen.findByRole('status')).toHaveTextContent('That is right. You are confirmed.');
    expect(api.to(`POST ${PATH}`)[0]!.body).toEqual({ code: '123456' });
    expect(screen.getByRole('link', { name: 'Go on' })).toHaveAttribute('href', back);
    expect(screen.queryByRole('button', { name: 'Confirm' })).not.toBeInTheDocument();
  });

  it('says what is wrong under the field, before and after asking', async () => {
    const api = mockApi({ [`GET ${PATH}`]: answer(), [`POST ${PATH}`]: { status: 422, body: { error: 'Check the fields.', fields: { code: 'That is not the code. 4 tries left.' } } } });
    show();
    const code = await screen.findByLabelText(/Code/, { selector: 'input' });
    await userEvent.click(button('Confirm'));
    expect(code).toHaveAccessibleDescription('Type the code');
    await userEvent.type(code, '12');
    expect(code).toHaveAccessibleDescription('The code has 6 digits');
    expect(api.to(`POST ${PATH}`)).toHaveLength(0);
    await userEvent.type(code, '3456');
    await userEvent.click(button('Confirm'));
    await waitFor(() => expect(code).toHaveAccessibleDescription('That is not the code. 4 tries left.'));
    expect(code).toHaveFocus();
  });

  it('sends another code after the wait', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true, toFake: ['setInterval', 'clearInterval', 'Date'] });
    const api = mockApi({ [`GET ${PATH}`]: answer({ wait: 2 }), [`POST ${PATH}`]: { status: 502, body: { error: 'The code could not be sent. Try again in a moment.' } } });
    show();
    expect(await screen.findByText(/You can ask for another code in 0:02/)).toBeInTheDocument();
    expect(button('Send another code')).toBeDisabled();
    await act(async () => { vi.advanceTimersByTime(3000); });
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    await user.click(button('Send another code'));
    expect(await screen.findByText('The code could not be sent. Try again in a moment.')).toBeInTheDocument();
    api.set(`POST ${PATH}`, { ...open, wait: 30, sendsLeft: 0 });
    await user.click(button('Send another code'));
    expect(await screen.findByRole('status')).toHaveTextContent('A new code is on its way.');
    expect(api.to(`POST ${PATH}`)[1]!.body).toEqual({ again: true, by: '' });
    expect(screen.getByText(/No further code can be sent here/)).toBeInTheDocument();
  });

  it('offers the ways of the provider, and takes codes of its length', async () => {
    const provider = { length: null, ways: ['sms', 'whatsapp', 'voice'], channel: 'pigeon', purpose: '', seconds: 0 };
    const api = mockApi({ [`GET ${PATH}`]: answer(provider, '/logo.png'), [`POST ${PATH}`]: { ...open, ...provider, wait: 30 } });
    show();
    expect(await screen.findByRole('heading', { name: 'Confirm it is you' })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Acme' })).toHaveAttribute('src', '/logo.png');
    expect(screen.getByRole('main')).not.toHaveTextContent('within');
    const code = screen.getByLabelText(/Code/, { selector: 'input' });
    await userEvent.type(code, '12');
    await userEvent.click(button('Confirm'));
    expect(code).toHaveAccessibleDescription('Type the digits of the code');
    await userEvent.click(button('Send another code by a phone call'));
    await screen.findByRole('status');
    expect(api.to(`POST ${PATH}`)[0]!.body).toEqual({ again: true, by: 'voice' });
  });

  it.each([['failed', 'Too many wrong codes.'], ['expired', 'This code has run out.']] as const)('says when a code is %s', async (state, says) => {
    mockApi({ [`GET ${PATH}`]: answer({ state, back: 'https://bookings.dashapp.cloud/' }) });
    show();
    expect(await screen.findByRole('status')).toHaveTextContent(says);
    expect(screen.getByRole('link', { name: 'Go back' })).toBeInTheDocument();
  });

  it('says when the page is gone, and drops an answer that comes too late', async () => {
    mockApi({});
    const view = show();
    expect(await screen.findByText(INVALID)).toBeInTheDocument();
    view.unmount();
    show().unmount();
    mockApi({ [`GET ${PATH}`]: answer() });
    show().unmount();
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.queryByRole('main')).not.toBeInTheDocument();
  });
});
