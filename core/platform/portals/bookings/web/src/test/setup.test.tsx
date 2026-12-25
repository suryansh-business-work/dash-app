import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import type { Hours } from '../api.ts';
import { hoursOf, hoursSchema, weekRows } from '../setup/HoursEditor.tsx';
import { SettingsSection } from '../setup/SettingsPage.tsx';
import { PlacesSection, ResourcesSection, ServicesSection } from '../setup/SetupPages.tsx';
import { API, click, list, M, open, pick, press, settings, type } from './fixtures.tsx';

const day = (...spans: Array<[string, string]>) => spans.map(([a, b]) => ({ from: a, until: b }));
const HOURS: Hours = { week: [[], day(['09:00', '17:00']), day(['09:00', '17:00']), day(['09:00', '12:00'], ['18:00', '24:00']), [], [], []], days: [{ date: '2027-12-24', spans: day(['09:00', '12:00']), note: 'Christmas Eve' }, { date: '2027-12-25', spans: [], note: '' }] };

describe('opening hours', () => {
  it('are told in rows of days with the same hours, and back', () => {
    const rows = weekRows(HOURS.week);
    expect(rows).toEqual([{ from: '09:00', until: '17:00', days: ['1', '2'] }, { from: '09:00', until: '12:00', days: ['3'] }, { from: '18:00', until: '00:00', days: ['3'] }]);
    const special = [{ date: '2027-12-24', from: '09:00', until: '12:00', note: 'Christmas Eve' }, { date: '2027-12-24', from: '13:00', until: '14:00', note: '' }, { date: '2027-12-25', from: '', until: '', note: '' }];
    const back = hoursOf(rows, special);
    expect(back.week).toEqual(HOURS.week);
    expect(back.days).toEqual([{ date: '2027-12-24', spans: day(['09:00', '12:00'], ['13:00', '14:00']), note: 'Christmas Eve' }, { date: '2027-12-25', spans: [], note: '' }]);
  });

  it('end after they start, and special days have both times or none', () => {
    const check = (week: object[], days: object[]) => checkForm(hoursSchema, { own: true, week, days }).errors;
    expect(check([{ days: [], from: '10:00', until: '09:00' }], [{ date: '', from: '10:00', until: '' }, { date: '2027-01-01', from: '10:00', until: '09:00' }])).toMatchObject({
      'week.0.days': 'Choose at least one day.', 'week.0.until': 'The end must be after the start.', 'days.0.date': 'Choose the day.', 'days.0.from': 'Enter both times, or none when it is closed.', 'days.1.until': 'The end must be after the start.',
    });
    expect(check([{ days: ['1'], from: '20:00', until: '00:00' }], [{ date: '2027-01-01' }])).toEqual({});
  });

  const at = (owner: string) => `${API}/hours/${owner}`;
  const common = { own: false, hours: HOURS, timeZone: 'Europe/Berlin' };
  const tab = (name: string) => press(name, 'tab');

  it('of everyone are changed', async () => {
    const { api } = open(ResourcesSection, 'resources', { [`GET ${M}/resources`]: list(), [`GET ${at('common')}`]: common, [`PUT ${at('common')}`]: {} });
    await tab('Working hours');
    expect(await screen.findByRole('group', { name: 'Monday, Tuesday' })).toBeInTheDocument();
    expect(screen.queryByRole('switch', { name: 'Has its own hours' })).toBeNull();
    click('Add hours');
    const row = within(screen.getByRole('group', { name: 'Monday, Tuesday, Wednesday, Thursday, Friday' }));
    for (const d of ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday']) fireEvent.click(row.getByRole('checkbox', { name: d }));
    click('Add a day');
    expect(await screen.findByRole('group', { name: 'New day' })).toBeInTheDocument();
    click('Save hours');
    expect(await screen.findByText('Choose at least one day.')).toBeInTheDocument();
    expect(screen.getByText('Choose the day.')).toBeInTheDocument();
    fireEvent.click(within(screen.getByRole('group', { name: 'No day' })).getByRole('checkbox', { name: 'Sunday' }));
    fireEvent.change(within(screen.getByRole('group', { name: 'New day' })).getByLabelText(/^Day/), { target: { value: '2027-05-01' } });
    click('Save hours');
    await waitFor(() => expect(api.to(`PUT ${at('common')}`)).toHaveLength(1));
    const { hours } = api.to(`PUT ${at('common')}`)[0]!.body as { hours: Hours };
    expect(hours.week[0]).toEqual(day(['09:00', '17:00']));
    expect(hours.week[3]).toEqual(HOURS.week[3]);
    expect(hours.days.at(-1)).toEqual({ date: '2027-05-01', spans: [], note: '' });
    expect(await screen.findByText('The hours are saved.')).toBeInTheDocument();
  });

  it('of one person are their own or those of the place', async () => {
    const { api } = open(ResourcesSection, 'resources', { [`GET ${at('common')}`]: common, [`GET ${at('r1')}`]: { ...common, own: true }, [`PUT ${at('r1')}`]: {} });
    await tab('Working hours');
    await pick('Of', 'Ben');
    const own = await screen.findByRole('switch', { name: 'Has its own hours' });
    expect(own).toBeChecked();
    fireEvent.click(own);
    expect(await screen.findByText(/^The hours of its place, or those of everyone, count now\.$/)).toBeInTheDocument();
    api.set(`GET ${at('r1')}`, common);
    click('Save hours');
    await waitFor(() => expect(api.to(`PUT ${at('r1')}`)[0]?.body).toEqual({ hours: null }));
    await waitFor(() => expect(screen.getByRole('switch', { name: 'Has its own hours' })).not.toBeChecked());
  });

  it('of places need a place first', async () => {
    const { unmount } = open(PlacesSection, 'places', { [`GET ${M}/places`]: list() });
    await tab('Opening hours');
    expect(await screen.findByText('Add one first.')).toBeInTheDocument();
    unmount();
    open(PlacesSection, 'places', { [`GET ${at('p1')}`]: { status: 500, body: { error: 'Broken.' } } });
    await tab('Opening hours');
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
  });
});

describe('who does a service', () => {
  const CREW = `${API}/services/s1/crew`;

  it('is chosen from the team, the rooms and the equipment', async () => {
    const { api } = open(ServicesSection, 'services', { [`PUT ${CREW}`]: {} });
    await press('Who does it', 'tab');
    expect(await screen.findByRole('checkbox', { name: 'Ben' })).toBeChecked();
    fireEvent.click(await screen.findByRole('checkbox', { name: 'Studio' }));
    fireEvent.click(await screen.findByRole('checkbox', { name: 'Projector' }));
    click('Save');
    await waitFor(() => expect(api.to(`PUT ${CREW}`)[0]?.body).toEqual({ people: ['r1'], rooms: ['r2'], equipment: ['r3'] }));
    expect(await screen.findByText('Saved.')).toBeInTheDocument();
  });

  it('needs a team first', async () => {
    open(ServicesSection, 'services', { [`GET ${M}/resources`]: list() });
    await press('Who does it', 'tab');
    expect(await screen.findByText(/^Add people, rooms or equipment/)).toBeInTheDocument();
  });

  it('is a tab next to the services, on a page with one heading', async () => {
    open(ServicesSection, 'services');
    expect(await screen.findByText('Haircut')).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('Page');
  });
});

describe('the settings', () => {
  const PUT = `PUT ${API}/settings`;
  const show = (facts = settings(), routes: Record<string, unknown> = {}) => open(SettingsSection, 'settings', { [`GET ${API}/settings`]: facts, [PUT]: {}, ...routes });

  it('are saved with the version that was read', async () => {
    const { api } = show();
    expect(await screen.findByRole('checkbox', { name: '5 hours' })).toBeChecked();
    type(/^Headline/, 'Book your hour');
    click('2 days', 'checkbox');
    click('Dark', 'radio');
    click('Other systems may book with an API key', 'switch');
    click('Save settings');
    expect(await screen.findByText('The settings are saved.')).toBeInTheDocument();
    expect(api.to(PUT)[0]!.body).toMatchObject({ headline: 'Book your hour', look: 'dark', partnerApi: true, reminders: [24, 5, 48], holdMinutes: 60, version: 3 });
    expect(api.to(PUT)[0]!.body).not.toHaveProperty('usedName');
    expect(api.to(`GET ${API}/settings`).length).toBeGreaterThan(1);
  });

  it('point at what is wrong', async () => {
    const { api } = show();
    await screen.findByLabelText(/^Website/);
    type(/^Website/, 'example');
    type(/^Minutes a place/, '1');
    for (const h of ['1 hour', '2 hours', '3 hours']) click(h, 'checkbox');
    click('Save settings');
    expect(await screen.findByText('Use at most 4 reminders.')).toBeInTheDocument();
    expect(screen.getByLabelText(/^Website/)).toBeInvalid();
    expect(screen.getByLabelText(/^Minutes a place/)).toBeInvalid();
    expect(api.to(PUT)).toHaveLength(0);
  });

  it('are only read by members', async () => {
    show(settings({ canEdit: false, page: false }));
    expect(await screen.findByText('Only owners and admins can change these.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save settings' })).toBeNull();
    expect(screen.getByRole('switch', { name: 'Anybody can open the booking page' })).toBeDisabled();
    expect(screen.queryByRole('link', { name: /p\/acme/ })).toBeNull();
  });

  it('hand out the address', async () => {
    const write = vi.fn().mockResolvedValueOnce(undefined).mockRejectedValueOnce(new Error('denied'));
    vi.stubGlobal('navigator', Object.assign(Object.create(navigator), { clipboard: { writeText: write } }));
    show();
    expect(await screen.findByRole('link', { name: 'https://bookings.example.com/p/acme' })).toBeInTheDocument();
    click('Copy the address');
    expect(await screen.findByText('The address is copied.')).toBeInTheDocument();
    click('Copy the address');
    expect(await screen.findByText(/^It could not be copied/)).toBeInTheDocument();
    expect(write).toHaveBeenCalledWith('https://bookings.example.com/p/acme');
    vi.unstubAllGlobals();
  });
});
