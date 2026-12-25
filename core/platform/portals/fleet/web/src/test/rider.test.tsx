import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, vi } from 'vitest';
import type { Offer, RideJob, Settings, Track } from '../api.ts';
import { proofOf } from '../common.tsx';
import { custom } from '../custom.tsx';
import { whereAmI } from '../MyRides.tsx';
import { places, TrackPage, trackOf } from '../TrackPage.tsx';
import { API, click, drop, here, open, pick, pickup, refused, ride, type } from './fixtures.tsx';

type Got = (p: { coords: { latitude: number; longitude: number } }) => void;
const phone = (at: ((got: Got, not: () => void) => void) | null) => vi.stubGlobal('navigator', Object.create(navigator, { geolocation: { value: at && { getCurrentPosition: at } } }));
const here26: (got: Got) => void = (got) => got({ coords: { latitude: 26.85, longitude: 80.95 } });
afterEach(() => { vi.restoreAllMocks(); })

const Rides = custom.ride!;
const offer: Offer = { id: 'f1', number: 'J1001', away: 0.4, km: 2, pay: 40, cod: 250, until: '2026-12-24T10:01:00Z', stops: [{ kind: 'pickup', name: 'Casa', address: '1 Hill Road' }, { kind: 'drop', name: 'Ida', address: '2 Lake Road' }] };
const work = (change: Partial<RideJob> = {}): RideJob => ({ id: 'j1', number: 'J1001', status: 'assigned', note: '2 × Pizza', dueAt: '', ready: true, km: 2, cod: 250, stops: [pickup(), drop()], ...change });

