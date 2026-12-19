import { mockApi, record, renderPage, type ApiCall } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { CRM, definition, member, owner, pick, stages, everyGroup } from '../../fixtures.ts';
import type { FormMeta } from '../api.ts';
import { AudiencePage } from './AudiencePage.tsx';
import type { AudienceRow } from './api.ts';

vi.setConfig({ testTimeout: 30_000 });

const fail = (error: string) => ({ status: 500, body: { error } });
const row = (id: string, name: string, over: Partial<AudienceRow> = {}): AudienceRow => ({
  id, name, phone: '+91 98765 43210', whatsapp: null, email: null, stage: 'new', stageName: 'New', city: 'Pune', area: null, leadType: 'business',
  tags: [], aiTags: [], leftOut: false, replied: false, createdAt: '2026-12-01T00:00:00Z', ...over,
});
const facets = { fields: [{ key: 'city', label: 'City', kind: 'text' }, { key: 'replied', label: 'Replied', kind: 'boolean' }] };
const hot = { id: 'l1', name: 'Hot', description: 'Warm leads', kind: 'manual', filter: null, count: 2, sendable: 2 };
const ai = { id: 'l3', name: 'Smart', description: '', kind: 'ai', filter: { match: 'ALL', rules: [{ field: 'replied', op: 'is_true' }], groups: [] }, count: 1, sendable: 1 };
const lists = { items: [hot, ai] };
const two = [
  row('a', 'Blue Cafe', { phone: null, whatsapp: '+91 90000 00000', email: 'blue@x.com', city: null, area: 'Baner', leadType: null, replied: true, leftOut: true, tags: ['vip'] }),
  row('b', 'Red "Cafe"', { phone: null, city: null }),
];
const base = (items: AudienceRow[] = two, total = items.length) => ({
  [`GET ${CRM}/audience/stats`]: { total: 2, replied: 1, converted: 0, optedOut: 0, sendable: 2 },
  [`GET ${CRM}/audience/facets`]: facets,
  [`GET ${CRM}/audience/lists`]: lists,
  [`POST ${CRM}/audience/table`]: { items, total, page: 1, pageSize: 25 },
  [`POST ${CRM}/audience/count`]: { count: 1, sendable: 1 },
});
const tableCalls = (calls: ApiCall[]) => calls.filter((c) => c.path === `${CRM}/audience/table`);
const lastTable = (calls: ApiCall[]) => tableCalls(calls).at(-1)!.body as Record<string, unknown>;

/** Closes the toast saying `text`, so the next one in the queue shows. */
async function dismiss(text: string) {
  const toast = (await screen.findByText(text)).closest('[role="alert"],[role="status"]') as HTMLElement;
  await userEvent.click(within(toast).getByRole('button', { name: 'Close', hidden: true }));
  await waitFor(() => expect(screen.queryByText(text)).not.toBeInTheDocument());
}

