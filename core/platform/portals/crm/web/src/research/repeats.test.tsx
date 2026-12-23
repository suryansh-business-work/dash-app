import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { CRM, definition, member } from '../fixtures.ts';
import { repeatChangeSchema } from '../schemas.ts';
import type { DiscoveryList, Repeat, RepeatList } from './api.ts';
import { ResearchPage } from './ResearchPage.tsx';
import { RepeatCard, RepeatDialog, RepeatsPanel } from './Repeats.tsx';

vi.setConfig({ testTimeout: 30_000 });

const R = `${CRM}/research`;
const noTypes = { ...definition, modules: definition.modules.filter((m) => m.id !== 'leads') };
const data = (over: Partial<DiscoveryList> = {}): DiscoveryList => ({ jobs: [], total: 0, configured: true, cities: ['Pune'], defaults: {}, ...over });
const repeat = (over: Partial<Repeat> = {}): Repeat => ({
  id: 'r1', label: 'Discover 5 business leads in Pune', request: { city: 'Pune', area: 'Baner', category: 'Cafe', keywords: 'brunch', sources: ['maps', 'tv'] },
  everyDays: 7, paused: false, nextRunAt: '2026-12-30T10:00:00Z', lastRunAt: '2026-12-23T10:00:00Z', lastJob: 'j9', lastError: '',
  createdBy: 'sam@acme.com', createdAt: '2026-12-01T10:00:00Z', ...over,
});
const list = (repeats: Repeat[], most = 20): RepeatList => ({ repeats, everyDays: [7, 14, 30, 90], most });

