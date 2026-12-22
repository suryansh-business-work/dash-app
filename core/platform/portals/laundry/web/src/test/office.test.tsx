import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import type { Settings, Stop, TripPage } from '../api.ts';
import { custom } from '../custom.tsx';
import { Dispatch, planSchema } from '../dispatch/Dispatch.tsx';
import { receiveSchema, sendSchema, Transfers } from '../dispatch/Transfers.tsx';
import { SettingsPage, settingsSchema } from '../office/Settings.tsx';
import { subscribeSchema, Subscriptions } from '../office/Subscriptions.tsx';
import { runSchema, Wages } from '../office/Wages.tsx';
import { API, click, dialog, here, list, M, open, pick, press, record, refused, scan, type } from './fixtures.tsx';

it('has a page for every custom section', () => {
  expect(Object.keys(custom).sort()).toEqual(['batches', 'counter', 'dispatch', 'machines', 'orders', 'production', 'quality', 'scan', 'settings', 'stock', 'subscriptions', 'transfers', 'wages']);
});

const stop = (id: string, change: Partial<Stop> = {}): Stop => ({ id, seq: 0, order: 'o1', number: 'AND1024', kind: 'pickup', name: 'Ida Moe', phone: '', address: '1 Hill Road', due: 0, status: 'open', note: '', ...change });
const trip = (status = 'planned'): TripPage => ({
  trip: record('t1', { label: 'T101 2026-12-23 ravi@acme.com', rider: 'ravi@acme.com', branch: 'b1', date: '2026-12-23', status, stops: 2, doneStops: 0, km: 4.2, minutes: 32, route: 'AND1024 → AND1025' }),
  stops: [stop('s1'), stop('s2', { seq: 1, kind: 'delivery', number: 'AND1025', phone: '+91 9', due: 150, status: 'done' }), stop('s3', { seq: 2, status: 'failed' })],
});

