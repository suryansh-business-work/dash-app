import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { formatValue } from '../format.ts';
import { mockApi, renderPage, sampleSessionValue as session } from '../testing.tsx';
import type { EventRow } from '../types.ts';
import { ActivitySection } from './ActivitySection.tsx';
import { EventsSection } from './EventsSection.tsx';
import { MembersSection } from './MembersSection.tsx';
import { OverviewSection } from './OverviewSection.tsx';
import { SectionHeader } from './SectionHeader.tsx';

// No data: the chart shows its empty state, so jsdom never has to draw (and redraw) a canvas.
const chart = { id: 'per-day', title: 'Events per day', description: 'Every portal', type: 'bar', axis: 'category', labels: [], series: [], format: 'number' };

describe('SectionHeader', () => {
  it('shows the title alone when there is no description', () => {
    renderPage(<SectionHeader title="Plain" />);
    expect(screen.getByRole('heading', { name: 'Plain' })).toBeInTheDocument();
  });
});

describe('ActivitySection', () => {
  it('lists portals by event count with their share, and changes the range', async () => {
    const api = mockApi({
      'GET /api/o/acme/activity': ({ query }: { query: URLSearchParams }) => ({
        charts: [chart],
        totals: query.get('days') === '7'
          ? []
          : [{ source: 'hr', name: 'HR', count: 1 }, { source: 'crm', name: '', count: 3 }],
      }),
    });
    renderPage(<ActivitySection title="Analytics" />);
    expect(screen.getByText('Activity across every portal of Acme Corp.')).toBeInTheDocument();
    const table = await screen.findByRole('table', { name: 'Events per portal' });
    const rows = within(table).getAllByRole('row').slice(1);
    expect(rows[0]).toHaveTextContent('crm');
    expect(rows[0]).toHaveTextContent(formatValue(0.75, 'percent'));
    expect(rows[1]).toHaveTextContent('HR');
    expect(rows[1]).toHaveTextContent(formatValue(0.25, 'percent'));
    expect(screen.getByText('Events per day')).toBeInTheDocument();
    expect(api.calls[0]!.query.get('days')).toBe('30');

    await userEvent.click(screen.getByRole('button', { name: '30 days' }));
    expect(api.calls).toHaveLength(1);
    await userEvent.click(screen.getByRole('button', { name: '7 days' }));
    expect(await screen.findByText('No activity in the last 7 days.')).toBeInTheDocument();
  });

  it('shows no share when every count is zero', async () => {
    mockApi({ 'GET /api/o/acme/activity': { charts: [], totals: [{ source: 'crm', name: 'CRM', count: 0 }] } });
    renderPage(<ActivitySection title="Analytics" />);
    const table = await screen.findByRole('table', { name: 'Events per portal' });
    expect(within(table).getAllByRole('row')[1]).toHaveTextContent('—');
  });

  it('shows the error and retries', async () => {
    const api = mockApi({ 'GET /api/o/acme/activity': { status: 500, body: { error: 'Analytics are down' } } });
    renderPage(<ActivitySection title="Analytics" />);
    expect(await screen.findByText('Analytics are down')).toBeInTheDocument();
    api.set('GET /api/o/acme/activity', { charts: [], totals: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await screen.findByText('No activity in the last 30 days.')).toBeInTheDocument();
  });
});

describe('MembersSection', () => {
  it('lists members with their portals, for a platform admin with a link to the super-admin', async () => {
    mockApi({
      'GET /api/o/acme/members': {
        items: [
          { email: 'owner@acme.com', role: 'owner', portals: [] },
          { email: 'sam@acme.com', role: 'member', portals: ['hr', 'legacy'] },
          { email: 'new@acme.com', role: 'member', portals: [] },
        ],
      },
    });
    renderPage(<MembersSection title="Members" />, { session: { ...session, user: { ...session.user, admin: true } } });
    expect(screen.getByRole('link', { name: 'Open the Super-admin' })).toHaveAttribute('href', 'https://app.dashapp.cloud/');
    const table = await screen.findByRole('table', { name: 'Members' });
    const rows = within(table).getAllByRole('row').slice(1);
    expect(rows[0]).toHaveTextContent('Owner');
    expect(rows[0]).toHaveTextContent('Every portal');
    expect(within(rows[1]!).getByText('HR')).toBeInTheDocument();
    expect(within(rows[1]!).getByText('legacy')).toBeInTheDocument();
    expect(rows[2]).toHaveTextContent('None');
  });

  it('names the super-admin generically, hides the link from others and says when there are no members', async () => {
    mockApi({ 'GET /api/o/acme/members': { items: [] } });
    renderPage(<MembersSection title="Members" />, { session: { ...session, superadmin: { name: '', url: 'https://app.dashapp.cloud/' } } });
    expect(screen.getByText(/managed in the super-admin/)).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /Open the/ })).not.toBeInTheDocument();
    expect(await screen.findByText('No members yet.')).toBeInTheDocument();
  });

  it('links to an unnamed super-admin for platform admins', () => {
    mockApi({ 'GET /api/o/acme/members': { items: [] } });
    renderPage(<MembersSection title="Members" />, { session: { ...session, user: { ...session.user, admin: true }, superadmin: { name: '', url: '/admin' } } });
    expect(screen.getByRole('link', { name: 'Open the super-admin' })).toHaveAttribute('href', '/admin');
  });

  it('shows the error and retries', async () => {
    const api = mockApi({ 'GET /api/o/acme/members': { status: 403, body: { error: 'Not allowed' } } });
    renderPage(<MembersSection title="Members" />);
    expect(await screen.findByText('Not allowed')).toBeInTheDocument();
    api.set('GET /api/o/acme/members', { items: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await screen.findByText('No members yet.')).toBeInTheDocument();
  });
});

