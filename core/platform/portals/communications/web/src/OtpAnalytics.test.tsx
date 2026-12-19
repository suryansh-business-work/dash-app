import { dates } from '@dashapp/platform-ui';
import { checkForm, mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, definition, member } from './fixtures.ts';
import { OtpAnalytics } from './OtpAnalytics.tsx';
import { otpWindowSchema } from './schemas.ts';

vi.mock('react-chartjs-2', () => import('./test/stubs.tsx'));

const PATH = `${API}/otp/analytics`;
const day = (date: string, total: number, verified: number) => ({ date, total, verified, token_verified: verified, failed: total - verified, expired: 0, retries: 1, sms: total, whatsapp: 0, email: 0, voice: 0 });
const analytics = { days: [day('2026-12-12', 2, 1), day('2026-12-11', 1, 1)], total: day('total', 3, 2), verify_rate: 67 };

describe('OTP analytics', () => {
  it('loads the last 7 days with the totals and a row per day', async () => {
    const api = mockApi({ [`GET ${PATH}`]: analytics });
    renderPage(<OtpAnalytics title="OTP analytics" />, { definition, session: member });
    expect(await screen.findByText('67% of requests')).toBeInTheDocument();
    const table = screen.getByRole('table', { name: 'OTP requests per day' });
    const rows = within(table).getAllByRole('row');
    expect(rows[1]).toHaveTextContent('2026-12-12');
    expect(rows.at(-1)).toHaveTextContent('Total');
    expect(within(table).getByRole('columnheader', { name: 'Failed' })).toBeInTheDocument();
    expect(screen.getByText('1 sent again')).toBeInTheDocument();
    const today = dates.todayKey();
    const q = api.to(`GET ${PATH}`)[0]!.query;
    expect([q.get('start'), q.get('end'), q.get('today')]).toEqual([dates.addDays(today, -6), today, today]);
  });

  it('checks the window before loading', async () => {
    const api = mockApi({ [`GET ${PATH}`]: analytics });
    renderPage(<OtpAnalytics title="OTP analytics" />, { definition, session: member });
    await screen.findByText('67% of requests');
    const from = screen.getByLabelText('From');
    await userEvent.clear(from);
    await userEvent.type(from, dates.addDays(dates.todayKey(), 1));
    await userEvent.click(screen.getByRole('button', { name: 'Load' }));
    expect(await screen.findByText('The first day must be on or before the last')).toBeInTheDocument();
    expect(api.to(`GET ${PATH}`)).toHaveLength(1);
  });

  it('loads the window chosen', async () => {
    const api = mockApi({ [`GET ${PATH}`]: analytics });
    renderPage(<OtpAnalytics title="OTP analytics" />, { definition, session: member });
    await screen.findByText('67% of requests');
    const today = dates.todayKey();
    const [start, end] = [dates.addDays(today, -3), dates.addDays(today, -1)];
    await userEvent.clear(screen.getByLabelText('From'));
    await userEvent.type(screen.getByLabelText('From'), start);
    await userEvent.clear(screen.getByLabelText('To'));
    await userEvent.type(screen.getByLabelText('To'), end);
    await userEvent.click(screen.getByRole('button', { name: 'Load' }));
    await vi.waitFor(() => expect(api.to(`GET ${PATH}`)).toHaveLength(2));
    const q = api.to(`GET ${PATH}`)[1]!.query;
    expect([q.get('start'), q.get('end')]).toEqual([start, end]);
  });

  it('says when no code was asked for, and shows a refused window', async () => {
    const empty = { days: [], total: day('total', 0, 0), verify_rate: null };
    const api = mockApi({ [`GET ${PATH}`]: empty });
    const view = renderPage(<OtpAnalytics title="OTP analytics" />, { definition, session: member });
    expect(await screen.findByText(/No code was asked for between/)).toBeInTheDocument();
    expect(screen.getByText('No requests')).toBeInTheDocument();
    view.unmount();
    api.set(`GET ${PATH}`, { status: 422, body: { error: 'Check the highlighted fields', fields: { end: 'The last day cannot be in the future' } } });
    renderPage(<OtpAnalytics title="OTP analytics" />, { definition, session: member });
    expect(await screen.findByText('Check the highlighted fields')).toBeInTheDocument();
  });

  it('matches the server on the window rules', () => {
    const check = (start: string, end: string) => checkForm(otpWindowSchema('2026-12-12'), { start, end }).errors;
    expect(check('2026-11-11', '2026-12-12')).toEqual({});
    expect(check('2026-11-10', '2026-12-12')).toEqual({ start: 'Choose a window of at most 31 days' });
    expect(check('2026-12-12', '2026-12-13')).toEqual({ end: 'The last day cannot be in the future' });
    expect(check('', '2026-12-12')).toEqual({ start: 'Choose the first day' });
    expect(check('2026-12-01', '')).toEqual({ end: 'Choose the last day' });
  });
});
