import { mockApi } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { API, show, toast } from './fixtures.ts';
import { ReplayPlayer, type ReplayRow, type ReplayStep, Replays, stateAt } from './Replays.tsx';

const T = 1_000_000;
const steps: ReplayStep[] = [
  { k: 'view', t: T, page: '/deals', w: 1000, h: 600 },
  { k: 'frame', t: T + 10, boxes: [[10, 20, 200, 40, 'button', 'New deal'], [10, 80, 300, 30, 'odd', '']] },
  { k: 'move', t: T + 50, x: 30, y: 40 },
  { k: 'click', t: T + 100, x: 40, y: 45, label: 'New deal' },
  { k: 'click', t: T + 150, x: 50, y: 50 },
  { k: 'input', t: T + 200, label: 'Name' },
  { k: 'input', t: T + 210 },
  { k: 'scroll', t: T + 250, y: 120 },
  { k: 'view', t: T + 300 },
];
const row = (over: Partial<ReplayRow> = {}): ReplayRow => ({
  id: 'acme|crm|s1', portal: 'crm', person: 'ab12cd34', started: '2026-12-02T10:00:00Z', ended: '2026-12-02T10:05:00Z', durationMs: 300_000, steps: 9, clicks: 2, pages: ['/deals'], ...over,
});
const LIST = `GET ${API}/replays`;
const ID = encodeURIComponent('acme|crm|s1');
const WATCH = `POST ${API}/replays/${ID}/watch`;
const DELETE = `DELETE ${API}/replays/${ID}`;

afterEach(() => vi.useRealTimers());

describe('stateAt', () => {
  it('starts empty', () => {
    expect(stateAt([], 0)).toEqual({ page: '', w: 1280, h: 800, boxes: [], scroll: 0, pointer: null, clicks: [] });
  });

  it('shows the page, boxes, pointer, fresh clicks and scrolling of a moment', () => {
    const s = stateAt(steps, 160);
    expect(s).toMatchObject({ page: '/deals', w: 1000, h: 600, scroll: 0, pointer: { x: 50, y: 50 } });
    expect(s.boxes).toHaveLength(2);
    expect(s.clicks.map((c) => c.t)).toEqual([T + 100, T + 150]);
    const later = stateAt(steps, 1000);
    expect(later).toMatchObject({ page: '', w: 1280, h: 800, scroll: 120, clicks: [] });
    expect(stateAt([{ k: 'click', t: 5 }], 0).pointer).toEqual({ x: 0, y: 0 });
  });
});

describe('ReplayPlayer', () => {
  it('says when nothing was seen yet', () => {
    show(<ReplayPlayer steps={[]} />);
    expect(screen.getByText('No page yet')).toBeInTheDocument();
  });

  it('plays, pauses, jumps and goes faster', async () => {
    vi.useFakeTimers();
    show(<ReplayPlayer steps={steps} />);
    expect(screen.getByLabelText('Page')).toHaveTextContent('/deals');
    fireEvent.click(screen.getByRole('button', { name: /Changed Name/ }));
    expect(screen.getByText('New deal', { selector: 'text' })).toBeInTheDocument();
    expect(screen.getByTestId('pointer')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Clicked the page/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Changed a field/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Opened$/ })).toBeInTheDocument();
    fireEvent.change(screen.getByRole('slider', { name: 'Time' }), { target: { value: 100 } });
    expect(screen.getAllByTestId('click')).toHaveLength(1);
    fireEvent.click(screen.getByRole('button', { name: 'Play' }));
    act(() => { vi.advanceTimersByTime(100); });
    fireEvent.click(screen.getByRole('button', { name: 'Pause' }));
    act(() => { vi.advanceTimersByTime(1000); });
    expect(screen.getByRole('button', { name: 'Play' })).toBeInTheDocument();
    fireEvent.mouseDown(screen.getByRole('combobox', { name: 'Speed' }));
    fireEvent.click(screen.getByRole('option', { name: '8×' }));
    fireEvent.click(screen.getByRole('button', { name: 'Play' }));
    act(() => { vi.advanceTimersByTime(300); });
    expect(screen.getByRole('button', { name: 'Play' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Play' }));
    expect(screen.getByRole('button', { name: 'Pause' })).toBeInTheDocument();
    expect(screen.getByLabelText('Page')).toHaveTextContent('/deals');
  });
});

describe('Replays', () => {
  it('says when no visit is kept', async () => {
    mockApi({ [LIST]: { total: 0, page: 1, pageSize: 50, items: [] } });
    show(<Replays title="Session replays" />);
    expect(await screen.findByText(/No visit is kept/)).toBeInTheDocument();
  });

  it('asks why, opens a visit, closes it and turns pages', async () => {
    const api = mockApi({ [LIST]: { total: 60, page: 1, pageSize: 50, items: [row()] }, [WATCH]: { replay: row(), steps } });
    show(<Replays title="Session replays" />);
    await userEvent.click(await screen.findByRole('button', { name: /^Watch the visit of/ }));
    const dialog = within(await screen.findByRole('dialog', { name: 'Watch this visit' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Watch' }));
    expect(await dialog.findByText(/Say in a few words/)).toBeInTheDocument();
    await userEvent.type(dialog.getByRole('textbox', { name: /Why do you watch it/ }), 'A bug report');
    await userEvent.click(dialog.getByRole('button', { name: 'Watch' }));
    expect(await screen.findByRole('img', { name: 'The screen' })).toBeInTheDocument();
    expect(api.to(WATCH)[0]?.body).toEqual({ reason: 'A bug report' });
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('img', { name: 'The screen' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Go to page 2' }));
    await waitFor(() => expect(api.to(LIST).at(-1)?.query.get('page')).toBe('2'));
    await userEvent.click(await screen.findByRole('button', { name: /^Watch the visit of/ }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('deletes a visit after asking, and says when that fails', async () => {
    const api = mockApi({ [LIST]: { total: 1, page: 1, pageSize: 50, items: [row()] }, [WATCH]: { replay: row(), steps }, [DELETE]: { status: 500, body: { error: 'Database down' } } });
    show(<Replays title="Session replays" />);
    await userEvent.click(await screen.findByRole('button', { name: /^Watch the visit of/ }));
    await userEvent.type(await screen.findByRole('textbox', { name: /Why do you watch it/ }), 'Support case');
    await userEvent.click(screen.getByRole('button', { name: 'Watch' }));
    await screen.findByRole('img', { name: 'The screen' });
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete this visit?' })).getByRole('button', { name: 'Cancel' }));
    expect(api.to(DELETE)).toHaveLength(0);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete this visit?' })).getByRole('button', { name: 'Delete' }));
    await toast('Database down');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    api.set(DELETE, { deleted: true });
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete this visit?' })).getByRole('button', { name: 'Delete' }));
    await toast('The visit is deleted.');
    expect(screen.queryByRole('img', { name: 'The screen' })).not.toBeInTheDocument();
  });
});
