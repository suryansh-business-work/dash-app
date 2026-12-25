import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { DayDetail } from '../../shared/api.ts';
import { settingsOf, START } from '../../main/test/answers.ts';
import { longDay, monthName, shortDay, timeOf } from '../format.ts';
import { EMPTY_DAY, dayOf, daysOf, expectAccessible, failure, open } from '../test/app.tsx';

const HOUR = 3_600_000;
const plain = (text: string) => text.replace(/\s/g, ' ');
const at = (ms: number) => plain(timeOf(ms, 'UTC'));
const value = (label: string) => screen.getByText(label, { selector: 'dt' }).nextElementSibling;

const MONTH = daysOf([
  dayOf({ day: '2026-09-01', status: 'done', workedMs: 8 * HOUR }), dayOf({ day: '2026-09-02', status: 'leave', name: 'Holiday in Goa' }), dayOf({ day: '2026-09-21', status: 'today', workedMs: 3 * HOUR }), dayOf({ day: '2026-09-30', status: 'future' }),
], { workedMs: 11 * HOUR, targetMs: 16 * HOUR, missingMs: 5 * HOUR, activity: 71 });

const DETAIL: DayDetail = {
  day: dayOf(),
  sessions: [
    { id: 's1', startedAt: START, endedAt: START + HOUR, project: 'Website', task: 'Homepage', note: '', activeMs: HOUR, idleMs: 0, keys: 40, clicks: 7 },
    { id: 's2', startedAt: START + 2 * HOUR, endedAt: null, project: null, task: null, note: 'Mail', activeMs: 0, idleMs: 0, keys: 0, clicks: 0 },
  ],
  apps: [{ name: 'Editor', ms: HOUR }],
  screenshots: [
    { id: 'shot-1', takenAt: START, screen: 1, blurred: true, webcam: true, activity: 90, deletableUntil: START + HOUR },
    { id: 'shot-2', takenAt: START, screen: 2, blurred: false, webcam: false, activity: null, deletableUntil: START - 1 },
  ],
  attendance: { at: START, status: 'remote', label: 'Working remotely', note: 'Back at noon' },
};
const PICTURE = 'data:image/jpeg;base64,AQID';

async function openTime(prepare: NonNullable<Parameters<typeof open>[1]> = () => {}, change: Parameters<typeof open>[0] = {}) {
  const view = await open(change, (fake) => {
    fake.answer('time.days', MONTH);
    fake.answer('shot.picture', PICTURE);
    prepare(fake);
  });
  await view.go('My time');
  await screen.findByRole('table');
  return view;
}