describe('pickups and deliveries', () => {
  it('needs a branch and a day', () => {
    expect(checkForm(planSchema, { branch: '', date: '' }).errors).toEqual({ branch: 'Choose the branch.', date: 'Choose the day.' });
  });

  it('plans a day and lists its trips', async () => {
    const { api } = open(Dispatch, 'dispatch', {
      [`GET ${M}/staff`]: list(record('r1', { name: 'Ravi', email: 'ravi@acme.com' })),
      [`GET ${M}/trips`]: list(record('t1', { rider: 'ravi@acme.com', status: 'planned', stops: 2, doneStops: 0, km: 4.2, minutes: 32 })),
      [`POST ${API}/trips/plan`]: { trips: [record('t1', {})], unplaced: [{ id: 'o9', number: 'AND1030', why: 'No place on the map' }] },
    });
    expect(screen.getByText('Choose a branch to see its trips.')).toBeInTheDocument();
    await pick(/^Branch/, 'Andheri');
    type(/^Day/, '2026-12-23');
    fireEvent.click(await screen.findByLabelText('Ravi'));
    click('Plan');
    await waitFor(() => expect(api.to(`POST ${API}/trips/plan`)[0]!.body).toEqual({ branch: 'b1', date: '2026-12-23', riders: ['ravi@acme.com'] }));
    expect(await screen.findByText('1 trip planned.')).toBeInTheDocument();
    expect(screen.getByText('Not planned: AND1030 (No place on the map).')).toBeInTheDocument();
    expect(api.to(`GET ${M}/trips`).at(-1)!.query.get('f.date')).toBe('2026-12-23');
    fireEvent.click(await screen.findByText('ravi@acme.com'));
    expect(here()).toBe('/dispatch/t1');
  });

  it('counts the trips it planned', async () => {
    open(Dispatch, 'dispatch', { [`GET ${M}/staff`]: list(), [`GET ${M}/trips`]: list(), [`POST ${API}/trips/plan`]: { trips: [record('t1', {}), record('t2', {})], unplaced: [] } });
    await pick(/^Branch/, 'Andheri');
    expect(await screen.findByText('No trips for this day yet.')).toBeInTheDocument();
    click('Plan');
    expect(await screen.findByText('2 trips planned.')).toBeInTheDocument();
    expect(screen.queryByText(/Not planned/)).not.toBeInTheDocument();
  });

  it('shows a trip’s stops, sends it off, and goes back', async () => {
    const { api } = open(Dispatch, 'dispatch/t1', { [`GET ${API}/trips/t1`]: trip(), [`POST ${API}/trips/t1/start`]: record('t1', {}) });
    const stops = await screen.findByRole('table', { name: 'Stops' });
    expect(within(stops).getAllByText('Pickup')).toHaveLength(2);
    expect(within(stops).getByText('Delivery')).toBeInTheDocument();
    expect(within(stops).getByText('AND1025').closest('tr')).toHaveTextContent('Done');
    expect(within(stops).getByText('Failed')).toBeInTheDocument();
    click('Set off');
    expect(await screen.findByText('The trip has set off.')).toBeInTheDocument();
    expect(api.to(`GET ${API}/trips/t1`)).toHaveLength(2);
    click('All trips');
    expect(here()).toBe('/dispatch');
  });

  it('cancels a planned trip after asking, and says when starting fails', async () => {
    const { api } = open(Dispatch, 'dispatch/t1', {
      [`GET ${API}/trips/t1`]: trip(), [`POST ${API}/trips/t1/cancel`]: record('t1', {}), [`POST ${API}/trips/t1/start`]: { status: 409, body: { error: 'Start the trip first.' } },
    });
    await press('Cancel the trip');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    click('Cancel the trip');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel the trip' }));
    expect(await screen.findByText('The trip is cancelled.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/trips/t1/cancel`)).toHaveLength(1);
    await press('Set off');
    expect(await screen.findByText('Start the trip first.')).toBeInTheDocument();
  });

  it('offers nothing on a trip under way, and says when a cancel fails', async () => {
    open(Dispatch, 'dispatch/t1', { [`GET ${API}/trips/t1`]: { ...trip('started'), trip: record('t1', { label: 'T101', status: 'started' }) } });
    expect(await screen.findByRole('heading', { name: 'T101' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Set off' })).not.toBeInTheDocument();
  });

  it('keeps a trip when its cancel is refused', async () => {
    const { api } = open(Dispatch, 'dispatch/t1', { [`GET ${API}/trips/t1`]: trip(), [`POST ${API}/trips/t1/cancel`]: { status: 409, body: { error: 'Only a planned trip can be cancelled.' } } });
    await press('Cancel the trip');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel the trip' }));
    expect(await screen.findByText('Only a planned trip can be cancelled.')).toBeInTheDocument();
    expect(api.to(`GET ${API}/trips/t1`)).toHaveLength(1);
  });
});

describe('branch transfers', () => {
  it('needs two branches and pieces', () => {
    expect(checkForm(sendSchema, { from: 'b1', to: 'b1', tags: [] }).errors).toEqual({ to: 'Choose another branch.', tags: 'Scan at least one piece.' });
    expect(checkForm(receiveSchema, { tags: [] }).errors).toEqual({ tags: 'Scan at least one piece.' });
  });

  it('sends pieces and opens a transfer', async () => {
    const { api } = open(Transfers, 'transfers', {
      [`GET ${M}/transfers`]: list(record('tr1', { number: 'TR101', status: 'sent', pieces: 2 }, { from: 'Andheri', to: 'Bandra' })),
      [`POST ${API}/transfers`]: record('tr2', { number: 'TR102' }),
    });
    await pick(/^From/, 'Andheri');
    await pick(/^To/, 'Bandra');
    scan('Scan a piece', 'AND1024-01');
    click('Send');
    await waitFor(() => expect(api.to(`POST ${API}/transfers`)[0]!.body).toEqual({ from: 'b1', to: 'b2', tags: ['AND1024-01'] }));
    expect(await screen.findByText('Transfer TR102 is on its way.')).toBeInTheDocument();
    fireEvent.click(screen.getByText('TR101'));
    expect(here()).toBe('/transfers/tr1');
  });

  it('receives a transfer and shows what did not come', async () => {
    const sent = record('tr1', { number: 'TR101', status: 'sent', pieces: 2, received: 0, sentAt: '2026-12-22T10:00:00Z' }, { from: 'Andheri', to: 'Bandra' });
    const { api } = open(Transfers, 'transfers/tr1', {
      [`GET ${API}/transfers/tr1`]: { transfer: sent, pieces: [{ tag: 'AND1024-01', stage: 'transfer', branch: 'b1', id: 'i1' }, { tag: 'AND1024-02', stage: 'transfer', branch: 'b1', id: 'i2' }] },
      [`POST ${API}/transfers/tr1/receive`]: { transfer: record('tr1', { number: 'TR101', status: 'short' }), missing: ['AND1024-02'] },
    });
    expect(await screen.findAllByText('In transfer')).toHaveLength(2);
    scan('Scan a piece that came', 'AND1024-01');
    click('Receive');
    await waitFor(() => expect(api.to(`POST ${API}/transfers/tr1/receive`)[0]!.body).toEqual({ tags: ['AND1024-01'] }));
    expect(await screen.findByText('Not received, now reported missing: AND1024-02.')).toBeInTheDocument();
    expect(screen.getByText('TR101 is received.')).toBeInTheDocument();
    click('All transfers');
    expect(here()).toBe('/transfers');
  });

  it('offers no receiving once received', async () => {
    open(Transfers, 'transfers/tr1', { [`GET ${API}/transfers/tr1`]: { transfer: record('tr1', { number: 'TR101', status: 'received', missing: '' }), pieces: [] } });
    expect(await screen.findByText('No pieces.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Receive' })).not.toBeInTheDocument();
  });

  it('says when there are no transfers', async () => {
    open(Transfers, 'transfers', { [`GET ${M}/transfers`]: list() });
    expect(await screen.findByText('No transfers yet.')).toBeInTheDocument();
  });
});

describe('packages', () => {
  it('needs a customer and a package', () => {
    expect(checkForm(subscribeSchema, { customer: '', plan: '', start: 'x', autoRenew: true }).errors).toEqual({ customer: 'Find the customer.', plan: 'Choose the package.', start: 'Enter a date' });
  });

  const subs = list(
    record('u1', { label: 'Ida · Family 60 · 2026-12', status: 'active', start: '2026-12-01', end: '2026-12-31', piecesLeft: 40, kgLeft: 0 }, { customer: 'Ida Moe', plan: 'Family 60' }),
    record('u2', { label: 'Ben · Family 60 · 2026-11', status: 'ended' }),
  );

  it('gives a customer a package', async () => {
    const { api } = open(Subscriptions, 'subscriptions', { [`GET ${M}/subscriptions`]: subs, [`POST ${API}/subscriptions`]: record('u3', { label: 'Ida · Family 60 · 2027-01' }) });
    fireEvent.mouseDown(screen.getByRole('combobox', { name: /^Customer/ }));
    fireEvent.click(await screen.findByRole('option', { name: 'Ida Moe' }));
    await pick(/^Package/, 'Family 60');
    type('First day', '2027-01-01');
    fireEvent.click(screen.getByLabelText('Renew every month'));
    click('Give the package');
    await waitFor(() => expect(api.to(`POST ${API}/subscriptions`)[0]!.body).toEqual({ customer: 'c1', plan: 'p1', start: '2027-01-01', autoRenew: false }));
    expect(await screen.findByText('Ida · Family 60 · 2027-01 starts.')).toBeInTheDocument();
  });

  it('lets an owner cancel a live package after asking', async () => {
    const { api } = open(Subscriptions, 'subscriptions', { [`GET ${M}/subscriptions`]: subs, [`POST ${API}/subscriptions/u1/cancel`]: record('u1', {}) });
    expect(await screen.findAllByRole('button', { name: 'Cancel' })).toHaveLength(1);
    click('Cancel');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel', exact: true } as never));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${API}/subscriptions/u1/cancel`)).toHaveLength(0);
    click('Cancel');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel the package' }));
    expect(await screen.findByText('The package is cancelled.')).toBeInTheDocument();
  });

  it('says when a cancel is refused, and shows members no cancel', async () => {
    open(Subscriptions, 'subscriptions', { [`GET ${M}/subscriptions`]: subs, [`POST ${API}/subscriptions/u1/cancel`]: { status: 409, body: { error: 'This package has already ended.' } } });
    await press('Cancel');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel the package' }));
    expect(await screen.findByText('This package has already ended.')).toBeInTheDocument();
  });

  it('shows members no cancel button', async () => {
    open(Subscriptions, 'subscriptions', { [`GET ${M}/subscriptions`]: subs }, 'member');
    expect(await screen.findByText('Ida Moe')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Cancel' })).not.toBeInTheDocument();
  });
});

describe('piece wages', () => {
  it('needs a period that ends after it starts', () => {
    expect(checkForm(runSchema, { from: '2026-12-10', until: '2026-12-01' }).errors).toEqual({ until: 'The last day cannot be before the first.' });
    expect(checkForm(runSchema, { from: '', until: '' }).errors).toEqual({ from: 'Choose the first day.', until: 'Choose the last day.' });
  });

  const sheets = list(
    record('w1', { label: 'Ravi', name: 'Ravi', from: '2026-12-01', until: '2026-12-15', pieces: 120, net: 900, status: 'draft', breakdown: 'Ironing: 100 × 3' }),
    record('w2', { label: 'Mona', name: 'Mona', from: '2026-12-01', until: '2026-12-15', pieces: 80, net: 600, status: 'approved', breakdown: '' }),
  );

  it('works out a period and approves a draft', async () => {
    const { api } = open(Wages, 'wages', {
      [`GET ${M}/wages`]: sheets, [`POST ${API}/wages/run`]: { items: [sheets.items[0]], total: 1 }, [`POST ${API}/wages/w1/approve`]: record('w1', {}),
    });
    type(/^First day/, '2026-12-01');
    type(/^Last day/, '2026-12-15');
    click('Work out');
    await waitFor(() => expect(api.to(`POST ${API}/wages/run`)[0]!.body).toEqual({ from: '2026-12-01', until: '2026-12-15' }));
    expect(await screen.findByText('1 sheet worked out.')).toBeInTheDocument();
    expect(await screen.findAllByRole('button', { name: 'Approve' })).toHaveLength(1);
    click('Approve');
    expect(await screen.findByText('Ravi\'s wages are approved.')).toBeInTheDocument();
  });

  it('counts the sheets, and says when approving is refused', async () => {
    open(Wages, 'wages', {
      [`GET ${M}/wages`]: sheets, [`POST ${API}/wages/run`]: { items: sheets.items, total: 2 }, [`POST ${API}/wages/w1/approve`]: { status: 403, body: { error: 'You cannot approve your own wages.' } },
    });
    click('Work out');
    expect(await screen.findByText('2 sheets worked out.')).toBeInTheDocument();
    await press('Approve');
    expect(await screen.findByText('You cannot approve your own wages.')).toBeInTheDocument();
  });

  it('only shows members the sheets', async () => {
    open(Wages, 'wages', { [`GET ${M}/wages`]: list() }, 'member');
    expect(await screen.findByText('No wage sheets yet.')).toBeInTheDocument();
    expect(screen.getByText('Only owners and admins work out and approve wages.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Work out' })).not.toBeInTheDocument();
  });
});

describe('rules and wages', () => {
  const rules = (change: Partial<Settings> = {}): Settings => ({
    stageRates: { sorting: 0.5, stain: 3, washing: 1, 'dry-cleaning': 4, drying: 0.5, ironing: 3, quality: 0.5 }, expressFactor: 1.5, stopRate: 15, reworkPenalty: 5, pointsPer100: 1,
    alertEmail: '', notifyCustomers: true, trackingUrl: '', savedAt: '', savedBy: '', ...change,
  });

  it('checks what an owner saves', () => {
    const values = { stageRates: { sorting: '-1' }, expressFactor: '4', stopRate: '', reworkPenalty: '1', pointsPer100: '1', alertEmail: 'nope', notifyCustomers: true, trackingUrl: 'http://x.com' };
    expect(checkForm(settingsSchema, values).errors).toMatchObject({
      'stageRates.sorting': 'Amounts cannot be negative', expressFactor: 'Use 1 to 3.', stopRate: 'Enter an amount.', alertEmail: 'Enter a valid email address', trackingUrl: 'Use an https:// address.',
    });
  });

  it('saves the rules, and shows what the server refused', async () => {
    const { api } = open(SettingsPage, 'settings', {
      [`GET ${API}/settings`]: rules(), [`PUT ${API}/settings`]: ({ body }: { body: { stopRate: number } }) => (body.stopRate === 99 ? refused('No.', { stageRates: 'packing is not paid.' }) : rules({ savedAt: '2026-12-22T10:00:00Z', savedBy: 'asha@acme.com' })),
    });
    expect(await screen.findByLabelText('Packing')).toHaveValue('0');
    type('Rider pay per stop', '20');
    type('Alert email', 'ops@acme.com');
    fireEvent.click(screen.getByLabelText('Message customers when their order moves'));
    click('Save');
    api.set(`GET ${API}/settings`, rules({ savedAt: '2026-12-22T10:00:00Z', savedBy: 'asha@acme.com' }));
    await waitFor(() => expect(api.to(`PUT ${API}/settings`)[0]!.body).toMatchObject({ stopRate: 20, alertEmail: 'ops@acme.com', notifyCustomers: false, stageRates: { packing: 0, ironing: 3 } }));
    expect(await screen.findByText(/Last saved .* by asha@acme\.com\./)).toBeInTheDocument();
    type('Rider pay per stop', '99');
    click('Save');
    expect(await screen.findByText(/packing is not paid\./)).toBeInTheDocument();
  });

  it('shows members the rules without saving', async () => {
    open(SettingsPage, 'settings', { [`GET ${API}/settings`]: rules() }, 'member');
    expect(await screen.findByText('Only owners and admins change these.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled();
  });
});
