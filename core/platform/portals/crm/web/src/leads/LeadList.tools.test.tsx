import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import userEvent from '@testing-library/user-event';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { useLocation } from 'react-router-dom';
import type { ReactElement } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member, owner, pick, stages } from '../fixtures.ts';
import type { LeadPage, LeadRow } from './api.ts';
import { LeadList } from './LeadList.tsx';
import { RADAR_MS } from './Nearby.tsx';

const BASE = '/o/acme/leads';
const common = {
  'GET /api/o/acme/views/crm-leads': { items: [] },
  'GET /api/o/acme/jobs': { items: [], total: 0, page: 1, pageSize: 20 },
  [`GET ${CRM}/settings/stages/all`]: { stages },
  [`POST ${CRM}/email-statuses`]: { statuses: {} },
};
const row = (id: string, name: string, over: Partial<LeadRow> = {}): LeadRow => ({
  id, version: 1, createdAt: '2026-12-01T10:00:00Z', updatedAt: '2026-12-01T10:00:00Z', isDuplicate: false, assigneeName: '', quality: null, distanceKm: null, geoPrecision: null,
  values: { name, leadType: 'business', city: 'Pune', pipelineStage: 'new' },
  ...over,
});
const page = (items: LeadRow[]): LeadPage => ({ items, total: items.length, page: 1, pageSize: 25, unlocated: null, lowQuality: 0 });

function Where() {
  return <output aria-label="Location">{useLocation().pathname}</output>;
}
const show = (ui: ReactElement = <LeadList title="Leads" onOpen={vi.fn()} onEdit={vi.fn()} onNew={vi.fn()} />) =>
  renderPage(<>{ui}<Where /></>, { session: member, definition, path: BASE });

/** Reads a toast and closes it, so the next one in the queue shows. */
async function toast(text: string) {
  const alert = (await screen.findByText(text)).closest('[role="alert"],[role="status"]') as HTMLElement;
  fireEvent.click(within(alert).getByRole('button', { name: 'Close' }));
  await waitFor(() => expect(screen.queryByText(text)).not.toBeInTheDocument());
}

