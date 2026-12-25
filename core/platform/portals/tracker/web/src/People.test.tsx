import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { accessOf, People, PERSON } from './People.tsx';
import { boss, click, confirm, exported, nobody, open, roster, rosterPerson, type } from './test/fixtures.ts';

const STAFF = { items: [{ email: 'ida@acme.com', name: 'Ida Moe', role: 'member' }, { email: 'olaf@acme.com', name: 'Olaf Bee', role: 'owner' }] };
const show = (people = [rosterPerson()], routes: Record<string, unknown> = {}) => open(<People title="People" />, boss(), { 'GET people': roster(people), 'GET staff': STAFF, ...routes });
async function choose(label: RegExp, name: string) {
  const field = screen.getByRole('combobox', { name: label });
  fireEvent.mouseDown(field);
  fireEvent.change(field, { target: { value: name.slice(0, 3) } });
  fireEvent.click(await screen.findByRole('option', { name: new RegExp(name) }));
}

test('what a person’s access needs', () => {
  const good = { email: 'ben@acme.com', manager: '', targetMinutes: '', ownDays: false, days: [], note: '' };
  expect(checkForm(PERSON, good).value).toMatchObject({ targetMinutes: null });
  expect(checkForm(PERSON, { ...good, email: '', manager: 'ben@acme.com', ownDays: true }).errors).toMatchObject({ email: 'Choose a person', days: 'Choose at least one day' });
  expect(checkForm(PERSON, { ...good, manager: 'ben@acme.com' }).errors.manager).toBe('Choose somebody else than the person');
  expect([{ active: false, consentAt: 1, devices: 1 }, { active: true, consentAt: null, devices: 1 }, { active: true, consentAt: 1, devices: 0 }, { active: true, consentAt: 1, devices: 2 }].map(accessOf)).toEqual(['ended', 'consent', 'app', 'ready']);
});

test('an owner gives somebody access, with days of their own', async () => {
  const { sent } = show([], { 'POST people': {} });
  expect(await screen.findByText(/^Nobody has tracking access yet/)).toBeInTheDocument();
  click('Give access');
  await screen.findByRole('dialog');
  await choose(/^Person/, 'Ida Moe');
  await choose(/^Who manages/, 'Olaf Bee');
  click('Hours, days and note');
  type('Minutes expected a day', '240');
  click('Working days of their own', 'switch');
  for (const day of screen.getAllByRole('checkbox').slice(2, 5)) fireEvent.click(day);
  fireEvent.click(screen.getAllByRole('button', { name: 'Give access' }).at(-1)!);
  await waitFor(() => expect(sent('POST people')[0]?.body).toEqual({ email: 'ida@acme.com', manager: 'olaf@acme.com', targetMinutes: 240, days: ['mon', 'tue'], note: '' }));
  expect(await screen.findByText(/^Access given/)).toBeInTheDocument();
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
});

test('access is changed, ended and given again', async () => {
  const gone = rosterPerson({ email: 'kim@acme.com', name: 'Kim Lee', active: false, lastSeenAt: null, manager: 'olaf@acme.com', targetMinutes: 60, days: ['mon'] });
  const { api, sent } = show([rosterPerson(), gone], { 'PUT people/ben%40acme.com': {}, 'POST people': {}, 'DELETE people/ben%40acme.com': { status: 500, body: { error: 'Not now' } } });
  await screen.findByText('Ben Roy');
  const csv = await exported('Working days', 'Access since');
  expect(csv).toMatch(/Kim Lee,Ended,olaf@acme\.com,60,Mon[a-z]*,/);
  expect(csv).toMatch(/Ben Roy,Ready,Owners and admins,480,/);
  fireEvent.click(screen.getByText('Ben Roy'));
  type('Note', 'Mornings');
  click('Save');
  await waitFor(() => expect(sent('PUT people/ben%40acme.com')[0]?.body).toEqual({ email: 'ben@acme.com', manager: '', targetMinutes: null, days: null, note: 'Mornings' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  fireEvent.click(screen.getByText('Kim Lee'));
  await screen.findByRole('dialog');
  fireEvent.click(screen.getAllByRole('button', { name: 'Give access' }).at(-1)!);
  await waitFor(() => expect(sent('POST people')[0]?.body).toMatchObject({ email: 'kim@acme.com', days: ['mon'], targetMinutes: 60 }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  expect(screen.queryByRole('button', { name: 'End access of Kim Lee' })).toBeNull();
  click('End access of Ben Roy');
  await confirm('Cancel');
  click('End access of Ben Roy');
  await confirm('End access');
  expect(await screen.findByText('Not now')).toBeInTheDocument();
  api.set('DELETE /api/o/acme/people/ben%40acme.com', {});
  api.set('GET /api/o/acme/people', roster([gone]));
  click('End access of Ben Roy');
  await confirm('End access');
  await waitFor(() => expect(screen.queryByText('Ben Roy')).toBeNull());
});

test('a manager sees the list and changes nothing', async () => {
  open(<People title="People" />, nobody({ leads: true }), { 'GET people': roster([rosterPerson()], { mayEdit: false }) });
  expect(await screen.findByText('Ben Roy')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: /^(Give|End) access/ })).toBeNull();
});
