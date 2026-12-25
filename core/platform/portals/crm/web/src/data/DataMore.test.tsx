import type { PortalDefinition } from '@dashapp/platform-ui';
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { definition, member, pick } from '../fixtures.ts';
import { serviceTitlesFor, type CallPrompt, type ManagedOption, type OptionList, type ServiceRow } from './api.ts';
import { CallPrompts } from './CallPrompts.tsx';
import { OptionLists } from './OptionLists.tsx';
import { ServicesOffered } from './ServicesOffered.tsx';

vi.setConfig({ testTimeout: 30_000 });

const C = '/api/o/acme/crm';
const M = '/api/o/acme/m';
const L = `${C}/option-lists`;
/** A request that never reaches the server: the browser rejects with a bare value, not an Error. */
const offline = () => { throw 'offline'; };
/** The portal without the modules these pages read their options from. */
const bare: PortalDefinition = { ...definition, modules: definition.modules.filter((m) => !['call-scripts', 'leads'].includes(m.id)) };

beforeEach(() => localStorage.clear());
afterEach(() => vi.unstubAllGlobals());

const prompt = (over: Partial<CallPrompt> = {}): CallPrompt => ({
  id: 'p1', version: 3, name: 'Venue pitch', description: 'First call', language: 'hi-in', audience: 'business', script: 'Talk about the venue tour',
  active: true, createdBy: 'sam@acme.com', createdAt: '2026-10-01T10:00:00Z', updatedAt: '2026-10-02T10:00:00Z', ...over,
});
const service = (over: Partial<ServiceRow> = {}): ServiceRow => ({
  id: 's1', version: 1, title: 'Catering', slug: 'catering', group: 'Events', subGroup: 'Corporate', appliesTo: ['business'],
  active: true, sortOrder: 0, createdAt: '2026-10-01T10:00:00Z', updatedAt: '2026-10-01T10:00:00Z', ...over,
});
const list = (over: Partial<OptionList> = {}): OptionList => ({
  id: 'l1', version: 1, key: 'amenities', name: 'Amenities', itemName: 'amenity', description: '', count: 1, activeCount: 1,
  createdAt: '2026-10-01T10:00:00Z', updatedAt: '2026-10-01T10:00:00Z', ...over,
});
const option = (over: Partial<ManagedOption> = {}): ManagedOption => ({
  id: 'o1', version: 1, list: 'amenities', name: 'Parking', sortOrder: 0, active: true, createdAt: '', updatedAt: '', ...over,
});

/** Closes the toast saying `text`, so the next one can show. */
async function dismiss(text: string) {
  const toast = (await screen.findByText(text)).closest('[role="alert"]') as HTMLElement;
  await userEvent.click(within(toast).getByRole('button', { name: 'Close', hidden: true }));
  await waitFor(() => expect(screen.queryByText(text)).not.toBeInTheDocument());
}

/** Captures the file a table export offers for download, as text. */
function captureDownload(): () => Promise<string> {
  let blob: Blob | null = null;
  vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: (b: Blob) => { blob = b; return 'blob:export'; }, revokeObjectURL: () => undefined }));
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);
  return async () => { await waitFor(() => expect(blob).not.toBeNull()); return blob!.text(); };
}

describe('data API calls', () => {
  it('reads the service titles of a lead type, with or without a group', async () => {
    const api = mockApi({
      [`GET ${C}/services-offered/titles/business`]: { titles: ['Catering'] },
    });
    await expect(serviceTitlesFor('acme', 'business')).resolves.toEqual({ titles: ['Catering'] });
    await serviceTitlesFor('acme', 'business', 'Food & drink');
    expect(api.calls[0]!.query.toString()).toBe('');
    expect(api.calls[1]!.query.get('group')).toBe('Food & drink');
  });
});

