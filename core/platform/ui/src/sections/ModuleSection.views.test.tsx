import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { mockApi, record, renderPage, type ApiCall } from '../testing.tsx';
import { definition } from '../test/fixtures.ts';
import type { Module } from '../types.ts';
import { ModuleSection } from './ModuleSection.tsx';

const deals = definition.modules[0]!;
const acme = record({ name: 'Acme', stage: 'new' });
const page = (items = [acme], total = items.length) => ({ items, total, page: 1, pageSize: 25 });
const board = { columns: [{ value: 'new', label: 'New', total: 1, items: [acme] }, { value: 'won', label: 'Won', total: 0, items: [] }] };
const lastList = (api: { to: (key: string) => ApiCall[] }) => api.to('GET /api/o/acme/m/deals').at(-1)!.query;

describe('ModuleSection', () => {
  afterEach(() => vi.useRealTimers());

  it('searches, filters, sorts and pages the table', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const api = mockApi({ 'GET /api/o/acme/m/deals': ({ query }: ApiCall) => ({ ...page(), total: 60, page: Number(query.get('page')) }) });
    renderPage(<ModuleSection module={deals} title="Deals" />);
    const table = await screen.findByRole('table', { name: 'Deals' });

    fireEvent.click(screen.getByRole('button', { name: 'Go to next page' }));
    await waitFor(() => expect(lastList(api).get('page')).toBe('2'));

    fireEvent.click(within(table).getByRole('button', { name: 'Name' }));
    await waitFor(() => expect(lastList(api).get('sort')).toBe('name'));
    expect(lastList(api).get('dir')).toBe('asc');
    expect(lastList(api).get('page')).toBe('1');

    fireEvent.mouseDown(screen.getByRole('combobox', { name: 'Stage' }));
    fireEvent.click(within(await screen.findByRole('listbox')).getByRole('option', { name: 'Won' }));
    await waitFor(() => expect(lastList(api).get('f.stage')).toBe('won'));

    fireEvent.change(screen.getByRole('textbox', { name: 'Search Deals' }), { target: { value: 'acme' } });
    await act(async () => { vi.advanceTimersByTime(350); });
    await waitFor(() => expect(lastList(api).get('q')).toBe('acme'));
  });

  it('shows deleted records and restores one', async () => {
    const api = mockApi({
      'GET /api/o/acme/m/deals': ({ query }: ApiCall) => page(query.get('deleted') ? [{ ...acme, deletedAt: '2026-12-03T10:00:00Z' }] : []),
      'POST /api/o/acme/m/deals/r1/restore': acme,
    });
    renderPage(<ModuleSection module={deals} title="Deals" />);
    expect(await screen.findByText(/No deals yet/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Show deleted' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Restore deal' }));
    expect(await screen.findByText('Restored “Acme”.')).toBeInTheDocument();
    expect(api.to('POST /api/o/acme/m/deals/r1/restore')).toHaveLength(1);
  });

  it('moves a card on the board', async () => {
    const api = mockApi({
      'GET /api/o/acme/m/deals': page(),
      'GET /api/o/acme/m/deals/board': board,
      'PUT /api/o/acme/m/deals/r1': { ...acme, values: { name: 'Acme', stage: 'won' } },
    });
    renderPage(<ModuleSection module={deals} title="Deals" />);
    await screen.findByRole('table', { name: 'Deals' });
    await userEvent.click(screen.getByRole('button', { name: 'Board view' }));
    expect(await screen.findByRole('region', { name: 'New: 1' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Move Acme' }));
    await userEvent.click(await screen.findByRole('menuitem', { name: 'Won' }));
    await waitFor(() => expect(api.to('PUT /api/o/acme/m/deals/r1')).toHaveLength(1));
    expect(api.to('PUT /api/o/acme/m/deals/r1')[0]!.body).toEqual({ version: 1, values: { name: 'Acme', stage: 'won' } });
    await waitFor(() => expect(api.to('GET /api/o/acme/m/deals/board')).toHaveLength(2));
  });

  it('shows the board of an extension-written module without moving cards', async () => {
    mockApi({ 'GET /api/o/acme/m/deals': page(), 'GET /api/o/acme/m/deals/board': board });
    const locked: Module = { ...deals, writes: 'extension' };
    renderPage(<ModuleSection module={locked} title="Deals" />);
    await screen.findByRole('table', { name: 'Deals' });
    await userEvent.click(screen.getByRole('button', { name: 'Board view' }));
    expect(await screen.findByRole('region', { name: 'New: 1' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Move Acme' })).not.toBeInTheDocument();
  });

  it('warns about a conflicting delete and reloads', async () => {
    const api = mockApi({
      'GET /api/o/acme/m/deals': page(),
      'DELETE /api/o/acme/m/deals/r1': { status: 409, body: { error: 'Version mismatch', current: acme } },
    });
    renderPage(<ModuleSection module={deals} title="Deals" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Delete deal' }));
    expect(await screen.findByText('Someone else changed this record. Reload to see the latest version.')).toBeInTheDocument();
    const before = api.to('GET /api/o/acme/m/deals').length;
    await userEvent.click(screen.getByRole('button', { name: 'Reload' }));
    expect(screen.queryByText(/Someone else changed/)).not.toBeInTheDocument();
    await waitFor(() => expect(api.to('GET /api/o/acme/m/deals').length).toBeGreaterThan(before));
  });

  it('shows a failed delete as an error that can be closed', async () => {
    mockApi({
      'GET /api/o/acme/m/deals': page(),
      'DELETE /api/o/acme/m/deals/r1': { status: 500, body: { error: 'Database is down' } },
    });
    renderPage(<ModuleSection module={deals} title="Deals" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Delete deal' }));
    expect(await screen.findByText('Database is down')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('Database is down')).not.toBeInTheDocument();
  });

  it('undoes a delete', async () => {
    const api = mockApi({
      'GET /api/o/acme/m/deals': page(),
      'DELETE /api/o/acme/m/deals/r1': { status: 204 },
      'POST /api/o/acme/m/deals/r1/restore': acme,
    });
    renderPage(<ModuleSection module={deals} title="Deals" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Delete deal' }));
    expect(api.to('DELETE /api/o/acme/m/deals/r1')[0]!.query.get('version')).toBe('1');
    await userEvent.click(await screen.findByRole('button', { name: 'Undo' }));
    expect(await screen.findByText('Restored “Acme”.')).toBeInTheDocument();
    expect(api.to('POST /api/o/acme/m/deals/r1/restore')).toHaveLength(1);
  });

  it('shows a failed load and retries', async () => {
    const api = mockApi({ 'GET /api/o/acme/m/deals': { status: 500, body: { error: 'List failed' } } });
    renderPage(<ModuleSection module={deals} title="Deals" />);
    expect(await screen.findByText('List failed')).toBeInTheDocument();
    api.set('GET /api/o/acme/m/deals', page());
    await userEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await screen.findByRole('table', { name: 'Deals' })).toBeInTheDocument();
  });

  it('opens a record, closes it, and keeps the undo notice through a click elsewhere until Escape', async () => {
    mockApi({ 'GET /api/o/acme/m/deals': page(), 'DELETE /api/o/acme/m/deals/r1': { status: 204 } });
    renderPage(<ModuleSection module={deals} title="Deals" />, { mode: 'dark' });
    await userEvent.click(await screen.findByText('Acme'));
    expect(await screen.findByRole('dialog')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await userEvent.click(await screen.findByRole('button', { name: 'Delete deal' }));
    expect(await screen.findByText('Deleted “Acme”.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Undo' })).toBeInTheDocument();
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 10)); });
    await userEvent.click(document.body);
    expect(screen.getByText('Deleted “Acme”.')).toBeInTheDocument();
    fireEvent.keyDown(document, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByText('Deleted “Acme”.')).not.toBeInTheDocument());
  });

  it('gives every notice its whole time, also right after another one', async () => {
    const api = mockApi({ 'GET /api/o/acme/m/deals': page(), 'POST /api/o/acme/m/deals/r1/restore': { status: 204 } });
    renderPage(<ModuleSection module={deals} title="Deals" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Show deleted' }));
    const again = async (times: number) => {
      fireEvent.click(await screen.findByRole('button', { name: 'Restore deal' }));
      await waitFor(() => expect(api.to('POST /api/o/acme/m/deals/r1/restore')).toHaveLength(times));
      await act(() => vi.advanceTimersByTimeAsync(100));
      expect(screen.getByText('Restored “Acme”.')).toBeInTheDocument();
    };
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      await again(1);
      await act(() => vi.advanceTimersByTimeAsync(3000));
      await again(2);
      await act(() => vi.advanceTimersByTimeAsync(2500));
      expect(screen.getByText('Restored “Acme”.')).toBeInTheDocument();
      await act(() => vi.advanceTimersByTimeAsync(3000));
      expect(screen.queryByText('Restored “Acme”.')).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });
});
