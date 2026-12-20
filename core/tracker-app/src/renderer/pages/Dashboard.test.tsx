import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { settingsOf, START } from '../../main/test/answers.ts';
import { moneyOf, numberOf, timeOf } from '../format.ts';
import { expectAccessible, failure, open } from '../test/app.tsx';

const HOUR = 3_600_000;
const plain = (text: string) => text.replace(/\s/g, ' ');
const time = plain(timeOf(START, 'UTC'));
const value = (label: string) => screen.getByText(label, { selector: 'dt' }).nextElementSibling;
const timerLine = () => screen.getByRole('region', { name: 'This session' });

describe('the timer', () => {
  it('starts with the project, task and note that were chosen', async () => {
    const { user, press, sent } = await open();
    expect(screen.getByRole('timer')).toHaveTextContent('0:00:00');
    expect(screen.queryByRole('combobox', { name: 'Task' })).not.toBeInTheDocument();
    await user.selectOptions(screen.getByRole('combobox', { name: 'Project' }), 'Website · Acme');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Task' }), 'Homepage (yours)');
    await user.type(screen.getByRole('textbox', { name: 'What are you working on?' }), ' New header ');
    await press('Start');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Project' }), 'Support');
    expect(screen.queryByRole('combobox', { name: 'Task' })).not.toBeInTheDocument();
    await press('Start');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Project' }), 'No project');
    await press('Start');
    expect(sent('record.start')).toEqual([{ project: 'p1', task: 't1', note: 'New header' }, { project: 'p2', task: null, note: 'New header' }, { project: null, task: null, note: 'New header' }]);
  });

  it('says which project gets the time of who chooses none', async () => {
    const { user, update } = await open({ defaultProject: 'p1' });
    const project = screen.getByRole('combobox', { name: 'Project' });
    expect(project).toHaveAccessibleDescription('Without one your time counts for Website · Acme.');
    await user.selectOptions(project, 'Support');
    expect(project).not.toHaveAccessibleDescription();
    await user.selectOptions(project, 'No project');
    await update({ defaultProject: 'gone' });
    expect(project).not.toHaveAccessibleDescription();
  });

  it('keeps what was worked on last, unless it is not there any more', async () => {
    const { update } = await open({ work: { project: 'p1', task: 't2', note: 'Prices' } });
    expect(screen.getByRole('combobox', { name: 'Project' })).toHaveValue('p1');
    expect(screen.getByRole('combobox', { name: 'Task' })).toHaveValue('t2');
    await update({ work: { project: 'p1', task: 'gone', note: '' } });
    expect(screen.getByRole('combobox', { name: 'Task' })).toHaveValue('');
    await update({ work: { project: 'gone', task: 't2', note: '' } });
    expect(screen.getByRole('combobox', { name: 'Project' })).toHaveValue('');
  });

  it('says why starting did not work, at the field when it is about one', async () => {
    const { user, press, reply, sent } = await open();
    const note = screen.getByRole('textbox', { name: 'What are you working on?' });
    await user.click(note);
    await user.paste('x'.repeat(501));
    await user.tab();
    expect(await screen.findByText('Use at most 500 characters')).toHaveRole('alert');
    await press('Start');
    expect(sent('record.start')).toEqual([]);
    expect(note).toHaveFocus();
    await user.clear(note);
    reply('record.start', failure('Wrong', { note: 'Write something else', project: 'This project is closed', other: 'x' }));
    await press('Start');
    expect(note).toHaveAccessibleDescription('Write something else');
    expect(screen.getByRole('combobox', { name: 'Project' })).toHaveAccessibleDescription('This project is closed');
    reply('record.start', () => Promise.reject(new Error('gone')));
    await press('Start');
    expect(screen.getByText('That did not work. Try again.')).toBeInTheDocument();
  });

  it('pauses, goes on, switches and stops', async () => {
    const { user, update, press, calls, reply } = await open({ recording: { state: 'recording', activeMs: 3_725_000, keys: 1234, clicks: 56, lastShotAt: START }, settings: settingsOf({ screenshots: { perInterval: 2 } }) });
    expect(screen.getByRole('timer')).toHaveTextContent('1:02:05');
    expect(value('Keys')).toHaveTextContent(numberOf(1234));
    expect(value('Clicks')).toHaveTextContent('56');
    expect(timerLine()).toHaveTextContent(`Only the number is counted, never which key. Last screenshot at ${time}.`);
    const change = screen.getByRole('button', { name: 'Switch' });
    expect(change).toBeDisabled();
    await user.type(screen.getByRole('textbox', { name: 'What are you working on?' }), 'Mail');
    await user.click(change);
    expect(calls.at(-1)).toEqual(['record.start', { project: null, task: null, note: 'Mail' }]);
    await press('Pause');
    expect(calls.at(-1)).toEqual(['record.pause', undefined]);
    await update({ recording: { idle: true } });
    expect(within(timerLine()).getByRole('status')).toHaveTextContent('Recording, you seem to be away');
    await update({ recording: { state: 'paused', pause: 'locked', lastShotAt: null } });
    expect(timerLine()).toHaveTextContent('The screen is locked. Nothing is recorded.');
    expect(timerLine()).toHaveTextContent('No screenshot in this session.');
    await press('Go on');
    expect(calls.at(-1)).toEqual(['record.resume', undefined]);
    reply('record.stop', failure('It did not stop.'));
    await press('Stop');
    expect(timerLine()).toHaveTextContent('It did not stop.');
    await update({ settings: settingsOf() });
    expect(timerLine()).toHaveTextContent('Screenshots are switched off.');
  });

  it('cannot start while the server does not allow it', async () => {
    const { update } = await open({ mayRecord: { ok: false, code: 'no-access', message: 'Ask your manager for access.' } });
    expect(screen.getByRole('alert')).toHaveTextContent('Recording is not possible right now. Ask your manager for access.');
    expect(screen.getByRole('button', { name: 'Start' })).toBeDisabled();
    await update({ mayRecord: { ok: false, code: 'offline', message: null }, recording: { state: 'paused', pause: 'offline' } });
    expect(screen.getByRole('alert')).toHaveTextContent('could not reach the server for 24 hours');
    expect(screen.getByRole('button', { name: 'Go on' })).toBeDisabled();
  });
});

