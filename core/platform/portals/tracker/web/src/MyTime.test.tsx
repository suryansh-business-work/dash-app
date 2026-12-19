import { FakeEventSource, stubEventSource } from '../../../../ui/src/test/eventSource.ts';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import type { Me, Tracked } from './api.ts';
import { MyTime } from './MyTime.tsx';
import { at, BREAKS, click, confirm, consentText, days, device, grant, H, line, nobody, open, pick, total, tracked, type } from './test/fixtures.ts';

const MARCH = days([line('2026-03-05', { name: 'Founders day', status: 'holiday', workedMs: 0 }), line('2026-03-06'), line('2026-03-07', { status: 'weekly', workedMs: 0 }), line('2026-03-09', { status: 'today', workedMs: H })]);
const show = (me: Me, routes: Record<string, unknown> = {}, query = '') => open(<MyTime title="My time" />, me, { 'GET days': MARCH, 'GET earnings': { earnings: null }, ...routes }, `/o/acme/my-time?month=2026-03${query}`);

test('somebody without access reads that nothing is recorded', async () => {
  const member = show(nobody());
  expect(await screen.findByText(/^Nothing is recorded about you\. Ask an owner or admin of Acme Corp/)).toBeInTheDocument();
  member.unmount();
  show(nobody({ manages: true }));
  expect(await screen.findByRole('link', { name: 'Open People' })).toHaveAttribute('href', '/o/acme/people');
});

