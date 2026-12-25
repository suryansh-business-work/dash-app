import type { PortalDefinition } from '@dashapp/platform-ui';
import { answer, click, here, list, opener, pick, rec, refused, type } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import portal from '../../portal.json';
import { gone } from './fixtures.ts';
import { type Desk, daysText, hoursText, type PersonPage, stepsOf } from './it.ts';
import { ItDesk, ItPeople } from './ItDesk.tsx';
import { AccessRequests, Applications, ChangeRequests, Devices, Licences, PurchaseRequests } from './ItLists.tsx';

const O = '/api/o/acme';
const IT = `${O}/tech/it`;
const people = { items: [{ email: 'ida@acme.com', name: 'Ida Low' }, { email: 'bob@acme.com', name: '' }] };
const open = opener(portal as PortalDefinition, { [`GET ${IT}/people`]: people });

const laptop = rec('a1', { tag: 'LAP-1', name: 'Laptop 14', kind: 'laptop', status: 'in-stock', holder: null, currency: 'inr', cost: 90000 });
const held = rec('h1', { title: 'Laptop 14 (LAP-1)', kind: 'device', person: 'ida@acme.com', role: null, since: '2026-12-01T10:00:00Z', endsOn: null, endedAt: null, note: 'With charger', endNote: null });
const past = rec('h2', { title: 'GitHub', kind: 'access', person: 'bob@acme.com', role: 'editor', since: '2026-11-01T10:00:00Z', endsOn: '2026-11-30', endedAt: '2026-11-30T10:00:00Z', note: null, endNote: 'Broken key' });

test('the steps of a request and the words for days and hours', () => {
  const to = (module: string, status: string, boss: boolean, mine = false) => stepsOf(module, status, boss, mine).map((s) => s.to);
  expect(to('it-access', 'requested', true)).toEqual(['approved', 'rejected', 'withdrawn']);
  expect(to('it-access', 'requested', false)).toEqual([]);
  expect(to('it-access', 'approved', false, true)).toEqual(['withdrawn']);
  expect(to('it-purchases', 'ordered', false)).toEqual(['received']);
  expect(to('it-changes', 'approved', true)).toEqual(['done', 'failed', 'rolled-back', 'withdrawn']);
  expect(to('it-changes', 'done', true)).toEqual([]);
  expect([-2, 0, 1, 5].map(daysText)).toEqual(['2 days over', 'Today', 'Tomorrow', 'In 5 days']);
  expect([null, 3, 72].map(hoursText)).toEqual(['—', '3 hours', '3 days']);
});

test('a device is added, given, taken back, edited and deleted', async () => {
  const ITEM = `GET ${IT}/items/it-assets/a1`;
  const { api } = open(Devices, 'it-assets', {
    [`GET ${O}/m/it-assets`]: list(laptop), [ITEM]: { record: laptop, holdings: [past], canManage: false }, [`POST ${O}/m/it-assets`]: { status: 422, body: { error: 'Look again.', fields: { tag: 'Taken' } } },
    [`POST ${IT}/give`]: { holding: held }, [`POST ${IT}/holdings/h1/end`]: { holding: held }, [`PUT ${O}/m/it-assets/a1`]: laptop, [`DELETE ${O}/m/it-assets/a1`]: { status: 204 },
  }, 'member');
  await click('Add a device');
  type(/^Tag/, 'LAP-2');
  type(/^Make and model/, 'Laptop 16');
  expect(screen.queryByLabelText(/^Status/)).not.toBeInTheDocument();
  await click('Save');
  expect(await screen.findByText('Taken')).toBeInTheDocument();
  api.set(`POST ${O}/m/it-assets`, laptop);
  await click('Save');
  await gone();

  await click('LAP-1', 'cell');
  const drawer = await screen.findByRole('dialog', { name: 'Device' });
  expect(await within(drawer).findByText('bob@acme.com')).toBeInTheDocument();
  expect(within(drawer).getByText(/Broken key/)).toBeInTheDocument();
  await click('Give it to somebody');
  await click('Save');
  expect(await screen.findByText('Choose who gets it.')).toBeInTheDocument();
  type(/^Person/, 'ida@acme.com');
  api.set(ITEM, { record: { ...laptop, values: { ...laptop.values, status: 'assigned', holder: 'ida@acme.com' } }, holdings: [held, past], canManage: false });
  await click('Save');
  await waitFor(() => expect(api.to(`POST ${IT}/give`)[0]?.body).toEqual({ module: 'it-assets', item: 'a1', person: 'ida@acme.com', role: '', endsOn: '', note: '' }));

  await click('Take back');
  await pick('The device is now', 'In repair');
  await click('Cancel');
  await click('Yes, close');
  await click('Take back');
  await pick('The device is now', 'In repair');
  type('Note', 'Broken key');
  await click('Take it back');
  await waitFor(() => expect(api.to(`POST ${IT}/holdings/h1/end`)[0]?.body).toEqual({ status: 'repair', note: 'Broken key' }));

  await click('Edit');
  type(/^Place/, 'Pune');
  await click('Save');
  await waitFor(() => expect(api.to(`PUT ${O}/m/it-assets/a1`)[0]?.body).toMatchObject({ version: 1, values: { place: 'Pune', holder: 'ida@acme.com' } }));
  await click('Delete');
  await answer('Cancel');
  await gone('Delete it?');
  await click('Delete');
  await answer('Delete');
  await waitFor(() => expect(here()).toBe('/it-assets'));
}, 30_000);