describe('Audience › Leads, the table', () => {
  it('shows missing values, searches, picks a list, toggles a chip, pages and resizes', async () => {
    const api = mockApi(base(two, 60));
    renderPage(<AudiencePage title="Audience" />, { session: member, definition });
    const table = await screen.findByRole('table', { name: 'Audience' });
    const [, blue, red] = within(table).getAllByRole('row');
    expect(blue).toHaveTextContent('+91 90000 00000');
    expect(blue).toHaveTextContent('Yes Replied');
    expect(blue).toHaveTextContent('India');
    expect(within(red!).getAllByText('—')).toHaveLength(4);
    fireEvent.change(screen.getByLabelText('Search'), { target: { value: 'blue' } });
    await waitFor(() => expect(lastTable(api.calls).q).toBe('blue'));
    await pick('List', 'Hot');
    await waitFor(() => expect(lastTable(api.calls).list).toBe('l1'));
    await userEvent.click(screen.getByRole('button', { name: 'Has email' }));
    await waitFor(() => expect(lastTable(api.calls).filter).not.toBeNull());
    await userEvent.click(screen.getByRole('button', { name: 'Has email' }));
    await waitFor(() => expect(lastTable(api.calls).filter).toBeNull());
    await userEvent.click(screen.getByRole('button', { name: 'Go to next page' }));
    await waitFor(() => expect(lastTable(api.calls).page).toBe(2));
    await pick('Rows per page:', '50');
    await waitFor(() => expect(lastTable(api.calls)).toMatchObject({ page: 1, pageSize: 50 }));
  });

  it('drops a table request a newer search replaced, without showing an error', async () => {
    const api = mockApi(base());
    const inner = globalThis.fetch;
    let held = true;
    vi.stubGlobal('fetch', (input: string, init: RequestInit = {}) => {
      if (held && input.includes('/audience/table')) {
        held = false;
        // The first page load hangs until the page cancels it.
        return new Promise((_, reject) => init.signal!.addEventListener('abort', () => reject(new DOMException('Aborted', 'AbortError'))));
      }
      return inner(input, init);
    });
    renderPage(<AudiencePage title="Audience" />, { session: member, definition });
    fireEvent.change(await screen.findByLabelText('Search'), { target: { value: 'blue' } });
    expect(await screen.findByRole('table', { name: 'Audience' })).toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(lastTable(api.calls).q).toBe('blue');
    expect(tableCalls(api.calls)).toHaveLength(1);
  });

  it('shows a failed table and retries it, then says when nothing matches', async () => {
    const api = mockApi({ ...base(), [`POST ${CRM}/audience/table`]: fail('Table is down') });
    renderPage(<AudiencePage title="Audience" />, { session: member, definition });
    expect(await screen.findByText('Table is down')).toBeInTheDocument();
    api.set(`POST ${CRM}/audience/table`, { items: [], total: 0, page: 1, pageSize: 25 });
    await userEvent.click(screen.getByRole('button', { name: /retry|try again/i }));
    expect(await screen.findByText('No leads match.')).toBeInTheDocument();
  });

  it('ticks and unticks rows and the page, clears the selection, and exports every picked lead as CSV', async () => {
    const blobs: Blob[] = [];
    const urls = URL as unknown as { createObjectURL?: (b: Blob) => string; revokeObjectURL?: (u: string) => void };
    const saved = { create: urls.createObjectURL, revoke: urls.revokeObjectURL };
    urls.createObjectURL = (b: Blob) => { blobs.push(b); return 'blob:x'; };
    urls.revokeObjectURL = vi.fn();
    onTestFinished(() => { urls.createObjectURL = saved.create; urls.revokeObjectURL = saved.revoke ?? (() => undefined); });
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);
    const api = mockApi({ ...base(two, 60), [`POST ${CRM}/audience/export`]: { csv: 'Name\r\nBlue Cafe\r\n', total: 1 } });
    const asked = () => api.to(`POST ${CRM}/audience/export`).at(-1)?.body;
    renderPage(<AudiencePage title="Audience" />, { session: member, definition });
    await screen.findByRole('table', { name: 'Audience' });
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select Blue Cafe' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select Red "Cafe"' }));
    expect(screen.getByText('2 selected')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select Red "Cafe"' }));
    expect(screen.getByText('1 selected')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await dismiss('Exported 1 leads.');
    expect(click).toHaveBeenCalledTimes(1);
    expect(await blobs[0]!.text()).toBe('Name\r\nBlue Cafe\r\n');
    expect(asked()).toEqual({ ids: ['a'] });
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select this page' }));
    expect(screen.getByText('2 selected')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select this page' }));
    expect(screen.queryByLabelText('Bulk actions')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select this page' }));
    // "Select all matching" asks for the whole filter in the table's order, not for the page on screen.
    await userEvent.click(screen.getByRole('button', { name: 'Select all 60 matching' }));
    await userEvent.click(screen.getByRole('button', { name: 'Name' }));
    api.set(`POST ${CRM}/audience/export`, { csv: 'Name\r\n', total: 60 });
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await dismiss('Exported 60 leads.');
    expect(asked()).toEqual({ filter: null, list: null, q: '', sort: 'name', dir: 'asc' });
    api.set(`POST ${CRM}/audience/export`, fail('Export is down'));
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    expect(await screen.findByText('Export is down')).toBeInTheDocument();
    expect(click).toHaveBeenCalledTimes(2);
    await userEvent.click(screen.getByRole('button', { name: 'Clear' }));
    expect(screen.queryByLabelText('Bulk actions')).not.toBeInTheDocument();
    click.mockRestore();
  });
});

