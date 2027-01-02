import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { CRM, definition, member } from '../../fixtures.ts';
import { activityWindow, anchorText, canStepForward, dayOf, stepAnchor, type ActivityPick, type MyActivity } from './myActivity.ts';
import { MyActivityCard } from './MyActivityCard.tsx';

// Chart.js cannot draw in jsdom.
vi.mock('react-chartjs-2', () => {
  const stub = (kind: string) => () => <canvas data-kind={kind} />;
  return { Bar: stub('bar'), Line: stub('line'), Doughnut: stub('doughnut'), PolarArea: stub('polar') };
});

const today = dayOf(new Date());
const KEY = `GET ${CRM}/my-activity`;
/** An answer for the days asked, as the server gives it. */
const answer = (over: Partial<MyActivity> = {}) => (call: { query: URLSearchParams }): MyActivity => ({
  from: call.query.get('from')!, to: call.query.get('to')!, bucket: 'DAY', generatedAt: '', calls: 3, peopleCalled: 2, statusChanges: 1,
  manualLogs: 4, manualLogsAdded: 2, manualLogsEdited: 1, manualLogsDeleted: 1,
  trend: [{ period: call.query.get('from')!, calls: 3, statusChanges: 1, manualLogs: 4 }], ...over,
});
const show = () => renderPage(<MyActivityCard />, { session: member, definition });
const choose = (name: string) => userEvent.click(screen.getByRole('button', { name }));

describe('the activity periods', () => {
  const day = '2026-12-18';
  const p = (over: Partial<ActivityPick>): ActivityPick => ({ period: 'today', anchor: day, from: '', to: '', ...over });

  it('asks for the right days and never past today', () => {
    expect(activityWindow(p({}), day)).toEqual({ from: day, to: day });
    expect(activityWindow(p({ period: 'date', anchor: '2026-12-01' }), day)).toEqual({ from: '2026-12-01', to: '2026-12-01' });
    expect(activityWindow(p({ period: 'month' }), day)).toEqual({ from: '2026-12-01', to: day });
    expect(activityWindow(p({ period: 'month', anchor: '2026-02-10' }), day)).toEqual({ from: '2026-02-01', to: '2026-02-28' });
    expect(activityWindow(p({ period: 'last3Months' }), day)).toEqual({ from: '2026-09-19', to: day });
    expect(activityWindow(p({ period: 'year' }), day)).toEqual({ from: '2026-01-01', to: day });
    expect(activityWindow(p({ period: 'year', anchor: '2025-06-01' }), day)).toEqual({ from: '2025-01-01', to: '2025-12-31' });
    expect(activityWindow(p({ period: 'custom', from: '2026-12-01', to: '2027-01-31' }), day)).toEqual({ from: '2026-12-01', to: day });
  });

  it('has nothing to ask for while a day is missing, out of order, in the future or too far apart', () => {
    for (const [from, to] of [['', ''], ['2026-12-01', ''], ['', '2026-12-01'], ['2026-12-10', '2026-12-01'], ['2024-01-01', '2026-12-01']] as const) {
      expect(activityWindow(p({ period: 'custom', from, to }), day)).toBeNull();
    }
    expect(activityWindow(p({ period: 'date', anchor: '2026-12-19' }), day)).toBeNull();
  });

  it('steps a day, month or year, forward only up to today', () => {
    expect(stepAnchor(p({ period: 'date', anchor: '2026-03-01' }), -1)).toBe('2026-02-28');
    expect(stepAnchor(p({ period: 'month', anchor: '2026-03-31' }), -1)).toBe('2026-02-01');
    expect(stepAnchor(p({ period: 'year' }), -1)).toBe('2025-01-01');
    expect(canStepForward(p({ period: 'month' }), day)).toBe(false);
    expect(canStepForward(p({ period: 'month', anchor: '2026-11-30' }), day)).toBe(true);
    expect(anchorText(p({ period: 'year' }))).toBe('2026');
    expect(anchorText(p({ period: 'month' }))).toMatch(/2026/);
  });
});

