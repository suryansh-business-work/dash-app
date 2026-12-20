import { mockApi, type ApiCall } from '@dashapp/platform-ui/testing';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { asks, figure, open, view } from '../fixtures.ts';
import { keepToken, tokenOf, type PublicBoard, type View } from './api.ts';
import { ContestApp, contestOrg } from './ContestApp.tsx';

const LIST = '/api/p/acme/contests';
const ONE = `${LIST}/c1`;
const go = (path = '') => {
  window.history.pushState({}, '', `/c/acme${path}`);
  return render(<ContestApp org="acme" />);
};
const press = async (name: string | RegExp) => userEvent.click(await screen.findByRole('button', { name }));
const type = (label: string | RegExp, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
const inside = (more: Partial<NonNullable<View['entry']>> = {}) => ({ shown: 'A. R.', done: false, out: false, answers: {}, score: 0, most: 15, ...more });

beforeEach(() => {
  localStorage.clear();
  keepToken('acme', 'c1', null);
});
afterEach(() => vi.restoreAllMocks());

it('knows its own addresses', () => {
  expect(['/c/acme', '/c/acme/', '/c/acme/c1', '/o/acme', '/c/', '/campaigns/x'].map(contestOrg)).toEqual(['acme', 'acme', 'acme', null, null, null]);
});

it('lists what is open, what is over and the leaderboards', async () => {
  const api = mockApi({ [`GET ${LIST}`]: { status: 500, body: { error: 'Down' } } });
  const first = go();
  await screen.findByText('Down');
  api.set(`GET ${LIST}`, { org: 'Acme', items: [], boards: [] });
  await press('Try again');
  expect(await screen.findByText('There is nothing to take part in right now.')).toBeInTheDocument();
  first.unmount();
  api.set(`GET ${LIST}`, { org: 'Acme', items: [open({ startsAt: '2026-12-01T10:00:00Z' }), open({ id: 'c2', name: 'Old poll', state: 'ended', endsAt: null })], boards: [{ id: 'fans', name: 'Fans', about: 'Our best' }, { id: 'team', name: 'Team', about: '' }] });
  api.set(`GET ${ONE}`, view());
  go();
  expect(within(await screen.findByRole('region', { name: 'Over' })).getByRole('link', { name: 'Old poll' })).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'Fans' })).toHaveAttribute('href', '/c/acme/board/fans');
  await userEvent.click(within(screen.getByRole('region', { name: 'Take part' })).getByRole('link', { name: 'Tea quiz' }));
  expect(await screen.findByRole('heading', { level: 1, name: 'Tea quiz' })).toBeInTheDocument();
  await userEvent.click(screen.getByRole('link', { name: 'All contests' }));
  expect(await screen.findByRole('heading', { level: 1, name: 'Acme' })).toBeInTheDocument();
});

it('says when there is nothing at an address', async () => {
  mockApi({});
  go('/a/b/c');
  expect(await screen.findByText('There is nothing at this address.')).toBeInTheDocument();
});

it('shows a leaderboard without addresses', async () => {
  const board: PublicBoard = {
    org: 'Acme', board: { id: 'fans', name: 'Fans', about: '' }, period: 'month', key: '2026-12', rows: [{ rank: 1, shown: 'A. R.', score: 30, reward: 'Free tea' }, { rank: 2, shown: 'Tea fan', score: 10, reward: '' }], people: 2,
    rewards: [{ from: 1, to: 1, title: 'Free tea', about: '' }], earns: [{ name: 'Purchase', points: 2, per: 100 }, { name: 'Review', points: 5, per: 0 }], published: null,
  };
  const api = mockApi({ 'GET /api/p/acme/boards/fans': { status: 404, body: { error: 'There is no leaderboard at this address.' } } });
  go('/board/fans');
  await screen.findByText('There is no leaderboard at this address.');
  api.set('GET /api/p/acme/boards/fans', (c: ApiCall) => (c.query.get('period') === 'all'
    ? { ...board, rows: [], people: 0, rewards: [], earns: [], published: { title: 'Fans', version: 2, at: '2026-12-18T10:00:00Z', rows: board.rows } } : board));
  await press('Try again');
  expect(await screen.findByText('Tea fan')).toBeInTheDocument();
  expect(screen.getByText('Purchase: 2 points for every 100 spent')).toBeInTheDocument();
  expect(screen.getByText('Review: 5 points')).toBeInTheDocument();
  await userEvent.click(screen.getByLabelText('Period'));
  await userEvent.click(await screen.findByRole('option', { name: 'All time' }));
  expect(await screen.findByText(/, corrected$/)).toBeInTheDocument();
  expect(screen.getByText('Nobody has points in this period yet.')).toBeInTheDocument();
});

