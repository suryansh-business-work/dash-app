import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { generateSchema, holdSchema, Inventory, noteSchema, positions } from '../Inventory.tsx';
import { Matching } from '../Matching.tsx';
import { quoteSchema, Quotes } from '../Quotes.tsx';
import { API, click, dialog, here, inventory, list, M, open, pick, press, quote, record, rows, type, unit } from './fixtures.tsx';

const INV = `GET ${API}/inventory`;

describe('the stacking plan', () => {
  it('reads the units of a floor', () => {
    expect(positions('apartment | 2bhk | 800 | east | corner\n\nshop')).toEqual([
      { kind: 'apartment', configuration: '2bhk', carpetArea: 800, facing: 'east', corner: true },
      { kind: 'shop', configuration: '', carpetArea: 0, facing: '', corner: false },
    ]);
    expect(checkForm(generateSchema, { floorFrom: '3', floorTo: '1', positions: 'shop' }).errors).toMatchObject({
      floorTo: 'Use the first floor or one above it', positions: 'Write kind | configuration | carpet area on every line, with an area above 0.',
    });
    expect(checkForm(generateSchema, { floorFrom: '1', floorTo: '1', positions: Array(41).fill('shop | | 10').join('\n') }).errors).toMatchObject({ positions: 'Use at most 40 units on a floor.' });
    expect(checkForm(holdSchema, { buyer: '', hours: '0' }).errors).toMatchObject({ buyer: 'Choose the buyer it is held for.', hours: 'Hold for at least 1 hour' });
    expect(checkForm(noteSchema, { note: '' }).errors).toMatchObject({ note: 'Say why, for the team.' });
  });

  it('shows the floors and holds a unit for a buyer', async () => {
    const { api } = open(Inventory, 'inventory', { [INV]: inventory(), [`POST ${API}/units/u1/hold`]: {} });
    fireEvent.click(await screen.findByRole('button', { name: 'A-101 2bhk available' }));
    expect(screen.getByText('Ground')).toBeInTheDocument();
    click('Hold');
    const d = await dialog();
    await pick('For buyer', 'Asha Rao');
    fireEvent.click(d.getByRole('button', { name: 'Hold' }));
    await waitFor(() => expect(api.to(`POST ${API}/units/u1/hold`)[0]!.body).toMatchObject({ buyer: 'b1', hours: 48 }));
    expect(api.to(INV)[0]!.query.get('project')).toBe('p1');
    click('Cost sheet');
    expect(here()).toBe('/quotes/new?unit=u1');
  });

  it('finds buyers for a unit and takes it off sale with a note', async () => {
    const { api } = open(Inventory, 'inventory?project=p1', { [INV]: inventory(), [`POST ${API}/units/u1/block`]: {} });
    await press('A-101 2bhk available');
    click('Take off sale');
    type(/^Note/, 'Owner keeps it');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Take off sale' }));
    await waitFor(() => expect(api.to(`POST ${API}/units/u1/block`)[0]!.body).toEqual({ note: 'Owner keeps it' }));
    click('Find buyers');
    expect(here()).toBe('/matching?unit=u1');
  });

  it('releases a held unit, shows who holds it and opens its booking', async () => {
    const held = unit({ status: 'held', who: 'Asha Rao', holdUntil: '2027-01-01T10:00:00Z', holdNote: 'Wants east', booking: 'bk1' });
    const { api } = open(Inventory, 'inventory', { [INV]: inventory([held], { counts: { held: 1 }, worth: {} }), [`POST ${API}/units/u1/release`]: {} });
    await press('A-101 2bhk held');
    expect(screen.getByText(/^For Asha Rao until/)).toBeInTheDocument();
    expect(screen.getByText('Wants east')).toBeInTheDocument();
    click('Release');
    await waitFor(() => expect(api.to(`POST ${API}/units/u1/release`)).toHaveLength(1));
    click('Open the booking');
    expect(here()).toBe('/bookings/bk1');
  });

  it('shows a sold unit without steps, and closes it', async () => {
    const sold = unit({ status: 'sold', configuration: '', facing: '', who: 'Asha' });
    const odd = unit({ id: 'u9', number: 'A-109', status: 'odd' });
    open(Inventory, 'inventory', { [INV]: inventory([sold], { towers: [{ name: '', floors: [{ floor: 1, units: [sold, odd] }] }] }) });
    await press('A-101 apartment sold');
    expect(screen.getAllByText('Units')).toHaveLength(2);
    expect(screen.queryByRole('button', { name: 'Hold' })).toBeNull();
    click('Close');
    expect(screen.queryByText('Unit A-101')).toBeNull();
  });

  it('makes units floor by floor', async () => {
    const { api } = open(Inventory, 'inventory', { [INV]: inventory([], { total: 0, counts: {}, project: { id: 'p1', name: 'S', code: 'S', towers: [] } }), [`POST ${API}/units/generate`]: { made: 20, skipped: 2 } });
    expect(await screen.findByText('No units yet. Make them floor by floor.')).toBeInTheDocument();
    click('Make units');
    type(/^Tower/, 'B');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Make units' }));
    await waitFor(() => expect(api.to(`POST ${API}/units/generate`)[0]!.body).toMatchObject({ project: 'p1', tower: 'B', floorFrom: 1, floorTo: 10 }));
    expect(await screen.findByText('20 units made, 2 were there already.')).toBeInTheDocument();
  });

  it('makes units in a tower of the project, and says so plainly', async () => {
    const { api } = open(Inventory, 'inventory', { [INV]: inventory(), [`POST ${API}/units/generate`]: { made: 4, skipped: 0 } });
    await press('Make units');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Make units' }));
    expect(await screen.findByText('4 units made.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/units/generate`)[0]!.body).toMatchObject({ tower: 'A' });
  });

  it('asks for a project first, and moves to another', async () => {
    open(Inventory, 'inventory', { [`GET ${M}/projects`]: list() });
    expect(await screen.findByText('Add a project first.')).toBeInTheDocument();
  });

  it('changes the project', async () => {
    open(Inventory, 'inventory', { [INV]: inventory(), [`GET ${M}/projects`]: list(record('p1', { name: 'Skyline' }), record('p2', { name: 'Lake' })) });
    await pick('Project', 'Lake');
    expect(here()).toBe('/inventory?project=p2');
  });
});

describe('matching', () => {
  it('asks for a buyer or a unit', async () => {
    open(Matching, 'matching');
    expect(await screen.findByText('Choose a buyer or a unit.')).toBeInTheDocument();
    await pick('Buyer', 'Asha Rao');
    expect(here()).toBe('/matching?buyer=b1');
    await pick('Unit on sale', 'A-101');
    expect(here()).toBe('/matching?unit=u1');
  });

  it('adds a buyer that is not listed and matches them', async () => {
    const { api } = open(Matching, 'matching', { [`POST ${M}/buyers`]: record('b9', { name: 'Meena' }), [`GET ${API}/match/buyer/b9`]: { buyer: { id: 'b9', name: 'Meena' }, matches: [] } });
    await screen.findByText('Choose a buyer or a unit.');
    await pick('Buyer', '+ Add new buyer');
    const d = await dialog();
    fireEvent.click(d.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await pick('Buyer', '+ Add new buyer');
    const again = await dialog();
    fireEvent.change(again.getByRole('textbox', { name: /Name/ }), { target: { value: 'Meena' } });
    fireEvent.click(again.getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(here()).toBe('/matching?buyer=b9'));
    expect(api.to(`POST ${M}/buyers`)[0]!.body).toMatchObject({ values: { name: 'Meena', stage: 'new' } });
  });

  it('ranks units for a buyer', async () => {
    const m = { id: 'u1', score: 80, why: ['In budget'], number: 'A-101', project: 'Skyline', projectId: 'p1', tower: 'A', floor: 1, configuration: '2bhk', kind: 'apartment', carpetArea: 800, facing: '', price: 1, status: 'available' };
    open(Matching, 'matching?buyer=b1', { [`GET ${API}/match/buyer/b1`]: { buyer: { id: 'b1', name: 'Asha' }, matches: [m, { ...m, id: 'u2', score: 50 }, { ...m, id: 'u3', score: 10 }] } });
    expect(await screen.findByText('Units for Asha')).toBeInTheDocument();
    expect(screen.getByText('80%')).toBeInTheDocument();
    fireEvent.click(screen.getAllByRole('button', { name: 'Cost sheet' })[0]!);
    expect(here()).toBe('/quotes/new?unit=u1&buyer=b1');
  });

  it('ranks buyers for a unit', async () => {
    const b = { id: 'b1', score: 90, why: ['Wants 2BHK'], name: 'Asha', phone: '98', email: '', stage: 'new', budgetMax: 1, assignedTo: '' };
    open(Matching, 'matching?unit=u1', { [`GET ${API}/match/unit/u1`]: { unit: { id: 'u1', number: 'A-101', price: 1 }, matches: [b] } });
    expect(await screen.findByText('Buyers for A-101')).toBeInTheDocument();
    click('Cost sheet');
    expect(here()).toBe('/quotes/new?unit=u1&buyer=b1');
    await pick('Unit on sale', 'A-101');
  });
});

describe('cost sheets', () => {
  it('need a unit and a reason for a discount', () => {
    expect(checkForm(quoteSchema, { unit: '', discount: '500' }).errors).toEqual({ unit: 'Choose the unit.', discountReason: 'Say why there is a discount.' });
    expect(checkForm(quoteSchema, { unit: 'u1', discount: '' }).value).toMatchObject({ discount: 0 });
  });

  it('are listed and opened', async () => {
    open(Quotes, 'quotes');
    fireEvent.click(await screen.findByText('CS-SKY-0001'));
    expect(here()).toBe('/quotes/q1');
    open(Quotes, 'quotes');
    await press('New cost sheet');
    expect(here()).toBe('/quotes/new');
  });

  it('are worked out, with optional charges, then saved', async () => {
    const preview = { rows, lines: [{ charge: 'c1', name: 'Club', part: 'agreement', optional: true, amount: 100, gst: 0 }, { charge: 'c2', name: 'Parking', part: 'agreement', optional: false, amount: 1, gst: 0 }], total: 9, discountPercent: 6, needsApproval: true, unitStatus: 'available' };
    const { api } = open(Quotes, 'quotes/new?unit=u1&buyer=b1', { [`POST ${API}/quotes/preview`]: preview, [`POST ${API}/quotes`]: quote() });
    expect(await screen.findByText('Choose a unit and work it out.')).toBeInTheDocument();
    type(/^Discount/, '5000');
    type(/^Why the discount/, 'Festival');
    click('Work it out');
    expect(await screen.findByText('The discount is 6%: an owner or admin approves it first.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/quotes/preview`)[0]!.body).toMatchObject({ unit: 'u1', buyer: 'b1', discount: 5000 });
    fireEvent.click(screen.getByRole('checkbox', { name: /Club/ }));
    click('Save cost sheet');
    await waitFor(() => expect(here()).toBe('/quotes/q1'));
    expect(api.to(`POST ${API}/quotes`)[0]!.body).toMatchObject({ leaveOut: ['c1'], discountReason: 'Festival' });
  });

  it('say when they cannot be worked out, and go back', async () => {
    open(Quotes, 'quotes/new', { [`POST ${API}/quotes/preview`]: { status: 422, body: { error: 'Choose a unit.' } } });
    await press('Work it out');
    expect(await screen.findByText('Choose a unit.')).toBeInTheDocument();
    click('Back');
    expect(here()).toBe('/quotes');
  });

  it('are sent and booked', async () => {
    const { api } = open(Quotes, 'quotes/q1', { [`GET ${API}/quotes/q1`]: quote({ discountReason: 'Festival' }), [`POST ${API}/quotes/q1/send`]: quote() });
    await press('Send to the buyer');
    await waitFor(() => expect(api.to(`POST ${API}/quotes/q1/send`)).toHaveLength(1));
    expect(screen.getByText('Discount: Festival')).toBeInTheDocument();
    click('Book');
    expect(here()).toBe('/bookings/new?quote=q1');
  });

  it('with a big discount wait for an owner', async () => {
    const { api } = open(Quotes, 'quotes/q1', { [`GET ${API}/quotes/q1`]: quote({ status: 'approval', validUntil: '' }, { unit: null, buyer: null }), [`POST ${API}/quotes/q1/approve`]: {}, [`POST ${API}/quotes/q1/reject`]: {} });
    await press('Approve the discount');
    click('Refuse');
    await waitFor(() => expect(api.to(`POST ${API}/quotes/q1/reject`)).toHaveLength(1));
    expect(screen.queryByRole('button', { name: 'Book' })).toBeNull();
    click('Back');
    expect(here()).toBe('/quotes');
  });

  it('with a big discount are not approved by a member', async () => {
    open(Quotes, 'quotes/q1', { [`GET ${API}/quotes/q1`]: quote({ status: 'approval' }) }, 'member');
    expect(await screen.findByText('Cost sheet CS-SKY-0001')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Approve the discount' })).toBeNull();
    expect(record('x', {}).id).toBe('x');
  });
});
