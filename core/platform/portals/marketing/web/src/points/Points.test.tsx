import { checkForm, mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { place, published } from '../contests/fixtures.ts';
import { planSchema } from '../contests/schemas.ts';
import { today } from '../common.tsx';
import { API as ORG, definition, member, owner } from '../fixtures.ts';
import { choose } from '../planner/fixtures.ts';
import type { Line, Plan, Standing } from './api.ts';
import { monthBefore, Points } from './Points.tsx';

const API = `${ORG}/points`;
const BOARD = `GET ${API}/boards/fans`;
const plan: Plan = {
  boards: [{ id: 'fans', name: 'Fans', about: '', public: true, top: 20 }, { id: 'team', name: 'Team', about: '', public: false, top: 10 }],
  rules: [{ name: 'Purchase', source: 'orders', board: 'fans', points: 2, per: 100, most: 0, perDay: 0, on: true }, { name: 'Review', source: 'reviews', board: 'fans', points: 5, per: 0, most: 0, perDay: 0, on: true }],
  rewards: [{ board: 'fans', period: 'month', from: 1, to: 1, title: 'Free tea', about: '', on: true }], lowest: 0,
};
const standing = (more: Partial<Standing> = {}): Standing => ({
  board: plan.boards[0]!, period: 'month', key: '2026-12', from: '2026-11-30T18:30:00Z', until: '2026-12-31T18:30:00Z', over: false, rows: [place({ who: 'asha@example.com' }), place({ rank: 2, who: 'phone', name: '', reward: '' })], people: 2,
  rewards: [{ from: 1, to: 1, title: 'Free tea', about: '' }, { from: 2, to: 3, title: 'A cup', about: '' }], versions: [], ...more,
});
const line = (more: Partial<Line> = {}): Line => ({
  id: 'l1', board: 'fans', person: 'asha@example.com', name: 'Asha Rao', source: 'orders', rule: 'Purchase', label: '#1042', points: 18, at: '2026-12-18T10:00:00Z', counts: '2026-12-18T10:00:00Z', by: 'x', note: '', undo: false, ...more,
});
const show = (session = owner, path = '/o/acme') => renderPage(<Points title="Points" />, { definition, session, path });
const press = async (name: string | RegExp, scope: HTMLElement = document.body) => userEvent.click(await within(scope).findByRole('button', { name }));

it('knows the month before', () => {
  expect([monthBefore('2026-12'), monthBefore('2026-01')]).toEqual(['2026-11', '2025-12']);
});

it('shows a leaderboard for a period, and who somebody is', async () => {
  const api = mockApi({ [`GET ${API}/plan`]: { status: 500, body: { error: 'Down' } }, [BOARD]: { status: 500, body: { error: 'No board now' } } });
  show(member);
  await screen.findByText('Down');
  api.set(`GET ${API}/plan`, plan);
  await press('Try again');
  await screen.findByText('No board now');
  api.set(BOARD, standing());
  await press('Try again');
  expect(await screen.findByRole('link', { name: 'http://localhost:3000/c/acme/board/fans' })).toBeInTheDocument();
  expect(screen.getByText('Places 2 to 3: A cup')).toBeInTheDocument();
  expect(screen.getByText('Winners are published once the period is over.')).toBeInTheDocument();
  api.set(`GET ${API}/person`, { status: 404, body: { error: 'Nobody' } });
  await userEvent.click(screen.getByText('Asha Rao'));
  let box = await screen.findByRole('dialog', { name: 'asha@example.com' });
  await within(box).findByText('Nobody');
  api.set(`GET ${API}/person`, { person: 'asha@example.com', name: 'Asha Rao', boards: [{ board: 'fans', balance: 18 }, { board: 'gone', balance: 1 }], lines: [line(), line({ id: 'l2', points: -18, undo: true, note: 'Cancelled' })] });
  await press('Try again', box);
  box = await screen.findByRole('dialog', { name: 'Asha Rao' });
  expect(within(box).getByText('18 points')).toBeInTheDocument();
  expect(within(box).getByText('Purchase · #1042 · taken back · Cancelled')).toBeInTheDocument();
  await press('Close', box);
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  api.set(`GET ${API}/person`, { person: 'phone', name: '', boards: [], lines: [] });
  await userEvent.click(screen.getByText('phone'));
  expect(await screen.findByText('No lines yet.')).toBeInTheDocument();
  await press('Close');
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

  api.set(BOARD, standing({ key: 'x', over: true, rewards: [], versions: [published()] }));
  await choose('Period', 'Last month');
  expect(await screen.findByRole('button', { name: 'Ask for a correction' })).toBeInTheDocument();
  expect(api.to(BOARD).at(-1)!.query.get('period')).toBe(monthBefore(today().slice(0, 7)));
  fireEvent.change(screen.getByLabelText('Another month'), { target: { value: '2024-02' } });
  await waitFor(() => expect(api.to(BOARD).at(-1)!.query.get('period')).toBe('2024-02'));
  expect(await screen.findByLabelText('Period')).toHaveTextContent('2024-02');
  fireEvent.change(screen.getByLabelText('Another month'), { target: { value: '' } });
  await waitFor(() => expect(screen.getByLabelText('Period')).toHaveTextContent('This month'));
  api.set(`GET ${API}/boards/team`, standing({ board: plan.boards[1]!, period: 'all', key: 'all', from: null, until: null, rewards: [], rows: [], people: 0 }));
  await choose('Leaderboard', 'Team');
  expect(await screen.findByText('Nobody has points in this period yet.')).toBeInTheDocument();
  expect(screen.queryByText('Winners')).not.toBeInTheDocument();
}, 30_000);

it('shows the history and gives points by hand', async () => {
  const HISTORY = `GET ${API}/history`;
  const GIVE = `POST ${API}/give`;
  const lines = [line(), line({ id: 'l2', name: '', board: 'gone', points: -5, source: 'manual', rule: 'By hand', label: '', note: 'Spent' })];
  const api = mockApi({ [`GET ${API}/plan`]: plan, [HISTORY]: { items: lines, total: 2 }, [GIVE]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { points: 'They have 3: you can take 3 at most' } } } });
  show(owner, '/o/acme?selectedtab=history');
  expect(await screen.findByText('+18')).toBeInTheDocument();
  expect(screen.getByText('By hand · Spent')).toBeInTheDocument();
  expect(api.to(HISTORY)[0]!.query.get('sort')).toBe('');
  await userEvent.click(screen.getByRole('button', { name: 'Points' }));
  await waitFor(() => expect(api.to(HISTORY).at(-1)!.query.get('sort')).toMatch(/^-?points$/));
  const first = api.to(HISTORY).at(-1)!.query.get('sort');
  await userEvent.click(screen.getByRole('button', { name: 'Points' }));
  await waitFor(() => expect(api.to(HISTORY).at(-1)!.query.get('sort')).not.toBe(first));
  await choose('Leaderboard', 'Fans');
  await choose('What for', 'Given by hand');
  await waitFor(() => expect(Object.fromEntries(api.to(HISTORY).at(-1)!.query)).toMatchObject({ board: 'fans', source: 'manual' }));
  api.set(`GET ${API}/person`, () => new Promise(() => {}));
  await userEvent.click(await screen.findByText('+18'));
  await press('Close', await screen.findByRole('dialog'));
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

  await press('Give points');
  await press('Cancel', await screen.findByRole('dialog'));
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  await press('Give points');
  const box = await screen.findByRole('dialog', { name: 'Give points' });
  const type = (label: string, value: string) => fireEvent.change(within(box).getByLabelText(label), { target: { value } });
  type('Points', '0');
  await press('Save', box);
  for (const text of ['Give their email address', 'Give a number, but not 0', 'Say why, for the history']) expect(await within(box).findByText(text)).toBeInTheDocument();
  type('Email address', 'asha@example.com');
  type('Points', '-5');
  type('What for', 'Spent');
  await press('Save', box);
  expect(await within(box).findByText('They have 3: you can take 3 at most')).toBeInTheDocument();
  api.set(GIVE, { balance: 1 });
  type('Points', '-2');
  const before = api.to(HISTORY).length;
  await press('Save', box);
  expect(await screen.findByText('Saved. They have 1 point now.')).toBeInTheDocument();
  await waitFor(() => expect(api.to(HISTORY).length).toBeGreaterThan(before));
  const [one, two] = api.to(GIVE).map((c) => c.body as { once: string; points: number });
  expect([one!.once === two!.once, two!.points]).toEqual([true, -2]);
}, 30_000);

