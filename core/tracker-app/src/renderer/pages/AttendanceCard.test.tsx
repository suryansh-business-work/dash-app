import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { Attendance } from '../../shared/api.ts';
import { heartbeatOf, settingsOf, START } from '../../main/test/answers.ts';
import { timeOf } from '../format.ts';
import { expectAccessible, failure, open } from '../test/app.tsx';

const ASKED: Attendance = {
  asked: true, day: '2026-09-21', marked: false, mark: null, statuses: [{ value: 'present', label: 'Present' }, { value: 'remote', label: 'Working remotely' }], place: true,
};
const MARK = { at: START, status: 'remote', label: 'Working remotely', note: 'Back at noon' };
const settings = settingsOf({ askAttendance: true });
const TITLE = 'Your attendance today';

describe('the attendance of the day', () => {
  it('is asked for before recording, with a note and the place', async () => {
    const refused = { ok: false, code: 'attendance', message: 'Mark your attendance first.' };
    const { press, user, sent, reply, answer } = await open({ settings, mayRecord: refused }, (fake) => fake.answer('attendance.get', ASKED));
    expect(await screen.findByRole('form', { name: TITLE })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Start' })).toBeDisabled();
    expect(screen.getByText(/Mark your attendance first\./)).toBeInTheDocument();
    await expectAccessible();
    await press('Mark attendance');
    expect(await screen.findByText('Choose one')).toHaveRole('alert');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Today I am' }), 'Working remotely');
    await user.type(screen.getByRole('textbox', { name: 'Note' }), ' Back at noon ');
    await user.click(screen.getByRole('checkbox', { name: 'Add where I am now' }));
    reply('attendance.mark', failure('There is no connection.'));
    await press('Mark attendance');
    expect(await screen.findByText('There is no connection.')).toBeInTheDocument();
    answer('attendance.mark', { placed: false });
    answer('attendance.get', { ...ASKED, marked: true, mark: MARK });
    await press('Mark attendance');
    expect(sent('attendance.mark').at(-1)).toEqual({ status: 'remote', note: 'Back at noon', place: true });
    expect(await screen.findByText(`Marked at ${timeOf(START, 'UTC')}: Working remotely. Back at noon`, { normalizer: (text) => text })).toBeInTheDocument();
    expect(screen.getByText(/^Marked without your place/)).toBeInTheDocument();
  });

  it('can be changed, or left as it is', async () => {
    const { press, sent, answer } = await open({ settings }, (fake) => {
      fake.answer('attendance.get', { ...ASKED, marked: true, place: false, mark: { ...MARK, note: '' } });
      fake.answer('attendance.mark', { placed: false });
    });
    await screen.findByText(/^Marked at/);
    await press('Change');
    expect(screen.queryByRole('checkbox', { name: 'Add where I am now' })).not.toBeInTheDocument();
    await press('Cancel');
    expect(screen.queryByRole('form', { name: TITLE })).not.toBeInTheDocument();
    await press('Change');
    answer('attendance.get', { ...ASKED, marked: true, mark: null });
    await press('Mark attendance');
    expect(sent('attendance.mark')).toEqual([{ status: 'remote', note: '', place: false }]);
    expect(await screen.findByText('Your first session of today marked it.')).toBeInTheDocument();
    expect(screen.queryByText(/^Marked without your place/)).not.toBeInTheDocument();
  });

  it('is not there when nobody asks for it', async () => {
    const { sent, unmount } = await open({ today: heartbeatOf().today });
    expect(sent('attendance.get')).toEqual([]);
    unmount();
    await open({ settings }, (fake) => fake.answer('attendance.get', { ...ASKED, asked: false }));
    expect(screen.queryByText(TITLE)).not.toBeInTheDocument();
  });
});