test('what somebody still has is not deleted', async () => {
  open(Devices, 'it-assets?record=a1', { [`GET ${O}/m/it-assets`]: list(laptop), [`GET ${IT}/items/it-assets/a1`]: { record: laptop, holdings: [], canManage: true }, [`DELETE ${O}/m/it-assets/a1`]: refused('Somebody still has this.') });
  await click('Delete');
  await answer('Delete');
  expect(await screen.findByText('Somebody still has this.')).toBeInTheDocument();
  expect(here()).toBe('/it-assets?record=a1');
});

test('seats and access are given until a day; members only see who has access', async () => {
  const figma = rec('l1', { name: 'Figma', status: 'active', seats: 2, used: 0 });
  const github = rec('p1', { name: 'GitHub', forEveryone: true });
  const seats = open(Licences, 'it-licences?record=l1', { [`GET ${O}/m/it-licences`]: list(figma), [`GET ${IT}/items/it-licences/l1`]: { record: figma, holdings: [{ ...held, values: { ...held.values, kind: 'seat', endsOn: '2027-01-01' } }], canManage: false } }, 'member');
  await click('Give a seat');
  expect(await screen.findByLabelText('Only until')).toBeInTheDocument();
  expect(screen.queryByLabelText('Role')).not.toBeInTheDocument();
  await click('Cancel');
  await gone('Give a seat');
  await click('Take back');
  expect(screen.queryByLabelText('The device is now')).not.toBeInTheDocument();
  await click('Take it back');
  await waitFor(() => expect(seats.api.to(`POST ${IT}/holdings/h1/end`)[0]?.body).toEqual({ status: '', note: '' }));
  seats.unmount();

  const routes = { [`GET ${O}/m/it-apps`]: list(github), [`GET ${IT}/items/it-apps/p1`]: { record: github, holdings: [{ ...held, values: { ...held.values, kind: 'access' } }], canManage: false } };
  const plain = open(Applications, 'it-apps?record=p1', routes, 'member');
  expect(await screen.findByText('ida@acme.com')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Take back' })).not.toBeInTheDocument();
  plain.unmount();
  open(Applications, 'it-apps?record=p1', { ...routes, [`GET ${IT}/items/it-apps/p1`]: { record: github, holdings: [], canManage: true } });
  await click('Note who has access');
  expect(await screen.findByLabelText('Role')).toBeInTheDocument();
  await click('Cancel');
  await gone('Note who has access');
  await click('Edit');
  expect(screen.queryByRole('button', { name: 'More options' })).not.toBeInTheDocument();
  await click('Cancel');
  await gone('Edit application');
  await click('Close');
  await waitFor(() => expect(here()).toBe('/it-apps'));
}, 30_000);

const ask = (status: string, by = 'ida@acme.com') => rec('r1', { title: 'Access to GitHub for ida@acme.com', kind: 'access', application: 'application1', person: 'ida@acme.com', status, requestedBy: by }, { application: 'GitHub' });

test('access is asked for, decided on and carried out', async () => {
  const ONE = `GET ${O}/m/it-access/r1`;
  const STEP = `POST ${IT}/requests/it-access/r1`;
  const { api } = open(AccessRequests, 'it-access', {
    [`GET ${O}/m/it-access`]: list(ask('requested')), [ONE]: ask('requested'), [STEP]: refused('You cannot approve your own request.', 403), [`GET ${O}/m/it-apps`]: list(rec('p1', { name: 'GitHub' })),
    [`PUT ${O}/m/it-access/r1`]: ask('requested'), [`DELETE ${O}/m/it-access/r1`]: { status: 204 },
  });
  await click('Ask for access');
  expect(await screen.findByLabelText(/^What is needed/)).toBeInTheDocument();
  expect(screen.queryByLabelText(/^Request/)).not.toBeInTheDocument();
  await click('Cancel');
  await gone();
  await click('Access to GitHub for ida@acme.com', 'cell');
  expect(await screen.findByText('GitHub')).toBeInTheDocument();
  await click('Edit');
  await click('Cancel');
  await gone('Edit access request');
  await click('Reject');
  await answerIn('Reject');
  expect(await screen.findByText('Say why, so the others understand.')).toBeInTheDocument();
  await click('Cancel');
  await waitFor(() => expect(screen.queryByRole('dialog', { name: /^Reject/ })).not.toBeInTheDocument());
  await click('Approve');
  await answerIn('Approve');
  expect(await screen.findByText('You cannot approve your own request.')).toBeInTheDocument();
  api.set(STEP, { request: ask('approved') });
  api.set(ONE, ask('approved'));
  await answerIn('Approve');
  await waitFor(() => expect(api.to(STEP)[1]?.body).toEqual({ to: 'approved', note: '', version: 1 }));
  expect(await screen.findByRole('button', { name: 'It is done' })).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Delete' })).not.toBeInTheDocument();
}, 30_000);

/** Presses a button of the dialog on top, which has the name of the button under it. */
async function answerIn(name: string) {
  const dialogs = await screen.findAllByRole('dialog', { name: new RegExp(`^${name}`) });
  within(dialogs.at(-1)!).getByRole('button', { name }).click();
}

test('whoever asked takes a request back, and deletes one that was not approved', async () => {
  const mine = open(PurchaseRequests, 'it-purchases?record=r1', { [`GET ${O}/m/it-purchases`]: list(), [`GET ${O}/m/it-purchases/r1`]: ask('approved', 'asha@acme.com'), [`POST ${IT}/requests/it-purchases/r1`]: {} }, 'member');
  await click('Take the request back');
  await answerIn('Take the request back');
  await waitFor(() => expect(mine.api.to(`POST ${IT}/requests/it-purchases/r1`)[0]?.body).toEqual({ to: 'withdrawn', note: '', version: 1 }));
  mine.unmount();
  const { api } = open(ChangeRequests, 'it-changes?record=r1', { [`GET ${O}/m/it-changes`]: list(), [`GET ${O}/m/it-changes/r1`]: ask('rejected'), [`DELETE ${O}/m/it-changes/r1`]: { status: 204 } });
  await click('Delete');
  await answer('Delete');
  await waitFor(() => expect(api.to(`DELETE ${O}/m/it-changes/r1`)).toHaveLength(1));
  await waitFor(() => expect(here()).toBe('/it-changes'));
}, 30_000);

const line = { module: 'it-access', id: 'r1', title: 'Access to GitHub', status: 'requested', kind: 'access', by: 'ida@acme.com', at: '2026-12-01T10:00:00Z', version: 1 };
const person = (name: string, extra = {}) => ({ email: `${name.toLowerCase()}@acme.com`, name, jobTitle: '', department: '', status: 'active', joins: '', leaves: '', holds: [], missing: [], ...extra });
const desk: Desk = {
  waiting: [{ ...line, urgent: true }, { ...line, id: 'r2', title: 'Two monitors', module: 'it-purchases', status: 'approved' }],
  joiners: [person('Nia', { jobTitle: 'Designer', joins: '2027-01-04', missing: ['Mail', 'GitHub'], holds: [{ id: 'h', title: 'Laptop', kind: 'device' }] }), person('Tom')],
  leavers: [person('Lee', { leaves: '2027-01-02', holds: [{ id: 'h', title: 'Mail', kind: 'access' }] }), person('Max', { holds: [{ id: 'h', title: 'Phone', kind: 'device' }] }), person('Zoe')],
  ending: [
    { kind: 'licence', module: 'it-licences', id: 'l1', name: 'Figma', on: '2026-12-20', daysLeft: -4, owner: 'ida@acme.com', note: '3 seats are unused.' },
    { kind: 'warranty', module: 'it-assets', id: 'a1', name: 'Laptop', on: '2026-12-25', daysLeft: 1, owner: '', note: null },
  ],
  warnDays: 30, costs: { months: [{ currency: 'usd', cost: 120 }], vendors: [{ vendor: 'Figma', currency: 'usd', cost: 120 }] },
  figures: { days: 90, devices: { 'in-stock': 3, assigned: 9 }, repairs: [{ severity: 'sev1', count: 2, hours: 3 }], accessHours: null }, canManage: true,
};

test('the desk shows what waits, and does what new people and leavers need', async () => {
  const { api } = open(ItDesk, 'it-desk', { [`GET ${IT}/desk`]: desk, [`POST ${IT}/joiners`]: { asked: 2 }, [`POST ${IT}/leavers`]: { ended: 1 }, [`GET ${O}/m/it-access/r1`]: ask('requested'), [`DELETE ${O}/m/it-access/r1`]: { status: 204 } });
  expect(await screen.findByText('Emergency')).toBeInTheDocument();
  for (const text of ['With somebody', '4 days over', 'has given everything back', /3 seats are unused/, /Fixed after 3 hours/, 'SEV1: 2']) expect(screen.getByText(text)).toBeInTheDocument();
  await click('Ask for all of it');
  await waitFor(() => expect(api.to(`POST ${IT}/joiners`)[0]?.body).toEqual({ email: 'nia@acme.com' }));
  await click('Take all access');
  await answer('Cancel');
  await gone();
  expect(api.to(`POST ${IT}/leavers`)).toHaveLength(0);
  await click('Take all access');
  await answer('Take it all');
  await waitFor(() => expect(api.to(`POST ${IT}/leavers`)[0]?.body).toEqual({ email: 'lee@acme.com' }));
  await gone();
  const waiting = within(screen.getByRole('list', { name: 'Waiting' }));
  waiting.getAllByRole('button', { name: 'Open' })[0]!.click();
  await click('Delete');
  await answer('Delete');
  await gone();
  within(screen.getByRole('list', { name: 'Ends within 30 days' })).getAllByRole('button')[1]!.click();
  await waitFor(() => expect(here()).toBe('/it-assets'));
}, 30_000);

test('names on the desk open the page of that person', async () => {
  for (const name of ['Nia', 'Lee']) {
    const view = open(ItDesk, 'it-desk', { [`GET ${IT}/desk`]: { ...desk, canManage: false } });
    await click(name);
    await waitFor(() => expect(here()).toBe(`/it-people?person=${name.toLowerCase()}%40acme.com`));
    expect(screen.queryByRole('button', { name: 'Take all access' })).not.toBeInTheDocument();
    view.unmount();
  }
});

const page: PersonPage = {
  email: 'ida@acme.com', about: { ...person('Ida Low'), joins: '2026-01-05' }, holdings: [held, { ...held, id: 'h3', values: { ...held.values, title: 'GitHub', kind: 'access' } }, past], requests: [line],
  issues: [{ id: 'i1', title: 'Mail is slow', status: 'done' }], missing: ['Mail'], canManage: true,
};

test('one person: what they have, had, miss and asked for', async () => {
  const ONE = `GET ${IT}/person`;
  const { api } = open(ItPeople, 'it-people', { [ONE]: page, [`POST ${IT}/holdings/h1/end`]: {}, [`POST ${IT}/joiners`]: {}, [`POST ${IT}/leavers`]: {}, [`GET ${O}/m/it-access/r1`]: ask('requested') });
  await pick('Person', 'Ida Low (ida@acme.com)');
  await waitFor(() => expect(here()).toBe('/it-people?person=ida%40acme.com'));
  const now = within(await screen.findByRole('list', { name: 'Has now' }));
  expect(within(screen.getByRole('list', { name: 'Had before' })).getByText('Given back')).toBeInTheDocument();
  now.getAllByRole('button', { name: 'Take back' })[0]!.click();
  await click('Cancel');
  await gone();
  now.getAllByRole('button', { name: 'Take back' })[0]!.click();
  await click('Take it back');
  await waitFor(() => expect(api.to(`POST ${IT}/holdings/h1/end`)).toHaveLength(1));
  await gone();
  await click('Ask for all of it');
  await waitFor(() => expect(api.to(`POST ${IT}/joiners`)).toHaveLength(1));
  await click('Take all access');
  await answer('Take it all');
  await waitFor(() => expect(api.to(`POST ${IT}/leavers`)).toHaveLength(1));
  await gone();
  await click('Open');
  expect(await screen.findByRole('dialog', { name: 'Request' })).toBeInTheDocument();
  await click('Close');
  await gone();
  await click('Mail is slow', 'cell');
  await waitFor(() => expect(here()).toBe('/issues'));
}, 30_000);

test('somebody HR does not know is opened by a link; a member takes no access away', async () => {
  const { api } = open(ItPeople, 'it-people?person=new%40acme.com', { [`GET ${IT}/person`]: { ...page, email: 'new@acme.com', about: null, issues: [], canManage: false } }, 'member');
  expect(await screen.findByText('They reported no issues.')).toBeInTheDocument();
  expect(screen.getAllByRole('button', { name: 'Take back' })).toHaveLength(1);
  expect(screen.queryByRole('button', { name: 'Ask for all of it' })).not.toBeInTheDocument();
  expect(api.to(`GET ${IT}/person`)[0]?.query.get('email')).toBe('new@acme.com');
  await pick('Person', 'Choose a person');
  await waitFor(() => expect(here()).toBe('/it-people'));
});