it('lets somebody in with a code and goes through the questions', async () => {
  const api = mockApi({ [`GET ${ONE}`]: view(), [`POST ${ONE}/enter`]: { code: true }, [`POST ${ONE}/confirm`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { code: 'This code is wrong' } } } });
  go('/c1');
  await press('Start');
  for (const text of ['Give your name', 'Give your email address', 'Tick the box to take part']) expect(await screen.findByText(text)).toBeInTheDocument();
  type('Name others see (optional)', 'call 98765 43210');
  expect(await screen.findByText('Pick a name without an address or number')).toBeInTheDocument();
  type('Name others see (optional)', 'Tea fan');
  type('Your name', 'Asha Rao');
  type('Your email address', 'asha@example.com');
  await userEvent.click(screen.getByLabelText('I agree.'));
  await userEvent.click(screen.getByLabelText('Tell me of new teas.'));
  await press('Start');
  expect(await screen.findByText(/^We sent a code to asha@example.com/)).toBeInTheDocument();
  expect(api.to(`POST ${ONE}/enter`)[0]!.body).toEqual({ name: 'Asha Rao', email: 'asha@example.com', shown: 'Tea fan', consent: true, news: true, website: '' });
  await press('Change the address or get a new code');
  await press('Start');
  expect(await screen.findByLabelText('Code')).toBeInTheDocument();
  await press('Go on');
  expect(await screen.findByText('Type the code from the email')).toBeInTheDocument();
  type('Code', '123');
  expect(await screen.findByText('The code has 6 digits')).toBeInTheDocument();
  type('Code', '123456');
  await press('Go on');
  expect(await screen.findByText('This code is wrong')).toBeInTheDocument();
  api.set(`POST ${ONE}/confirm`, { token: 'tok' });
  const questions = open({ questions: asks, thanks: 'See you soon.' });
  api.set(`POST ${ONE}/me`, view({ contest: questions, entry: inside() }));
  type('Code', '123457');
  await press('Go on');

  // One question after the other; the next answer fails once.
  expect(await screen.findByRole('region', { name: 'Question 1 of 2' })).toBeInTheDocument();
  expect(tokenOf('acme', 'c1')).toBe('tok');
  expect(screen.getByRole('button', { name: 'Answer' })).toBeDisabled();
  await userEvent.click(screen.getByRole('radio', { name: 'India' }));
  api.set(`POST ${ONE}/answer`, { status: 409, body: { error: 'It is paused right now.' } });
  await press('Answer');
  expect(await screen.findByText('It is paused right now.')).toBeInTheDocument();
  const right = { pick: 'o1', stars: {}, right: true, points: 10, correct: 'o1', explain: 'In the north-east.' };
  api.set(`POST ${ONE}/answer`, view({ contest: questions, entry: inside({ answers: { q1: right }, score: 10 }), figures: [figure()] }));
  await press('Answer');
  expect(await screen.findByText('Right. 10 points. In the north-east.')).toBeInTheDocument();
  expect(screen.getByText('India (your pick)')).toBeInTheDocument();
  expect(api.to(`POST ${ONE}/answer`)[1]!.body).toEqual({ token: 'tok', question: 'q1', pick: 'o1', stars: {} });
  await press('Next question');
  await userEvent.click(await screen.findByRole('radio', { name: '60 °C' }));
  const wrong = { pick: 'o1', stars: {}, right: false, points: 0, correct: 'o2', explain: '' };
  api.set(`POST ${ONE}/answer`, view({ contest: questions, entry: inside({ answers: { q1: right, q2: wrong }, score: 10, done: true }), figures: [figure()], best: [{ rank: 1, shown: 'Tea fan', score: 10, reward: '' }], place: { rank: 1, of: 7 } }));
  await press('Answer');
  expect(await screen.findByText('Not right. The answer is: 95 °C.')).toBeInTheDocument();
  await press('Finish');
  expect(await screen.findByText('See you soon.')).toBeInTheDocument();
  expect(screen.getByText('You have 10 points of 15.')).toBeInTheDocument();
  expect(screen.getByText('Place 1 of 7 so far.')).toBeInTheDocument();
  expect(screen.getByText('You picked: 60 °C')).toBeInTheDocument();
  expect(screen.getByRole('region', { name: 'The best so far' })).toHaveTextContent('Tea fan');
}, 30_000);