describe('the last screenshot', () => {
  it('is shown from the memory of this computer until it is closed', async () => {
    const { press, answer, reply, user } = await open({ recording: { state: 'recording', lastShotAt: START } });
    reply('shot.last', failure('It did not work.'));
    await press('See what was taken');
    expect(screen.getByRole('alert')).toHaveTextContent('It did not work.');
    answer('shot.last', { takenAt: START, pictures: ['data:image/jpeg;base64,AAAA', 'data:image/jpeg;base64,BBBB'] });
    await press('See what was taken');
    const dialog = screen.getByRole('dialog', { name: 'The last screenshot' });
    expect(within(dialog).getAllByRole('img').map((picture) => plain(picture.getAttribute('alt')!))).toEqual([`Screen 1 at ${time}`, `Screen 2 at ${time}`]);
    await expectAccessible();
    await press('Close');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    answer('shot.last', null);
    await press('See what was taken');
    expect(screen.getByRole('dialog')).toHaveTextContent('It is not here any more.');
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });
});

describe('today', () => {
  it('counts towards the target, as a bar or a ring', async () => {
    const { update } = await open({ today: { activeMs: 5 * HOUR, offComputerMs: HOUR, idleMs: HOUR / 2, present: true } });
    expect(screen.getByText('6:00')).toBeInTheDocument();
    expect(screen.getByText('6:00 of 8:00 hours')).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: 'Progress of today' })).toHaveAttribute('aria-valuenow', '75');
    expect([value('Attendance'), value('Idle'), value('Off-computer'), value('Left')].map((fact) => fact?.textContent)).toEqual(['Present', '0:30', '1:00', '2:00']);
    await update({ prefs: { progress: 'ring' }, today: { activeMs: 8 * HOUR, present: false } });
    expect(screen.getByRole('progressbar', { name: 'Progress of today' })).toHaveAttribute('aria-valuenow', '100');
    expect([value('Attendance'), value('More than the target')].map((fact) => fact?.textContent)).toEqual(['Not marked yet', '1:00']);
    await update({ today: { targetMs: 0, dayOff: { kind: 'holiday', name: 'Diwali' } } });
    expect(screen.getByText('No target today')).toBeInTheDocument();
    expect(screen.getByText('Holiday: Diwali. You may still record.')).toBeInTheDocument();
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument();
    await update({ today: null });
    expect(screen.queryByText('Worked today')).not.toBeInTheDocument();
  });

  it('says what waits to be sent, and what is wrong', async () => {
    const { update } = await open();
    expect(screen.getByText('Everything is sent')).toBeInTheDocument();
    await update({ lastSentAt: START });
    expect(screen.getByText(/^Everything is sent\. Last sent at/)).toHaveTextContent(time);
    await update({ waiting: { intervals: 1, screenshots: 3 }, online: false, diskFull: true });
    expect(screen.getByText('Waiting to be sent: 1 piece of time, 3 screenshots')).toBeInTheDocument();
    expect(screen.getByText(/No connection. Your time is kept/)).toBeInTheDocument();
    expect(screen.getByText(/could not write to the disk/)).toBeInTheDocument();
  });

  it('leads to the day in detail and to the page in the browser', async () => {
    const { press, calls, reply } = await open();
    reply('open', failure('There is no browser.'));
    await press('Open my page in the browser');
    expect(calls.at(-1)).toEqual(['open', { what: 'myTime' }]);
    expect(screen.getByRole('alert')).toHaveTextContent('There is no browser.');
    await press('See today in detail');
    expect(screen.getByRole('heading', { level: 1, name: 'My time' })).toBeInTheDocument();
  });

  it('names the hours of the schedule', async () => {
    const { update } = await open({ settings: settingsOf({ schedule: { enabled: true } }) });
    expect(screen.getByText('Recording starts by itself at 09:00 and stops at 18:00 on your working days.')).toBeInTheDocument();
    await update({ settings: null });
    expect(screen.queryByText(/Recording starts by itself/)).not.toBeInTheDocument();
  });
});

