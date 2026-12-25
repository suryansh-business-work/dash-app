import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { openLogId, searchBody, str, tone } from './api.ts';
import { custom } from './custom.tsx';
import { asked, definition, found, SEARCH } from './fixtures.ts';
import { MessageLogs, PaymentLogs } from './MessageLogs.tsx';
import { barsOf, changeText, Monitoring, periodQuery, targetText } from './Monitoring.tsx';

const PATH = '/api/o/acme/monitoring';
const figures = {
  days: 7, from: '2026-12-06', to: '2026-12-12',
  telemetry: {
    total: 12, byLevel: { error: 4, warn: 3, info: 5 }, productionErrors: 3,
    perDay: [{ day: '2026-12-12', error: 4, warn: 3, info: 5, debug: 0 }],
    topErrors: [{ summary: 'Checkout / Pay', errorName: 'TypeError', page: 'Checkout', count: 4, lastSeen: '2026-12-12T09:00:00Z', id: 'log1' }],
    errors: { current: 4, previous: 2, ratio: 1 },
  },
  messages: [{ channel: 'whatsapp', total: 4, sent: 4, delivered: 3, failed: 1, cost: 1234.5, rate: 0.75 }],
  payments: { total: 3, captured: 2, capturedAmount: 1500, failed: 1, refunded: 0, successRate: 0.6667 },
  blocked: { enforced: 5, monitored: 2, topRules: [{ name: 'login-burst', count: 5 }] },
  events: { total: 9, bySource: [{ name: 'crm', count: 6 }] },
  happened: [{ name: 'Policies accepted', count: 14, before: 3 }],
  alerts: [
    { id: 'a1', name: 'Payment failures', watch: 'events', pattern: 'finance.#', severity: 'critical', matched: 2, raised: 1 },
    { id: 'a0', name: 'Crashes', watch: 'logs', pattern: '', severity: 'critical', matched: 4, raised: 3 },
  ],
  before: { logs: 20, deliveredRate: 0.5, messages: 2, capturedAmount: 900, paymentRate: null, blocked: 6, events: 4 },
  targets: { errorsPerDay: 1, deliveryRate: 0.9, paymentSuccess: null, blockedPerDay: 0.5 },
};

