import { formatDate } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { zonesOf } from './api.ts';
import { ADMIN, definition, M, member, owner } from './fixtures.ts';
import { ServiceAreas, withSuggested } from './ServiceAreas.tsx';

const LIST = `GET ${M}/locations`;
const SAVE = `PUT ${ADMIN}/locations/l1/zones`;
const ASK = `POST ${ADMIN}/suggest-zones`;
const PIN = `GET ${ADMIN}/service-area`;
const city = record({ name: 'Bengaluru', type: 'store', city: 'Bengaluru', state: 'Karnataka', country: 'India', active: true, zones: '[{"name":"Indiranagar","pins":["560038"]}]' }, { id: 'l1', version: 3 });
const soon = record(
  { name: 'Pune', type: 'store', active: false, launchStatus: 'coming-soon', launchDate: '2027-01-15', zones: '[{"name":"Centre","pins":["411001","411002"]},{"name":"North","pins":[]}]' },
  { id: 'l2' },
);
const bare = record({ name: 'Head office', type: 'head-office', active: true }, { id: 'l3' });
const pageOf = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 100 });
const page = (session = owner) => renderPage(<ServiceAreas title="Service areas" />, { definition, session });
const dialog = () => within(screen.getByRole('dialog'));

describe('Service areas', () => {
  it('reads stored zones, and puts suggested ones next to the own ones', () => {
    expect(zonesOf('[{"name":"A","pins":[]}]')).toEqual([{ name: 'A', pins: [] }]);
    expect([zonesOf('{}'), zonesOf('broken'), zonesOf(undefined)]).toEqual([[], [], []]);
    const rows = withSuggested([{ name: 'Centre', pins: '1, 2' }, { name: '', pins: '' }], [{ name: 'centre', pins: ['9'] }, { name: 'North', pins: ['2', '3'] }, { name: 'East', pins: ['1'] }]);
    expect(rows).toEqual([{ name: 'Centre', pins: '1, 2' }, { name: 'North', pins: '3' }]);
  });

  it('lists every location with its launch and what it serves', async () => {
    mockApi({ [LIST]: pageOf([city, soon, bare]) });
    page();
    const table = within(await screen.findByRole('table', { name: 'Service areas' }));
    for (const t of ['1 zone, 1 PIN code', '2 zones, 2 PIN codes', 'No zones yet', 'Coming soon', formatDate('2027-01-15'), 'Off']) expect(table.getByText(t)).toBeInTheDocument();
    expect(table.getAllByText('Live')).toHaveLength(2);
  });

  it('shows no locations, and a failed load', async () => {
    mockApi({ [LIST]: pageOf([]) });
    const { unmount } = page();
    expect(await screen.findByText('No locations yet. Add one under Locations first.')).toBeInTheDocument();
    unmount();
    mockApi({ [LIST]: { status: 500, body: { error: 'Locations are down' } } });
    page();
    expect(await screen.findByText('Locations are down')).toBeInTheDocument();
  });

  it('saves the zones and puts what is wrong under the row', async () => {
    const api = mockApi({ [LIST]: pageOf([city]), [SAVE]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { 'zones.1.pins': '560038 is in the zone Indiranagar already.' } } } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit zones: Bengaluru' }));
    expect(dialog().getByLabelText('PIN codes')).toHaveValue('560038');
    await userEvent.click(dialog().getByRole('button', { name: 'Add a zone' }));
    const second = within(dialog().getByRole('group', { name: 'Zone 2' }));
    await userEvent.type(second.getByLabelText('Name'), 'Koramangala');
    await userEvent.type(second.getByLabelText('PIN codes'), '560038; 560 034,');
    await userEvent.click(dialog().getByRole('button', { name: 'Save zones' }));
    expect(await second.findByText('560038 is in the zone Indiranagar already.')).toBeInTheDocument();
    api.set(SAVE, city);
    await userEvent.click(dialog().getByRole('button', { name: 'Save zones' }));
    expect(await screen.findByText('Zones saved.')).toBeInTheDocument();
    expect(api.to(SAVE)[1]?.body).toEqual({ zones: [{ name: 'Indiranagar', pins: ['560038'] }, { name: 'Koramangala', pins: ['560038', '560 034'] }], version: 3 });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(LIST)).toHaveLength(2);
  });

  it('asks the AI for zones, and says when it cannot answer', async () => {
    const api = mockApi({ [LIST]: pageOf([city, bare]), [ASK]: { zones: [{ name: 'Jayanagar', pins: ['560041'] }] } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit zones: Bengaluru' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Suggest zones with AI' }));
    expect(await dialog().findByText(/Check what the AI found/)).toBeInTheDocument();
    expect(within(dialog().getByRole('group', { name: 'Zone 2' })).getByLabelText('Name')).toHaveValue('Jayanagar');
    expect(api.to(ASK)[0]?.body).toEqual({ city: 'Bengaluru', state: 'Karnataka', country: 'India' });
    api.set(ASK, { status: 403, body: { error: 'AI is switched off for this organization.' } });
    await userEvent.click(dialog().getByRole('button', { name: 'Suggest zones with AI' }));
    expect(await dialog().findByText('AI is switched off for this organization.')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Edit zones: Head office' }));
    expect(dialog().getByRole('button', { name: 'Suggest zones with AI' })).toBeDisabled();
    expect(dialog().getByText('Give the location a city first.')).toBeInTheDocument();
  });

  it('answers whether a PIN code is served', async () => {
    const place = { id: 'l1', name: 'Bengaluru', city: 'Bengaluru', zone: 'Indiranagar', status: 'live', launchDate: null, note: null };
    const api = mockApi({ [LIST]: pageOf([]), [PIN]: { pin: '560038', served: true, places: [place, { ...place, id: 'l2', name: 'Pune', status: 'planned', launchDate: '2027-01-15' }] } });
    page(member);
    await userEvent.type(await screen.findByLabelText('PIN code'), '560 038{Enter}');
    expect(await screen.findByText('560038 is served.')).toBeInTheDocument();
    expect(screen.getByText('Bengaluru · Indiranagar')).toBeInTheDocument();
    expect(screen.getByText(formatDate('2027-01-15'))).toBeInTheDocument();
    expect(api.to(PIN)[0]?.query.get('pin')).toBe('560 038');
    api.set(PIN, { pin: '999', served: false, places: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Check' }));
    expect(await screen.findByText('999 is not served yet.')).toBeInTheDocument();
    api.set(PIN, { status: 422, body: { error: 'Enter a PIN code like 560001.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Check' }));
    expect(await screen.findByText('Enter a PIN code like 560001.')).toBeInTheDocument();
  });

  it('lets a plain member look', async () => {
    mockApi({ [LIST]: pageOf([city, bare]) });
    page(member);
    await userEvent.click(await screen.findByRole('button', { name: 'See zones: Bengaluru' }));
    expect(dialog().getByText('560038')).toBeInTheDocument();
    expect(dialog().queryByRole('button', { name: 'Save zones' })).not.toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'See zones: Head office' }));
    expect(dialog().getByText('No zones yet.')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });
});