describe('Audience › Leads, bulk actions', () => {
  it('edits with remove tags, a list and campaigns, reports failures, and can be cancelled', async () => {
    const api = mockApi({ ...base(), [`POST ${CRM}/audience/bulk`]: { changed: 1, failed: 1 } });
    renderPage(<AudiencePage title="Audience" />, { session: member, definition });
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Select Blue Cafe' }));
    await userEvent.click(screen.getByRole('button', { name: 'Edit' }));
    let dialog = await screen.findByRole('dialog', { name: 'Edit leads' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    dialog = await screen.findByRole('dialog', { name: 'Edit leads' });
    fireEvent.change(within(dialog).getByLabelText('Remove tags'), { target: { value: 'old, cold' } });
    await pick('Add to list', 'Hot', dialog);
    await pick('Campaigns', 'Leave out of campaigns', dialog);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Apply' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/audience/bulk`)).toHaveLength(1));
    expect(api.to(`POST ${CRM}/audience/bulk`)[0]!.body).toEqual({ ids: ['a'], edit: { addTags: [], removeTags: ['old', 'cold'], addLists: ['l1'], campaign: 'exclude' } });
    expect(await screen.findByText('Changed 1 leads. 1 could not be changed.')).toBeInTheDocument();
  });

  it('tags all matching with AI, and says when tagging and sending fail', async () => {
    const api = mockApi({ ...base(two, 40), [`POST ${CRM}/audience/ai-tag`]: { id: 'j1' }, [`POST ${CRM}/audience/lists`]: fail('Cannot make a list') });
    renderPage(<AudiencePage title="Audience" />, { session: member, definition });
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Select this page' }));
    await userEvent.click(screen.getByRole('button', { name: 'Select all 40 matching' }));
    await userEvent.click(screen.getByRole('button', { name: 'Tag with AI' }));
    await dismiss('AI tagging started. Follow it in Jobs.');
    expect(api.to(`POST ${CRM}/audience/ai-tag`)[0]!.body).toMatchObject({ filter: null, list: null, q: '' });
    api.set(`POST ${CRM}/audience/ai-tag`, fail('Tagging is off'));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select Blue Cafe' }));
    await userEvent.click(screen.getByRole('button', { name: 'Tag with AI' }));
    await dismiss('Tagging is off');
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Cannot make a list')).toBeInTheDocument();
  });

  it('sends picked leads, then closes the new send', async () => {
    mockApi({
      ...base(),
      [`POST ${CRM}/audience/lists`]: { id: 'l9', name: 'Send now', description: '', kind: 'manual', filter: null, count: 0, sendable: 0 },
      [`POST ${CRM}/audience/bulk`]: { changed: 1, failed: 0 },
    });
    renderPage(<AudiencePage title="Audience" />, { session: member, definition });
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Select Blue Cafe' }));
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    const dialog = await screen.findByRole('dialog', { name: 'New bulk send' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('lets an owner back out of delete and clean, and shows a failed clean', async () => {
    const api = mockApi({ ...base(), [`POST ${CRM}/audience/clean`]: fail('Cannot clean') });
    renderPage(<AudiencePage title="Audience" />, { session: owner, definition });
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Select Blue Cafe' }));
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Clean data' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.calls.filter((c) => c.path.endsWith('/bulk-delete') || c.path.endsWith('/clean'))).toHaveLength(0);
    await userEvent.click(screen.getByRole('button', { name: 'Clean data' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Clean data' }));
    expect(await screen.findByText('Cannot clean')).toBeInTheDocument();
  });
});

describe('Audience › Leads, the filter drawer', () => {
  it('says when the AI cannot build a filter, applies a filter, then removes it and clears it', async () => {
    const api = mockApi({ ...base(), [`POST ${CRM}/audience/ai-filter`]: fail('The AI is busy') });
    renderPage(<AudiencePage title="Audience" />, { session: member, definition });
    await screen.findByRole('table', { name: 'Audience' });
    await userEvent.click(screen.getByRole('button', { name: 'Filter' }));
    let drawer = await screen.findByRole('dialog', { name: 'Filter leads' });
    fireEvent.change(within(drawer).getByLabelText('Ask AI'), { target: { value: 'cafes' } });
    await userEvent.click(within(drawer).getByRole('button', { name: 'Build filter' }));
    await dismiss('The AI is busy');
    api.set(`POST ${CRM}/audience/ai-filter`, { filter: { match: 'ALL', rules: [{ field: 'city', op: 'contains', value: 'pune' }], groups: [] }, count: 1 });
    await userEvent.click(within(drawer).getByRole('button', { name: 'Build filter' }));
    await dismiss('The AI built a filter: 1 match.');
    await userEvent.click(within(drawer).getByRole('button', { name: 'Apply' }));
    const banner = await screen.findByText(/Filter: /);
    await waitFor(() => expect(lastTable(api.calls).filter).not.toBeNull());
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Filter leads' })).not.toBeInTheDocument());
    await userEvent.click(within(banner.closest('[role="alert"]') as HTMLElement).getByRole('button', { name: 'Close', hidden: true }));
    await waitFor(() => expect(lastTable(api.calls).filter).toBeNull());
    expect(screen.queryByText(/Filter: /)).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Filter' }));
    drawer = await screen.findByRole('dialog', { name: 'Filter leads' });
    await userEvent.click(within(drawer).getAllByRole('button', { name: 'Clear' }).at(-1)!);
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Filter leads' })).not.toBeInTheDocument());
    expect(screen.getByRole('button', { name: 'Filter' })).toBeInTheDocument();
  });
});

const lead = record({ name: 'Blue Cafe', leadType: 'business', category: 'Cafe', pipelineStage: 'new', priority: 'high', contacts: JSON.stringify([{ name: 'Asha', role: '', phone: '+91 98765 43210', whatsapp: '', email: '' }]) }, { id: 'a', version: 4 });
const meta: FormMeta = {
  lead, stages: stages.map((s) => ({ ...s, allowed: true })), stagesByType: {}, groups: everyGroup, fields: [],
  options: {
    leadTypes: [{ value: 'business', label: 'Business' }], priorities: [{ value: 'high', label: 'High' }], sources: [], platforms: [], lostReasons: [],
    collaborationTypes: [], communityTypes: [], meetupFrequencies: [],
  },
  cities: [], canManage: false,
};

describe('Audience › Leads, the contact drawer', () => {
  it('shows a contact with no phone, a reply, a failed AI ask, and edits the lead', async () => {
    const insight = { summary: 'Keen.', intent: 'Buy', nextStep: 'Call', reply: 'Thanks!', at: '', by: '' };
    const api = mockApi({
      ...base(),
      [`GET ${CRM}/audience/insight/a`]: { insight, aiTags: [], confidence: null, taggedAt: null },
      [`POST ${CRM}/audience/insight/a`]: fail('No AI now'),
      [`GET ${CRM}/leads/a/form`]: meta,
      [`POST ${CRM}/leads/duplicates`]: { items: [] },
      [`PUT ${CRM}/leads/a/form`]: { lead: { ...lead, version: 5 } },
      'GET /api/o/acme/staff': { items: [] },
    });
    renderPage(<AudiencePage title="Audience" />, { session: member, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Blue Cafe' }));
    const drawer = await screen.findByRole('dialog', { name: 'Blue Cafe' });
    expect(within(drawer).getByText('Phone: —')).toBeInTheDocument();
    expect(within(drawer).getByText('City: Baner')).toBeInTheDocument();
    expect(within(drawer).getByText('Left out of campaigns')).toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('tab', { name: 'Insight' }));
    expect(await within(drawer).findByText('Suggested reply: Thanks!')).toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Ask again' }));
    await dismiss('No AI now');
    await userEvent.click(within(drawer).getByRole('tab', { name: 'Edit' }));
    expect(within(drawer).getByRole('link', { name: 'Open the lead page' })).toHaveAttribute('href', '/o/acme/leads/a');
    expect(await within(drawer).findByDisplayValue('Blue Cafe')).toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Cancel' }));
    expect(await within(drawer).findByText('Phone: —')).toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('tab', { name: 'Edit' }));
    await userEvent.click(await within(drawer).findByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${CRM}/leads/a/form`)).toHaveLength(1));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Blue Cafe' })).not.toBeInTheDocument());
  });

  it('closes a contact from its backdrop', async () => {
    mockApi({ ...base(), [`GET ${CRM}/audience/insight/b`]: { insight: null, aiTags: [], confidence: null, taggedAt: null } });
    renderPage(<AudiencePage title="Audience" />, { session: member, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Red "Cafe"' }));
    const drawer = await screen.findByRole('dialog', { name: 'Red "Cafe"' });
    expect(within(drawer).getByText('City: —')).toBeInTheDocument();
    fireEvent.click(document.querySelector('.MuiBackdrop-root')!);
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Red "Cafe"' })).not.toBeInTheDocument());
  });
});

describe('Audience › Lists, more', () => {
  const at = { session: member, definition, path: '/?selectedtab=lists' };

  it('edits an AI list into a hand-made one, and cancels a new list', async () => {
    const api = mockApi({ ...base(), [`PUT ${CRM}/audience/lists/l3`]: ai });
    renderPage(<AudiencePage title="Audience" />, at);
    const table = await screen.findByRole('table', { name: 'Lists' });
    expect(within(table).getByText('AI')).toBeInTheDocument();
    expect(within(table).getByText('Warm leads')).toBeInTheDocument();
    await userEvent.click(within(table).getAllByRole('button', { name: 'Edit' })[1]!);
    let dialog = await screen.findByRole('dialog', { name: 'Edit list' });
    expect(within(dialog).getByRole('combobox', { name: 'Kind' })).toHaveTextContent('Suggested by AI');
    fireEvent.change(within(dialog).getByLabelText('Name'), { target: { value: ' Smarter ' } });
    fireEvent.change(within(dialog).getByLabelText('Description'), { target: { value: 'By hand now' } });
    await pick('Kind', 'By hand (add leads from the Leads tab)', dialog);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save list' }));
    await waitFor(() => expect(api.to(`PUT ${CRM}/audience/lists/l3`)).toHaveLength(1));
    expect(api.to(`PUT ${CRM}/audience/lists/l3`)[0]!.body).toEqual({ name: 'Smarter', description: 'By hand now', kind: 'manual', filter: null });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await userEvent.click(await screen.findByRole('button', { name: 'New list' }));
    dialog = await screen.findByRole('dialog', { name: 'New list' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('shows a server error on the filter', async () => {
    mockApi({ ...base(), [`POST ${CRM}/audience/lists`]: { status: 400, body: { error: 'Check the list.', fields: { filter: 'Add at least one rule.' } } } });
    renderPage(<AudiencePage title="Audience" />, at);
    await userEvent.click(await screen.findByRole('button', { name: 'New list' }));
    const dialog = await screen.findByRole('dialog', { name: 'New list' });
    fireEvent.change(within(dialog).getByLabelText('Name'), { target: { value: 'Pune' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save list' }));
    expect(await within(dialog).findByText('Add at least one rule.')).toBeInTheDocument();
  });

  it('says when the AI has no suggestion or fails, and keeps a list when delete is cancelled or fails', async () => {
    const api = mockApi({ ...base(), [`POST ${CRM}/audience/ai-lists`]: { items: [] }, [`DELETE ${CRM}/audience/lists/l1`]: fail('Cannot delete') });
    renderPage(<AudiencePage title="Audience" />, at);
    await userEvent.click(await screen.findByRole('button', { name: 'Suggest lists with AI' }));
    expect(await screen.findByText('The AI had no useful suggestion.')).toBeInTheDocument();
    api.set(`POST ${CRM}/audience/ai-lists`, fail('No AI now'));
    await userEvent.click(screen.getByRole('button', { name: 'Suggest lists with AI' }));
    await dismiss('No AI now');
    const table = screen.getByRole('table', { name: 'Lists' });
    await userEvent.click(within(table).getAllByRole('button', { name: 'Delete' })[0]!);
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`DELETE ${CRM}/audience/lists/l1`)).toHaveLength(0);
    await userEvent.click(within(table).getAllByRole('button', { name: 'Delete' })[0]!);
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('Cannot delete')).toBeInTheDocument();
  });

  it('says when there are no lists, and shows a failed load', async () => {
    mockApi({ ...base(), [`GET ${CRM}/audience/lists`]: { items: [] } });
    const { unmount } = renderPage(<AudiencePage title="Audience" />, at);
    expect(await screen.findByText('No lists yet.')).toBeInTheDocument();
    unmount();
    mockApi({ ...base(), [`GET ${CRM}/audience/lists`]: fail('Lists are down') });
    renderPage(<AudiencePage title="Audience" />, at);
    expect(await screen.findByText('Lists are down')).toBeInTheDocument();
  });
});
