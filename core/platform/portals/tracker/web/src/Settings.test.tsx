import { checkForm } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import type { Settings as Values } from './api.ts';
import { SETTINGS as SCHEMA, Settings } from './Settings.tsx';
import { boss, click, consentText, nobody, open, pick, saved, SETTINGS, type } from './test/fixtures.ts';

const SAVE = 'PUT settings';
const show = (routes: Record<string, unknown> = {}) => open(<Settings title="Settings" />, boss(), { 'GET settings': saved(), ...routes });
/** All sections open. */
const ready = async () => { await screen.findByLabelText('Minutes of a piece'); click('Expand all'); };
const errors = (extra: Partial<Values>) => checkForm(SCHEMA, { ...SETTINGS, ...extra }).errors;

test('the defaults are valid, and limits are the server’s', () => {
  expect(checkForm(SCHEMA, SETTINGS).errors).toEqual({});
  expect(checkForm(SCHEMA, { ...SETTINGS, billing: { currency: 'eur' } }).value!.billing.currency).toBe('EUR');
  expect(errors({ schedule: { enabled: true, days: [], start: '09:00', stop: '09:00' } })).toEqual({ 'schedule.days': 'Choose at least one day', 'schedule.stop': 'Choose another time than the start' });
  expect(errors({ keep: { screenshotDays: 30, activityDays: 10 } })).toEqual({ 'keep.activityDays': 'Use 35 days or more, or 0 to keep it' });
  expect(errors({ keep: { screenshotDays: 0, activityDays: 0 } })).toEqual({});
  expect(errors({ billing: { currency: 'E' } })).toEqual({ 'billing.currency': 'Use three letters, such as EUR' });
});

test('an owner sets what is recorded; parts that are off ask for nothing more', async () => {
  const { sent } = show({ [SAVE]: saved({ version: 4, settings: { ...SETTINGS, intervalMinutes: 5 } }) });
  await ready();
  type('Minutes of a piece', '5');
  expect(screen.getByText('Changes are not saved yet.')).toBeInTheDocument();
  expect(screen.queryByLabelText('Corner of the camera picture')).toBeNull();
  expect(screen.getByRole('switch', { name: /^People mark their attendance/ })).not.toBeChecked();
  for (const name of [/^Add a camera picture/, /^Start and stop by itself/, /^Record places/]) click(name, 'switch');
  expect(screen.getByLabelText('Corner of the camera picture')).toBeInTheDocument();
  expect(screen.getByLabelText('Every … minutes')).toBeInTheDocument();
  for (const name of [/^Add a camera picture/, /^Start and stop by itself/, /^Record places/]) click(name, 'switch');
  click(/^Save/);
  expect(await screen.findByText('Saved. The apps follow within a minute.')).toBeInTheDocument();
  expect(sent(SAVE)[0]!.body).toEqual({ settings: { ...SETTINGS, intervalMinutes: 5 }, version: 3 });
  expect(screen.getByLabelText('Minutes of a piece')).toHaveValue(5);
});

test('a new consent text asks everybody again; a change by somebody else wins', async () => {
  const { api } = show({ [SAVE]: { status: 409, body: { error: 'Changed' } } });
  await ready();
  type('Your own words', 'Ask Olaf.');
  api.set('GET /api/o/acme/settings', saved({ version: 5, settings: { ...SETTINGS, syncMinutes: 9 } }));
  click(/^Save/);
  expect(await screen.findByText(/^Somebody else changed the settings/)).toBeInTheDocument();
  await waitFor(() => expect(screen.getByLabelText('Send every … minutes')).toHaveValue(9));
  type('Your own words', 'Ask Olaf.');
  api.set('PUT /api/o/acme/settings', { status: 500, body: { error: 'Not now' } });
  click(/^Save/);
  expect(await screen.findByText('Not now')).toBeInTheDocument();
  api.set('PUT /api/o/acme/settings', saved({ version: 6, consent: consentText({ version: 'v2' }) }));
  await waitFor(() => expect(screen.getByRole('button', { name: /^Save/ })).toBeEnabled());
  click(/^Save/);
  expect(await screen.findByText(/^Saved. Everybody is asked to accept/)).toBeInTheDocument();
});

test('the preview is what people will read, once the fields are right', async () => {
  const { api, sent } = show({ 'POST settings/preview': { status: 500, body: { error: 'Not now' } } });
  await ready();
  type('Minutes a day', 'many');
  type('Your own words', 'Ask Olaf.');
  click('Show what people will read');
  expect(await screen.findByText('Correct the marked fields first.')).toBeInTheDocument();
  type('Minutes a day', '450');
  click('Show what people will read');
  expect(await screen.findByText('Not now')).toBeInTheDocument();
  api.set('POST /api/o/acme/settings/preview', saved({ consent: consentText({ own: 'Ask Olaf.' }) }));
  await waitFor(() => expect(screen.getByRole('button', { name: 'Show what people will read' })).toBeEnabled());
  click('Show what people will read');
  expect(within(await screen.findByRole('region', { name: 'What people will read' })).getByText('Ask Olaf.')).toBeInTheDocument();
  expect(sent('POST settings/preview').at(-1)!.body).toMatchObject({ settings: { consentText: 'Ask Olaf.', work: { targetMinutes: 450 } }, version: 3 });
});

test('a policy of Legal goes with the text, breaks are kept, and time without a project has a home', async () => {
  const { sent } = show({ [SAVE]: saved({ version: 4 }) });
  await ready();
  await pick('Policy', 'Monitoring at work');
  await pick('Project for time without one', 'Website');
  click(/^Keep how long lunch/, 'switch');
  click(/^Save/);
  await waitFor(() => expect(sent(SAVE)[0]?.body).toEqual({ settings: { ...SETTINGS, consentPolicy: 'pol1', defaultProject: 'p1', breaks: true }, version: 3 }));
});

test('what was chosen and is gone can still be read', async () => {
  show({ 'GET settings': saved({ settings: { ...SETTINGS, consentPolicy: 'old', defaultProject: 'p1' } }) });
  await ready();
  expect(screen.getByRole('combobox', { name: 'Policy' })).toHaveTextContent('A policy that is no longer published');
  expect(screen.getByRole('combobox', { name: 'Project for time without one' })).toHaveTextContent('Website');
});

test('errors name their field', async () => {
  show();
  await ready();
  type('Days to keep counts, apps and places', '3');
  type('Minutes of a piece', '');
  click(/^Save/);
  expect(await screen.findByText('Use 35 days or more, or 0 to keep it')).toBeInTheDocument();
  expect(screen.getByLabelText('Days to keep counts, apps and places')).toBeInvalid();
});

test('managers read what is in force', async () => {
  open(<Settings title="Settings" />, nobody({ leads: true }), { 'GET settings': saved({ mayEdit: false }) });
  expect(await screen.findByText(/^Only the owners and admins of Acme Corp change these settings/)).toBeInTheDocument();
  expect(screen.getByText('We bill by the hour.')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: /^Save/ })).toBeNull();
});