describe('Monitoring', () => {
  it('shows the period across every log', async () => {
    const api = mockApi({ [`GET ${PATH}`]: figures });
    renderPage(<Monitoring title="Monitoring" />, { definition });
    expect(await screen.findByText('Up 100% on the period before · Target 1 a day: reached')).toBeInTheDocument();
    expect(screen.getByText('50% before · Target 90%: missed')).toBeInTheDocument();
    expect(screen.getByText('6 before · Target 0.5 a day: missed')).toBeInTheDocument();
    expect(screen.getByText('2026-12-06 to 2026-12-12 · 20 before')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'TypeError' })).toHaveAttribute('href', expect.stringContaining('/explorer?log=log1'));
    expect(screen.getByRole('link', { name: 'All messages' })).toHaveAttribute('href', expect.stringContaining('/message-logs'));
    expect(screen.getByRole('list', { name: 'Logs per day' })).toBeInTheDocument();
    expect(screen.getByRole('table', { name: 'Errors seen most' })).toHaveTextContent('TypeError');
    expect(screen.getByRole('table', { name: 'Messages per channel' })).toHaveTextContent('WhatsApp');
    expect(screen.getByRole('table', { name: 'Messages per channel' })).toHaveTextContent('75%');
    expect(screen.getByText('5 refused, 2 only watched')).toBeInTheDocument();
    expect(screen.getByRole('table', { name: 'Blocking rules' })).toHaveTextContent('login-burst');
    expect(screen.getByRole('table', { name: 'Events by portal' })).toHaveTextContent('crm');
    expect(screen.getByRole('table', { name: 'What happened' })).toHaveTextContent('Policies accepted143');
    expect(screen.getByRole('table', { name: 'Alert rules' })).toHaveTextContent('finance.#');
    expect(screen.getByRole('table', { name: 'Alert rules' })).toHaveTextContent('Logs of the apps');
    expect(api.to(`GET ${PATH}`)[0]?.query.get('days')).toBe('7');
    await userEvent.click(screen.getByRole('combobox', { name: 'Period' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Last 30 days' }));
    expect(api.to(`GET ${PATH}`).at(-1)?.query.get('days')).toBe('30');

    await userEvent.click(screen.getByRole('combobox', { name: 'Period' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Other dates' }));
    expect(screen.getByText('Choose a first and a last day, at most a year apart.')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('First day'), { target: { value: '2026-11-01' } });
    fireEvent.change(screen.getByLabelText('Last day'), { target: { value: '2026-11-30' } });
    await waitFor(() => expect(api.to(`GET ${PATH}`).at(-1)?.query.toString()).toBe('from=2026-11-01&to=2026-11-30'));
    expect(screen.queryByText('Choose a first and a last day, at most a year apart.')).not.toBeInTheDocument();
  });

  it('knows the days of each period', () => {
    const days = (choice: string, from = '', to = '') => periodQuery(choice, from, to, '2026-03-15');
    expect(days('90')).toBe('days=90');
    expect(days('month')).toBe('from=2026-03-01&to=2026-03-15');
    expect(days('last-month')).toBe('from=2026-02-01&to=2026-02-28');
    expect(days('year')).toBe('from=2025-03-16&to=2026-03-15');
    expect(days('dates', '2026-03-10', '2026-03-01')).toBeNull();
    expect(days('dates', '2024-01-01', '2026-03-01')).toBeNull();
  });

  it('says how a figure stands against its target', () => {
    expect(targetText(0.95, 0.9, 'least')).toBe('Target 90%: reached');
    expect(targetText(null, 0.9, 'least')).toBeUndefined();
  });

  it('adds long periods up by month', () => {
    const day = (key: string) => ({ day: key, error: 1, warn: 2, info: 3, debug: 4 });
    const long = [...Array.from({ length: 31 }, (_, i) => day(`2026-01-${String(i + 1).padStart(2, '0')}`)), ...Array.from({ length: 62 }, () => day('2026-02-01'))];
    const months = barsOf(long);
    expect(months).toHaveLength(2);
    expect(months[0]).toMatchObject({ error: 31, warn: 62, info: 93, debug: 124 });
  });

  it('draws the months of a year', async () => {
    const perDay = Array.from({ length: 100 }, () => figures.telemetry.perDay[0]!);
    mockApi({ [`GET ${PATH}`]: { ...figures, telemetry: { ...figures.telemetry, perDay } } });
    renderPage(<Monitoring title="Monitoring" />, { definition });
    expect(await screen.findByRole('list', { name: 'Logs per month' })).toBeInTheDocument();
  });

  it('says when there is nothing, and when the figures fail', async () => {
    const empty = {
      ...figures,
      telemetry: { ...figures.telemetry, total: 0, byLevel: {}, productionErrors: 0, perDay: [], topErrors: [], errors: { current: 0, previous: 0, ratio: null } },
      messages: [], blocked: { enforced: 0, monitored: 0, topRules: [] }, events: { total: 0, bySource: [] }, alerts: [],
    };
    const api = mockApi({ [`GET ${PATH}`]: empty });
    const view = renderPage(<Monitoring title="Monitoring" />, { definition });
    expect(await screen.findByText('No errors in this period.')).toBeInTheDocument();
    expect(screen.getByText('No messages in this period.')).toBeInTheDocument();
    expect(screen.getByText('No alert rules are on.')).toBeInTheDocument();
    view.unmount();
    api.set(`GET ${PATH}`, { status: 500, body: { error: 'The figures could not be read.' } });
    renderPage(<Monitoring title="Monitoring" />, { definition });
    expect(await screen.findByText('The figures could not be read.')).toBeInTheDocument();
  });

  it('falls back for unnamed errors, unknown channels, missing rates and each severity', async () => {
    const odd = {
      ...figures,
      telemetry: {
        ...figures.telemetry, byLevel: { error: 1 },
        topErrors: [{ ...figures.telemetry.topErrors[0]!, errorName: '', summary: 'Home / Nav' }],
      },
      messages: [{ channel: 'push', total: 1, sent: 1, delivered: 0, failed: 0, cost: 0, rate: null }],
      payments: { ...figures.payments, successRate: null },
      alerts: [
        { id: 'a2', name: 'Slow pages', raised: 0, watch: 'events', pattern: 'web.#', severity: 'warning', matched: 1 },
        { id: 'a3', name: 'Sign-ins', raised: 0, watch: 'events', pattern: 'auth.#', severity: 'info', matched: 0 },
      ],
    };
    mockApi({ [`GET ${PATH}`]: odd });
    renderPage(<Monitoring title="Monitoring" />, { definition });
    const errors = await screen.findByRole('table', { name: 'Errors seen most' });
    expect(errors).toHaveTextContent('Home / Nav');
    const channels = screen.getByRole('table', { name: 'Messages per channel' });
    expect(channels).toHaveTextContent('push');
    expect(channels).toHaveTextContent('—');
    expect(screen.getByText('Warnings').parentElement).toHaveTextContent('0');
    const alerts = screen.getByRole('table', { name: 'Alert rules' });
    expect(alerts).toHaveTextContent('warning');
    expect(alerts).toHaveTextContent('info');
  });

  it('words the change in errors', () => {
    expect(changeText(0, 0)).toBe('None this period or the one before');
    expect(changeText(3, 0)).toBe('None in the period before');
    expect(changeText(2, 2)).toBe('The same as the period before');
    expect(changeText(1, 4)).toBe('Down 75% on the period before');
  });
});

describe('Message and payment logs', () => {
  it('lists messages by channel and filters them by status', async () => {
    const sent = record({ summary: 'OTP to +91 98…10', channel: 'otp', status: 'failed', recipient: '+91 98…10', provider: 'sms-gateway' }, { id: 'm1' });
    const api = mockApi({ [SEARCH('message-logs')]: found([sent]) });
    renderPage(<MessageLogs title="Message logs" />, { definition });
    expect(await screen.findByText('OTP to +91 98…10')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'WhatsApp' }));
    await waitFor(() => expect(asked(api.to(SEARCH('message-logs')).at(-1)).filters).toEqual([{ field: 'channel', op: 'eq', value: 'whatsapp' }]));
    await userEvent.click(screen.getByRole('button', { name: 'Filter by status' }));
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Bounced' }));
    await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
    await waitFor(() => expect(asked(api.to(SEARCH('message-logs')).at(-1)).filters).toContainEqual({ field: 'status', op: 'in', values: ['bounced'] }));
  });

  it('lists payments by status and adds them up', async () => {
    const paid = record({ summary: 'INV-7', status: 'captured', amount: 1500, reference: 'pay_1' }, { id: 'p1' });
    const api = mockApi({ [SEARCH('payment-logs')]: found([paid], { totals: [{ status: 'captured', count: 1, amount: 1500, fee: 30, refunded: 0 }, { status: 'refunded', count: 2, amount: 800, fee: 0, refunded: 800 }] }) });
    renderPage(<PaymentLogs title="Payment logs" />, { definition });
    expect(await screen.findByText('INV-7')).toBeInTheDocument();
    const totals = screen.getByRole('group', { name: 'Totals of the payments found' });
    expect(totals).toHaveTextContent('1 payment');
    expect(totals).toHaveTextContent('2 payments');
    expect(totals).toHaveTextContent('Gateway fees');
    expect(totals).toHaveTextContent('Given back');
    expect(screen.queryByRole('checkbox', { name: 'Select INV-7' })).not.toBeInTheDocument();
    const sheet = { document: { open: vi.fn(), write: vi.fn(), close: vi.fn() }, focus: vi.fn(), print: vi.fn() };
    const frame = vi.spyOn(HTMLIFrameElement.prototype, 'contentWindow', 'get').mockReturnValue(sheet as unknown as Window);
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'PDF: this page (1)' }));
    await waitFor(() => expect(sheet.print).toHaveBeenCalledTimes(1));
    const page = String(sheet.document.write.mock.calls[0]![0]);
    expect(page).toMatch(/<p>Captured: \S*1,500\S* \(1 payment\)<\/p>/);
    expect(page).toContain('<p>Gateway fees: ');
    expect(page).toContain('<p>Given back: ');
    frame.mockRestore();
    api.set(SEARCH('payment-logs'), found([paid], { totals: [{ status: 'created', count: 1, amount: 10, fee: 0, refunded: 0 }] }));
    await userEvent.click(screen.getByRole('tab', { name: 'Refunded' }));
    await waitFor(() => expect(asked(api.to(SEARCH('payment-logs')).at(-1)).filters).toEqual([{ field: 'status', op: 'eq', value: 'refunded' }]));
    await waitFor(() => expect(totals).not.toHaveTextContent('Gateway fees'));
  });

  it('colours each value', () => {
    expect(tone('level', 'error')).toBe('bad');
    expect(tone('environment', 'staging')).toBe('warn');
    expect(tone('status', 'delivered')).toBe('good');
    expect(tone('mode', 'enforce')).toBe('bad');
    expect(tone('mode', 'monitor')).toBe('warn');
    expect(tone('status', 'unknown')).toBeUndefined();
    expect(tone('platform', 'web')).toBeUndefined();
  });

  it('reads text values and the open log from the address', () => {
    expect(str('a')).toBe('a');
    expect(str(3)).toBe('');
    expect(openLogId('?log=L-1')).toBe('L-1');
    expect(openLogId('')).toBeNull();
  });

  it('asks for whole days where the viewer is', () => {
    const at = (day: string, time: string) => new Date(`${day}T${time}`).toISOString();
    const body = searchBody({
      search: 'pay',
      filters: [
        { field: 'occurredAt', op: 'between', values: ['2026-12-01', '2026-12-02'] }, { field: 'sentAt', op: 'gte', value: '2026-12-01' },
        { field: 'sentAt', op: 'lte', value: '2026-12-02' }, { field: 'app', op: 'eq', value: 'shop' },
      ],
    });
    expect(body.q).toBe('pay');
    expect(body.filters.map((f) => f.values ?? f.value)).toEqual([
      [at('2026-12-01', '00:00:00'), at('2026-12-02', '23:59:59')], at('2026-12-01', '00:00:00'), at('2026-12-02', '23:59:59'), 'shop',
    ]);
  });

  it('gives each custom section its page', () => {
    const sections = definition.sections.filter((s) => s.kind === 'custom').map((s) => s.id);
    expect(Object.keys(custom).sort()).toEqual(sections.sort());
  });
});