describe('my time', () => {
  it('shows the month with the sums and the change against the one before', async () => {
    const { sent, user } = await openTime();
    const table = screen.getByRole('table', { name: `Days of ${monthName('2026-09-21')}` });
    expect(within(table).getAllByRole('columnheader')).toHaveLength(7);
    expect(within(table).getByRole('button', { name: `${longDay('2026-09-01')}: Target reached, 8:00 worked` })).toHaveAttribute('aria-pressed', 'false');
    expect(within(table).getByRole('button', { name: `${longDay('2026-09-02')}: Leave (Holiday in Goa)` })).toBeInTheDocument();
    expect(within(table).getByRole('button', { current: 'date' })).toHaveAttribute('aria-pressed', 'true');
    expect([value('Worked'), value('Target'), value('Missing'), value('Activity'), value('Than the month before')].map((fact) => fact?.textContent)).toEqual(['11:00', '16:00', '5:00', '71%', '+0:00']);
    expect(sent('time.days')).toEqual(expect.arrayContaining([{ from: '2026-09-01', to: '2026-09-30' }, { from: '2026-08-01', to: '2026-08-31' }]));
    expect(screen.getByText('Worked hours of each day')).toBeInTheDocument();
    await expectAccessible();
    await user.click(within(table).getByRole('button', { name: new RegExp(`^${longDay('2026-09-02')}`) }));
    expect(screen.getByRole('region', { name: longDay('2026-09-02') })).toBeInTheDocument();
    expect(sent('time.day').at(-1)).toEqual({ day: '2026-09-02' });
  });

  it('goes to other months and weeks, and back to now', async () => {
    const { sent, press } = await openTime();
    await press('Earlier');
    expect(sent('time.days')).toContainEqual({ from: '2026-07-01', to: '2026-07-31' });
    await press('Now');
    await press('Week');
    await press('Week');
    expect(await screen.findByRole('table', { name: 'Days of this week' })).toBeInTheDocument();
    expect(screen.getByRole('region', { name: `${shortDay('2026-09-21')} to ${shortDay('2026-09-27')}` })).toBeInTheDocument();
    await press('Later');
    expect(sent('time.days')).toEqual(expect.arrayContaining([{ from: '2026-09-21', to: '2026-09-27' }, { from: '2026-09-14', to: '2026-09-20' }, { from: '2026-09-28', to: '2026-10-04' }]));
  });

  it('says less work than before with a minus, and nothing when that is not known', async () => {
    const { press, reply } = await openTime((fake) => {
      let turn = 0;
      fake.reply('time.days', () => ({ ok: true, value: (turn += 1) % 2 === 1 ? MONTH : daysOf([], { workedMs: 12 * HOUR }) }));
    });
    expect(value('Than the month before')).toHaveTextContent('\u22121:00');
    let turn = 0;
    reply('time.days', () => ((turn += 1) === 1 ? { ok: true, value: daysOf([]) } : failure('no')));
    await press('Earlier');
    expect(await screen.findByRole('table')).toBeInTheDocument();
    expect(screen.queryByText('Than the month before')).not.toBeInTheDocument();
    expect(screen.queryByText('Activity')).not.toBeInTheDocument();
    expect(screen.queryByText('Worked hours of each day')).not.toBeInTheDocument();
  });

  it('says why nothing came, and tries again', async () => {
    const view = await open({}, (fake) => fake.reply('time.days', failure('The server is busy.')));
    await view.go('My time');
    expect(await screen.findByText('The server is busy.')).toBeInTheDocument();
    view.answer('time.days', MONTH);
    await view.press('Try again');
    expect(await screen.findByRole('table')).toBeInTheDocument();
  });

  it('draws a whole month without a number under every day', async () => {
    const days = Array.from({ length: 30 }, (_, n) => dayOf({ day: `2026-09-${String(n + 1).padStart(2, '0')}`, workedMs: n * HOUR / 4 }));
    await openTime((fake) => fake.answer('time.days', daysOf(days)));
    const chart = screen.getByText('Worked hours of each day').closest('figure')!;
    expect(chart).toHaveAttribute('aria-hidden', 'true');
    expect(chart).toHaveTextContent('0:004:008:001611162126');
  });

  it('saves the days as a file', async () => {
    const { press, sent, answer, reply } = await openTime();
    await press('Save as a file');
    expect(sent('time.save')).toEqual([{ from: '2026-09-01', to: '2026-09-30' }]);
    expect(screen.getByText('The file is saved.')).toBeInTheDocument();
    answer('time.save', false);
    await press('Save as a file');
    expect(screen.queryByText('The file is saved.')).not.toBeInTheDocument();
    reply('time.save', failure('The file could not be written.'));
    await press('Save as a file');
    expect(screen.getByRole('alert')).toHaveTextContent('The file could not be written.');
  });
});

