/** The pages a manager looks at: who works now, the days of one person, the reports. */
import { dates } from '@dashapp/platform-ui';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { useLocation } from 'react-router-dom';
import { Activity } from './Activity.tsx';
import { rangeOf } from './common.tsx';
import { Live } from './Live.tsx';
import { sums } from './ProjectLog.tsx';
import { Reports } from './Reports.tsx';
import { at, boss, click, days, exported, H, line, livePerson, MIN, open, pick, report, roster, rosterPerson, showTables, total } from './test/fixtures.ts';

const Where = () => { const { pathname, search } = useLocation(); return <output aria-label="Address">{pathname + search}</output>; };
const address = () => screen.getByLabelText('Address').textContent;
const IDA = rosterPerson({ email: 'ida@acme.com', name: 'Ida Moe' });

test('who records time now, and on what', async () => {
  const people = [
    livePerson(), livePerson({ email: 'ida@acme.com', name: 'Ida Moe', state: 'paused', session: { startedAt: at('2026-03-09', 9), project: '', task: '', note: 'Calls' }, presence: { state: 'lunch', note: 'Back soon', since: null } }),
    livePerson({ email: 'kim@acme.com', name: 'Kim Lee', online: false, connected: false, state: 'offline', lastSeenAt: null, session: null, today: null, appVersion: null }),
    livePerson({ email: 'lou@acme.com', name: 'Lou Fox', state: 'idle', today: line('2026-03-09', { targetMs: 0, workedMs: 30 * MIN }) }),
  ];
  open(<><Live title="Live" /><Where /></>, boss(), { 'GET team/live': { at: 0, people } });
  expect(await screen.findByText('No project · Calls')).toBeInTheDocument();
  expect(screen.getByText('Lunch · Back soon')).toBeInTheDocument();
  expect(screen.getAllByText('Never connected').length).toBeGreaterThan(1);
  expect(screen.getAllByText('2 h of 8 h').length).toBeGreaterThan(0);
  expect(screen.getByText('30 min')).toBeInTheDocument();
  expect(await exported()).toMatch(/Kim Lee,Offline,Working,,,Never connected/);
  fireEvent.click(screen.getByText('Ben Roy'));
  await waitFor(() => expect(address()).toBe('/o/acme/activity?person=ben%40acme.com'));
});

test('nobody to look at yet', async () => {
  const view = open(<Live title="Live" />, boss(), { 'GET team/live': { at: 0, people: [] } });
  expect(await screen.findByText(/^Nobody has tracking access yet/)).toBeInTheDocument();
  view.unmount();
  open(<Activity title="Activity" />, boss(), { 'GET people': roster([]) });
  expect(await screen.findByText(/^Nobody has tracking access yet/)).toBeInTheDocument();
});

test('the days of one person, whom the manager chooses', async () => {
  const { sent } = open(<Activity title="Activity" />, boss(), { 'GET people': roster([rosterPerson(), IDA]), 'GET days': days([]), 'GET earnings': { earnings: null } });
  expect(await screen.findByDisplayValue('Ben Roy')).toBeInTheDocument();
  fireEvent.mouseDown(screen.getByRole('combobox', { name: 'Person' }));
  fireEvent.click(await screen.findByRole('option', { name: 'Ida Moe' }));
  await waitFor(() => expect(sent('GET days').at(-1)!.query.get('person')).toBe('ida@acme.com'));
});

const PROJECT = {
  project: { id: 'p1', name: 'Website', client: 'Globex' },
  sessions: [
    { id: 's1', email: 'ben@acme.com', name: 'Ben Roy', day: '2026-03-06', startedAt: at('2026-03-06', 9), endedAt: at('2026-03-06', 11), task: 'Homepage', note: '', activeMs: 2 * H },
    { id: 's2', email: 'ida@acme.com', name: 'Ida Moe', day: '2026-03-07', startedAt: at('2026-03-07', 9), endedAt: null, task: '', note: 'Calls', activeMs: H },
  ],
  away: [{ email: 'ben@acme.com', name: 'Ben Roy', ms: 2 * H }],
};