describe('earnings', () => {
  const earned = { currency: 'EUR', rate: 20, today: { workedMs: HOUR, amount: 20 }, month: { workedMs: 10 * HOUR, amount: 200 } };

  it('are what the server says, asked again after something was sent', async () => {
    const { answer, reply, sent, update } = await open({}, (fake) => fake.answer('earnings', earned));
    const card = screen.getByRole('region', { name: 'Earnings' });
    expect(value('Today')).toHaveTextContent(plain(`${moneyOf(20, 'EUR')} · 1:00`));
    expect(value('This month')).toHaveTextContent(plain(`${moneyOf(200, 'EUR')} · 10:00`));
    expect(card).toHaveTextContent(plain(`Worked hours times ${moneyOf(20, 'EUR')} an hour.`));
    answer('earnings', { ...earned, today: { workedMs: 2 * HOUR, amount: 40 } });
    await update({ lastSentAt: START });
    expect(value('Today')).toHaveTextContent(plain(`${moneyOf(40, 'EUR')} · 2:00`));
    reply('earnings', failure('There is no connection.'));
    await update({ lastSentAt: START + 1 });
    expect(card).toBeInTheDocument();
    expect(sent('earnings')).toHaveLength(3);
    answer('earnings', { ...earned, rate: null });
    await update({ lastSentAt: START + 2 });
    expect(card).not.toBeInTheDocument();
  });
});

describe('what the team sees', () => {
  it('is set with a note', async () => {
    const { user, press, sent, reply, update } = await open();
    expect(screen.getByRole('button', { name: 'Set' })).toBeDisabled();
    await user.selectOptions(screen.getByRole('combobox', { name: 'I am' }), 'At lunch');
    await user.type(screen.getByRole('textbox', { name: 'Note for your team' }), 'Back at two');
    reply('presence.set', failure('There is no connection.'));
    await press('Set');
    expect(sent('presence.set')).toEqual([{ state: 'lunch', note: 'Back at two' }]);
    expect(screen.getByRole('alert')).toHaveTextContent('There is no connection.');
    await update({ presence: { state: 'meeting', note: 'Room 4', since: START } });
    expect(screen.getByRole('combobox', { name: 'I am' })).toHaveValue('meeting');
    await update({ presence: null });
    expect(screen.getByRole('combobox', { name: 'I am' })).toHaveValue('working');
  });
});