it('sets what counts', async () => {
  const api = mockApi({ [`GET ${API}/plan`]: plan, [`PUT ${API}/plan`]: plan });
  show(owner, '/o/acme?selectedtab=rules');
  const group = (name: string) => screen.findByRole('group', { name });
  const type = (scope: HTMLElement, label: string, value: string) => fireEvent.change(within(scope).getByLabelText(label), { target: { value } });
  expect(within(await group('Leaderboard 1')).getByLabelText('Short name in the address')).toBeDisabled();
  await press('Add a leaderboard');
  const board = await group('Leaderboard 3');
  type(board, 'Short name in the address', 'fans');
  await press('Add an action');
  const action = await group('Action 3');
  expect(within(action).getByLabelText('For every full amount of')).toBeInTheDocument();
  await press('Add a reward');
  await press('Save');
  for (const text of ['Give the board a name', 'Say what people read in their history', 'Name the reward']) expect(await screen.findByText(text)).toBeInTheDocument();
  expect(screen.getAllByText('Another board has this address').length).toBeGreaterThan(0);
  expect(screen.getAllByText('This action counts on this board already').length).toBeGreaterThan(0);
  type(board, 'Short name in the address', 'partners');
  type(board, 'Name', 'Partners');
  type(action, 'Your word for it', 'Visit');
  await choose('What happened', 'A lead becomes a customer', action);
  expect(within(action).queryByLabelText('For every full amount of')).not.toBeInTheDocument();
  await choose('Leaderboard', 'Partners', action);
  const reward = await group('Reward 2');
  type(reward, 'Reward', 'A cup');
  await press('Save');
  expect(await screen.findByText('Saved. It counts from now on.')).toBeInTheDocument();
  expect(api.to(`PUT ${API}/plan`)[0]!.body).toMatchObject({
    boards: [{ id: 'fans', top: 20 }, { id: 'team' }, { id: 'partners', name: 'Partners', public: false }], lowest: 0,
    rules: [{ points: 2, per: 100 }, { name: 'Review' }, { name: 'Visit', source: 'leads', board: 'partners', points: 10, per: 0, on: true }],
    rewards: [{ title: 'Free tea' }, { board: 'fans', period: 'month', from: 1, to: 1, title: 'A cup', on: true }],
  });
}, 30_000);