describe('a day', () => {
  it('lists sessions, apps and screenshots', async () => {
    const { press, calls, reply } = await openTime((fake) => fake.answer('time.day', DETAIL));
    const day = screen.getByRole('region', { name: longDay('2026-09-21') });
    expect(plain(day.textContent!)).toContain(`${at(START)} to ${at(START + HOUR)} · 1:00Website · Homepage40 keys, 7 clicks`);
    expect(plain(day.textContent!)).toContain(`${at(START + 2 * HOUR)} to now · 0:00No project · Mail`);
    expect(day).toHaveTextContent('Editor1:00');
    expect(day).toHaveTextContent('90% active, Blurred, With a photo');
    expect(plain(day.textContent!)).toContain(`Attendance at ${at(START)}: Working remotely. Back at noon`);
    expect(day).toHaveTextContent('Can no longer be deleted');
    reply('open', failure('There is no browser.'));
    await press('Open my page');
    expect(calls.at(-1)).toEqual(['open', { what: 'myTime' }]);
    expect(day).toHaveTextContent('There is no browser.');
  });

  it('deletes a screenshot after asking', async () => {
    const { press, sent, reply, answer } = await openTime((fake) => fake.answer('time.day', DETAIL));
    const name = /^Delete the screenshot of screen 1/;
    await press(name);
    const dialog = screen.getByRole('alertdialog', { name: 'Delete this screenshot?' });
    expect(dialog).toHaveAccessibleDescription('It is removed for everybody. Your recorded time stays.');
    await expectAccessible();
    await press('Cancel');
    expect(sent('shot.delete')).toEqual([]);
    await press(name);
    reply('shot.delete', failure('It is too late.'));
    await press('Delete');
    expect(screen.getByRole('alertdialog')).toHaveTextContent('It is too late.');
    answer('shot.delete', undefined);
    answer('time.day', EMPTY_DAY);
    await press('Delete');
    expect(await screen.findByText('No screenshots on this day.')).toBeInTheDocument();
    expect(screen.getByText('No time was recorded on this day.')).toBeInTheDocument();
    expect(sent('shot.delete')).toEqual([{ id: 'shot-1' }, { id: 'shot-1' }]);
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
  });

  it('offers no deleting when the organization does not allow it', async () => {
    await openTime((fake) => fake.answer('time.day', DETAIL), { settings: settingsOf({ deleteScreenshots: { allowed: false } }) });
    expect(screen.getAllByText('Can no longer be deleted')).toHaveLength(2);
  });

  it('shows the pictures small, and one large', async () => {
    const { press, sent, reply } = await openTime((fake) => fake.answer('time.day', DETAIL));
    const show = await screen.findByRole('button', { name: /^Show the screenshot of screen 1/ });
    expect(sent('shot.picture')).toEqual([{ id: 'shot-1', size: 'thumb' }, { id: 'shot-2', size: 'thumb' }]);
    expect(show.querySelector('img')).toHaveAttribute('src', PICTURE);
    await expectAccessible();
    await press(/^Show the screenshot of screen 1/);
    expect(await screen.findByRole('img', { name: /^Screen 1 at/ })).toHaveAttribute('src', PICTURE);
    expect(sent('shot.picture').at(-1)).toEqual({ id: 'shot-1', size: 'full' });
    await press('Close');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    reply('shot.picture', failure('This is not there any more.'));
    await press(/^Show the screenshot of screen 2/);
    expect(await screen.findByText('This is not there any more.')).toBeInTheDocument();
  });

  it('loads a long day in steps, and says when a picture did not come', async () => {
    const many = Array.from({ length: 30 }, (_, n) => ({ ...DETAIL.screenshots[1]!, id: `shot-${n}` }));
    const { press } = await openTime((fake) => {
      fake.answer('time.day', { ...DETAIL, screenshots: many, attendance: { ...DETAIL.attendance!, note: '' } });
      fake.reply('shot.picture', failure('No.'));
    });
    expect(await screen.findAllByText('The picture did not load')).toHaveLength(24);
    await press('Show more');
    expect(await screen.findAllByText('The picture did not load')).toHaveLength(30);
    expect(screen.queryByRole('button', { name: 'Show more' })).not.toBeInTheDocument();
  });

  it('loads no picture when the organization shows them in the browser only', async () => {
    const { sent } = await openTime((fake) => fake.answer('time.day', DETAIL), { settings: settingsOf({ screenshots: { inApp: false } }) });
    expect(screen.getByText(/^Your organization shows pictures only on your page/)).toBeInTheDocument();
    expect(sent('shot.picture')).toEqual([]);
  });

  it('lists the places, and opens a map only when asked', async () => {
    const place = { id: 'p1', day: '2026-09-21', at: START, latitude: 38.72, longitude: -9.14, accuracy: 40.4, kind: 'attendance' } as const;
    const { press, sent, reply } = await openTime((fake) => fake.answer('places.list', [place, { ...place, id: 'p2', at: START + HOUR, kind: 'track' }]));
    const day = screen.getByRole('region', { name: longDay('2026-09-21') });
    expect(plain(day.textContent!)).toContain(`${at(START)}, within 40 mWith your attendance`);
    expect(day).toHaveTextContent('While you tracked');
    expect(sent('places.list')).toEqual([{ day: '2026-09-21' }]);
    reply('place.open', failure('There is no browser.'));
    await press(new RegExp(`^Open the map of ${timeOf(START, 'UTC').replace(/\s/g, '\\s')}$`));
    expect(sent('place.open')).toEqual([{ latitude: 38.72, longitude: -9.14 }]);
    expect(day).toHaveTextContent('There is no browser.');
  });
});
