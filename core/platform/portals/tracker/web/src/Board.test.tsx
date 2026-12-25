import type { PortalDefinition } from '@dashapp/platform-ui';
import { find, here, opener, rec, refused } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import portal from '../../portal.json';
import { Board } from './Board.tsx';
import { Health } from './Health.tsx';
import { Sprints } from './Sprints.tsx';
import { click, pick, type } from './test/fixtures.ts';
import { type BoardPage, type Health as Project, shown, type Task, weigh } from './tickets.ts';

const task = (key: string, extra: Partial<Task> = {}): Task => ({
  id: key.toLowerCase(), version: 1, key, title: `Task ${key}`, type: 'task', priority: 'medium', assignee: null, points: null, dueDate: null, labels: null, sprint: null, milestone: null,
  epic: null, status: 'open', estimateHours: null, column: 'todo', ...extra,
});
const TASKS = [
  task('WEB-1', { title: 'Cart', type: 'bug', priority: 'highest', assignee: 'ben@acme.com', points: 3, dueDate: '2020-01-02', labels: ['shop'], sprint: 's1', milestone: 'm1' }),
  task('WEB-2', { title: 'Search', status: 'done', column: 'done', sprint: 's1', dueDate: '2020-01-02' }),
  task('WEB-3', { title: 'Shop', type: 'epic' }),
];
const sprint = (id: string, name: string, status: 'planned' | 'active' | 'completed', extra = {}) => ({ id, name, status, startDate: null, endDate: null, goal: null, pointsPlanned: null, pointsDone: null, ...extra });
const PAGE: BoardPage = {
  projects: [{ id: 'p1', name: 'Website', status: 'open' }, { id: 'p2', name: 'App', status: 'planning' }], mayPlan: true,
  board: {
    project: 'p1', columns: [{ id: 'todo', name: 'To do', done: false }, { id: 'done', name: 'Done', done: true }], tasks: TASKS,
    sprints: [sprint('s0', 'Zero', 'completed'), sprint('s1', 'One', 'active', { startDate: '2026-03-01', endDate: '2026-03-14', goal: 'Sell' }), sprint('s2', 'Two', 'planned')],
    milestones: [{ id: 'm1', name: 'Launch', status: 'planned', dueDate: '2020-02-01' }, { id: 'm2', name: 'Beta', status: 'hit', dueDate: '2020-01-05' }, { id: 'm4', name: 'Later', status: 'planned', dueDate: null }, { id: 'm3', name: 'Alpha', status: 'missed', dueDate: '2020-01-01' }],
  },
};
const O = '/api/o/acme';
const open = opener(portal as PortalDefinition, { [`GET ${O}/board`]: PAGE, [`GET ${O}/staff`]: { items: [{ email: 'ida@acme.com', name: 'Ida Low', role: 'member' }] } });
const column = (name: string) => screen.getByRole('region', { name });

test('filters and sums of tasks', () => {
  const keys = (f: Partial<Parameters<typeof shown>[1]>) => shown(TASKS, { sprint: '', who: '', type: '', words: '', ...f }).map((x) => x.key);
  expect(keys({ sprint: 'none' })).toEqual(['WEB-3']);
  expect(keys({ who: 'ben@acme.com', type: 'bug', words: 'SHOP' })).toEqual(['WEB-1']);
  expect(weigh(TASKS)).toEqual({ done: 0, all: 3, points: true });
  expect(weigh(TASKS.slice(1))).toEqual({ done: 1, all: 2, points: false });
});