describe('the rider’s page', () => {
  it('goes on duty, says where the phone is, and answers an offer', async () => {
    phone(here26);
    const { api, unmount } = open(Rides, 'ride', { [`GET ${API}/ride`]: ride({ rider: { ...ride().rider, duty: 'off' } }), [`POST ${API}/ride/duty`]: {}, [`POST ${API}/ride/offers/f1`]: {}, [`POST ${API}/ride/place`]: refused('Later.') });
    expect(await screen.findByText('Go on duty to get jobs.')).toBeInTheDocument();
    api.set(`GET ${API}/ride`, ride({ offers: [offer] }));
    await click('Go on duty');
    await waitFor(() => expect(api.to(`POST ${API}/ride/duty`)[0]!.body).toEqual({ on: true, lat: 26.85, lng: 80.95 }));
    expect(await screen.findByText('Will you bring J1001?')).toBeInTheDocument();
    await waitFor(() => expect(api.to(`POST ${API}/ride/place`)[0]!.body).toEqual({ lat: 26.85, lng: 80.95 }));
    expect(screen.getByText('Deliver to Ida, 2 Lake Road')).toBeInTheDocument();
    await click('No');
    await waitFor(() => expect(api.to(`POST ${API}/ride/offers/f1`)[0]!.body).toEqual({ yes: false }));
    await click('Yes');
    await waitFor(() => expect(api.to(`POST ${API}/ride/offers/f1`)[1]!.body).toEqual({ yes: true }));
    await click('Go off duty');
    await waitFor(() => expect(api.to(`POST ${API}/ride/duty`).at(-1)!.body).toEqual({ on: false }));
    unmount();
  });

  it('keeps telling where it is while on duty', async () => {
    phone(here26);
    const timers = vi.spyOn(globalThis, 'setInterval');
    const { api } = open(Rides, 'ride', { [`GET ${API}/ride`]: ride(), [`POST ${API}/ride/place`]: {} });
    expect(await screen.findByText(/^No jobs now/)).toBeInTheDocument();
    await waitFor(() => expect(api.to(`POST ${API}/ride/place`)).toHaveLength(1));
    (timers.mock.calls.find(([, every]) => every === 20_000)![0] as () => void)();
    await waitFor(() => expect(api.to(`POST ${API}/ride/place`)).toHaveLength(2));
  });

  it('works without a place', async () => {
    phone(null);
    expect(await whereAmI()).toBeNull();
    phone((_, not) => not());
    expect(await whereAmI()).toBeNull();
  });

  it('picks up and delivers with the code', async () => {
    phone(null);
    const { api } = open(Rides, 'ride', { [`GET ${API}/ride`]: ride({ jobs: [work({ ready: false, stops: [pickup(), drop(), { ...drop({ name: 'Bo' }), id: 's3' }] })] }), [`POST ${API}/ride/stops/s1`]: {}, [`POST ${API}/ride/stops/s1/arrive`]: {}, [`POST ${API}/ride/stops/s2`]: refused('This is not the customer’s code.', 422) });
    expect(await screen.findByText('Not packed yet')).toBeInTheDocument();
    expect(screen.getByText('Ida Moe, Bo')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Show me the way' })).toHaveAttribute('href', expect.stringContaining('destination=1+Hill+Road'));
    await click('I am there');
    await waitFor(() => expect(api.to(`POST ${API}/ride/stops/s1/arrive`)).toHaveLength(1));
    api.set(`GET ${API}/ride`, ride({ jobs: [work({ status: 'picked-up', note: '', stops: [pickup({ status: 'done' }), drop({ status: 'arrived' })] })] }));
    await click('I have it');
    expect(await screen.findByText('Collect ₹250.00')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Call' })).toHaveAttribute('href', 'tel:+919876543210');
    expect(screen.getByRole('link', { name: 'Show me the way' })).toHaveAttribute('href', expect.stringContaining('26.86%2C80.95'));
    await click('It is delivered');
    const dialog = within(await screen.findByRole('dialog'));
    dialog.getByRole('button', { name: 'It is delivered' }).click();
    expect(await screen.findByText('Ask the customer for the code.')).toBeInTheDocument();
    type(/^Code of the customer/, '4711');
    dialog.getByRole('button', { name: 'It is delivered' }).click();
    expect(await screen.findByText('This is not the customer’s code.')).toBeInTheDocument();
    api.set(`POST ${API}/ride/stops/s2`, {});
    dialog.getByRole('button', { name: 'It is delivered' }).click();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${API}/ride/stops/s2`).at(-1)!.body).toMatchObject({ status: 'done', code: '4711', method: 'cash', collected: 250 });
    api.set(`POST ${API}/ride/stops/s2`, refused('This job is over.'));
    await click('It failed');
    await screen.findByRole('dialog');
    type(/^Why/, 'Refused');
    within(screen.getByRole('dialog')).getByRole('button', { name: 'It failed' }).click();
    await waitFor(() => expect(api.to(`POST ${API}/ride/stops/s2`).at(-1)!.body).toEqual({ status: 'failed', why: 'Refused' }));
    await click('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('asks for a photo or a signature, also where no code could be sent', async () => {
    phone(null);
    expect([proofOf(drop({ phone: '' }), 'code'), proofOf(drop(), 'code'), proofOf(drop({ phone: '' }), 'none')]).toEqual(['photo', 'code', 'none']);
    const routes = (proof: string) => ({ [`GET ${API}/ride`]: ride({ proof, jobs: [work({ status: 'picked-up', stops: [drop({ cod: 0, note: '', phone: '' })] })] }), [`POST ${API}/ride/stops/s2`]: {} });
    for (const [proof, label] of [['photo', /Photo of the delivery/], ['signature', /Photo of the signature/]] as const) {
      const { unmount } = open(Rides, 'ride', routes(proof));
      await click('It is delivered');
      const dialog = within(await screen.findByRole('dialog'));
      expect(dialog.getAllByText(label).length).toBeGreaterThan(0);
      dialog.getByRole('button', { name: 'It is delivered' }).click();
      expect(await screen.findByText('Add the photo.')).toBeInTheDocument();
      await click('Cancel');
      unmount();
    }
    const { api } = open(Rides, 'ride', routes('photo'));
    await click('It is delivered');
    await screen.findByRole('dialog');
    vi.stubGlobal('XMLHttpRequest', class {
      upload = {}; status = 200; responseText = JSON.stringify({ id: 'p1', name: 'door.jpg', size: 3, mime: 'image/jpeg' }); onload = () => {};
      open() {}
      setRequestHeader() {}
      send() { this.onload(); }
    });
    fireEvent.change(document.querySelector('input[type=file]')!, { target: { files: [new File(['abc'], 'door.jpg', { type: 'image/jpeg' })] } });
    expect(await screen.findByText(/door\.jpg/)).toBeInTheDocument();
    within(screen.getByRole('dialog')).getByRole('button', { name: 'It is delivered' }).click();
    await waitFor(() => expect(api.to(`POST ${API}/ride/stops/s2`)[0]!.body).toMatchObject({ status: 'done', photo: { id: 'p1' } }));
  });

  it('tells somebody who is no rider', async () => {
    open(Rides, 'ride', { [`GET ${API}/ride`]: { rider: null } });
    expect(await screen.findByText(/You are not on the list/)).toBeInTheDocument();
    await click('Open the list of riders');
    expect(here()).toBe('/riders');
  });
});

describe('the rules', () => {
  const rules: Settings = { autoOffer: true, offerSeconds: 60, mostJobs: 2, radiusKm: 8, proof: 'code', payPerJob: 30, payPerKm: 5, payFailed: true, notifyCustomers: true, savedAt: '', savedBy: '' };
  it('saves what an owner sets', async () => {
    const { api } = open(custom.settings!, 'settings', { [`GET ${API}/settings`]: rules, [`PUT ${API}/settings`]: refused('Not now.') });
    await click('A photo', 'radio');
    type(/^Ask riders within/, '300');
    await click('Save');
    expect(await screen.findByText('Use 0.5 to 200.')).toBeInTheDocument();
    type(/^Ask riders within/, '12.5');
    await click('Save');
    expect(await screen.findByText('Not now.')).toBeInTheDocument();
    api.set(`PUT ${API}/settings`, {});
    api.set(`GET ${API}/settings`, { ...rules, savedAt: '2026-12-24T10:00:00Z', savedBy: 'asha@acme.com' });
    await click('Save');
    expect(await screen.findByText(/^Last saved .* by asha@acme.com/)).toBeInTheDocument();
    expect(api.to(`PUT ${API}/settings`).at(-1)!.body).toEqual({ autoOffer: true, offerSeconds: 60, mostJobs: 2, radiusKm: 12.5, proof: 'photo', payPerJob: 30, payPerKm: 5, payFailed: true, notifyCustomers: true });
  });

  it('only shows them to a member', async () => {
    open(custom.settings!, 'settings', { [`GET ${API}/settings`]: rules }, 'member');
    expect(await screen.findByRole('button', { name: 'Save' })).toBeDisabled();
  });
});

describe('the page behind a delivery’s link', () => {
  const at = { org: 'acme', code: 'abc123' };
  const T = '/api/public/fleet/acme/track/abc123';
  const track = (change: Partial<Track> = {}): Track => ({ number: 'S-7', status: 'picked-up', dueAt: '2026-12-24T11:00:00Z', closedAt: '', drops: 1, left: 1, rated: false, minutes: 4, to: { lat: 26.86, lng: 80.95 }, rider: { name: 'Ravi', phone: '+919876500001', vehicle: 'bike', rating: 4.5, lat: 26.85, lng: 80.95 }, ...change });
  const visit = (answer: unknown) => { const api = mockApi({ [`GET ${T}`]: answer }); return { api, ...render(<TrackPage at={at} />) }; };

  it('opens from its address only', () => {
    expect(trackOf('/t/acme/abc123')).toEqual(at);
    expect(trackOf('/o/acme/jobs')).toBeNull();
    expect(places(track({ rider: null, to: undefined }))).toEqual([]);
    expect(places(track({ rider: null }))).toHaveLength(1);
  });

  it('shows the rider on their way', async () => {
    const { unmount } = visit(track());
    expect(await screen.findByRole('heading', { name: 'On its way' })).toBeInTheDocument();
    expect(screen.getByText('About 4 minutes')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'You' })).toBeInTheDocument();
    expect(screen.getByText('4.5 of 5 stars')).toBeInTheDocument();
    unmount();
    visit(track({ drops: 3, left: 2, to: undefined, minutes: null, rider: { name: 'Ravi', phone: '1', vehicle: 'bike', rating: 0 } }));
    expect(await screen.findByText('2 deliveries are left on this round.')).toBeInTheDocument();
    expect(screen.getByText('Your rider')).toBeInTheDocument();
  });

  it('takes stars at the end', async () => {
    const done = track({ status: 'delivered', rider: null, to: undefined, minutes: null, closedAt: '2026-12-24T10:30:00Z' });
    const { api } = visit(done);
    api.set(`POST ${T}/rate`, refused('This delivery cannot be rated.'));
    expect(await screen.findByRole('button', { name: 'Send' })).toBeDisabled();
    fireEvent.click(screen.getByLabelText('4 Stars'));
    await click('Send');
    expect(await screen.findByText('This delivery cannot be rated.')).toBeInTheDocument();
    api.set(`POST ${T}/rate`, { rated: true });
    api.set(`GET ${T}`, { ...done, rated: true });
    await click('Send');
    expect(await screen.findByText('Thank you for your answer.')).toBeInTheDocument();
    expect(api.to(`POST ${T}/rate`).at(-1)!.body).toEqual({ note: '', rating: 4 });
  });

  it('says when a link is wrong or the server is away', async () => {
    const { unmount } = visit({ status: 404, body: { error: 'Not found' } });
    expect(await screen.findByText(/was not found/)).toBeInTheDocument();
    unmount();
    visit(refused('Down', 500));
    expect(await screen.findByText(/could not be opened/)).toBeInTheDocument();
  });
});
