import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { checkForm, late } from '@dashapp/platform-ui/testing';
import { custom } from '../custom.tsx';
import { jobSchema } from '../NewJob.tsx';
import { sheet } from '../Plan.tsx';
import { API, click, drop, here, job, list, M, open, page, pick, pickup, rec, refused, rider, type } from './fixtures.tsx';

const Jobs = custom.jobs!;
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('the board', () => {
  it('shows deliveries and riders, and opens them', async () => {
    const board = { live: [job({ late: true }), rec('j2', { ...job({ status: 'picked-up', reference: '' }).values })], done: [job({ status: 'delivered' })], riders: [rider(), rider({ id: 'r2', name: 'Asha', duty: 'off', seenAt: '' })] };
    open(Jobs, 'jobs', { [`GET ${API}/board`]: board, [`GET ${API}/jobs/j1`]: page() });
    const live = await screen.findByRole('table', { name: 'Under way' });
    expect(within(live).getByText('Late')).toBeInTheDocument();
    expect(within(live).getByText('Ida Moe, S-7')).toBeInTheDocument();
    within(live).getAllByRole('row')[1]!.click();
    await waitFor(() => expect(here()).toBe('/jobs/j1'));
    await click('All deliveries');
    within(await screen.findByRole('table', { name: 'Riders' })).getAllByRole('row')[1]!.click();
    await waitFor(() => expect(here()).toBe('/settlements?rider=r1'));
  });
});

describe('a new delivery', () => {
  it('asks what it costs, then sends it out', async () => {
    const quote = { zone: 'Centre', outside: false, km: 2, price: 55, minutes: 14 };
    const { api } = open(Jobs, 'jobs', { [`GET ${API}/board`]: { live: [], done: [], riders: [] }, [`POST ${API}/quote`]: quote, [`POST ${API}/jobs`]: page(), [`GET ${API}/jobs/j1`]: page() });
    await click('New delivery');
    const names = await screen.findAllByLabelText(/^Who is there/);
    ['Casa', 'Ida Moe'].forEach((value, i) => fireEvent.change(names[i]!, { target: { value } }));
    screen.getAllByLabelText(/^Address/).forEach((input, i) => fireEvent.change(input, { target: { value: `${i + 1} Road` } }));
    type('Cash to collect', '250');
    type('It should be there by', '2026-12-24T18:30');
    await click('What does it cost?');
    expect(await screen.findByText('14 minutes')).toBeInTheDocument();
    expect(screen.getByText('Centre')).toBeInTheDocument();
    api.set(`POST ${API}/quote`, { ...quote, outside: true });
    await click('What does it cost?');
    expect(await screen.findByText('Outside your zones')).toBeInTheDocument();
    await click('Add a stop');
    expect(await screen.findByText('Stop 3')).toBeInTheDocument();
    await click(/Remove.*3/);
    await click('All deliveries');
    expect(here()).toBe('/jobs');
    await click('New delivery');
    (await screen.findAllByLabelText(/^Who is there/)).forEach((input, i) => fireEvent.change(input, { target: { value: ['Casa', 'Ida Moe'][i] } }));
    screen.getAllByLabelText(/^Address/).forEach((input, i) => fireEvent.change(input, { target: { value: `${i + 1} Road` } }));
    await click('Send it out');
    await waitFor(() => expect(here()).toBe('/jobs/j1'));
    const cods = (path: string) => (api.to(`POST ${API}/${path}`)[0]!.body as { stops: Array<{ kind: string; cod: number }> }).stops.map((s) => [s.kind, s.cod]);
    expect(cods('quote')).toEqual([['pickup', 0], ['drop', 250]]);
    expect(cods('jobs')).toEqual([['pickup', 0], ['drop', 0]]);
    expect(api.to(`POST ${API}/quote`)[0]!.body).toMatchObject({ dueAt: expect.stringMatching(/Z$/) as unknown });
  });

  it('checks the stops', () => {
    const stop = (more: object) => ({ kind: 'drop', name: 'A', phone: '', address: 'B', pincode: '', lat: '', lng: '', cod: '', note: '', ...more });
    expect(checkForm(jobSchema, { stops: [stop({}), stop({ lat: '26' })] }).errors).toEqual({ stops: 'Start with a pickup and add a delivery.', 'stops.1.lng': 'Give latitude and longitude, or neither.' });
    expect(checkForm(jobSchema, { stops: [stop({ kind: 'pickup', lat: '26', lng: '80' }), stop({})] }).errors).toEqual({});
  });
});

