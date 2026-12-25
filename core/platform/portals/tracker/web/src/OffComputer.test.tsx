import { dates } from '@dashapp/platform-ui';
import { checkForm } from '@dashapp/platform-ui/testing';
import { screen, waitFor } from '@testing-library/react';
import { claimSchema, OffComputer } from './OffComputer.tsx';
import { claim, click, confirm, myClaims, nobody, open, pick, tracked, type } from './test/fixtures.ts';
import type { Me } from './api.ts';

const show = (me: Me, routes: Record<string, unknown>) => open(<OffComputer title="Off-computer time" />, me, routes);

test('what a claim needs', () => {
  const schema = claimSchema(14, '2026-03-09');
  const good = { day: '2026-03-06', from: '', minutes: '45', reason: 'visit', project: '', note: 'Visit at Globex' };
  expect(checkForm(schema, good).value).toMatchObject({ minutes: 45, from: '' });
  expect(checkForm(schema, { ...good, day: '2026-03-12', from: '9:30', minutes: '', reason: '', note: '' }).errors).toMatchObject({
    day: 'This day is still to come', from: 'Enter a time like 14:30', reason: 'Choose a reason', note: 'Say what you did',
  });
  expect(checkForm(schema, { ...good, day: '2026-01-01' }).errors.day).toBe('Claim time of the last 14 days');
});

test('a person claims time once, also when the answer got lost', async () => {
  const { api, sent } = show(tracked(), {
    'GET me/claims': myClaims([]), 'POST me/claims': { status: 500, body: { error: 'Not now' } },
    'GET me/projects': { projects: [{ id: 'p1', name: 'Website', code: '', client: 'Globex', color: '', tasks: [{ id: 't1', title: 'Homepage', mine: true }, { id: 't2', title: 'Footer', mine: false }] }, { id: 'p2', name: 'Inside', code: '', client: '', color: '', tasks: [] }], defaultProject: 'p2' },
  });
  expect(await screen.findByText('You have not claimed any time yet.')).toBeInTheDocument();
  click('New claim');
  click('Start time, project and task');
  await screen.findByRole('combobox', { name: 'Project' });
  expect(screen.getByText('Without one it counts for Inside.')).toBeInTheDocument();
  type(/^Minutes/, '45');
  await pick(/^Reason/, 'Visit to a client');
  expect(screen.queryByRole('combobox', { name: 'Task' })).toBeNull();
  await pick('Project', 'Website (Globex)');
  await pick('Task', 'Homepage (yours)');
  type(/^What did you do/, 'Visit at Globex');
  click('Send');
  expect(await screen.findByText('Not now')).toBeInTheDocument();
  api.set('POST /api/o/acme/me/claims', {});
  api.set('GET /api/o/acme/me/claims', myClaims([claim()]));
  await waitFor(() => expect(screen.getByRole('button', { name: 'Send' })).toBeEnabled());
  click('Send');
  expect(await screen.findByText('Your claim was sent.')).toBeInTheDocument();
  const [first, second] = sent('POST me/claims').map((c) => c.body as Record<string, unknown>);
  expect(second).toEqual({ id: first!.id, day: dates.todayKey(), from: '', minutes: 45, reason: 'visit', project: 'p1', task: 't1', note: 'Visit at Globex' });
  expect(await screen.findByText('Visit at Globex')).toBeInTheDocument();
  click('New claim');
  click('Cancel');
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
});

test('without projects none is asked for, and none is sent', async () => {
  const { sent } = show(tracked(), { 'GET me/claims': myClaims([]), 'POST me/claims': {}, 'GET me/projects': { projects: [] } });
  await screen.findByText('You have not claimed any time yet.');
  click('New claim');
  type(/^Minutes/, '30');
  await pick(/^Reason/, 'Meeting');
  expect(screen.queryByRole('combobox', { name: 'Project' })).toBeNull();
  type(/^What did you do/, 'Planning');
  click('Send');
  await waitFor(() => expect(sent('POST me/claims')[0]?.body).toMatchObject({ project: null, task: null, minutes: 30 }));
});

test('claims with their answers; one that waits can be withdrawn', async () => {
  const { api, sent } = show(tracked(), {
    'GET me/claims': myClaims([claim(), claim({ id: 'c2', projectName: 'Website', taskTitle: 'Homepage', from: '', reason: 'gone', status: 'rejected', decisionNote: 'Which client?' })], { enabled: false }),
    'POST me/claims/c1/withdraw': { status: 500, body: { error: 'Not now' } },
  });
  expect(await screen.findByText('Which client?')).toBeInTheDocument();
  expect(screen.getByText('from 14:30')).toBeInTheDocument();
  expect(screen.getByText('gone')).toBeInTheDocument();
  expect(screen.getByText('Website · Homepage · Visit at Globex')).toBeInTheDocument();
  expect(screen.getByText(/does not take claims/)).toBeInTheDocument();
  click('Withdraw');
  await confirm('Cancel');
  click('Withdraw');
  await confirm('Withdraw');
  expect(await screen.findByText('Not now')).toBeInTheDocument();
  api.set('POST /api/o/acme/me/claims/c1/withdraw', {});
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  click('Withdraw');
  await confirm('Withdraw');
  await waitFor(() => expect(sent('POST me/claims/c1/withdraw')).toHaveLength(2));
});

test('somebody without access sees old claims, or that nothing is recorded', async () => {
  const view = show(nobody(), { 'GET me/claims': myClaims([], { access: false }) });
  expect(await screen.findByText(/^Nothing is recorded about you/)).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'New claim' })).toBeNull();
  view.unmount();
  show(nobody(), { 'GET me/claims': myClaims([claim()], { access: false }) });
  expect(await screen.findByText('Visit at Globex')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Withdraw' })).toBeNull();
});