describe('Call prompts, more', () => {
  it('shows the hidden For and Updated columns, falling back to the audience value', async () => {
    localStorage.setItem('dashapp.table.crm-call-prompts', JSON.stringify({ hidden: [] }));
    mockApi({ [`POST ${C}/call-prompts/table`]: { rows: [prompt(), prompt({ id: 'p2', name: 'Odd one', audience: 'robots' })], total: 2 } });
    renderPage(<CallPrompts title="Call prompts" />, { session: member, definition, path: '/o/acme/call-scripts' });
    const table = await screen.findByRole('table', { name: 'Static Content' });
    expect(await within(table).findByText('Odd one')).toBeInTheDocument();
    expect(within(table).getByRole('columnheader', { name: /^For/ })).toBeInTheDocument();
    expect(within(table).getByRole('columnheader', { name: /^Updated/ })).toBeInTheDocument();
    expect(within(table).getByText('robots')).toBeInTheDocument();
  });

  it('offers nothing to pick when the portal has no audience field', async () => {
    mockApi({ [`POST ${C}/call-prompts/table`]: { rows: [], total: 0 } });
    renderPage(<CallPrompts title="Call prompts" />, { session: member, definition: bare, path: '/o/acme/call-scripts' });
    await userEvent.click(await screen.findByRole('button', { name: 'Add Static Content' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'More options' }));
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'For' }));
    expect(screen.queryAllByRole('option')).toHaveLength(0);
  });

  it('keeps the prompt when the delete is cancelled, and shows a failed delete', async () => {
    const api = mockApi({
      [`POST ${C}/call-prompts/table`]: { rows: [prompt()], total: 1 },
      [`DELETE ${M}/call-scripts/p1`]: { status: 409, body: { error: 'Someone else changed it.' } },
    });
    renderPage(<CallPrompts title="Call prompts" />, { session: member, definition, path: '/o/acme/call-scripts' });
    await userEvent.click(await screen.findByRole('button', { name: 'Delete Venue pitch' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`DELETE ${M}/call-scripts/p1`)).toHaveLength(0);

    await userEvent.click(await screen.findByRole('button', { name: 'Delete Venue pitch' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await dismiss('Someone else changed it.');
    api.set(`DELETE ${M}/call-scripts/p1`, offline);
    await userEvent.click(await screen.findByRole('button', { name: 'Delete Venue pitch' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('Deleting failed')).toBeInTheDocument();
  });

  it('edits every field and saves, and closes on Cancel', async () => {
    const api = mockApi({
      [`POST ${C}/call-prompts/table`]: { rows: [prompt()], total: 1 },
      [`PUT ${M}/call-scripts/p1`]: offline,
    });
    renderPage(<CallPrompts title="Call prompts" />, { session: member, definition, path: '/o/acme/call-scripts' });
    await userEvent.click(await screen.findByText('Venue pitch'));
    let dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'More options' }));
    fireEvent.change(within(dialog).getByLabelText('Description'), { target: { value: 'Second call' } });
    await pick('Language', 'English (India)', dialog);
    await pick('For', 'Partner', dialog);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save changes' }));
    expect(await within(dialog).findByText('Something went wrong')).toBeInTheDocument();

    api.set(`PUT ${M}/call-scripts/p1`, {});
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save changes' }));
    expect(await screen.findByText('Static content saved')).toBeInTheDocument();
    expect(api.to(`PUT ${M}/call-scripts/p1`).at(-1)!.body).toMatchObject({ values: { description: 'Second call', language: 'en-in', audience: 'partner' } });

    await userEvent.click(screen.getByRole('button', { name: 'Edit Venue pitch' }));
    dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('does not send an invalid form on Enter', async () => {
    const api = mockApi({ [`POST ${C}/call-prompts/table`]: { rows: [], total: 0 } });
    renderPage(<CallPrompts title="Call prompts" />, { session: member, definition, path: '/o/acme/call-scripts' });
    await userEvent.click(await screen.findByRole('button', { name: 'Add Static Content' }));
    await userEvent.type(screen.getByLabelText(/^Name/), '{Enter}');
    expect(await screen.findByText('Name must be at least 2 characters')).toBeInTheDocument();
    expect(api.to(`POST ${M}/call-scripts`)).toHaveLength(0);
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });
});

describe('Services offered, more', () => {
  it('shows dashes for a service without a group or lead types, and exports the lead types', async () => {
    const download = captureDownload();
    mockApi({ [`POST ${C}/services-offered/table`]: { rows: [service(), service({ id: 's2', title: 'Loose', group: '', subGroup: '', appliesTo: [] })], total: 2 } });
    renderPage(<ServicesOffered title="Services offered" />, { session: member, definition, path: '/o/acme/services-offered' });
    const table = await screen.findByRole('table', { name: 'Services offered' });
    const row = (await within(table).findByText('Loose')).closest('tr')!;
    expect(within(row).getAllByText('—')).toHaveLength(3);
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await userEvent.click(screen.getByRole('menuitem', { name: /^CSV: this page/ }));
    const csv = await download();
    expect(csv).toContain('Business');
    expect(csv.split('\n').find((l) => l.includes('Loose'))).toContain('—');
  });

  it('cancels a delete, shows a failed delete, and saves an edit with the active switch', async () => {
    const api = mockApi({
      [`POST ${C}/services-offered/table`]: { rows: [service({ subGroup: '' })], total: 1 },
      [`DELETE ${C}/services-offered/s1`]: { status: 409, body: { error: 'In use' } },
      [`PUT ${C}/services-offered/s1`]: offline,
    });
    renderPage(<ServicesOffered title="Services offered" />, { session: member, definition, path: '/o/acme/services-offered' });
    await userEvent.click(await screen.findByRole('button', { name: 'Delete Catering' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`DELETE ${C}/services-offered/s1`)).toHaveLength(0);
    await userEvent.click(await screen.findByRole('button', { name: 'Delete Catering' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await dismiss('In use');
    api.set(`DELETE ${C}/services-offered/s1`, offline);
    await userEvent.click(await screen.findByRole('button', { name: 'Delete Catering' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await dismiss('Deleting failed');

    await userEvent.click(await screen.findByText('Catering'));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('Events')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('switch', { name: 'Active' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Something went wrong')).toBeInTheDocument();
    api.set(`PUT ${C}/services-offered/s1`, service({ active: false }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Service saved')).toBeInTheDocument();
    expect(api.to(`PUT ${C}/services-offered/s1`).at(-1)!.body).toEqual({ title: 'Catering', active: false, appliesTo: ['business'] });
  });

  it('adds titles with nothing skipped, shows a failed add, and closes on Cancel', async () => {
    const api = mockApi({
      [`POST ${C}/services-offered/table`]: { rows: [], total: 0 },
      [`GET ${C}/services-offered/groups`]: { groups: [], leadTypes: [] },
      [`POST ${C}/services-offered`]: offline,
    });
    renderPage(<ServicesOffered title="Services offered" />, { session: member, definition, path: '/o/acme/services-offered' });
    await userEvent.click(await screen.findByRole('button', { name: 'Add service offered' }));
    let dialog = await screen.findByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/^Group/), 'Food');
    await userEvent.type(within(dialog).getByLabelText(/^Service titles/), 'Snacks{Enter}');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    expect(await within(dialog).findByText('Something went wrong')).toBeInTheDocument();
    api.set(`POST ${C}/services-offered`, { status: 201, body: { created: [service()], skipped: 0 } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    expect(await screen.findByText('1 added')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Add service offered' }));
    dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('ignores groups that arrive after the add dialog closed', async () => {
    const api = mockApi({ [`POST ${C}/services-offered/table`]: { rows: [], total: 0 }, [`GET ${C}/services-offered/groups`]: { groups: [{ group: 'Late', subGroups: [] }], leadTypes: [] } });
    const answer = globalThis.fetch;
    let open: () => void = () => undefined;
    const gate = new Promise<void>((resolve) => { open = resolve; });
    vi.stubGlobal('fetch', async (input: string, init?: RequestInit) => {
      if (input.endsWith('/services-offered/groups')) await gate;
      return answer(input, init);
    });
    renderPage(<ServicesOffered title="Services offered" />, { session: member, definition, path: '/o/acme/services-offered' });
    await userEvent.click(await screen.findByRole('button', { name: 'Add service offered' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    open();
    await waitFor(() => expect(api.to(`GET ${C}/services-offered/groups`)).toHaveLength(1));
    expect(screen.queryByText('Late')).not.toBeInTheDocument();
  });

  it('has no lead type switches when the portal has no lead types', async () => {
    mockApi({ [`POST ${C}/services-offered/table`]: { rows: [], total: 0 }, [`GET ${C}/services-offered/groups`]: { groups: [], leadTypes: [] } });
    renderPage(<ServicesOffered title="Services offered" />, { session: member, definition: bare, path: '/o/acme/services-offered' });
    await userEvent.click(await screen.findByRole('button', { name: 'Add service offered' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('switch', { name: 'All lead types' })).not.toBeChecked();
    expect(within(dialog).getByText('Turn on at least one lead type.')).toBeInTheDocument();
  });
});

describe('Option lists, more', () => {
  it('retries a failed load, and a bare failure reads "Loading failed"', async () => {
    const api = mockApi({ [`GET ${L}`]: offline });
    renderPage(<OptionLists title="Option lists" />, { session: member, definition, path: '/o/acme/option-lists' });
    expect(await screen.findByText('Loading failed')).toBeInTheDocument();
    api.set(`GET ${L}`, { items: [] });
    await userEvent.click(screen.getByRole('button', { name: /retry|try again/i }));
    expect(await screen.findByText('No option lists yet. Click "New list" to create your first one.')).toBeInTheDocument();
  });

  it('cancels a list delete and shows a failed one', async () => {
    const api = mockApi({
      [`GET ${L}`]: { items: [list()] },
      [`GET ${L}/amenities/values`]: { items: [] },
      [`DELETE ${L}/amenities`]: { status: 409, body: { error: 'A lead field uses this list' } },
    });
    renderPage(<OptionLists title="Option lists" />, { session: member, definition, path: '/o/acme/option-lists' });
    expect(await screen.findByText('Key: amenities')).toBeInTheDocument();
    await userEvent.click(await screen.findByRole('button', { name: 'Delete list' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`DELETE ${L}/amenities`)).toHaveLength(0);
    await userEvent.click(await screen.findByRole('button', { name: 'Delete list' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await dismiss('A lead field uses this list');
    api.set(`DELETE ${L}/amenities`, offline);
    await userEvent.click(await screen.findByRole('button', { name: 'Delete list' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('Deleting failed')).toBeInTheDocument();
  });

  it('creates a list with a key and description, shows field errors, and closes on Cancel', async () => {
    const api = mockApi({
      [`GET ${L}`]: { items: [] },
      [`POST ${L}`]: { status: 422, body: { error: 'That key is taken', fields: { key: 'That key is taken' } } },
    });
    renderPage(<OptionLists title="Option lists" />, { session: member, definition, path: '/o/acme/option-lists' });
    await userEvent.click(await screen.findByRole('button', { name: 'New list' }));
    let dialog = await screen.findByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText(/^Name/), { target: { value: 'Vibes' } });
    fireEvent.change(within(dialog).getByLabelText('Key'), { target: { value: 'moods' } });
    fireEvent.change(within(dialog).getByLabelText('Description'), { target: { value: 'How it feels' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create' }));
    expect(await within(dialog).findAllByText('That key is taken')).toHaveLength(2);
    expect(api.to(`POST ${L}`)[0]!.body).toEqual({ name: 'Vibes', key: 'moods', itemName: '', description: 'How it feels', starter: [] });
    api.set(`POST ${L}`, offline);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create' }));
    expect(await within(dialog).findByText('Something went wrong')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'New list' }));
    dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByLabelText(/^Name/)).toHaveValue('');
  });
});

describe('Managed option list, more', () => {
  it('names entries "option" when the list has no word for one, and shows a failed load', async () => {
    const api = mockApi({ [`GET ${L}`]: { items: [list({ itemName: '' })] }, [`GET ${L}/amenities/values`]: { status: 500, body: { error: 'Values are down' } } });
    renderPage(<OptionLists title="Option lists" />, { session: member, definition, path: '/o/acme/option-lists' });
    expect(await screen.findByText('Values are down')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Add option' })).toBeInTheDocument();
    api.set(`GET ${L}/amenities/values`, offline);
    await userEvent.click(screen.getByRole('tab', { name: /Amenities/ }));
    expect(screen.getByLabelText('Search options')).toBeInTheDocument();
  });

  it('a bare load failure reads "Loading failed"', async () => {
    mockApi({ [`GET ${L}`]: { items: [list()] }, [`GET ${L}/amenities/values`]: offline });
    renderPage(<OptionLists title="Option lists" />, { session: member, definition, path: '/o/acme/option-lists' });
    expect(await screen.findByText('Loading failed')).toBeInTheDocument();
  });

  it('adds an inactive entry, cancels a new row, shows why one was not saved, and dismisses a failed switch', async () => {
    const api = mockApi({
      [`GET ${L}`]: { items: [list()] },
      [`GET ${L}/amenities/values`]: { items: [option()] },
      [`POST ${L}/amenities/values`]: offline,
      [`PUT ${L}/amenities/values/o1`]: offline,
    });
    renderPage(<OptionLists title="Option lists" />, { session: member, definition, path: '/o/acme/option-lists' });
    expect(await screen.findByText('Parking')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Add amenity' }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByLabelText('Order')).not.toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Add amenity' }));
    fireEvent.change(screen.getByLabelText('Name'), { target: { value: 'Wifi' } });
    await userEvent.click(screen.getByRole('switch', { name: 'Active' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Something went wrong')).toBeInTheDocument();
    expect(api.to(`POST ${L}/amenities/values`)[0]!.body).toEqual({ name: 'Wifi', sortOrder: 1, active: false });
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(screen.getByRole('switch', { name: 'Active: Parking' }));
    await userEvent.click(within((await screen.findByText('Saving failed')).closest('[role="alert"]') as HTMLElement).getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('Saving failed')).not.toBeInTheDocument();
    api.set(`PUT ${L}/amenities/values/o1`, { status: 409, body: { error: 'Someone else changed this entry.' } });
    await userEvent.click(screen.getByRole('switch', { name: 'Active: Parking' }));
    expect(await screen.findByText('Someone else changed this entry.')).toBeInTheDocument();
  });

  it('keeps an entry when its delete is cancelled', async () => {
    const api = mockApi({ [`GET ${L}`]: { items: [list()] }, [`GET ${L}/amenities/values`]: { items: [option()] } });
    renderPage(<OptionLists title="Option lists" />, { session: member, definition, path: '/o/acme/option-lists' });
    await userEvent.click(await screen.findByRole('button', { name: 'Delete Parking' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(screen.getByText('Parking')).toBeInTheDocument();
    expect(api.calls.filter((c) => c.method === 'DELETE')).toHaveLength(0);
  });

  it('asks what the leads that have a deleted entry get instead', async () => {
    let entries = [option({ leads: 1 }), option({ id: 'o2', name: 'Wifi', leads: 3 }), option({ id: 'o3', name: 'Lift', active: false }), option({ id: 'o4', name: 'Other', leads: 2 })];
    let answer: unknown = { status: 422, body: { error: 'Pick another entry of this list for its leads.' } };
    const api = mockApi({
      [`GET ${L}`]: { items: [list()] }, [`GET ${L}/amenities/values`]: () => ({ items: entries }), [`DELETE ${L}/amenities/values/o1`]: () => answer,
      [`DELETE ${L}/amenities/values/o4`]: { job: {} },
    });
    renderPage(<OptionLists title="Option lists" />, { session: member, definition, path: '/o/acme/option-lists' });
    expect(await screen.findByText('1 lead')).toBeInTheDocument();
    expect(screen.getByText('3 leads')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Delete Parking' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete "Parking"' });
    expect(within(dialog).getByText(/^1 lead has it\./)).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Delete' }));
    expect(await within(dialog).findByText('Pick what they get instead.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Change it on those leads to' }));
    expect(screen.getAllByRole('option').map((o) => o.textContent)).toEqual(['Wifi', 'Other']);
    await userEvent.click(screen.getByRole('option', { name: 'Wifi' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Delete' }));
    expect(await within(dialog).findByText('Pick another entry of this list for its leads.')).toBeInTheDocument();

    answer = { job: {} };
    entries = entries.slice(1);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('"Parking" is deleted. Its leads get "Wifi" in the background.')).toBeInTheDocument();
    expect(api.to(`DELETE ${L}/amenities/values/o1`)[1]!.query.get('moveTo')).toBe('Wifi');
    await waitFor(() => expect(screen.queryByText('Parking')).not.toBeInTheDocument());

    // "Other" itself goes to a real entry.
    await userEvent.click(screen.getByRole('button', { name: 'Delete Other' }));
    const other = await screen.findByRole('dialog', { name: 'Delete "Other"' });
    expect(within(other).getByText(/^2 leads have it\./)).toBeInTheDocument();
    await userEvent.click(within(other).getByRole('combobox', { name: 'Change it on those leads to' }));
    expect(screen.getAllByRole('option').map((o) => o.textContent)).toEqual(['Wifi']);
    await userEvent.keyboard('{Escape}');
    await userEvent.click(within(other).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});

describe('what the organization switched off', () => {
  /** The organization's own lists: Creator is off, Hindi is off and there is a language of its own. */
  const own: PortalDefinition = {
    ...definition,
    modules: definition.modules.map((m) => ({
      ...m,
      fields: m.fields.map((f) => {
        if (m.id === 'leads' && f.key === 'leadType') return { ...f, optionList: undefined, options: [{ value: 'business', label: 'Shop' }, { value: 'creator', label: 'Creator', hidden: true }] };
        if (m.id === 'call-scripts' && f.key === 'language') return { ...f, optionList: undefined, options: [{ value: 'fr', label: 'French' }, { value: 'hi-in', label: 'Hindi', hidden: true }] };
        return f;
      }),
    })),
  };

  it('offers the call languages of the organization, and keeps the one a prompt has', async () => {
    mockApi({ [`POST ${C}/call-prompts/table`]: { rows: [prompt()], total: 1 } });
    renderPage(<CallPrompts title="Call prompts" />, { session: member, definition: own, path: '/o/acme/call-scripts' });
    expect(await screen.findByText('Hindi')).toBeInTheDocument();
    const languages = async () => {
      const dialog = await screen.findByRole('dialog');
      await userEvent.click(within(dialog).getByRole('combobox', { name: 'Language' }));
      const names = screen.getAllByRole('option').map((o) => o.textContent);
      await userEvent.keyboard('{Escape}');
      await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
      return names;
    };
    await userEvent.click(screen.getByRole('button', { name: 'Edit Venue pitch' }));
    expect(await languages()).toEqual(['French', 'Hindi']);
    await userEvent.click(screen.getByRole('button', { name: 'Add Static Content' }));
    expect(within(await screen.findByRole('dialog')).getByRole('combobox', { name: 'Language' })).toHaveTextContent('French');
    expect(await languages()).toEqual(['French']);
  });

  it('asks about a switched-off lead type only where a service still has it', async () => {
    mockApi({
      [`POST ${C}/services-offered/table`]: { rows: [service(), service({ id: 's2', title: 'Reels', appliesTo: ['creator'] })], total: 2 },
      [`GET ${C}/services-offered/groups`]: { groups: [], leadTypes: [] },
    });
    renderPage(<ServicesOffered title="Services offered" />, { session: member, definition: own, path: '/o/acme/services-offered' });
    // The one type that is on is every type.
    expect(await screen.findByText('All lead types')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Edit Catering' }));
    let dialog = await screen.findByRole('dialog');
    expect(within(dialog).queryByRole('switch', { name: 'Creator' })).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Reels' }));
    dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('switch', { name: 'Creator' })).toBeChecked();
  });
});