describe('one delivery', () => {
  const visit = (values: Record<string, unknown>, more: object = {}, routes: object = {}, role: 'admin' | 'member' = 'admin') => open(Jobs, 'jobs/j1', { [`GET ${API}/jobs/j1`]: page(values, more), ...routes }, role);

  it('gets a rider, or the nearest is asked', async () => {
    const offers = [rec('f1', { status: 'declined', pay: 40 }, { rider: 'Asha' })];
    const { api } = visit({ ready: false, note: '' }, { offers }, { [`POST ${API}/jobs/j1/offer`]: {}, [`POST ${API}/jobs/j1/assign`]: refused('Ravi has too much to do.') });
    expect(await screen.findByText('Not packed yet')).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'Who was asked' })).getByText('Asha')).toBeInTheDocument();
    expect(screen.getByText('4711')).toBeInTheDocument();
    await click('Ask the nearest');
    await waitFor(() => expect(api.to(`POST ${API}/jobs/j1/offer`)).toHaveLength(1));
    await pick(/^Rider/, 'Ravi Kumar');
    await click('Give it to them');
    expect(await screen.findByText('Ravi has too much to do.')).toBeInTheDocument();
    api.set(`POST ${API}/jobs/j1/assign`, {});
    api.set(`GET ${API}/jobs/j1`, page({ status: 'assigned', rider: 'r1', riderName: 'Ravi Kumar', trackUrl: 'https://fleet.test/t/acme/x' }));
    await click('Give it to them');
    await click('Take it back');
    await waitFor(() => expect(api.to(`POST ${API}/jobs/j1/assign`).at(-1)!.body).toEqual({}));
    expect(screen.getByRole('link', { name: 'Open it' })).toHaveAttribute('href', 'https://fleet.test/t/acme/x');
  });

  it('is finished by the team, and called off', async () => {
    const { api } = visit({ status: 'picked-up', rider: 'r1' }, {}, { [`POST ${API}/stops/s1`]: {}, [`POST ${API}/stops/s2`]: refused('Pick up at Casa first.'), [`POST ${API}/jobs/j1/cancel`]: refused('This job is over.') });
    await click('It is picked up');
    await waitFor(() => expect(api.to(`POST ${API}/stops/s1`)[0]!.body).toEqual({ status: 'done' }));
    await click('It is delivered');
    await pick(/^Paid by/, 'UPI');
    const dialog = within(screen.getByRole('dialog'));
    dialog.getByRole('button', { name: 'It is delivered' }).click();
    expect(await screen.findByText('Pick up at Casa first.')).toBeInTheDocument();
    api.set(`POST ${API}/stops/s2`, {});
    dialog.getByRole('button', { name: 'It is delivered' }).click();
    await gone();
    expect(api.to(`POST ${API}/stops/s2`).at(-1)!.body).toMatchObject({ status: 'done', method: 'upi', collected: 250 });

    (await screen.findAllByRole('button', { name: 'It failed' }))[1]!.click();
    await screen.findByRole('dialog');
    type(/^Why/, 'Nobody home');
    within(screen.getByRole('dialog')).getByRole('button', { name: 'It failed' }).click();
    await gone();
    expect(api.to(`POST ${API}/stops/s2`).at(-1)!.body).toEqual({ status: 'failed', why: 'Nobody home' });

    await click('It is delivered');
    await click('Cancel');
    await gone();
    (await screen.findAllByRole('button', { name: 'It failed' }))[0]!.click();
    await click('Cancel');
    await gone();
    await click('Call it off');
    await screen.findByRole('dialog');
    await click('Call it off');
    await waitFor(() => expect(api.to(`POST ${API}/jobs/j1/cancel`)).toHaveLength(1));
    api.set(`POST ${API}/jobs/j1/cancel`, {});
    await click('Call it off');
    await gone();
    await click('Call it off');
    await click('Cancel');
    await gone();
  });

  it('goes out again when it failed', async () => {
    const stops = [pickup({ status: 'done', doneAt: '2026-12-24T10:00:00Z' }), drop({ status: 'failed', why: 'Refused' })];
    const { api } = visit({ status: 'failed', why: 'Refused', late: true, dueAt: '2026-12-24T10:00:00Z', rating: 4, ratingNote: 'Quick' }, { stops }, { [`POST ${API}/jobs/j1/again`]: {} }, 'member');
    expect(await screen.findByText('4 of 5 Quick')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Call it off' })).not.toBeInTheDocument();
    await click('Send it again');
    await waitFor(() => expect(api.to(`POST ${API}/jobs/j1/again`)).toHaveLength(1));
  });
});