it('takes ratings and shows votes', async () => {
  const picture = [{ id: 'o1', text: 'Masala', image: 'https://a.example/m.png' }, { id: 'o2', text: 'Green', image: '' }];
  const rating = open({ kind: 'rating', winner: 'options', rewards: [], rules: '', about: '', news: '', checkEmail: false, asks: 1, scale: 3, questions: [{ id: 'q1', text: 'How good?', options: picture, points: 0 }], endsAt: null });
  const api = mockApi({ [`GET ${ONE}`]: view({ contest: { ...rating, questions: null } }), [`POST ${ONE}/enter`]: { token: 'tok' }, [`POST ${ONE}/me`]: view({ contest: rating, entry: inside({ score: null }) }) });
  const page = go('/c1');
  await screen.findByText('Each address takes part once.');
  type('Your name', 'Asha');
  type('Your email address', 'asha@example.com');
  await userEvent.click(screen.getByLabelText('I agree.'));
  await press('Start');
  expect(await screen.findByRole('region', { name: 'Your answer' })).toBeInTheDocument();
  fireEvent.click(screen.getAllByRole('radio', { name: '3 Stars' })[0]!);
  // The same star once more does not take the rating away.
  fireEvent.click(screen.getAllByRole('radio', { name: '3 Stars' })[0]!, { clientX: 5 });
  expect(screen.getByRole('button', { name: 'Answer' })).toBeDisabled();
  fireEvent.click(screen.getAllByRole('radio', { name: '2 Stars' })[1]!);
  api.set(`POST ${ONE}/answer`, view({ contest: rating, entry: inside({ score: null, done: true, answers: { q1: { pick: '', stars: { o1: 3, o2: 2 } } } }) }));
  await press('Answer');
  expect(await screen.findByText('Masala: 3, Green: 2')).toBeInTheDocument();
  expect(api.to(`POST ${ONE}/answer`)[0]!.body).toMatchObject({ stars: { o1: 3, o2: 2 } });
  await press('Finish');
  expect(await screen.findByText('Thank you for taking part.')).toBeInTheDocument();
  page.unmount();

  const vote = open({ kind: 'vote', winner: 'options', questions: [{ id: 'q1', text: 'Which?', options: picture, points: 0 }], asks: 1 });
  api.set(`POST ${ONE}/me`, view({ contest: vote, entry: inside({ score: null }) }));
  const voting = go('/c1');
  expect(await screen.findByRole('radio', { name: 'Masala' })).toBeInTheDocument();
  voting.unmount();
  const rows = [{ rank: 1, shown: 'Masala', score: 12, reward: '' }];
  keepToken('acme', 'c1', null);
  api.set(`GET ${ONE}`, view({ contest: { ...vote, state: 'ended' }, figures: [figure()], published: { title: 'x', version: 1, at: '2026-12-18T10:00:00Z', rows } }));
  go('/c1');
  expect(await screen.findByRole('region', { name: 'Winners' })).not.toHaveTextContent('12');
  expect(screen.getByRole('region', { name: 'Where is Assam?' })).toHaveTextContent('75% · 3');
}, 20_000);

it('says why nobody can take part', async () => {
  const api = mockApi({});
  for (const [contest, text] of [
    [{ state: 'scheduled', startsAt: '2026-12-25T10:00:00Z' }, /^It opens .* Come back then\.$/], [{ state: 'paused' }, 'It is paused right now. Come back later.'],
    [{ state: 'ended' }, 'It is over. The winners are published here.'], [{ state: 'ended', kind: 'rating', winner: 'none' }, 'It is over.'],
  ] as const) {
    api.set(`GET ${ONE}`, view({ contest: open(contest), figures: contest.state === 'ended' ? [figure()] : [] }));
    const page = go('/c1');
    expect(await screen.findByText(text)).toBeInTheDocument();
    expect(screen.queryByRole('form', { name: 'Take part' })).not.toBeInTheDocument();
    page.unmount();
  }
});

it('remembers people, and forgets a token that ended', async () => {
  const api = mockApi({ [`GET ${ONE}`]: view({ contest: open({ kind: 'draw', asks: 0, winner: 'draw' }) }), [`POST ${ONE}/me`]: { status: 500, body: { error: 'Down' } } });
  localStorage.setItem('dashapp.contest.acme.c1', 'old');
  const page = go('/c1');
  await screen.findByText('Down');
  api.set(`POST ${ONE}/me`, { status: 403, body: { error: 'Not in it any more' } });
  await press('Try again');
  expect(await screen.findByRole('button', { name: 'Enter' })).toBeInTheDocument();
  expect(localStorage.getItem('dashapp.contest.acme.c1')).toBeNull();
  page.unmount();
  keepToken('acme', 'c1', 'tok');
  api.set(`POST ${ONE}/me`, view({ contest: open({ questions: null }), entry: inside({ out: true }) }));
  const out = go('/c1');
  expect(await screen.findByText(/^You were taken out of this contest/)).toBeInTheDocument();
  out.unmount();
  api.set(`POST ${ONE}/me`, view({ contest: open({ questions: asks, state: 'paused' }), entry: inside() }));
  const paused = go('/c1');
  expect(await screen.findByText('It is paused right now. Come back later.')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Answer' })).not.toBeInTheDocument();
  paused.unmount();
  api.set(`POST ${ONE}/me`, view({ contest: open({ questions: null, kind: 'draw' }), entry: inside({ done: true, score: null }) }));
  go('/c1');
  expect(await screen.findByRole('region', { name: 'You are in' })).toBeInTheDocument();
});

it('works in a browser that keeps nothing', () => {
  const no = () => { throw new Error('denied'); };
  vi.spyOn(Storage.prototype, 'getItem').mockImplementation(no);
  vi.spyOn(Storage.prototype, 'setItem').mockImplementation(no);
  expect(tokenOf('acme', 'c9')).toBeNull();
  keepToken('acme', 'c9', 'tok');
  expect(tokenOf('acme', 'c9')).toBe('tok');
});

it('shows a place nobody can open twice', async () => {
  mockApi({ [`GET ${ONE}`]: () => new Promise(() => {}) });
  go('/c1');
  await waitFor(() => expect(screen.getByLabelText('Loading')).toBeInTheDocument());
});