describe('Repeat dialog', () => {
  it('saves how often with the discovery, and explains a refusal', async () => {
    const api = mockApi({ [`POST ${R}/repeats`]: { status: 409, body: { error: 'An organization keeps at most 20 repeating researches. Delete one first.' } } });
    renderPage(<RepeatDialog org="acme" data={data()} onClose={vi.fn()} onSaved={vi.fn()} />, { session: member, definition });
    const dialog = screen.getByRole('dialog', { name: 'Repeat a discovery' });
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'How often' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Every 14 days' }));
    fireEvent.change(within(dialog).getByRole('combobox', { name: 'City' }), { target: { value: 'Pune' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('An organization keeps at most 20 repeating researches. Delete one first.')).toBeInTheDocument();
    const body = api.to(`POST ${R}/repeats`)[0]?.body as { everyDays: number; request: { city: string; targetCount: number } };
    expect(body.everyDays).toBe(14);
    expect(body.request).toMatchObject({ city: 'Pune', targetCount: 20 });
  });

  it('saves without lead types and hands the save back', async () => {
    mockApi({ [`POST ${R}/repeats`]: repeat() });
    const onSaved = vi.fn();
    renderPage(<RepeatDialog org="acme" data={data()} onClose={vi.fn()} onSaved={onSaved} />, { session: member, definition: noTypes });
    const dialog = screen.getByRole('dialog', { name: 'Repeat a discovery' });
    fireEvent.change(within(dialog).getByRole('combobox', { name: 'City' }), { target: { value: 'Pune' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
  });

  it('accepts only the four periods', () => {
    expect(repeatChangeSchema.isValidSync({ everyDays: 30 })).toBe(true);
    expect(() => repeatChangeSchema.validateSync({ everyDays: 3 })).toThrow('Repeat every 7, 14, 30 or 90 days');
  });
});

describe('Repeat card', () => {
  it('shows the next and last run, the request, a last error, and pauses', async () => {
    const onChanged = vi.fn().mockRejectedValue(new Error('Only the person who set this up, or an owner or admin, can change it.'));
    const onShow = vi.fn();
    renderPage(<RepeatCard repeat={repeat({ lastError: 'No search provider' })} onShow={onShow} onChanged={onChanged} onOften={vi.fn()} onDelete={vi.fn()} />, { session: member, definition });
    expect(screen.getByText('Every 7 days')).toBeInTheDocument();
    expect(screen.getByText(/^Next run .* · last run .* · set up by sam@acme.com$/)).toBeInTheDocument();
    for (const t of ['Baner, Pune', 'Cafe', 'Keywords: brunch', 'Maps search', 'tv']) expect(screen.getByText(t)).toBeInTheDocument();
    expect(screen.getByText('Last run did not start: No search provider')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Last candidates' }));
    expect(onShow).toHaveBeenCalledWith('j9');
    await userEvent.click(screen.getByRole('button', { name: 'Pause' }));
    expect(onChanged).toHaveBeenCalledWith(true);
    expect(await screen.findByText('Only the person who set this up, or an owner or admin, can change it.')).toBeInTheDocument();
  });

  it('shows a paused repeat that never ran, with no request', async () => {
    const onChanged = vi.fn().mockResolvedValue(undefined);
    renderPage(
      <RepeatCard repeat={repeat({ paused: true, nextRunAt: null, lastRunAt: null, lastJob: null, request: null })} onShow={vi.fn()} onChanged={onChanged} onOften={vi.fn()} onDelete={vi.fn()} />,
      { session: member, definition },
    );
    expect(screen.getAllByText('Paused').length).toBe(1);
    expect(screen.getByText('Paused · last run not yet · set up by sam@acme.com')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Last candidates' })).toBeNull();
    expect(screen.queryByLabelText('Request')).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Resume' }));
    expect(onChanged).toHaveBeenCalledWith(false);
  });

  it('shows a request with only a city', () => {
    renderPage(<RepeatCard repeat={repeat({ request: { city: 'Pune' } })} onShow={vi.fn()} onChanged={vi.fn()} onOften={vi.fn()} onDelete={vi.fn()} />, { session: member, definition });
    expect(within(screen.getByLabelText('Request')).getAllByText(/./).length).toBe(1);
  });
});

describe('Repeats panel', () => {
  it('shows load errors and an empty list', async () => {
    mockApi({ [`GET ${R}/repeats`]: { status: 500, body: { error: 'Server down' } }, [`GET ${R}/discoveries`]: { status: 500, body: { error: 'Search down' } } });
    renderPage(<RepeatsPanel org="acme" onShow={vi.fn()} />, { session: member, definition });
    expect(await screen.findByText('Search down')).toBeInTheDocument();
    mockApi({ [`GET ${R}/repeats`]: list([]), [`GET ${R}/discoveries`]: data() });
    renderPage(<RepeatsPanel org="acme" onShow={vi.fn()} />, { session: member, definition });
    expect(await screen.findByText('Nothing repeats yet.')).toBeInTheDocument();
  });

  it('pauses, changes how often, deletes after a yes, and adds one', async () => {
    const api = mockApi({
      [`GET ${R}/repeats`]: list([repeat()]),
      [`GET ${R}/discoveries`]: data(),
      [`PUT ${R}/repeats/r1`]: repeat({ everyDays: 30 }),
      [`DELETE ${R}/repeats/r1`]: { deleted: true },
      [`POST ${R}/repeats`]: repeat({ id: 'r2' }),
    });
    renderPage(<RepeatsPanel org="acme" onShow={vi.fn()} />, { session: member, definition });
    const card = await screen.findByLabelText('Discover 5 business leads in Pune');
    await userEvent.click(within(card).getByRole('button', { name: 'Pause' }));
    await waitFor(() => expect(api.to(`PUT ${R}/repeats/r1`)[0]?.body).toEqual({ paused: true }));

    await userEvent.click(within(card).getByRole('button', { name: 'How often' }));
    const often = await screen.findByRole('dialog', { name: 'How often: Discover 5 business leads in Pune' });
    await userEvent.click(within(often).getByRole('combobox', { name: 'How often' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Every 30 days' }));
    await userEvent.click(within(often).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${R}/repeats/r1`)[1]?.body).toEqual({ everyDays: 30 }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: /How often:/ })).toBeNull());

    await userEvent.click(await within(card).findByRole('button', { name: 'Delete' }));
    const no = await screen.findByRole('dialog', { name: 'Delete “Discover 5 business leads in Pune”?' });
    await userEvent.click(within(no).getByRole('button', { name: 'Cancel' }));
    expect(api.to(`DELETE ${R}/repeats/r1`)).toHaveLength(0);
    await userEvent.click(await within(card).findByRole('button', { name: 'Delete' }));
    const yes = await screen.findByRole('dialog', { name: 'Delete “Discover 5 business leads in Pune”?' });
    await userEvent.click(within(yes).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`DELETE ${R}/repeats/r1`)).toHaveLength(1));

    await userEvent.click(await screen.findByRole('button', { name: 'Repeat a discovery' }));
    const add = await screen.findByRole('dialog', { name: 'Repeat a discovery' });
    fireEvent.change(within(add).getByRole('combobox', { name: 'City' }), { target: { value: 'Pune' } });
    await userEvent.click(within(add).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Repeat a discovery' })).toBeNull());
  });

  it('closes its dialogs and explains a failed change of period', async () => {
    mockApi({
      [`GET ${R}/repeats`]: list([repeat()]),
      [`GET ${R}/discoveries`]: data(),
      [`PUT ${R}/repeats/r1`]: { status: 403, body: { error: 'Only the person who set this up, or an owner or admin, can change it.' } },
    });
    renderPage(<RepeatsPanel org="acme" onShow={vi.fn()} />, { session: member, definition });
    const card = await screen.findByLabelText('Discover 5 business leads in Pune');
    await userEvent.click(within(card).getByRole('button', { name: 'How often' }));
    const often = await screen.findByRole('dialog', { name: /How often:/ });
    await userEvent.click(within(often).getByRole('button', { name: 'Save' }));
    expect(await within(often).findByText('Only the person who set this up, or an owner or admin, can change it.')).toBeInTheDocument();
    await userEvent.click(within(often).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: /How often:/ })).toBeNull());
    await userEvent.click(screen.getByRole('button', { name: 'Repeat a discovery' }));
    const add = await screen.findByRole('dialog', { name: 'Repeat a discovery' });
    await userEvent.click(within(add).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Repeat a discovery' })).toBeNull());
  });

  it('says when the organization has as many as it may keep', async () => {
    mockApi({ [`GET ${R}/repeats`]: list([repeat()], 1), [`GET ${R}/discoveries`]: data() });
    renderPage(<RepeatsPanel org="acme" onShow={vi.fn()} />, { session: member, definition });
    expect(await screen.findByText('An organization keeps at most 1 repeating researches. Delete one to add another.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Repeat a discovery' })).toBeDisabled();
  });

  it('is a tab of Lead research whose last candidates open the queue', async () => {
    mockApi({
      [`GET ${R}/repeats`]: list([repeat()]),
      [`GET ${R}/discoveries`]: data(),
      [`GET ${R}/candidates`]: { rows: [], total: 0 },
    });
    renderPage(<ResearchPage title="Lead research" />, { session: member, definition, path: '/o/acme/research?selectedtab=repeats' });
    const card = await screen.findByLabelText('Discover 5 business leads in Pune');
    await userEvent.click(within(card).getByRole('button', { name: 'Last candidates' }));
    expect(await screen.findByRole('tab', { name: 'Review queue', selected: true })).toBeInTheDocument();
  });
});