test('the day so far, the status and the time zone, which the person sets', async () => {
  const { sent } = show(tracked(), { 'PUT me/presence': {}, 'PUT me/time-zone': { timeZone: 'Asia/Tokyo' } });
  expect(await screen.findByText('3 h of 8 h')).toBeInTheDocument();
  expect(screen.getByRole('progressbar', { name: 'Share of the expected time' })).toHaveAttribute('aria-valuenow', '38');
  expect(screen.getByText('As everybody in the organization')).toBeInTheDocument();
  click('Change my status');
  await pick('Status', 'Lunch');
  type('Note', 'Back at 14:00');
  click('Save');
  await waitFor(() => expect(sent('PUT me/presence')[0]?.body).toEqual({ state: 'lunch', note: 'Back at 14:00' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  click('Change my status');
  click('Cancel');
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  click('Change time zone');
  fireEvent.change(await screen.findByRole('combobox', { name: 'Time zone' }), { target: { value: 'Tokyo' } });
  fireEvent.click(await screen.findByRole('option', { name: 'Asia/Tokyo' }));
  click('Save');
  await waitFor(() => expect(sent('PUT me/time-zone')[0]?.body).toEqual({ timeZone: 'Asia/Tokyo' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  click('Change time zone');
  click('Cancel');
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
});

test.each<[string, Partial<Tracked>, string[]]>([
  ['a free day by name', { today: { ...tracked().today, targetMs: 0, dayOff: { kind: 'holiday', name: 'Founders day' } } }, ['3 h', 'Today is free: Founders day.']],
  ['a free day without a name', { today: { ...tracked().today, dayOff: { kind: 'weekly', name: '' } } }, ['Today is free: day off.']],
  ['own days and time', { access: grant({ days: ['mon', 'tue'], targetMinutes: 240 }) }, ['Monday, Tuesday, 4 h a day']],
  ['own days only', { access: grant({ days: ['mon'] }) }, ['Monday, the usual time a day']],
  ['own time only', { access: grant({ targetMinutes: 90 }) }, ['The usual days, 1 h 30 min a day']],
])('today shows %s', async (_, extra, texts) => {
  show(tracked(extra));
  for (const text of texts) expect(await screen.findByText((found) => found === text || found === text.replace('Monday', 'Mon').replace('Tuesday', 'Tue'))).toBeInTheDocument();
});

test('a month of days, which can be walked through and opened', async () => {
  const { sent } = show(tracked(), {
    'GET earnings': { earnings: { currency: 'EUR', rate: 30, ms: 8 * H, amount: 240 } }, 'GET places': { places: [], timeZone: 'UTC' },
    'GET days': { ...MARCH, total: total({ offComputerMs: H, breaks: { ...BREAKS, lunch: H / 2, meeting: 2 * H } }) },
  });
  expect(await screen.findByText(/1 h of it away from the computer/)).toBeInTheDocument();
  expect(await screen.findByText('Earned')).toBeInTheDocument();
  expect(screen.getByText('In a meeting')).toBeInTheDocument();
  expect(screen.getAllByText('Not counted as work')).toHaveLength(2);
  expect(screen.getByRole('button', { name: /Founders day/ })).toBeInTheDocument();
  expect(Object.fromEntries(sent('GET days')[0]!.query)).toEqual({ from: '2026-03-01', to: '2026-03-31', person: 'asha@acme.com' });
  click('Places of this month');
  expect(await screen.findByText('No places were recorded.')).toBeInTheDocument();
  click('Close');
  await waitFor(() => expect(screen.queryByText('No places were recorded.')).toBeNull());
  click(/worked 8 h of 8 h, Done/);
  await waitFor(() => expect(sent('GET day')[0]?.query.get('day')).toBe('2026-03-06'));
  fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Close' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  click('Previous month');
  await waitFor(() => expect(sent('GET days').at(-1)!.query.get('from')).toBe('2026-02-01'));
  click('Next month');
  await waitFor(() => expect(sent('GET days').at(-1)!.query.get('from')).toBe('2026-03-01'));
});

test('odd addresses show this month and no day', async () => {
  open(<MyTime title="My time" />, tracked(), { 'GET days': MARCH }, '/o/acme/my-time?month=soon&day=never');
  expect(await screen.findByText('Expected until now')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Next month' })).toBeDisabled();
  expect(screen.queryByRole('dialog')).toBeNull();
});

test('consent: nothing is recorded before the person accepts, and they can take it back', async () => {
  const asked = tracked({ consent: { ...consentText(), acceptedAt: null, nameRequired: false } });
  const { api, sent } = show(asked, { 'POST me/consent': { status: 409, body: { error: 'Changed' } } });
  expect(await screen.findByText('Nothing is recorded before you accept this text.')).toBeInTheDocument();
  expect(screen.getByRole('list', { name: 'What is recorded' })).toHaveTextContent('Keys and clicks are counted.');
  click('I accept what is recorded');
  expect(await screen.findByText(/^The text changed a moment ago/)).toBeInTheDocument();
  api.set('POST /api/o/acme/me/consent', { status: 500, body: { error: 'Not now' } });
  await waitFor(() => expect(screen.getByRole('button', { name: /^I accept/ })).toBeEnabled());
  click('I accept what is recorded');
  expect(await screen.findByText('Not now')).toBeInTheDocument();
  api.set('POST /api/o/acme/me/consent', {});
  api.set('GET /api/o/acme/me', tracked());
  await waitFor(() => expect(screen.getByRole('button', { name: /^I accept/ })).toBeEnabled());
  click('I accept what is recorded');
  expect(await screen.findByText('Thank you. The app may record your time now.')).toBeInTheDocument();
  expect(sent('POST me/consent').at(-1)!.body).toEqual({ version: 'v1', accept: true, name: '' });
  click('Privacy', 'tab');
  click('Withdraw consent');
  await confirm('Cancel');
  api.set('POST /api/o/acme/me/consent', { status: 500, body: { error: 'Try later' } });
  click('Withdraw consent');
  await confirm('Withdraw consent');
  expect(await screen.findByText('Try later')).toBeInTheDocument();
  api.set('POST /api/o/acme/me/consent', {});
  await waitFor(() => expect(screen.getByRole('button', { name: 'Withdraw consent' })).toBeEnabled());
  click('Withdraw consent');
  await confirm('Withdraw consent');
  expect(await screen.findByText(/^Recording stopped/)).toBeInTheDocument();
  expect(sent('POST me/consent').at(-1)!.body).toEqual({ version: 'v1', accept: false, name: '' });
});

test.each([['<p>We bill <strong>hours</strong>.</p>', /We bill hours\./], ['Plain words.', /Plain words\./]])('a policy of Legal is read with its formatting: %s', async (content, words) => {
  const policy = { id: 'pol1', title: 'Monitoring at work', revision: '2', content };
  show(tracked({ consent: { ...consentText({ own: '', text: 'Monitoring at work', policy }), acceptedAt: null, nameRequired: true } }));
  const region = await screen.findByRole('region', { name: 'Monitoring at work' });
  await waitFor(() => expect(region).toHaveTextContent(words));
  expect(screen.getByLabelText('Your full name')).toBeInTheDocument();
});

test('an organization may ask for the full name with the consent', async () => {
  const { sent } = show(tracked({ consent: { ...consentText(), acceptedAt: null, nameRequired: true } }), { 'POST me/consent': {} });
  await screen.findByLabelText('Your full name');
  click('I accept what is recorded');
  expect(await screen.findByText('Type your full name')).toBeInTheDocument();
  expect(sent('POST me/consent')).toHaveLength(0);
  type('Your full name', 'Asha Rao');
  click('I accept what is recorded');
  await waitFor(() => expect(sent('POST me/consent')[0]?.body).toEqual({ version: 'v1', accept: true, name: 'Asha Rao' }));
});

test('privacy tells who looked, how often, and what was accepted when', async () => {
  const of = at('2026-03-06');
  show(tracked({
    consent: { ...consentText({ text: '' }), acceptedAt: of, nameRequired: false },
    looks: [{ by: 'ben@acme.com', name: 'Ben Roy', what: 'screenshot', of, at: of, times: 3 }, { by: 'ida@acme.com', name: '', what: 'places', of, at: of, times: 1 }],
    consents: [{ version: 'v1', acceptedAt: of, withdrawnAt: null, device: '', name: 'Asha Rao' }, { version: 'v0', acceptedAt: of, withdrawnAt: of, device: '', name: '' }],
  }), {}, '&selectedtab=privacy');
  const looks = await screen.findByRole('table', { name: 'Who looked' });
  expect(looks).toHaveTextContent(/Ben RoyThe screenshot of .* · 3 times/);
  expect(looks).toHaveTextContent('ida@acme.comYour places of a day');
  expect(screen.getAllByText(/^Accepted on/)).toHaveLength(2);
  expect(screen.getByText(/^Accepted on .* · Asha Rao$/)).toBeInTheDocument();
  expect(screen.getByText(/withdrawn on/)).toBeInTheDocument();
});

test('nobody looked, and nothing was answered yet', async () => {
  show(tracked({ consent: { ...consentText(), acceptedAt: null, nameRequired: false }, access: grant({ active: false, endedAt: at('2026-03-08') }) }), {}, '&selectedtab=privacy');
  expect(await screen.findByText('Nobody looked at your screenshots or places.')).toBeInTheDocument();
  expect(screen.getByText(/^Your tracking access ended on/)).toBeInTheDocument();
  expect(screen.queryByText('My answers')).toBeNull();
  click('Hours', 'tab');
  expect(await screen.findByText('Today')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: /^Change/ })).toBeNull();
});

test('computers can be signed out', async () => {
  const me = tracked({ devices: [device(), device({ id: 'd2', name: 'Laptop', osName: '', osVersion: '', platform: 'linux', online: false, waiting: 2 })] });
  const { api, sent } = show(me, { 'DELETE devices/d1': { status: 500, body: { error: 'Not now' } } }, '&selectedtab=computers');
  expect(await screen.findByText('2 items')).toBeInTheDocument();
  expect(screen.getByText('Offline')).toBeInTheDocument();
  click('Sign out ASHA-PC');
  await confirm('Cancel');
  click('Sign out ASHA-PC');
  await confirm('Sign out');
  expect(await screen.findByText('Not now')).toBeInTheDocument();
  api.set('DELETE /api/o/acme/devices/d1', {});
  api.set('GET /api/o/acme/me', tracked());
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  click('Sign out ASHA-PC');
  await confirm('Sign out');
  expect(await screen.findByText(/^No computer is connected/)).toBeInTheDocument();
  expect(sent('DELETE devices/d1')).toHaveLength(2);
});

test('notices stay until they were seen, and new ones come by themselves', async () => {
  const stream = stubEventSource();
  const me = tracked({ notices: [{ id: 'n1', title: 'New rules', text: 'Read them', from: 'Ben Roy', at: at('2026-03-06') }] });
  const { api } = show(me, { 'POST me/notices/n1/seen': { status: 500, body: { error: 'Not now' } } });
  expect(await screen.findByText('Read them')).toBeInTheDocument();
  click('Got it: New rules');
  expect(await screen.findByText('Not now')).toBeInTheDocument();
  api.set('POST /api/o/acme/me/notices/n1/seen', {});
  api.set('GET /api/o/acme/me', tracked());
  click('Got it: New rules');
  await waitFor(() => expect(screen.queryByText('Read them')).toBeNull());
  api.set('GET /api/o/acme/me', me);
  expect(stream).toBe(FakeEventSource);
  act(() => FakeEventSource.all.forEach((s) => s.send('tracker.notice', {})));
  expect(await screen.findByText('Read them')).toBeInTheDocument();
});

