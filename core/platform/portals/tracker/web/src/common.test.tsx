import { checkForm, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { clock, Frame, hours, inHours, moment, percent, PeriodBar, PersonPick, presenceText, RANGE, rangeOf, short, wall, weekText, word, STATE } from './common.tsx';
import { systemOf, versionOrder } from './systems.ts';
import { at, boss, H, MIN, nobody, open, pick, type, click } from './test/fixtures.ts';

test('times read the same everywhere', () => {
  expect([45 * MIN, 2 * H, 7.5 * H].map(hours)).toEqual(['45 min', '2 h', '7 h 30 min']);
  expect([short(65 * MIN), inHours(90 * MIN)]).toEqual(['1:05', 1.5]);
  expect([percent(null), percent(90), moment(null), moment(0)]).toEqual(['—', '90%', '—', '—']);
  expect(moment(at('2026-03-06'))).toContain('2026');
  expect(wall(at('2026-03-06', 9), 'Asia/Tokyo').getHours()).toBe(18);
  expect(wall(at('2026-03-06', 9), 'Moon/Base').getTime()).toBe(at('2026-03-06', 9));
  expect(clock(at('2026-03-06', 9), 'UTC')).toMatch(/9:00/);
});

test('the clock follows how the organization writes times', () => {
  const Clock = () => <p>{clock(at('2026-03-06', 9), 'UTC')}</p>;
  renderPage(<Clock />, { language: { timeFormat: 'HH:mm' } });
  expect(screen.getByText('09:00')).toBeInTheDocument();
});

test('words the lists do not know show as they are', () => {
  expect(word(STATE, 'asleep')).toEqual(['asleep', 'neutral']);
  expect([presenceText('lunch'), presenceText('asleep'), weekText([])]).toEqual(['Lunch', 'asleep', '—']);
});

test('periods are weeks from Monday and whole months', () => {
  expect(rangeOf('week', '2026-03-11')).toEqual({ from: '2026-03-09', to: '2026-03-15' });
  expect(rangeOf('last-week', '2026-03-11')).toEqual({ from: '2026-03-02', to: '2026-03-08' });
  expect(rangeOf('month', '2026-02-11')).toEqual({ from: '2026-02-01', to: '2026-02-28' });
  expect(rangeOf('last-month', '2026-01-11')).toEqual({ from: '2025-12-01', to: '2025-12-31' });
  expect(checkForm(RANGE, { from: '2026-03-02', to: '2026-03-01' }).errors).toEqual({ to: 'The last day cannot be before the first' });
  expect(checkForm(RANGE, { from: '2026-01-01', to: '2026-12-31' }).errors.to).toMatch(/at most 93 days/);
});

test('a person chooses a named period or days of their own', async () => {
  const onRange = vi.fn();
  render(<PeriodBar range={{ from: '2026-03-01', to: '2026-03-31' }} onRange={onRange} />);
  await pick('Period', 'Last month');
  expect(onRange).toHaveBeenCalledWith(rangeOf('last-month'));
  await pick('Period', 'Other days');
  expect(onRange).toHaveBeenCalledTimes(1);
  type('From', '2026-03-05');
  click('Show');
  await waitFor(() => expect(onRange).toHaveBeenLastCalledWith({ from: '2026-03-05', to: '2026-03-31' }));
});

test('a person is chosen by name, and can be nobody in particular where that means everybody', async () => {
  const onChange = vi.fn();
  const people = [{ email: 'ben@acme.com', name: 'Ben Roy' }, { email: 'ida@acme.com', name: 'Ida Moe' }];
  const { rerender } = render(<PersonPick people={people} value="" onChange={onChange} all="Everybody" />);
  fireEvent.mouseDown(screen.getByRole('combobox', { name: 'Person' }));
  fireEvent.click(await screen.findByRole('option', { name: 'Ida Moe' }));
  expect(onChange).toHaveBeenCalledWith('ida@acme.com');
  rerender(<PersonPick people={people} value="ida@acme.com" onChange={onChange} all="Everybody" />);
  fireEvent.click(screen.getByLabelText('Clear'));
  expect(onChange).toHaveBeenLastCalledWith('');
});

test('pages for managers and owners say so to everybody else, and a failed load can be tried again', async () => {
  const page = <><Frame title="Team" description="d" need="lead">{() => 'team page'}</Frame><Frame title="Money" description="d" need="own">{() => 'money page'}</Frame></>;
  const view = open(page, nobody());
  expect(await screen.findByText(/^This page is for people who manage/)).toBeInTheDocument();
  expect(screen.getByText(/^Only the owners and admins/)).toBeInTheDocument();
  view.unmount();
  const again = open(page, boss());
  expect(await screen.findByText('team page')).toBeInTheDocument();
  expect(screen.getByText('money page')).toBeInTheDocument();
  again.unmount();
  const broken = open(<Frame title="Team" description="d">{() => 'shown'}</Frame>, boss(), { 'GET me': { status: 500, body: { error: 'Not now' } } });
  expect(await screen.findByText('Not now')).toBeInTheDocument();
  broken.api.set('GET /api/o/acme/me', boss());
  click('Try again');
  expect(await screen.findByText('shown')).toBeInTheDocument();
});

test('knows the visitor’s computer and which version is newer', () => {
  expect(['Windows NT 10.0', 'Macintosh; Intel Mac OS X', 'X11; Linux x86_64', 'iPhone; like Mac OS X', 'Android; Linux', 'PlayStation'].map(systemOf)).toEqual(['win32', 'darwin', 'linux', 'ios', 'android', null]);
  expect(versionOrder('1.10.0', '1.9.9')).toBeGreaterThan(0);
  expect(versionOrder('1.2', '1.2.0-beta')).toBe(0);
  expect(versionOrder('1.2.0', '1.2.1')).toBeLessThan(0);
});
