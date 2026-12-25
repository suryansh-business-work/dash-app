import { checkForm, mockApi, renderPage, type ApiCall } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { definition, member } from '../fixtures.ts';
import {
  filterOptions, nextOrder, normalizeTitles, slugify, sortOptions, targetLabels,
  type CallPrompt, type ManagedOption, type OptionList, type ServiceRow,
} from './api.ts';
import { CallPrompts } from './CallPrompts.tsx';
import { callPromptSchema, optionSchema } from '../schemas.ts';
import { plural } from './ManagedOptionList.tsx';
import { OptionLists } from './OptionLists.tsx';
import { ServicesOffered } from './ServicesOffered.tsx';

vi.setConfig({ testTimeout: 30_000 });

const C = '/api/o/acme/crm';
const M = '/api/o/acme/m';
const types = [
  { value: 'business', label: 'Business' }, { value: 'individual', label: 'Individual' }, { value: 'partner', label: 'Partner' },
  { value: 'reseller', label: 'Reseller' }, { value: 'creator', label: 'Creator' }, { value: 'community', label: 'Community' }, { value: 'other', label: 'Other' },
];

describe('data helpers', () => {
  it('checks a call prompt with a message for each field', () => {
    const empty = { name: '', description: '', language: 'auto', audience: 'any', script: '', active: true };
    const problems = (typed: object) => checkForm(callPromptSchema, typed).errors;
    expect(problems(empty)).toEqual({ name: 'Name must be at least 2 characters', script: 'Add at least 10 characters of context' });
    const ok = { ...empty, name: 'Pitch', script: 'Ten chars!!' };
    expect(problems(ok)).toEqual({});
    expect(problems({ ...ok, name: 'x'.repeat(81), description: 'd'.repeat(201), language: '', script: 'y'.repeat(5001) })).toEqual({
      name: 'Keep the name under 80 characters', description: 'Keep the description under 200 characters', language: 'Select a language',
      script: 'Context is too long (max 5000 characters)',
    });
  });

  it('normalises service titles and labels the lead types', () => {
    expect(slugify('Sound & Lighting!')).toBe('sound-lighting');
    expect(normalizeTitles([' Catering ', 'catering!', '', 'Decor', '!!'])).toEqual(['Catering', 'Decor']);
    expect(targetLabels(types.map((t) => t.value), types)).toEqual(['All lead types']);
    expect(targetLabels(['creator', 'business'], types)).toEqual(['Business', 'Creator']);
    expect(targetLabels([], types)).toEqual([]);
  });

  it('orders, searches and places managed options', () => {
    const rows = [{ name: 'Stage', sortOrder: 2 }, { name: 'bar', sortOrder: 1 }, { name: 'AC', sortOrder: 1 }];
    expect(sortOptions(rows).map((r) => r.name)).toEqual(['AC', 'bar', 'Stage']);
    expect(filterOptions(rows, ' ST ').map((r) => r.name)).toEqual(['Stage']);
    expect(filterOptions(rows, '')).toHaveLength(3);
    expect(nextOrder(rows)).toBe(3);
    expect(nextOrder([])).toBe(0);
    const place = (sortOrder: string) => checkForm(optionSchema, { name: 'AC', sortOrder });
    expect(place('').value).toMatchObject({ sortOrder: 0 });
    expect(place(' 4 ').value).toMatchObject({ sortOrder: 4 });
    expect(place('-1').errors).toEqual({ sortOrder: 'Use a whole number from 0 up.' });
    expect(place('1.5').errors).toEqual({ sortOrder: 'Use a whole number from 0 up.' });
    expect(plural('amenity')).toBe('amenities');
    expect(plural('day')).toBe('days');
    expect(plural('box')).toBe('boxes');
    expect(plural('')).toBe('options');
  });
});

const prompt = (over: Partial<CallPrompt> = {}): CallPrompt => ({
  id: 'p1', version: 3, name: 'Venue pitch', description: 'First call', language: 'hi-in', audience: 'any', script: 'Talk about the venue tour',
  active: true, createdBy: 'sam@acme.com', createdAt: '2026-10-01T10:00:00Z', updatedAt: '2026-10-02T10:00:00Z', ...over,
});

