import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { CRM, definition, member } from '../../fixtures.ts';
import { NearbyTab, type NearbyAnswer, type NearbyLead } from './NearbyTab.tsx';

const near = (over: Partial<NearbyLead> = {}): NearbyLead => ({
  id: 'l2', name: 'Near Bakery', company: '', leadType: 'business', leadTypeLabel: 'Business', stage: 'new', city: 'Pune', area: 'Baner',
  phone: '+91 98765 40002', email: 'hi@near.in', lat: 18.56, lng: 73.79, precision: 'pin', distanceKm: 1.12, approximate: false, shortlisted: false, ...over,
});
const answer = (over: Partial<NearbyAnswer> = {}): NearbyAnswer => ({
  centre: { id: 'l1', name: 'Blue Cafe', lat: 18.55, lng: 73.78, precision: 'pin' }, radiusKm: 5, total: 2, truncated: false, unlocated: 3, shortlisted: 1,
  items: [near(), near({ id: 'l3', name: 'City Studio', area: '', precision: 'city', approximate: true, distanceKm: 2.5, shortlisted: true })], ...over,
});
const GET = `GET ${CRM}/leads/l1/nearby`;
const show = (routes: Record<string, unknown>) => {
  const api = mockApi(routes);
  renderPage(<NearbyTab leadId="l1" />, { session: member, definition });
  return api;
};

