import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import { click, closed, LIB, pick, said, show } from './test/fixtures.ts';
import { Organizer } from './Organizer.tsx';

const ORG = `${LIB}/organizer`;
const counts = { pending: 0, done: 0, inPlace: 0, failed: 0, rolledBack: 0 };
const run = (extra = {}) => ({
  id: 'o1', rule: 'kind', scope: 'unfiled', status: 'planned', dryRun: true, by: 'asha@acme.com', startedAt: '2026-12-05T10:00:00Z', appliedAt: null, rolledBackAt: null, counts: { ...counts, pending: 2 }, ...extra,
});
const rules = [{ key: 'kind', label: 'By kind' }, { key: 'month', label: 'By month' }];
const moves = [
  { id: 'm1', file: 'f1', name: 'plan.pdf', from: null, to: 'Documents', status: 'pending', error: null },
  { id: 'm2', file: 'f2', name: 'shop.png', from: 'Mine', to: 'Images', status: 'failed', error: 'The file was moved since the preview.' },
];
const page = (extra = {}) => ({ ...run(), files: moves, total: 2, page: 1, pageSize: 25, ...extra });
const setup = (items = [run()], routes = {}) => {
  const api = mockApi({ [`GET ${ORG}`]: { items, rules, maxFiles: 1000 }, [`GET ${ORG}/o1`]: page(), ...routes });
  show(<Organizer title="Organizer" />);
  return api;
};

test('lists runs, shows the files of one and moves them after a question', async () => {
  const api = setup([run(), run({ id: 'o2', status: 'applied', rule: 'month', counts: { ...counts, done: 3 } }), run({ id: 'o3', status: 'rolled-back', rule: 'weird', counts: { ...counts, rolledBack: 1 } })], { [`POST ${ORG}/o1/apply`]: { status: 409, body: { error: 'This run was already applied.' } } });
  const table = await screen.findByRole('table', { name: 'Organizer runs' });
  expect(table).toHaveTextContent('2 waiting, 0 moved');
  expect(table).toHaveTextContent('By month');
  expect(table).toHaveTextContent('weird');
  expect(table).toHaveTextContent('Rolled back');
  fireEvent.click(within(table).getAllByRole('button', { name: 'Files' })[0]!);
  const files = await screen.findByRole('table', { name: 'Files of the run' });
  expect(await within(files).findByText('plan.pdf')).toBeInTheDocument();
  expect(files).toHaveTextContent('Top level');
  expect(files).toHaveTextContent('Waiting');
  expect(files).toHaveTextContent('The file was moved since the preview.');
  expect(Object.fromEntries(api.to(`GET ${ORG}/o1`)[0]!.query)).toEqual({ page: '1', pageSize: '25' });
  click('Move the files');
  fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
  await closed();
  expect(api.to(`POST ${ORG}/o1/apply`)).toHaveLength(0);
  click('Move the files');
  fireEvent.click(await screen.findByRole('button', { name: 'Move the files', hidden: false }));
  await said('This run was already applied.');
  api.set(`POST ${ORG}/o1/apply`, page({ status: 'applied' }));
  click('Move the files');
  fireEvent.click(await screen.findByRole('button', { name: 'Move the files' }));
  await said('The files were moved.');
  fireEvent.click(within(table).getAllByRole('button', { name: 'Hide files' })[0]!);
  expect(screen.queryByRole('table', { name: 'Files of the run' })).toBeNull();
});

test('rolls an applied run back', async () => {
  const api = setup([run({ status: 'applied', counts: { ...counts, done: 2 } })], { [`POST ${ORG}/o1/rollback`]: page({ status: 'rolled-back' }) });
  await screen.findByRole('table', { name: 'Organizer runs' });
  click('Roll back');
  fireEvent.click(await screen.findByRole('button', { name: 'Roll back', hidden: false }));
  await said('The run was rolled back.');
  expect(api.to(`POST ${ORG}/o1/rollback`)).toHaveLength(1);
});

test('plans a run with a preview, or moves at once', async () => {
  const MAKE = `POST ${ORG}`;
  const api = setup([], { [MAKE]: page() });
  expect(await screen.findByText('No runs yet.')).toBeInTheDocument();
  click('Organize files');
  await pick('Put files in folders', 'By month');
  await pick('Which files', 'Every file of the library');
  fireEvent.click(screen.getByRole('switch', { name: 'Move the files now, without a preview' }));
  click('Plan it');
  expect(await screen.findByRole('table', { name: 'Files of the run' })).toBeInTheDocument();
  expect(api.to(MAKE)[0]!.body).toEqual({ rule: 'month', scope: 'all', dryRun: false });
  click('Organize files');
  click('Plan it');
  await screen.findAllByRole('table', { name: 'Files of the run' });
  expect(api.to(MAKE)[1]!.body).toEqual({ rule: 'kind', scope: 'unfiled', dryRun: true });
});

test('a member is told it is for admins', async () => {
  mockApi({});
  show(<Organizer title="Organizer" />, { role: 'member' });
  expect(await screen.findByText('Only owners and admins organize files.')).toBeInTheDocument();
});

test('says when the runs cannot be read', async () => {
  mockApi({ [`GET ${ORG}`]: { status: 500, body: { error: 'Broken' } } });
  show(<Organizer title="Organizer" />);
  expect(await screen.findByText('Broken')).toBeInTheDocument();
});

test('a plan can be dropped', async () => {
  setup();
  await screen.findByRole('table', { name: 'Organizer runs' });
  click('Organize files');
  fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
  await closed();
});
