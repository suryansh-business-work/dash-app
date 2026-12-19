import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ADMIN, definition, member, owner } from './fixtures.ts';
import { dayOf, LiveBoard } from './LiveBoard.tsx';

vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null, Doughnut: () => null }));

const LIVE = 'GET /api/o/acme/boards/live';
const STATS = `GET ${ADMIN}/member-stats`;
const LOOK = `GET ${ADMIN}/live-figures`;
const board = { id: 'live', name: 'Live board', every: 15, at: '2026-12-19T10:00:00Z', kpis: [{ id: 'now', label: 'On now', value: 7, format: 'number', hint: 'Used a portal' }], charts: [] };
const chart = (id: string, title: string) => ({ id, title, description: 'People', type: 'line', axis: 'category', labels: ['10:00'], series: [{ key: 'people', label: 'People', data: [2] }], format: 'number' });
const figures = (label: string, value: number, charts: unknown[]) => ({ kpis: [{ id: 'one', label, value, format: 'number', hint: 'Different people' }], charts });
const stats = { cities: [{ label: 'Pune', count: 2 }, { label: 'Delhi', count: 1 }] };

afterEach(() => vi.useRealTimers());

describe('Live board', () => {
  it('shows how many people are on now, with a TV view and links', async () => {
    mockApi({ [LIVE]: board, [STATS]: stats });
    renderPage(<LiveBoard title="Live board" />, { definition, session: owner });
    expect(await screen.findByText('On now')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'TV view' })).toHaveAttribute('href', '/tv/acme/live');
    expect(screen.getByRole('button', { name: 'Share' })).toBeInTheDocument();
  });

  it('shows one city, keeps it fresh, and goes back to everyone', async () => {
    const api = mockApi({ [LIVE]: board, [STATS]: stats, [LOOK]: figures('On now', 2, [chart('hours', 'Last 24 hours')]) });
    renderPage(<LiveBoard title="Live board" />, { definition, session: owner });
    await waitFor(() => expect(api.to(STATS)).toHaveLength(1));
    await userEvent.click(screen.getByRole('combobox', { name: 'City' }));
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await userEvent.setup({ advanceTimers: vi.advanceTimersByTime }).click(await screen.findByRole('option', { name: 'Pune' }));
    expect(await screen.findByText('Only people whose profile says Pune.')).toBeInTheDocument();
    expect(screen.getByText('Last 24 hours')).toBeInTheDocument();
    expect(screen.queryByText(/Hours and portals are kept/)).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'TV view' })).not.toBeInTheDocument();
    expect(api.to(LOOK)[0]?.query.get('city')).toBe('Pune');
    expect(api.to(LOOK)[0]?.query.get('tz')).toBeTruthy();
    await act(() => vi.advanceTimersByTimeAsync(15_500));
    expect(api.to(LOOK)).toHaveLength(2);
    vi.useRealTimers();
    await userEvent.click(screen.getByRole('button', { name: 'Show everyone, now' }));
    expect(await screen.findByRole('link', { name: 'TV view' })).toBeInTheDocument();
  });

  it('shows an earlier day, and says what is not kept of it', async () => {
    const api = mockApi({ [LIVE]: board, [STATS]: stats, [LOOK]: { status: 422, body: { error: 'Choose a day from 2025-11-15 to today.' } } });
    renderPage(<LiveBoard title="Live board" />, { definition, session: owner });
    const old = dayOf(new Date(Date.now() - 9 * 86_400_000));
    fireEvent.change(screen.getByLabelText('Day'), { target: { value: old } });
    expect(await screen.findByText(/Choose a day from/)).toBeInTheDocument();
    api.set(LOOK, figures('Here that day', 4, [chart('days', '14 days up to it')]));
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Here that day')).toBeInTheDocument();
    expect(screen.getByText(/Hours and portals are kept for today and yesterday/)).toBeInTheDocument();
    expect(screen.queryByText(/Only people whose profile/)).not.toBeInTheDocument();
    expect(api.to(LOOK)[1]?.query.get('date')).toBe(old);
  });

  it('is for owners and admins', () => {
    const api = mockApi({});
    renderPage(<LiveBoard title="Live board" />, { definition, session: member });
    expect(screen.getByText(/Only organization owners and admins/)).toBeInTheDocument();
    expect(api.calls).toHaveLength(0);
  });
});
