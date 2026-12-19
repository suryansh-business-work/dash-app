import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { CountedPart, StorageAnswer } from './api.ts';
import { API, member, show, toast } from './fixtures.ts';
import { when } from './format.ts';
import { countLine, limitLine, StoredData } from './StoredData.tsx';

vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null }));

const MB = 1024 ** 2;
const limit = { bytes: 100 * MB, percent: 42, step: 0, reason: 'Your plan', by: 'op@dashapp.test', at: '2026-12-01T10:00:00Z' } as const;
const stored: StorageAnswer = {
  countedAt: '2026-12-02T10:00:00Z', bytes: 42 * MB, kinds: [{ key: 'events', label: 'Events', count: 1200, bytes: 40 * MB }], growthPerDay: MB, limit, fullInDays: 58,
  days: [{ day: '2026-12-01', bytes: 41 * MB }, { day: '2026-12-02', bytes: 42 * MB }],
};
const counted: CountedPart = { until: '2026-12-02T10:00:00Z', events: 1200, visits: 90, first: '2026-11-01T00:00:00Z', last: '2026-11-30T00:00:00Z' };
const STORAGE = `${API}/storage`;
const routes = { [`GET ${STORAGE}`]: stored, [`GET ${API}/stored-sources`]: { sources: [{ id: 'web', name: 'Website', events: 1200 }] } };
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('StoredData', () => {
  it('says how full the storage is', () => {
    expect(limitLine({ ...stored, limit: null })).toBeNull();
    expect(limitLine(stored)).toBe('42 MB of 100 MB are used (42%). At this pace it is full in about 58 days.');
    expect(limitLine({ ...stored, fullInDays: 0 })).toMatch(/full in less than a day\.$/);
    expect(limitLine({ ...stored, fullInDays: null })).toMatch(/\(42%\)\.$/);
    expect(countLine(counted)).toBe(`1,200 events and 90 visits, from ${when(counted.first)} to ${when(counted.last)}.`);
  });

  it('shows what is stored and how it grows, and counts again', async () => {
    const api = mockApi({ ...routes, [`POST ${STORAGE}/count`]: { counted: true } });
    show(<StoredData title="Stored data" />);
    const table = within(await screen.findByRole('table', { name: 'What is stored' }));
    expect(table.getByRole('row', { name: 'Events 1,200 40 MB' })).toBeInTheDocument();
    expect(screen.getByText(/growing by 1 MB a day\. It is counted once a day\.$/)).toBeInTheDocument();
    expect(screen.getByText('Limit set by DashApp: Your plan')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save as an image: Stored over time (MB)' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Count again' }));
    await waitFor(() => expect(api.to(`GET ${STORAGE}`)).toHaveLength(2));
    api.set(`POST ${STORAGE}/count`, { status: 429, body: { error: 'Counted a moment ago.' } });
    await userEvent.click(await screen.findByRole('button', { name: 'Count again' }));
    await toast('Counted a moment ago.');
  });

  it('warns when it gets full, and says when nothing was counted yet', async () => {
    const api = mockApi({ ...routes, [`GET ${STORAGE}`]: { ...stored, growthPerDay: null, limit: { ...limit, percent: 85, step: 80 }, days: [] } });
    const nearly = show(<StoredData title="Stored data" />);
    expect((await screen.findByText(/Nothing is deleted or refused by itself/)).closest('.MuiAlert-colorWarning')).not.toBeNull();
    expect(screen.queryByText(/growing by/)).not.toBeInTheDocument();
    nearly.unmount();
    api.set(`GET ${STORAGE}`, { ...stored, limit: { ...limit, percent: 120, step: 100 } });
    const full = show(<StoredData title="Stored data" />);
    expect((await screen.findByText(/Nothing is deleted or refused by itself/)).closest('.MuiAlert-colorError')).not.toBeNull();
    full.unmount();
    api.set(`GET ${STORAGE}`, { countedAt: null, bytes: 0, kinds: [], growthPerDay: null, limit: null, fullInDays: null, days: [] });
    show(<StoredData title="Stored data" />);
    expect(await screen.findByText('Nothing was counted yet. It is counted once a day.')).toBeInTheDocument();
  });

  it('counts a part, asks, and deletes it', async () => {
    const COUNT = `POST ${API}/bulk-delete/count`;
    const DELETE = `POST ${API}/bulk-delete`;
    const api = mockApi({ ...routes, [COUNT]: counted, [DELETE]: { events: 1200, visits: 90 } });
    show(<StoredData title="Stored data" />);
    await userEvent.click(screen.getByRole('tab', { name: 'Delete a part' }));
    const press = (name: string) => userEvent.click(screen.getByRole('button', { name }));
    const flip = (name: string) => userEvent.click(screen.getByRole('switch', { name }));
    const day = (name: string, value: string) => fireEvent.change(screen.getByLabelText(name), { target: { value } });
    await press('Count them');
    expect(await screen.findByText('Choose a first day, a last day or a source.')).toBeInTheDocument();
    day('First day', '2026-11-30');
    day('Last day', '2026-11-01');
    await press('Count them');
    expect(await screen.findByText('The last day is before the first.')).toBeInTheDocument();
    day('First day', '2026-11-01');
    day('Last day', '2026-11-30');
    await flip('Events');
    await flip('Visits');
    await press('Count them');
    expect(await screen.findByText('Choose events, visits or both.')).toBeInTheDocument();
    expect(api.to(COUNT)).toHaveLength(0);
    await flip('Events');
    await flip('Visits');
    await press('Count them');
    expect(await screen.findByRole('status')).toHaveTextContent('1,200 events and 90 visits');
    // Another choice makes the count old.
    await userEvent.click(screen.getByRole('combobox', { name: 'Source' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Website (1,200 events)' }));
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
    await press('Count them');
    const ask = async () => {
      await userEvent.click(await screen.findByRole('button', { name: 'Delete them' }));
      return within(await screen.findByRole('dialog', { name: 'Delete 1,200 events and 90 visits?' }));
    };
    await userEvent.click((await ask()).getByRole('button', { name: 'Cancel' }));
    await gone();
    const dialog = await ask();
    const word = dialog.getByRole('textbox', { name: 'Type DELETE' });
    await userEvent.type(dialog.getByRole('textbox', { name: 'Why' }), 'Test data');
    await userEvent.type(word, 'delete');
    await userEvent.click(dialog.getByRole('button', { name: 'Delete for good' }));
    expect(await dialog.findByText('Type DELETE to go on.')).toBeInTheDocument();
    await userEvent.clear(word);
    await userEvent.type(word, 'DELETE');
    await userEvent.click(dialog.getByRole('button', { name: 'Delete for good' }));
    await toast('1,200 events and 90 visits deleted.');
    const part = { from: '2026-11-01', to: '2026-11-30', source: 'web', events: true, visits: true };
    expect(api.to(COUNT).at(-1)!.body).toEqual(part);
    expect(api.to(DELETE)[0]!.body).toEqual({ part, counted: { until: counted.until, events: 1200, visits: 90 }, reason: 'Test data' });
    await gone();
    expect(api.to(`GET ${API}/stored-sources`)).toHaveLength(2);
    api.set(COUNT, { until: counted.until, events: 0, visits: 0, first: null, last: null });
    await press('Count them');
    expect(await screen.findByText('There is nothing like that.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete them' })).not.toBeInTheDocument();
  });

  it('is closed to members without the right', async () => {
    mockApi(routes);
    show(<StoredData title="Stored data" />, member);
    expect(await screen.findByText('Only owners and admins see what is stored.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Delete a part' }));
    expect(await screen.findByText(/^You need access to delete tracking data\./)).toBeInTheDocument();
  });
});