describe('the map', () => {
  const Map = custom.map!;
  it('shows riders and stops where they are', async () => {
    const stops = [{ id: 's1', job: 'j1', name: 'Casa', kind: 'pickup', lat: 26.85, lng: 80.95 }, { id: 's2', job: 'j1', name: 'Ida', kind: 'drop', lat: 26.87, lng: 80.96 }];
    open(Map, 'map', { [`GET ${API}/map`]: { riders: [rider({ lat: 26.86 })], stops } });
    expect(await screen.findByRole('link', { name: 'Ravi Kumar' })).toHaveAttribute('href', 'https://www.google.com/maps/search/?api=1&query=26.86,80.95');
    within(screen.getByRole('table', { name: 'Stops to come' })).getAllByRole('row')[2]!.click();
    await waitFor(() => expect(here()).toBe('/jobs/j1'));
  });

  it('says when there is nothing, and keeps north up', async () => {
    const { api, unmount } = open(Map, 'map', { [`GET ${API}/map`]: { riders: [], stops: [] } });
    expect(await screen.findByText(/^Nobody is on duty, and/)).toBeInTheDocument();
    unmount();
    api.set(`GET ${API}/map`, { riders: [rider()], stops: [] });
    const [south, north] = sheet([{ id: 'a', label: 'a', kind: 'drop', lat: 26.8, lng: 80.9 }, { id: 'b', label: 'b', kind: 'drop', lat: 26.9, lng: 80.9 }]);
    expect(north!.y).toBeLessThan(south!.y);
    expect(sheet([])).toEqual([]);
    open(Map, 'map', { [`GET ${API}/map`]: { riders: [rider()], stops: [] } });
    expect(await screen.findByRole('table', { name: 'Riders on duty' })).toBeInTheDocument();
  });
});

describe('settling', () => {
  const Settlements = custom.settlements!;
  const board = { live: [], done: [], riders: [rider(), rider({ id: 'r2', name: 'Asha', cash: 0 })] };
  const settled = list(rec('t1', { rider: 'r1', name: 'Ravi Kumar', from: '2026-12-01', until: '2026-12-07', jobs: 9, earned: 400, cashIn: 1200 }));
  const earnings = list(rec('e1', { rider: 'r1', status: 'open', amount: 50 }), rec('e2', { rider: 'r1', status: 'settled', amount: 70 }), rec('e3', { rider: 'r2', status: 'settled', amount: 5 }));
  const routes = { [`GET ${API}/board`]: board, [`GET ${M}/settlements`]: settled, [`GET ${M}/earnings`]: earnings };

  it('pays what is open and takes the cash in', async () => {
    const { api } = open(Settlements, 'settlements', { ...routes, [`POST ${API}/riders/r1/settle`]: refused('There is nothing to settle.') });
    expect(await screen.findByText('Choose a rider to settle with them.')).toBeInTheDocument();
    expect(await screen.findByText('2026-12-01 to 2026-12-07')).toBeInTheDocument();
    await pick('Rider', 'Ravi Kumar');
    expect(await screen.findByText('₹50.00')).toBeInTheDocument();
    type(/^Cash handed in/, '91');
    await click('Settle');
    expect(await screen.findByText('Use 0 to ₹90.00.')).toBeInTheDocument();
    type(/^Cash handed in/, '90');
    await click('Settle');
    expect(await screen.findByText('There is nothing to settle.')).toBeInTheDocument();
    const slow = late({});
    api.set(`POST ${API}/riders/r1/settle`, slow.route);
    await click('Settle');
    slow.come();
    await waitFor(() => expect(api.to(`GET ${API}/board`).length).toBeGreaterThan(1));
    expect(api.to(`POST ${API}/riders/r1/settle`).at(-1)!.body).toEqual({ cashIn: 90 });
    await pick('Rider', 'Asha');
    expect(await screen.findByText('Nothing settled yet.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Settle' })).not.toBeInTheDocument();
    await pick('Rider', 'Choose a rider');
    expect(here()).toBe('/settlements');
  });
});