describe('OverviewSection', () => {
  it('shows KPI tiles and charts, and refreshes', async () => {
    const SUMMARY = 'GET /api/o/acme/summary';
    const api = mockApi({
      [SUMMARY]: { kpis: [{ id: 'open', label: 'Open deals', value: 4, format: 'number', hint: 'Not won yet' }], charts: [chart] },
    });
    renderPage(<OverviewSection />);
    expect(await screen.findByText('Open deals')).toBeInTheDocument();
    expect(screen.getByText('Events per day')).toBeInTheDocument();
    expect(api.to(SUMMARY)[0]!.query.get('today')).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    await userEvent.click(screen.getByRole('button', { name: 'Refresh overview' }));
    await waitFor(() => expect(api.to(SUMMARY)).toHaveLength(2));
  });

  it('leaves out the tiles when there are no KPIs, and shows errors with retry', async () => {
    const api = mockApi({ 'GET /api/o/acme/summary': { status: 500, body: { error: 'Summary failed' } } });
    renderPage(<OverviewSection />);
    expect(await screen.findByText('Summary failed')).toBeInTheDocument();
    api.set('GET /api/o/acme/summary', { kpis: [], charts: [chart] });
    await userEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await screen.findByText('Events per day')).toBeInTheDocument();
    expect(screen.queryByText('Open deals')).not.toBeInTheDocument();
  });
});

describe('EventsSection', () => {
  afterEach(() => vi.useRealTimers());

  const event = (extra: Partial<EventRow> = {}): EventRow => ({
    id: 'e1', type: 'crm.deals.updated', source: 'crm', actor: 'asha@acme.com', occurredAt: '2026-12-01T10:00:00Z', title: 'Deal updated', data: { id: 'r1' }, ...extra,
  });

  it('lists events, opens their details and names unknown sources by id', async () => {
    mockApi({
      'GET /api/o/acme/events': {
        items: [event(), event({ id: 'e2', title: '', type: 'billing.paid', source: 'billing', data: { amount: 5 } }), event({ id: 'e3', source: 'superadmin' })],
        total: 3, page: 1, pageSize: 25,
      },
    });
    renderPage(<EventsSection title="Logs" />);
    const table = await screen.findByRole('table', { name: 'Events' });
    expect(within(table).getAllByText('Deal updated')).toHaveLength(2);
    expect(within(table).getAllByText('billing.paid')).toHaveLength(2);
    expect(within(table).getByText('billing')).toBeInTheDocument();
    expect(within(table).getAllByText('CRM')).toHaveLength(1);
    expect(within(table).getByText('Super-admin')).toBeInTheDocument();

    const toggle = within(table).getAllByRole('button', { name: 'Show details' })[1]!;
    await userEvent.click(toggle);
    expect(within(table).getByRole('button', { name: 'Hide details' })).toHaveAttribute('aria-expanded', 'true');
    expect(within(table).getByText(/"amount": 5/)).toBeInTheDocument();
    await userEvent.click(within(table).getByRole('button', { name: 'Hide details' }));
    await waitFor(() => expect(within(table).queryByText(/"amount": 5/)).not.toBeInTheDocument());
  });

  it('filters by search, type and source, and pages', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const api = mockApi({
      'GET /api/o/acme/events': ({ query }: { query: URLSearchParams }) => ({
        items: query.get('q') === 'none' ? [] : [event()],
        total: 60, page: Number(query.get('page')), pageSize: Number(query.get('pageSize')),
      }),
    });
    renderPage(<EventsSection title="Logs" />, { session: { ...session, superadmin: { name: '', url: '/' } } });
    await screen.findByRole('table', { name: 'Events' });
    const last = () => api.calls[api.calls.length - 1]!.query;

    fireEvent.click(screen.getByRole('button', { name: 'Go to next page' }));
    await waitFor(() => expect(last().get('page')).toBe('2'));

    fireEvent.mouseDown(screen.getByRole('combobox', { name: 'Rows per page:' }));
    fireEvent.click(await screen.findByRole('option', { name: '50' }));
    await waitFor(() => expect(last().get('pageSize')).toBe('50'));
    expect(last().get('page')).toBe('1');

    fireEvent.mouseDown(screen.getByRole('combobox', { name: 'Source' }));
    const listbox = await screen.findByRole('listbox');
    expect(within(listbox).getByRole('option', { name: 'Super-admin' })).toBeInTheDocument();
    fireEvent.click(within(listbox).getByRole('option', { name: 'HR' }));
    await waitFor(() => expect(last().get('source')).toBe('hr'));

    fireEvent.change(screen.getByRole('textbox', { name: 'Type' }), { target: { value: ' crm.deals ' } });
    await act(async () => { vi.advanceTimersByTime(350); });
    await waitFor(() => expect(last().get('type')).toBe('crm.deals'));

    fireEvent.change(screen.getByRole('textbox', { name: 'Search events' }), { target: { value: 'none' } });
    await act(async () => { vi.advanceTimersByTime(350); });
    expect(await screen.findByText('No events match.')).toBeInTheDocument();
    expect(last().get('q')).toBe('none');
  });

  it('shows the error and retries', async () => {
    const api = mockApi({ 'GET /api/o/acme/events': { status: 500, body: { error: 'Logs are down' } } });
    renderPage(<EventsSection title="Logs" />);
    expect(await screen.findByText('Logs are down')).toBeInTheDocument();
    api.set('GET /api/o/acme/events', { items: [], total: 0, page: 1, pageSize: 25 });
    await userEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await screen.findByText('No events match.')).toBeInTheDocument();
  });
});