describe('Your recent activity', () => {
  it('shows today first, with the figures and who was called', async () => {
    const api = mockApi({ [KEY]: answer() });
    show();
    expect(await screen.findByText('to 2 different people')).toBeInTheDocument();
    expect(screen.getByText('2 added · 1 edited · 1 deleted')).toBeInTheDocument();
    const asked = api.to(KEY)[0]!.query;
    expect([asked.get('from'), asked.get('to'), asked.has('utcOffset')]).toEqual([today, today, true]);
    expect(screen.queryByText('Day by day')).not.toBeInTheDocument();
    await choose('Today'); // picking the same period again changes nothing
    expect(api.to(KEY)).toHaveLength(1);
  });

  it('steps back through days, and takes a typed day', async () => {
    const api = mockApi({ [KEY]: answer({ peopleCalled: 1 }) });
    show();
    expect(await screen.findByText('to 1 different person')).toBeInTheDocument();
    await choose('Date');
    expect(screen.getByRole('button', { name: 'Next day' })).toBeDisabled();
    await choose('Previous day');
    await waitFor(() => expect(api.to(KEY).at(-1)!.query.get('to')).not.toBe(today));
    await choose('Next day');
    expect(screen.getByLabelText('Day')).toHaveValue(today);
    fireEvent.change(screen.getByLabelText('Day'), { target: { value: '2026-01-05' } });
    await waitFor(() => expect(api.to(KEY).at(-1)!.query.get('from')).toBe('2026-01-05'));
    fireEvent.change(screen.getByLabelText('Day'), { target: { value: '' } });
    expect(screen.getByLabelText('Day')).toHaveValue('2026-01-05');
  });

  it('draws a chart per day for a month and per month for a year', async () => {
    // In January a month and a year so far are the same days, which are asked only once: so this runs in November.
    vi.useFakeTimers({ toFake: ['Date'], now: new Date(2026, 10, 18, 12) });
    const days = [{ period: '2026-11-01', calls: 1, statusChanges: 0, manualLogs: 2 }, { period: '2026-11-02', calls: 2, statusChanges: 1, manualLogs: 2 }];
    const api = mockApi({ [KEY]: answer({ trend: days }) });
    show();
    await screen.findByText('Calls made');
    await choose('Month');
    expect((await screen.findAllByText('Day by day')).length).toBeGreaterThan(0);
    api.set(KEY, answer({ bucket: 'MONTH', trend: days }));
    await choose('Year');
    expect((await screen.findAllByText('Month by month')).length).toBeGreaterThan(0);
    expect(screen.getByRole('status')).toHaveTextContent(String(new Date().getFullYear()));
    vi.useRealTimers();
  });

  it('asks for both custom days, and says when nothing happened', async () => {
    const api = mockApi({ [KEY]: answer({ calls: 0, statusChanges: 0, manualLogs: 0 }) });
    show();
    expect(await screen.findByText('No activity in this period yet.')).toBeInTheDocument();
    await choose('Custom');
    expect(screen.getByText(/^Pick a From and a To day/)).toBeInTheDocument();
    expect(screen.queryByText('Calls made')).not.toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Activity from'), { target: { value: '2026-01-01' } });
    fireEvent.change(screen.getByLabelText('Activity to'), { target: { value: '2026-01-31' } });
    expect(await screen.findByText('Calls made')).toBeInTheDocument();
    expect(api.to(KEY).at(-1)!.query.get('to')).toBe('2026-01-31');
  });

  it('shows a failed load and retries it', async () => {
    const api = mockApi({ [KEY]: { status: 500, body: { error: 'Server down' } } });
    show();
    const card = screen.getByRole('region', { name: 'Your recent activity' });
    expect(await within(card).findByText('Server down')).toBeInTheDocument();
    api.set(KEY, answer());
    await userEvent.click(within(card).getByRole('button', { name: /retry|try again/i }));
    expect(await within(card).findByText('Calls made')).toBeInTheDocument();
  });
});