test('cards move by menu and by dragging, and a refusal is said', async () => {
  const { api } = open(Board, 'board', { [`POST ${O}/board/move`]: { task: {} } });
  expect(await screen.findByRole('heading', { name: 'To do' })).toBeInTheDocument();
  expect(within(column('To do: 2')).getByText(/^Late:/)).toBeInTheDocument();
  click('Move WEB-1');
  fireEvent.click(await screen.findByRole('menuitem', { name: 'Move to Done' }));
  const moves = () => api.to(`POST ${O}/board/move`).map((c) => c.body);
  await waitFor(() => expect(moves()).toEqual([{ task: 'web-1', column: 'done' }]));
  click('Move WEB-3');
  fireEvent.keyDown(await screen.findByRole('menu'), { key: 'Escape' });

  const card = screen.getByText('Shop').closest('li')!;
  const data = { dataTransfer: { setData: vi.fn() } };
  fireEvent.dragOver(column('Done: 1'));
  fireEvent.drop(column('Done: 1'));
  fireEvent.dragStart(card, data);
  fireEvent.dragOver(column('To do: 2'));
  fireEvent.drop(column('To do: 2'));
  fireEvent.dragStart(card, data);
  fireEvent.dragEnd(card);
  api.set(`POST ${O}/board/move`, refused('This project is not for you.', 403));
  fireEvent.dragStart(card, data);
  fireEvent.drop(column('Done: 1'));
  expect(await screen.findByText('This project is not for you.')).toBeInTheDocument();
  expect(moves()).toHaveLength(2);
  fireEvent.click(screen.getByText('Cart'));
  await waitFor(() => expect(here()).toBe('/board/WEB-1'));
});

test('filters, a quick task and the project are in the address', async () => {
  const { api } = open(Board, 'board', { [`POST ${O}/m/tasks`]: rec('n', {}) });
  await screen.findByText('Cart');
  await pick('Sprint', 'One');
  expect(screen.queryByText('Shop')).toBeNull();
  const quick = screen.getByRole('textbox', { name: 'Add a task to Done' });
  fireEvent.submit(quick);
  fireEvent.change(quick, { target: { value: ' Footer ' } });
  fireEvent.submit(quick);
  await waitFor(() => expect(api.to(`POST ${O}/m/tasks`)[0]?.body).toEqual({ values: { title: 'Footer', project: 'p1', column: 'done', status: 'done', type: 'task', priority: 'medium', sprint: 's1' } }));
  fireEvent.change(screen.getByRole('textbox', { name: 'Add a task to To do' }), { target: { value: 'Head' } });
  fireEvent.submit(screen.getByRole('textbox', { name: 'Add a task to To do' }));
  await waitFor(() => expect(api.to(`POST ${O}/m/tasks`)).toHaveLength(2));
  await pick('Person', 'ben@acme.com');
  await pick('Type', 'Bug');
  type('Search', 'nothing');
  expect(screen.queryByText('Cart')).toBeNull();
  expect(here()).toBe('/board?sprint=s1&who=ben%40acme.com&type=bug');
  for (const name of ['Sprint', 'Type']) await pick(name, 'All');
  await pick('Person', 'Everybody');
  await pick('Project', 'App');
  await waitFor(() => expect(api.to(`GET ${O}/board`).at(-1)!.query.get('project')).toBe('p2'));
});