test('reports for a period and a person, down to one person’s month', async () => {
  const { sent } = open(<><Reports title="Reports" /><Where /></>, boss(), { 'GET people': roster([rosterPerson()]), 'GET reports/hours': report() }, '/o/acme/reports?from=2026-03-01&to=2026-03-31');
  expect(await screen.findByText('Hours per project')).toBeInTheDocument();
  expect(Object.fromEntries(sent('GET reports/hours')[0]!.query)).toEqual({ from: '2026-03-01', to: '2026-03-31' });
  showTables();
  expect(screen.getByRole('row', { name: 'No project 2 h' })).toBeInTheDocument();
  expect(await exported('Lunch')).toMatch(/Ben Roy,8,8,0,0,0,0,89/);
  click('Excel');
  await waitFor(() => expect(sent('GET reports/hours/xlsx')[0]?.query.get('to')).toBe('2026-03-31'));
  fireEvent.mouseDown(screen.getByRole('combobox', { name: 'Person' }));
  fireEvent.click(await screen.findByRole('option', { name: 'Ben Roy' }));
  await waitFor(() => expect(sent('GET reports/hours').at(-1)!.query.get('person')).toBe('ben@acme.com'));
  await pick('Period', 'Last month');
  await waitFor(() => expect(sent('GET reports/hours').at(-1)!.query.get('from')).toBe(rangeOf('last-month').from));
  const cells = await screen.findAllByRole('cell', { name: 'Ben Roy' });
  fireEvent.click(cells[0]!);
  await waitFor(() => expect(address()).toBe('/o/acme/activity?person=ben%40acme.com&month=2026-03'));
});

test('the log of one project: people, tasks and sessions', async () => {
  const projects = [{ id: 'p1', name: 'Website', ms: 6 * H }, { id: 'p2', name: 'Inside', ms: H }];
  const { sent } = open(<><Reports title="Reports" /><Where /></>, boss(), { 'GET reports/hours': report({ projects, total: total() }), 'GET reports/project': PROJECT });
  fireEvent.click(await screen.findByRole('tab', { name: 'One project' }));
  expect(await screen.findByText('Hours per task')).toBeInTheDocument();
  showTables();
  expect(screen.getByRole('row', { name: 'No task 1 h' })).toBeInTheDocument();
  expect(sent('GET reports/project')[0]!.query.get('project')).toBe('p1');
  expect(sent('GET reports/hours')[0]!.query.get('from')).toBe(dates.firstDayOf(dates.monthOf(dates.todayKey())));
  expect(screen.getByRole('cell', { name: 'now' })).toBeInTheDocument();
  expect(await exported()).toMatch(/Ida Moe,2026-03-07,.*,—,,Calls,1/);
  await pick('Project', 'Inside');
  await waitFor(() => expect(sent('GET reports/project').at(-1)!.query.get('project')).toBe('p2'));
  fireEvent.click((await screen.findAllByRole('cell', { name: 'Homepage' })).at(-1)!);
  await waitFor(() => expect(address()).toBe('/o/acme/activity?person=ben%40acme.com&month=2026-03&day=2026-03-06'));
  expect(sums([{ label: 'a', ms: H }, { label: 'b', ms: 3 * H }, { label: 'a', ms: H }])).toEqual([{ label: 'b', value: 3 }, { label: 'a', value: 2 }]);
});

test('no project in these days', async () => {
  open(<Reports title="Reports" />, boss(), { 'GET reports/hours': report({ projects: [] }) }, '/o/acme/reports?from=2026-03-01');
  fireEvent.click(await screen.findByRole('tab', { name: 'One project' }));
  expect(await screen.findByText('Nobody worked on a project in these days.')).toBeInTheDocument();
  click('Hours', 'tab');
  expect(await screen.findByText('Hours per app')).toBeInTheDocument();
});