describe('Call prompts', () => {
  it('lists static content with the description under the name, and deletes after a confirm', async () => {
    let rows = [prompt(), prompt({ id: 'p2', name: 'Old pitch', description: '', active: false, language: 'auto' })];
    const api = mockApi({
      [`POST ${C}/call-prompts/table`]: () => ({ rows, total: rows.length }),
      [`DELETE ${M}/call-scripts/p2`]: () => { rows = rows.filter((r) => r.id !== 'p2'); return null; },
    });
    renderPage(<CallPrompts title="Call prompts" />, { session: member, definition, path: '/o/acme/call-scripts' });
    expect(await screen.findByText('Venue pitch')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Static Content' })).toBeInTheDocument();
    expect(screen.getByText('First call')).toBeInTheDocument();
    expect(screen.getByText('Hindi')).toBeInTheDocument();
    expect(screen.getByText('Inactive')).toBeInTheDocument();
    expect(screen.getByPlaceholderText('Search name, description or context')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Delete Old pitch' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('Delete "Old pitch"? This cannot be undone.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`DELETE ${M}/call-scripts/p2`)).toHaveLength(1));
    expect(api.to(`DELETE ${M}/call-scripts/p2`)[0]!.query.get('version')).toBe('3');
    await waitFor(() => expect(screen.queryByText('Old pitch')).not.toBeInTheDocument());
  });

  it('shows the empty text', async () => {
    mockApi({ [`POST ${C}/call-prompts/table`]: { rows: [], total: 0 } });
    renderPage(<CallPrompts title="Call prompts" />, { session: member, definition, path: '/o/acme/call-scripts' });
    expect(await screen.findByText('No Static Content yet. Click "Add Static Content" to create your first AI Call prompt.')).toBeInTheDocument();
  });

  it('adds a prompt, and says what is missing', async () => {
    const api = mockApi({
      [`POST ${C}/call-prompts/table`]: { rows: [], total: 0 },
      [`POST ${M}/call-scripts`]: { status: 201, body: {} },
    });
    renderPage(<CallPrompts title="Call prompts" />, { session: member, definition, path: '/o/acme/call-scripts' });
    await userEvent.click(await screen.findByRole('button', { name: 'Add Static Content' }));
    const dialog = await screen.findByRole('dialog');
    const add = within(dialog).getByRole('button', { name: 'Add' });
    expect(within(dialog).getByText('A short label, e.g. "Venue onboarding pitch"')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/^Name/), 'P');
    await userEvent.click(add);
    expect(await within(dialog).findByText('Name must be at least 2 characters')).toBeInTheDocument();
    expect(api.to(`POST ${M}/call-scripts`)).toHaveLength(0);
    await userEvent.type(within(dialog).getByLabelText(/^Name/), 'itch');
    fireEvent.change(within(dialog).getByLabelText(/^Static content/), { target: { value: 'Short' } });
    expect(await within(dialog).findByText('Add at least 10 characters of context')).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText(/^Static content/), { target: { value: 'Say hello and book a visit' } });
    await userEvent.click(add);
    await waitFor(() => expect(api.to(`POST ${M}/call-scripts`)).toHaveLength(1));
    expect(api.to(`POST ${M}/call-scripts`)[0]!.body).toEqual({
      values: { name: 'Pitch', description: '', language: 'auto', audience: 'any', script: 'Say hello and book a visit', active: true },
    });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('edits a prompt and shows a server error in the dialog', async () => {
    const api = mockApi({
      [`POST ${C}/call-prompts/table`]: { rows: [prompt()], total: 1 },
      [`PUT ${M}/call-scripts/p1`]: { status: 422, body: { error: 'Name must be 2 to 80 characters', fields: { name: 'Name must be 2 to 80 characters' } } },
    });
    renderPage(<CallPrompts title="Call prompts" />, { session: member, definition, path: '/o/acme/call-scripts' });
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Venue pitch' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('Edit Static Content')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'More options' }));
    await userEvent.click(within(dialog).getByRole('switch'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save changes' }));
    expect(await within(dialog).findAllByText('Name must be 2 to 80 characters')).toHaveLength(2);
    expect(api.to(`PUT ${M}/call-scripts/p1`)[0]!.body).toMatchObject({ version: 3, values: { active: false, language: 'hi-in' } });
  });
});

const service = (over: Partial<ServiceRow> = {}): ServiceRow => ({
  id: 's1', version: 1, title: 'Catering', slug: 'catering', group: 'Events', subGroup: 'Corporate', appliesTo: ['business', 'creator'],
  active: true, sortOrder: 0, createdAt: '2026-10-01T10:00:00Z', updatedAt: '2026-10-01T10:00:00Z', ...over,
});

describe('Services offered', () => {
  it('lists services with their lead types, edits and deletes one', async () => {
    const api = mockApi({
      [`POST ${C}/services-offered/table`]: { rows: [service(), service({ id: 's2', title: 'Decor', subGroup: '', appliesTo: types.map((t) => t.value), active: false })], total: 2 },
      [`PUT ${C}/services-offered/s1`]: { status: 409, body: { error: 'A service with that title already exists in this category' } },
      [`DELETE ${C}/services-offered/s2`]: { status: 204 },
    });
    renderPage(<ServicesOffered title="Services offered" />, { session: member, definition, path: '/o/acme/services-offered' });
    expect(await screen.findByText('Catering')).toBeInTheDocument();
    expect(screen.getByText('All lead types')).toBeInTheDocument();
    expect(screen.getByText('Creator')).toBeInTheDocument();
    expect(screen.getByText('Corporate')).toBeInTheDocument();
    expect(screen.getByText('—')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Edit Catering' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('Events › Corporate')).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText(/^Title/));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Title is required')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/^Title/), 'Decor');
    await userEvent.click(within(dialog).getByRole('switch', { name: 'All lead types' }));
    await userEvent.click(within(dialog).getByRole('switch', { name: 'All lead types' }));
    expect(within(dialog).getByText('Turn on at least one lead type.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(api.to(`PUT ${C}/services-offered/s1`)).toHaveLength(0);
    await userEvent.click(within(dialog).getByRole('switch', { name: 'Partner' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('A service with that title already exists in this category')).toBeInTheDocument();
    expect(api.to(`PUT ${C}/services-offered/s1`)[0]!.body).toEqual({ title: 'Decor', active: true, appliesTo: ['partner'] });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));

    await userEvent.click(await screen.findByRole('button', { name: 'Delete Decor' }));
    const confirm = await screen.findByRole('dialog');
    expect(within(confirm).getByText('Delete service "Decor"?')).toBeInTheDocument();
    await userEvent.click(within(confirm).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`DELETE ${C}/services-offered/s2`)).toHaveLength(1));
  });

  it('adds many titles under a group for the lead types switched on', async () => {
    const api = mockApi({
      [`POST ${C}/services-offered/table`]: { rows: [], total: 0 },
      [`GET ${C}/services-offered/groups`]: { groups: [{ group: 'Events', subGroups: ['Corporate'] }], leadTypes: types },
      [`POST ${C}/services-offered`]: { status: 201, body: { created: [service()], skipped: 1 } },
    });
    renderPage(<ServicesOffered title="Services offered" />, { session: member, definition, path: '/o/acme/services-offered' });
    expect(await screen.findByText('No services yet. Click "Add service offered" to create your first one.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Add service offered' }));
    const dialog = await screen.findByRole('dialog');
    const add = within(dialog).getByRole('button', { name: 'Add' });
    await userEvent.click(add);
    expect(await within(dialog).findByText('Group is required')).toBeInTheDocument();
    expect(within(dialog).getByText('Add at least one service title')).toBeInTheDocument();
    expect(within(dialog).getByLabelText(/^Sub-group/)).toBeDisabled();
    await userEvent.type(within(dialog).getByLabelText(/^Group/), 'Events');
    await waitFor(() => expect(api.to(`GET ${C}/services-offered/groups`)).toHaveLength(1));
    await userEvent.type(within(dialog).getByLabelText(/^Sub-group/), 'Corporate');
    const titles = within(dialog).getByLabelText(/^Service titles/);
    await userEvent.type(titles, 'Catering{Enter}');
    await userEvent.type(titles, 'catering!{Enter}');
    await userEvent.type(titles, 'Sound{Enter}');
    await userEvent.click(within(dialog).getByRole('switch', { name: 'All lead types' }));
    expect(within(dialog).getByText('Turn on at least one lead type.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('switch', { name: 'Creator' }));
    await userEvent.click(add);
    await waitFor(() => expect(api.to(`POST ${C}/services-offered`)).toHaveLength(1));
    expect(api.to(`POST ${C}/services-offered`)[0]!.body).toEqual({ group: 'Events', subGroup: 'Corporate', titles: ['Catering', 'Sound'], appliesTo: ['creator'] });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(await screen.findByText('1 added, 1 already in the group')).toBeInTheDocument();
  });

  it('shows a server error in the add dialog', async () => {
    mockApi({
      [`POST ${C}/services-offered/table`]: { rows: [], total: 0 },
      [`GET ${C}/services-offered/groups`]: { status: 500, body: { error: 'down' } },
      [`POST ${C}/services-offered`]: { status: 422, body: { error: 'Group is required', fields: { group: 'Group is required' } } },
    });
    renderPage(<ServicesOffered title="Services offered" />, { session: member, definition, path: '/o/acme/services-offered' });
    await userEvent.click(await screen.findByRole('button', { name: 'Add service offered' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('Optional')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/^Group/), 'New');
    expect(within(dialog).getByText('No sub-groups under this group yet. Type one, or leave it empty.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/^Service titles/), 'X{Enter}');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    expect(await within(dialog).findAllByText('Group is required')).toHaveLength(2);
  });
});

const list = (over: Partial<OptionList> = {}): OptionList => ({
  id: 'l1', version: 1, key: 'amenities', name: 'Amenities', itemName: 'amenity', description: 'Facilities a venue offers', count: 2, activeCount: 1,
  createdAt: '2026-10-01T10:00:00Z', updatedAt: '2026-10-01T10:00:00Z', ...over,
});
const option = (over: Partial<ManagedOption> = {}): ManagedOption => ({
  id: 'o1', version: 1, list: 'amenities', name: 'Parking', sortOrder: 0, active: true, createdAt: '', updatedAt: '', ...over,
});
const L = `${C}/option-lists`;

describe('Option lists', () => {
  it('shows the empty state and creates a list with starter entries', async () => {
    let lists: OptionList[] = [];
    const api = mockApi({
      [`GET ${L}`]: () => ({ items: lists }),
      [`POST ${L}`]: () => { lists = [list({ key: 'event-types', name: 'Event types', itemName: 'event type', description: '', count: 0 })]; return { status: 201, body: lists[0] }; },
      [`GET ${L}/event-types/values`]: { items: [] },
    });
    renderPage(<OptionLists title="Option lists" />, { session: member, definition, path: '/o/acme/option-lists' });
    expect(await screen.findByText('No option lists yet. Click "New list" to create your first one.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New list' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create' }));
    expect(await within(dialog).findByText('Name is required')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/^Name/), 'Event types');
    expect(within(dialog).getByLabelText('Key')).toHaveAttribute('placeholder', 'event-types');
    await userEvent.type(within(dialog).getByLabelText('One entry is called'), 'event type');
    fireEvent.change(within(dialog).getByLabelText('Starter entries'), { target: { value: 'Workshop\n\n Birthday \n' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create' }));
    await waitFor(() => expect(api.to(`POST ${L}`)).toHaveLength(1));
    expect(api.to(`POST ${L}`)[0]!.body).toEqual({ name: 'Event types', itemName: 'event type', description: '', starter: ['Workshop', 'Birthday'] });
    expect(await screen.findByText('No event types yet. Add the first one with "Add event type".')).toBeInTheDocument();
  });

  it('edits entries inline: add, rename, toggle, delete, search', async () => {
    let rows = [option(), option({ id: 'o2', name: 'Stage', sortOrder: 1, active: false })];
    const api = mockApi({
      [`GET ${L}`]: { items: [list()] },
      [`GET ${L}/amenities/values`]: () => ({ items: rows }),
      [`POST ${L}/amenities/values`]: (c: ApiCall) => {
        const b = c.body as { name: string; sortOrder: number; active: boolean };
        if (b.name === 'Parking') return { status: 409, body: { error: 'An option with that name already exists in this list' } };
        rows = [...rows, option({ id: 'o3', ...b })];
        return { status: 201, body: rows.at(-1) };
      },
      [`PUT ${L}/amenities/values/o2`]: (c: ApiCall) => { rows = rows.map((r) => (r.id === 'o2' ? { ...r, ...(c.body as object) } : r)); return rows[1]; },
      [`PUT ${L}/amenities/values/o1`]: (c: ApiCall) => { rows = rows.map((r) => (r.id === 'o1' ? { ...r, ...(c.body as object) } : r)); return rows[0]; },
      [`DELETE ${L}/amenities/values/o1`]: () => { rows = rows.filter((r) => r.id !== 'o1'); return { status: 204 }; },
    });
    renderPage(<OptionLists title="Option lists" />, { session: member, definition, path: '/o/acme/option-lists' });
    expect(await screen.findByText('Parking')).toBeInTheDocument();
    expect(screen.getByText('Facilities a venue offers')).toBeInTheDocument();
    expect(screen.getByText('Inactive')).toBeInTheDocument();

    // Add: blank refused, a duplicate shows the server's message, then a new one with the next place.
    await userEvent.click(screen.getByRole('button', { name: 'Add amenity' }));
    expect(screen.getByRole('button', { name: 'Add amenity' })).toBeDisabled();
    expect(screen.getByLabelText('Order')).toHaveValue('2');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Name is required.')).toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText('Order'));
    await userEvent.type(screen.getByLabelText('Order'), 'x');
    await userEvent.type(screen.getByLabelText('Name'), 'Wifi');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Use a whole number from 0 up.')).toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText('Order'));
    await userEvent.type(screen.getByLabelText('Order'), '2');
    await userEvent.clear(screen.getByLabelText('Name'));
    await userEvent.type(screen.getByLabelText('Name'), 'Parking{Enter}');
    expect(await screen.findByText('An option with that name already exists in this list')).toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText('Name'));
    await userEvent.type(screen.getByLabelText('Name'), 'Wifi');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Wifi')).toBeInTheDocument();
    expect(api.to(`POST ${L}/amenities/values`).at(-1)!.body).toEqual({ name: 'Wifi', sortOrder: 2, active: true });

    // The active switch saves at once.
    await userEvent.click(screen.getByRole('switch', { name: 'Active: Stage' }));
    await waitFor(() => expect(api.to(`PUT ${L}/amenities/values/o2`)).toHaveLength(1));
    expect(api.to(`PUT ${L}/amenities/values/o2`)[0]!.body).toEqual({ active: true });

    // Inline rename; Escape cancels.
    await userEvent.click(screen.getByRole('button', { name: 'Edit Parking' }));
    expect(screen.getByRole('button', { name: 'Delete Stage' })).toBeDisabled();
    await userEvent.type(screen.getByLabelText('Name'), '{Escape}');
    await userEvent.click(screen.getByRole('button', { name: 'Edit Parking' }));
    await userEvent.clear(screen.getByLabelText('Name'));
    await userEvent.type(screen.getByLabelText('Name'), 'Car parking');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Car parking')).toBeInTheDocument();

    // Search, then no matches.
    await userEvent.type(screen.getByLabelText('Search amenities'), 'zzz');
    expect(screen.getByText('No matches for your search.')).toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText('Search amenities'));

    // Delete after the confirm.
    await userEvent.click(screen.getByRole('button', { name: 'Delete Car parking' }));
    const confirm = await screen.findByRole('dialog');
    expect(within(confirm).getByText('No lead has it. Forms stop offering it.')).toBeInTheDocument();
    await userEvent.click(within(confirm).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(screen.queryByText('Car parking')).not.toBeInTheDocument());
  });

  it('edits and deletes a list', async () => {
    let lists = [list()];
    const api = mockApi({
      [`GET ${L}`]: () => ({ items: lists }),
      [`GET ${L}/amenities/values`]: { items: [] },
      [`PUT ${L}/amenities`]: (c: ApiCall) => { lists = [{ ...lists[0]!, ...(c.body as object) }]; return lists[0]; },
      [`DELETE ${L}/amenities`]: () => { lists = []; return { status: 204 }; },
    });
    renderPage(<OptionLists title="Option lists" />, { session: member, definition, path: '/o/acme/option-lists' });
    await userEvent.click(await screen.findByRole('button', { name: 'Edit list' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).queryByLabelText('Key')).not.toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText(/^Name/));
    await userEvent.type(within(dialog).getByLabelText(/^Name/), 'Facilities');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${L}/amenities`)).toHaveLength(1));
    expect(api.to(`PUT ${L}/amenities`)[0]!.body).toEqual({ name: 'Facilities', itemName: 'amenity', description: 'Facilities a venue offers' });
    expect(await screen.findByRole('tab', { name: /Facilities/ })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Delete list' }));
    const confirm = await screen.findByRole('dialog');
    await userEvent.click(within(confirm).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('No option lists yet. Click "New list" to create your first one.')).toBeInTheDocument();
  });

  it('never offers to delete a list the lead form uses', async () => {
    mockApi({ [`GET ${L}`]: { items: [list({ builtIn: true })] }, [`GET ${L}/amenities/values`]: { items: [] } });
    renderPage(<OptionLists title="Option lists" />, { session: member, definition, path: '/o/acme/option-lists' });
    expect(await screen.findByRole('button', { name: 'Edit list' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete list' })).not.toBeInTheDocument();
  });

  it('shows a load problem', async () => {
    mockApi({ [`GET ${L}`]: { status: 500, body: { error: 'Database down' } } });
    renderPage(<OptionLists title="Option lists" />, { session: member, definition, path: '/o/acme/option-lists' });
    expect(await screen.findByText('Database down')).toBeInTheDocument();
  });
});