test('a task with everything about it', async () => {
  const { api } = open(Board, 'board', { [`POST ${O}/m/tasks`]: rec('n', {}) });
  await screen.findByText('Cart');
  click('New task');
  const dialog = within(await screen.findByRole('dialog', { name: 'New task' }));
  fireEvent.change(dialog.getByRole('textbox', { name: /^Task/ }), { target: { value: 'Pay' } });
  for (const name of ['People', 'Planning']) fireEvent.click(dialog.getByRole('button', { name }));
  await pick('Epic', 'WEB-3 Shop');
  await find('Whose task', /Ida Low/, 'Ida');
  fireEvent.click(dialog.getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(api.to(`POST ${O}/m/tasks`)[0]?.body).toMatchObject({ values: { title: 'Pay', epic: 'web-3', assignee: 'ida@acme.com', project: 'p1', status: 'open', type: 'task' } }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  click('New task');
  fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
});

test('columns are named, added and given a meaning', async () => {
  const { api } = open(Board, 'board', { [`POST ${O}/board/columns`]: { saved: true } });
  await screen.findByText('Cart');
  click('Columns');
  fireEvent.click(await screen.findByRole('button', { name: 'Add a column' }));
  click('Save');
  expect(await screen.findByText('Give the column a name')).toBeInTheDocument();
  const names = screen.getAllByRole('textbox', { name: 'Name' });
  fireEvent.change(names[2]!, { target: { value: 'Review' } });
  click('Save');
  await waitFor(() => expect(api.to(`POST ${O}/board/columns`)[0]?.body).toEqual({
    project: 'p1', columns: [{ id: 'todo', name: 'To do', done: false }, { id: 'done', name: 'Done', done: true }, { id: '', name: 'Review', done: false }],
  }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  click('Columns');
  fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
});

test('somebody without a project is told so', async () => {
  const none = { [`GET ${O}/board`]: { projects: [], mayPlan: false, board: null } };
  open(Board, 'board', none, 'member');
  expect(await screen.findByText(/^There is no project for you yet/)).toBeInTheDocument();
  open(Sprints, 'sprints', none, 'member');
  await waitFor(() => expect(screen.getAllByText(/^There is no project for you yet/)).toHaveLength(2));
});

const VALUES = {
  key: 'WEB-1', title: 'Cart', project: 'p1', type: 'bug', priority: 'high', status: 'open', column: 'todo', assignee: 'ben@acme.com', reporter: 'asha@acme.com', dueDate: '2026-03-04', points: 3, sprint: 's1',
  labels: ['shop'], link: 'https://acme.com/bug', notes: 'It is empty.', files: [],
};
const said = (id: string, author: string, name: string) => ({ ...rec(id, { text: `By ${name}`, author, files: [] }), name });
const TICKET = {
  task: rec('web-1', VALUES, { project: 'Website', sprint: 'One', epic: 'Shop' }), parts: [task('WEB-9', { title: 'Part', points: 1 })], mayPlan: true,
  comments: [said('c1', 'ben@acme.com', 'Ben Roy'), said('c2', 'asha@acme.com', 'Asha Rao')], columns: PAGE.board!.columns,
};
const ONE = `GET ${O}/tickets/WEB-1`;

test('the page of a task: comments, sharing, moving and its log', async () => {
  const { api } = open(Board, 'board/WEB-1', {
    [ONE]: TICKET, [`POST ${O}/m/comments`]: rec('c3', {}), [`DELETE ${O}/m/comments/c1`]: {}, [`POST ${O}/board/move`]: {}, [`POST ${O}/tickets/WEB-1/share`]: { sent: 1 },
    [`GET ${O}/changes/tasks`]: { items: [], total: 0, page: 1, pageSize: 25 },
  });
  expect(await screen.findByRole('heading', { name: 'Cart' })).toBeInTheDocument();
  expect(screen.getByText('It is empty.')).toBeInTheDocument();
  click('Add comment');
  expect(await screen.findByText('Write something first')).toBeInTheDocument();
  type('Comment', 'Blue, please');
  click('Add comment');
  await waitFor(() => expect(api.to(`POST ${O}/m/comments`)[0]?.body).toEqual({ values: { text: 'Blue, please', files: [], task: 'web-1', about: 'WEB-1' } }));
  const remove = within(screen.getByRole('article', { name: 'Comment by Ben Roy' }));
  fireEvent.click(remove.getByRole('button', { name: 'Delete' }));
  expect(await screen.findByText('Comment deleted.')).toBeInTheDocument();
  await pick('Column', 'Done');
  expect(await screen.findByText('Moved.')).toBeInTheDocument();

  const writeText = vi.fn().mockResolvedValue(undefined);
  vi.stubGlobal('navigator', Object.assign(navigator, { clipboard: { writeText } }));
  click('Copy link');
  await waitFor(() => expect(writeText).toHaveBeenCalledWith(expect.stringMatching(/\/o\/acme\/board\/WEB-1$/)));

  click('Share');
  await find('Add a colleague', /Ida Low/, 'Ida');
  const chip = await screen.findByText('ida@acme.com');
  fireEvent.click(chip.parentElement!.querySelector('svg')!);
  expect(screen.queryByText('ida@acme.com')).toBeNull();
  await find('Add a colleague', /Ida Low/, 'Ida');
  type('Note', 'Look');
  click('Send');
  await waitFor(() => expect(api.to(`POST ${O}/tickets/WEB-1/share`)[0]?.body).toEqual({ to: ['ida@acme.com'], note: 'Look' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  click('Share');
  fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

  click('Change log');
  expect(await screen.findByText(/^No changes here/)).toBeInTheDocument();
  expect(api.to(`GET ${O}/changes/tasks`)[0]!.query.get('record')).toBe('web-1');
  fireEvent.click(screen.getByRole('button', { name: /close/i }));
  await waitFor(() => expect(screen.queryByText(/^No changes here/)).toBeNull());
  fireEvent.click(screen.getByRole('button', { name: 'WEB-9 Part' }));
  await waitFor(() => expect(here()).toBe('/board/WEB-9'));
});

test('a task is edited and deleted', async () => {
  const { api } = open(Board, 'board/WEB-1', { [ONE]: TICKET, [`PUT ${O}/m/tasks/web-1`]: TICKET.task, [`DELETE ${O}/m/tasks/web-1`]: {} });
  await screen.findByRole('heading', { name: 'Cart' });
  click('Edit');
  const dialog = within(await screen.findByRole('dialog', { name: 'Edit task' }));
  fireEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  click('Edit');
  const again = within(await screen.findByRole('dialog', { name: 'Edit task' }));
  fireEvent.change(again.getByRole('textbox', { name: /^Task/ }), { target: { value: 'Basket' } });
  fireEvent.click(again.getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(api.to(`PUT ${O}/m/tasks/web-1`)[0]?.body).toMatchObject({ version: 1, values: { title: 'Basket', key: 'WEB-1', status: 'open', column: 'todo' } }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  for (const name of ['Cancel', 'Delete']) {
    fireEvent.click(screen.getAllByRole('button', { name: 'Delete' })[0]!);
    fireEvent.click(within(await screen.findByRole('dialog', { name: 'Delete WEB-1?' })).getByRole('button', { name }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  }
  await waitFor(() => expect(here()).toBe('/board'));
});

test('what a member may not do is not there, and a refusal keeps the page', async () => {
  const bare = { ...TICKET, mayPlan: false, parts: [], task: rec('web-1', { ...VALUES, labels: null, notes: null, link: null }) };
  const { api } = open(Board, 'board/WEB-1', { [ONE]: bare, [`POST ${O}/board/move`]: refused('No') }, 'member');
  expect(await screen.findByText('No description.')).toBeInTheDocument();
  expect(screen.getAllByRole('button', { name: 'Delete' })).toHaveLength(1);
  expect(within(screen.getByRole('article', { name: 'Comment by Asha Rao' })).getByRole('button', { name: 'Delete' })).toBeInTheDocument();
  await pick('Column', 'Done');
  expect(await screen.findByText('No')).toBeInTheDocument();
  api.set(ONE, { ...bare, comments: [] });
  await pick('Column', 'Done');
  open(Board, 'board/WEB-1', { [ONE]: { ...bare, comments: [] } }, 'member');
  expect(await screen.findByText('No comments yet.')).toBeInTheDocument();
});

test('refused changes of a task are said', async () => {
  open(Board, 'board/WEB-1', { [ONE]: TICKET, [`DELETE ${O}/m/tasks/web-1`]: refused('Not this one'), [`DELETE ${O}/m/comments/c1`]: refused('Not yours'), [`POST ${O}/tickets/WEB-1/share`]: refused('Nobody') });
  await screen.findByRole('heading', { name: 'Cart' });
  const [task1, comment] = screen.getAllByRole('button', { name: 'Delete' });
  fireEvent.click(comment!);
  expect(await screen.findByText('Not yours')).toBeInTheDocument();
  fireEvent.click(task1!);
  fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
  expect(await screen.findByText('Not this one')).toBeInTheDocument();
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  click('Share');
  await find('Add a colleague', /Ida Low/, 'Ida');
  click('Send');
  expect(await screen.findByText('Nobody')).toBeInTheDocument();
});

test('a sprint is planned, changed, completed and opened', async () => {
  const { api } = open(Sprints, 'sprints', {
    [`POST ${O}/m/sprints`]: {}, [`GET ${O}/m/sprints/s2`]: rec('s2', { name: 'Two', project: 'p1', status: 'planned' }), [`PUT ${O}/m/sprints/s2`]: {}, [`POST ${O}/sprints/s1/complete`]: { moved: 1, done: 1 },
  });
  const one = within(await screen.findByRole('listitem', { name: 'One' }));
  expect(one.getByText('0 of 3 points done')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Start' })).toBeNull();
  click('New sprint');
  click('Save');
  expect(await screen.findByText('Give the sprint a name')).toBeInTheDocument();
  type('Name', 'Three');
  click('Save');
  await waitFor(() => expect(api.to(`POST ${O}/m/sprints`)[0]?.body).toEqual({ values: { name: 'Three', startDate: '', endDate: '', goal: '', project: 'p1', status: 'planned' } }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  fireEvent.click(within(screen.getByRole('listitem', { name: 'Two' })).getByRole('button', { name: 'Edit' }));
  type('Goal', 'Ship');
  click('Save');
  await waitFor(() => expect(api.to(`PUT ${O}/m/sprints/s2`)[0]?.body).toMatchObject({ version: 1, values: { name: 'Two', goal: 'Ship', status: 'planned' } }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  fireEvent.click(one.getByRole('button', { name: 'Complete' }));
  const dialog = within(await screen.findByRole('dialog', { name: 'Complete One' }));
  expect(dialog.getByText('1 task is not done.')).toBeInTheDocument();
  await pick('Unfinished tasks go to', 'The backlog');
  fireEvent.click(dialog.getByRole('button', { name: 'Complete' }));
  await waitFor(() => expect(api.to(`POST ${O}/sprints/s1/complete`)[0]?.body).toEqual({ to: '' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  fireEvent.click(one.getByRole('button', { name: 'Open on the board' }));
  await waitFor(() => expect(here()).toBe('/board?project=p1&sprint=s1'));
});

test('a planned sprint starts when none runs, and a finished one has nothing left', async () => {
  const board = { ...PAGE.board!, milestones: [], sprints: [sprint('s2', 'Two', 'planned')] };
  const { api } = open(Sprints, 'sprints', { [`GET ${O}/board`]: { ...PAGE, board }, [`POST ${O}/sprints/s2/start`]: {} });
  expect(await screen.findByText(/^No milestones yet/)).toBeInTheDocument();
  api.set(`GET ${O}/board`, { ...PAGE, board: { ...board, sprints: [sprint('s2', 'Two', 'active')] } });
  click('Start');
  expect(await screen.findByText('Sprint started.')).toBeInTheDocument();
  fireEvent.click(await screen.findByRole('button', { name: 'Complete' }));
  expect(await screen.findByText('Everything in it is done.')).toBeInTheDocument();
  click('Cancel');
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
});

test('a project without sprints says what they are', async () => {
  open(Sprints, 'sprints', { [`GET ${O}/board`]: { ...PAGE, mayPlan: false, board: { ...PAGE.board!, sprints: [sprint('s9', 'Nine', 'completed', { pointsDone: 5, pointsPlanned: 8 })], tasks: [] } } }, 'member');
  expect(await screen.findByText('5 of 8 points done')).toBeInTheDocument();
  open(Sprints, 'sprints', { [`GET ${O}/board`]: { ...PAGE, board: { ...PAGE.board!, tasks: [task('WEB-5', { sprint: 's1', status: 'done' })] } } });
  expect(await screen.findByText('1 of 1 tasks done')).toBeInTheDocument();
  open(Sprints, 'sprints', { [`GET ${O}/board`]: { ...PAGE, mayPlan: false, board: { ...PAGE.board!, sprints: [] } } }, 'member');
  expect(await screen.findByText(/^No sprints yet/)).toBeInTheDocument();
});

test('projects by their health, the worst with its reasons', async () => {
  const project: Project = {
    id: 'p1', name: 'Website', client: 'Globex', status: 'open', score: 45, level: 'risk', reasons: [{ code: 'over-budget', n: 120 }], tasks: 4, done: 1, progress: 25, usedMs: 12 * 3_600_000, budgetHours: 10,
    openBugs: 0, late: 0, startDate: '2026-01-01', endDate: '2026-04-01', elapsed: 60,
  };
  const { api } = open(Health, 'health', { [`GET ${O}/board/health`]: { projects: [project, { ...project, id: 'p2', name: 'App', level: 'good', reasons: [], budgetHours: null, elapsed: null }] } });
  expect(await screen.findByText('120% of its budgeted hours are used.')).toBeInTheDocument();
  expect(screen.getByText('Budgeted hours used: 120%')).toBeInTheDocument();
  expect(screen.getByText('On track')).toBeInTheDocument();
  fireEvent.click(screen.getAllByRole('button', { name: 'Open the board' })[0]!);
  await waitFor(() => expect(here()).toBe('/board?project=p1'));
  api.set(`GET ${O}/board/health`, { projects: [] });
  open(Health, 'health', { [`GET ${O}/board/health`]: { projects: [] } });
  expect(await screen.findByText('No running projects.')).toBeInTheDocument();
});