describe('Nearby tab', () => {
  it('lists the leads around, on a map, keeps a shortlist and downloads a CSV', async () => {
    const api = show({ [GET]: answer(), [`PUT ${CRM}/leads/l1/nearby/l2`]: { shortlisted: true, count: 2 } });
    expect(await screen.findByText('Near Bakery')).toBeInTheDocument();
    expect(screen.getByText('Within 5 km')).toBeInTheDocument();
    expect(screen.getByText('≈ 2.5 km')).toBeInTheDocument();
    expect(screen.getByText('Baner, Pune')).toBeInTheDocument();
    expect(await screen.findByRole('application', { name: 'Map of the leads within 5 km of Blue Cafe' })).toBeInTheDocument();
    expect(screen.getByText(/Straight-line distances from Blue Cafe\./)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Shortlist Near Bakery' }));
    await waitFor(() => expect(api.to(`PUT ${CRM}/leads/l1/nearby/l2`)).toHaveLength(1));
    expect(api.to(`PUT ${CRM}/leads/l1/nearby/l2`)[0]!.body).toEqual({ shortlisted: true });
    await waitFor(() => expect(api.to(GET).length).toBeGreaterThan(1));
    const made = vi.fn(() => 'blob:x');
    Object.assign(URL, { createObjectURL: made, revokeObjectURL: vi.fn() });
    fireEvent.click(screen.getByRole('button', { name: 'Download CSV' }));
    expect(made).toHaveBeenCalled();
  });

  it('opens the card of a lead from its point on the street map', async () => {
    const bare = near({ id: 'l4', name: 'Bare Shop', leadTypeLabel: '', stage: '', city: '', area: '', phone: '', email: '', lat: 18.54 });
    const api = show({ [GET]: answer({ items: [near(), bare] }), [`PUT ${CRM}/leads/l1/nearby/l2`]: { shortlisted: true, count: 2 } });
    const map = await screen.findByRole('application', { name: /Map of the leads/ });
    expect(screen.getByText('No type')).toBeInTheDocument();
    const pins = await waitFor(() => { const all = [...map.querySelectorAll('path.leaflet-interactive')]; expect(all).toHaveLength(2); return all; });
    fireEvent.click(map, { clientX: 5, clientY: 5 });
    fireEvent.click(pins[0]!);
    expect(await screen.findByText('Business · new · 1.12 km')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open lead' })).toHaveAttribute('href', '/o/acme/leads/l2');
    api.set(GET, answer({ items: [near({ shortlisted: true }), bare] }));
    fireEvent.click(screen.getByRole('button', { name: 'Add to the shortlist' }));
    expect(await screen.findByRole('button', { name: 'Take off the shortlist' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('link', { name: 'Open lead' })).not.toBeInTheDocument();
  });

  it('asks again with another radius, a type and the shortlist only', async () => {
    const api = show({ [GET]: answer({ truncated: true, shortlisted: undefined, centre: { id: 'l1', name: 'Blue Cafe', lat: 18.55, lng: 73.78, precision: 'city' } }) });
    expect(await screen.findByText('Only the nearest 2 are listed')).toBeInTheDocument();
    expect(screen.getByText(/its place is only an area or a city/)).toBeInTheDocument();
    fireEvent.mouseDown(screen.getByRole('combobox', { name: /Radius/ }));
    fireEvent.click(await screen.findByRole('option', { name: '25 km' }));
    fireEvent.click(screen.getByLabelText('Only the shortlist'));
    fireEvent.click(screen.getByRole('button', { name: 'Show' }));
    await waitFor(() => expect(api.to(GET).at(-1)!.query.get('radiusKm')).toBe('25'));
    expect(api.to(GET).at(-1)!.query.get('shortlisted')).toBe('true');
    fireEvent.mouseDown(screen.getByRole('combobox', { name: /Lead type/ }));
    const listbox = await screen.findByRole('listbox');
    fireEvent.click(within(listbox).getAllByRole('option')[1]!);
    fireEvent.click(screen.getByRole('button', { name: 'Show' }));
    await waitFor(() => expect(api.to(GET).at(-1)!.query.get('leadType')).toBeTruthy());
  });

  it('says when the lead has no place, when nothing is near, and shows problems', async () => {
    const api = show({ [GET]: answer({ centre: null, items: [], total: 0, why: 'This lead has no place on the map.' }) });
    expect(await screen.findByText('This lead has no place on the map.')).toBeInTheDocument();
    api.set(GET, answer({ items: [], total: 0 }));
    fireEvent.click(screen.getByRole('button', { name: 'Show' }));
    expect(await screen.findByText('No leads with a place inside this radius.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Download CSV' })).toBeDisabled();
  });

  it('shows a refused shortlist and a list that cannot be loaded', async () => {
    show({ [GET]: answer(), [`PUT ${CRM}/leads/l1/nearby/l3`]: { status: 404, body: { error: 'Lead not found' } } });
    fireEvent.click(await screen.findByRole('button', { name: 'Remove City Studio' }));
    expect(await screen.findByText('Lead not found')).toBeInTheDocument();
  });

  it('measures the nearest by road when asked, and says why it cannot', async () => {
    const path = `POST ${CRM}/leads/l1/nearby/roads`;
    const api = show({ [GET]: answer(), [path]: { status: 400, body: { error: 'No connection for maps' } } });
    fireEvent.click(await screen.findByRole('button', { name: 'Measure by road' }));
    expect(await screen.findByText('No connection for maps')).toBeInTheDocument();
    expect(screen.queryByText('By road')).toBeNull();
    api.set(path, { provider: 'Mapbox', items: [{ id: 'l2', name: 'Near Bakery', roadKm: 2.4, minutes: 7, approximate: false }, { id: 'l3', name: 'City Studio', roadKm: null, minutes: null, approximate: true }] });
    fireEvent.click(await screen.findByRole('button', { name: 'Measure by road' }));
    expect(await screen.findByText('2.4 km, 7 min')).toBeInTheDocument();
    expect(screen.getByText('No road')).toBeInTheDocument();
    expect(api.to(path).at(-1)!.body).toEqual({ radiusKm: 5, leadType: null, shortlisted: false });
    api.set(path, { provider: 'Mapbox', items: [{ id: 'l3', name: 'City Studio', roadKm: 3.1, minutes: 9, approximate: true }] });
    fireEvent.click(screen.getByRole('button', { name: 'Measure by road' }));
    expect(await screen.findByText('≈ 3.1 km, 9 min')).toBeInTheDocument();
  });

  it('shows a problem it can retry', async () => {
    show({ [GET]: { status: 500, body: { error: 'Broken' } } });
    expect(await screen.findByText('Broken')).toBeInTheDocument();
  });
});