/** Runs a Nearby search without waiting out its radar animation in real time. */
async function radar(start: () => void) {
  vi.useFakeTimers({ toFake: ['setTimeout'] });
  try {
    start();
    await act(() => vi.advanceTimersByTimeAsync(RADAR_MS));
    // and the dialog's closing transition.
    await act(() => vi.advanceTimersByTimeAsync(1000));
  } finally {
    vi.useRealTimers();
  }
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('Leads table, page tools', () => {
  it('tags, lists and deletes the leads that are ticked', async () => {
    const api = mockApi({
      ...common,
      [`GET ${CRM}/leads`]: page([row('l1', 'Blue Cafe'), row('l2', 'Red Studio')]),
      [`GET ${CRM}/audience/lists`]: { items: [] },
      [`POST ${CRM}/audience/bulk`]: { changed: 1, failed: 1 },
      [`POST ${CRM}/audience/bulk-delete`]: { deleted: 1 },
    });
    renderPage(<LeadList title="Leads" onOpen={vi.fn()} onEdit={vi.fn()} onNew={vi.fn()} />, { session: owner, definition, path: BASE });
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Select Blue Cafe' }));
    await userEvent.click(screen.getByRole('button', { name: 'Tags and lists' }));
    let dialog = await screen.findByRole('dialog', { name: 'Edit leads' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Tags and lists' }));
    dialog = await screen.findByRole('dialog', { name: 'Edit leads' });
    await userEvent.type(within(dialog).getByLabelText('Add tags'), 'vip');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Apply' }));
    expect(await screen.findByText('Changed 1 leads. 1 could not be changed.')).toBeInTheDocument();
    expect(api.to(`POST ${CRM}/audience/bulk`)[0]!.body).toMatchObject({ ids: ['l1'], edit: { addTags: ['vip'] } });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(within(screen.getByRole('region', { name: 'Selection' })).getByRole('button', { name: 'Delete' }));
    dialog = await screen.findByRole('dialog');
    expect(dialog).toHaveTextContent('Delete 1 leads?');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/audience/bulk-delete`)[0]!.body).toEqual({ ids: ['l1'] }));
  });

  it('opens services, downloads the template and the export, and runs Import and Fill with AI over the list', async () => {
    const hrefs: string[] = [];
    vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) { hrefs.push(this.href); });
    const api = mockApi({
      ...common,
      [`GET ${CRM}/leads`]: page([row('l1', 'Blue Cafe')]),
      [`GET ${CRM}/leads/import-fields`]: { fields: [{ key: 'name', label: 'Name', required: true, aliases: [] }], maxRows: 500 },
    });
    show();
    expect(await screen.findByText('Blue Cafe')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Template' }));
    fireEvent.click(screen.getByRole('button', { name: 'Export all' }));
    expect(hrefs).toEqual([`${location.origin}${CRM}/leads/import-template`, `${location.origin}/api/o/acme/m/leads/export?format=xlsx`]);
    expect(document.querySelector('a[rel="noopener"]')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'Fill with AI' }));
    let dialog = await screen.findByRole('dialog', { name: 'Fill with AI' });
    expect(await within(dialog).findByRole('button', { name: 'Read with AI' })).toBeInTheDocument();
    const before = api.to(`GET ${CRM}/leads`).length;
    fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await waitFor(() => expect(api.to(`GET ${CRM}/leads`).length).toBeGreaterThan(before));

    fireEvent.click(screen.getByRole('button', { name: 'Import' }));
    dialog = await screen.findByRole('dialog', { name: 'Import leads' });
    expect(await within(dialog).findByText('Step 1 of 3: File')).toBeInTheDocument();
    expect(within(dialog).getByText('Choose a file')).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    api.set(`GET ${CRM}/leads/import-fields`, { status: 500, body: { error: 'Import is down' } });
    fireEvent.click(screen.getByRole('button', { name: 'Import' }));
    dialog = await screen.findByRole('dialog', { name: 'Import leads' });
    expect(await within(dialog).findByText('Import is down')).toBeInTheDocument();
    expect(within(dialog).queryByText('Choose a file')).not.toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    fireEvent.click(await screen.findByRole('button', { name: 'Manage Services' }));
    expect(screen.getByRole('status', { name: 'Location' })).toHaveTextContent('/o/acme/services-offered');
  });

  it('marks the leads that are already a member or customer, in the list and in the export', async () => {
    let blob: Blob | null = null;
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: (b: Blob) => { blob = b; return 'blob:x'; }, revokeObjectURL: () => undefined }));
    mockApi({
      ...common,
      [`GET ${CRM}/leads`]: page([row('l1', 'Blue Cafe', { knownPerson: { kind: 'customer', label: 'Customer', count: 1, lastSeen: '2026-12-20T10:00:00Z', devices: [{ app: 'Shop', device: 'Pixel 9' }] } }), row('l2', 'Red Studio', { knownPerson: { kind: 'member', label: 'Member', count: 1, lastSeen: '', devices: [] } }), row('l3', 'Green Hall')]),
    });
    show();
    expect(await screen.findByText('Already a customer')).toBeInTheDocument();
    expect(screen.getByText('Shop, Pixel 9')).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: /Member or customer/ })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await userEvent.click(await screen.findByRole('menuitem', { name: /CSV: this page/ }));
    await waitFor(() => expect(blob).not.toBeNull());
    const lines = (await blob!.text()).trim().split(/\r?\n/);
    expect(lines[0]).toContain('Member or customer');
    expect(lines[1]).toContain('Customer');
    expect(lines[0]).toContain('Uses an app');
    expect(lines[1]).toContain('Signed in to an app');
    expect(lines[2]).toContain('No app');
    expect(lines[3]).toContain('Not known');
  });

  it('starts locating leads and says why it could not', async () => {
    const api = mockApi({ ...common, [`GET ${CRM}/leads`]: page([row('l1', 'Blue Cafe')]), [`POST ${CRM}/leads/locate`]: { id: 'j1', kind: 'lead-locate', status: 'queued' } });
    show();
    await screen.findByText('Blue Cafe');
    fireEvent.click(screen.getByRole('button', { name: 'Locate leads' }));
    await toast('Locating leads on the map. Follow it in Background jobs.');
    expect(api.to(`POST ${CRM}/leads/locate`)).toHaveLength(1);

    api.set(`POST ${CRM}/leads/locate`, { status: 409, body: { error: 'Leads are already being located.' } });
    fireEvent.click(screen.getByRole('button', { name: 'Locate leads' }));
    await toast('Leads are already being located.');

    api.set(`POST ${CRM}/leads/locate`, () => { throw 'offline'; });
    fireEvent.click(screen.getByRole('button', { name: 'Locate leads' }));
    expect(await screen.findByText('The job could not start')).toBeInTheDocument();
  });

  it('filters by staff and category, shows failed gates and classification, and shows an unexpected failure', async () => {
    let blob: Blob | null = null;
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: (b: Blob) => { blob = b; return 'blob:x'; }, revokeObjectURL: () => undefined }));
    const quality = { score: 40, maxScore: 100, classification: 'cold', classificationLabel: 'Cold', qualification: 'not-qualified' as const, verification: 'unverified' as const, failedGates: ['No contact', 'No city'], factors: [] };
    const api = mockApi({
      ...common,
      [`GET ${CRM}/leads`]: page([row('l1', 'Blue Cafe', { quality }), row('l2', 'Red Cafe', { quality: { ...quality, score: 70, classificationLabel: '', failedGates: [] } }), row('l3', 'Green Cafe')]),
      [`GET ${CRM}/leads/meta`]: { categories: ['Cafe', 'Bar', 'Cafe'] },
      'GET /api/o/acme/staff': { items: [{ email: 'asha@acme.com', name: 'Asha', role: 'member' }, { email: 'zed@acme.com', name: '', role: 'member' }] },
    });
    show();
    await screen.findByText('Blue Cafe');
    await waitFor(() => expect(api.to('GET /api/o/acme/staff')).toHaveLength(1));

    fireEvent.click(screen.getByRole('button', { name: 'Columns' }));
    for (const name of ['Category', 'Classification', 'Failed gates']) fireEvent.click(screen.getByRole('menuitemcheckbox', { name }));
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' });
    expect(await screen.findByText('No contact, No city')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Filter by assigned to' }));
    expect(await screen.findByText('Asha')).toBeInTheDocument();
    expect(screen.getByText('zed@acme.com')).toBeInTheDocument();
    fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByText('zed@acme.com')).not.toBeInTheDocument());
    fireEvent.click(screen.getByRole('button', { name: 'Filter by category' }));
    expect(await screen.findByText('Bar')).toBeInTheDocument();
    fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByText('Bar')).not.toBeInTheDocument());

    fireEvent.click(screen.getByRole('button', { name: 'Export' }));
    fireEvent.click(await screen.findByRole('menuitem', { name: /CSV: this page/ }));
    await waitFor(() => expect(blob).not.toBeNull());
    const lines = (await blob!.text()).trim().split(/\r?\n/);
    expect(lines[0]).toContain('Classification');
    expect(lines[0]).toContain('Failed gates');
    expect(lines[1]).toContain('Cold');
    expect(lines[1]).toContain('Yes');
    expect(lines[2]).toContain('No');

    // A failure the page did not plan for (here, an error whose message cannot be read) shows above the table.
    const broken = Object.create(Error.prototype, { message: { get: () => { throw new Error('Unreadable failure'); } } }) as Error;
    api.set(`POST ${CRM}/leads/rescore`, () => { throw broken; });
    fireEvent.click(screen.getByRole('button', { name: 'Recalculate scores' }));
    fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Recalculate' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    const alert = await screen.findByText('Error: Unreadable failure');
    fireEvent.click(within(alert.closest('[role="alert"]') as HTMLElement).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByText('Error: Unreadable failure')).not.toBeInTheDocument());
  });

  it('searches near the browser\'s position, then near an area of a city', async () => {
    vi.stubGlobal('navigator', { ...navigator, geolocation: { getCurrentPosition: (ok: (p: { coords: { latitude: number; longitude: number } }) => void) => ok({ coords: { latitude: 26.85, longitude: 80.95 } }) } });
    const api = mockApi({
      ...common,
      [`GET ${CRM}/leads`]: page([row('l1', 'Blue Cafe', { distanceKm: 2 })]),
      [`GET ${CRM}/places`]: { items: [{ name: 'Lucknow', lat: 26.85, lng: 80.95, areas: [{ name: 'Gomti Nagar', lat: 26.86, lng: 81.0 }] }] },
    });
    show();
    await screen.findByText('Blue Cafe');
    fireEvent.click(screen.getByRole('button', { name: 'Nearby' }));
    let dialog = await screen.findByRole('dialog', { name: 'Nearby leads' });
    await radar(() => fireEvent.click(within(dialog).getByRole('button', { name: 'Search' })));
    expect(await screen.findByText('Within 5 km of you', {}, { timeout: 4000 })).toBeInTheDocument();
    await waitFor(() => expect(api.to(`GET ${CRM}/leads`).some((c) => c.query.get('lat') === '26.85' && c.query.get('lng') === '80.95')).toBe(true));
    expect(await screen.findByText('1 lead within 5 km.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    fireEvent.click(await screen.findByRole('button', { name: 'Nearby' }));
    dialog = await screen.findByRole('dialog', { name: 'Nearby leads' });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Near a place' }));
    await pick('City', 'Lucknow', dialog);
    await pick('Area', 'Gomti Nagar', dialog);
    await radar(() => fireEvent.click(within(dialog).getByRole('button', { name: 'Search' })));
    expect(await screen.findByText('Within 5 km of Gomti Nagar, Lucknow', {}, { timeout: 4000 })).toBeInTheDocument();
    const last = api.to(`GET ${CRM}/leads`).at(-1)!.query;
    expect([last.get('city'), last.get('area'), last.get('lat')]).toEqual(['Lucknow', 'Gomti Nagar', null]);
  });
});