it('offers no board that has no address, and checks the places of rewards', async () => {
  const bare = { ...plan, boards: [{ ...plan.boards[0]!, id: '', name: '' }, { ...plan.boards[1]!, name: '' }], rules: [], rewards: [] };
  mockApi({ [`GET ${API}/plan`]: { ...bare, boards: [{ ...plan.boards[0]!, id: '' }] } });
  const { unmount } = show(owner, '/o/acme?selectedtab=rules');
  await press('Add an action');
  await press('Add a reward');
  await userEvent.click(within(await screen.findByRole('group', { name: 'Action 1' })).getByLabelText('Leaderboard'));
  expect(screen.queryByRole('option')).not.toBeInTheDocument();
  unmount();
  mockApi({ [`GET ${API}/plan`]: bare });
  show(owner, '/o/acme?selectedtab=rules');
  await press('Add an action');
  expect(await screen.findByText('team')).toBeInTheDocument();
  const wrong = { ...plan, rewards: [{ ...plan.rewards[0]!, from: 3, to: 2 }], rules: [{ ...plan.rules[0]!, board: '' }] };
  expect(checkForm(planSchema, wrong).errors).toEqual({ 'rewards.0.to': 'The last place comes after the first', 'rules.0.board': 'Pick a board' });
}, 20_000);

it('tells members what counts', async () => {
  const api = mockApi({ [`GET ${API}/plan`]: plan });
  const { unmount } = show(member, '/o/acme?selectedtab=rules');
  expect(await screen.findByText('Purchase: 2 for every 100')).toBeInTheDocument();
  expect(screen.getByText('Review: 5')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Save' })).not.toBeInTheDocument();
  unmount();
  api.set(`GET ${API}/plan`, { ...plan, rules: [] });
  show(member, '/o/acme?selectedtab=rules');
  expect(await screen.findByText(/^Nothing counts by itself yet/)).toBeInTheDocument();
});
