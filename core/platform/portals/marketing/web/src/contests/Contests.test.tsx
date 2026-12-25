import { formatDateTime } from '@dashapp/platform-ui';
import { checkForm, mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Approvals } from '../Approvals.tsx';
import { API as ORG, definition, member, owner } from '../fixtures.ts';
import { choose } from '../planner/fixtures.ts';
import { newContest, publicLink, WINS, type Contest } from './api.ts';
import { datesText } from './ContestPage.tsx';
import { Contests, daysOf } from './Contests.tsx';
import { Counts } from './Counts.tsx';
import { contest, detail, entry, figure, published, question } from './fixtures.ts';
import { contestSchema, publishSchema } from './schemas.ts';
import { STARTS } from './starts.ts';

const API = `${ORG}/contests`;
const ONE = `${API}/c1`;
const TEMPLATES = `${ORG}/contest-templates`;
const PUBLISH = `${ORG}/contest-results/publish`;
const GIVEN = `${ORG}/contest-results/given`;
const show = (session = owner, path = '/o/acme') => renderPage(<Contests title="Contests" />, { definition, session, path });
const openOne = (session = owner, tab = '') => show(session, `/o/acme?contest=c1${tab && `&selectedtab=${tab}`}`);
const press = async (name: string | RegExp, scope: HTMLElement = document.body) => userEvent.click(await within(scope).findByRole('button', { name }));
const agree = async (name: string) => press(name, await screen.findByRole('dialog'));
const typeIn = (scope: HTMLElement) => (label: string | RegExp, value: string, n = 0) => fireEvent.change(within(scope).getAllByLabelText(label)[n]!, { target: { value } });

describe('the list', () => {
  it('shows every contest, the days of them and the public address', async () => {
    const api = mockApi({ [`GET ${API}`]: { status: 500, body: { error: 'Down' } } });
    show(member);
    expect(await screen.findByText('Down')).toBeInTheDocument();
    api.set(`GET ${API}`, { items: [contest(), contest({ id: 'c2', name: 'Old poll', kind: 'poll', state: 'waiting', published: 1 })] });
    api.set(`GET ${ONE}`, detail());
    await press('Try again');
    expect(await screen.findByText('Waiting for approval')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: publicLink('acme') })).toHaveAttribute('href', 'http://localhost:3000/c/acme');
    await userEvent.click(screen.getByText('Tea quiz'));
    expect(await screen.findByRole('heading', { level: 1, name: 'Tea quiz' })).toBeInTheDocument();
    await press('Back to the contests');
    expect(await screen.findByRole('table', { name: 'Contests' })).toBeInTheDocument();
  });

  it('puts the days into the calendar', async () => {
    const now = new Date();
    now.setHours(12, 0, 0, 0);
    const dated = contest({ startsAt: now.toISOString(), endsAt: now.toISOString() });
    expect(daysOf([dated, contest({ state: 'ended', endsAt: '2026-01-01T00:00:00Z' }), contest()]).map((e) => [e.title, e.done])).toEqual([['Tea quiz opens', true], ['Tea quiz closes', false], ['Tea quiz closes', true]]);
    const api = mockApi({ [`GET ${API}`]: () => new Promise(() => {}) });
    const { unmount } = show(owner, '/o/acme?selectedtab=calendar');
    expect(await screen.findByLabelText('Loading')).toBeInTheDocument();
    unmount();
    api.set(`GET ${API}`, { items: [dated] });
    api.set(`GET ${ONE}`, detail());
    show(owner, '/o/acme?selectedtab=calendar');
    await userEvent.click((await screen.findAllByText(/Tea quiz opens/))[0]!);
    expect(await screen.findByText('Back to the contests')).toBeInTheDocument();
  });

  it('says dates in words', () => {
    const at = '2026-12-01T10:00:00Z';
    expect(datesText({ startsAt: at, endsAt: at })).toBe(`Opens ${formatDateTime(at)}, closes ${formatDateTime(at)}`);
    expect(datesText({ startsAt: '', endsAt: '' })).toBe('Open once it is started, until somebody ends it');
  });
});

describe('the form', () => {
  it('makes a quiz and shows what is wrong at the fields', async () => {
    const api = mockApi({ [`GET ${API}`]: { items: [] }, [`GET ${TEMPLATES}`]: { items: [] }, [`POST ${API}`]: contest(), [`GET ${ONE}`]: detail() });
    show();
    await press('New contest');
    const box = await screen.findByRole('dialog', { name: 'New contest' });
    const type = typeIn(box);
    for (const name of [/^Who wins/, /^Dates and limits/, /^What people see/]) await press(name, box);
    type('What people agree to', '');
    type('Opens', '2026-12-20T10:00');
    type('Closes', '2026-12-19T10:00');
    await press('Add a reward', box);
    type('From place', '3');
    await press('Save', box);
    for (const text of ['Give it a name', 'Write the question', 'Write 2 to 50 options, one per line', 'Name the reward', 'The last place comes after the first', 'Say what people agree to', 'It has to end after it starts']) {
      expect(await within(box).findByText(text)).toBeInTheDocument();
    }
    type('To place', '9');
    expect(await within(box).findByText('Fewer places win than that')).toBeInTheDocument();
    expect(api.to(`POST ${API}`)).toHaveLength(0);

    type('Name', 'Tea quiz');
    type('What people agree to', 'I agree.');
    type('Closes', '2026-12-31T10:00');
    type('To place', '3');
    type('Reward', 'A cup');
    type('Question', 'Where is Assam?');
    type('Options', 'India\n\nPeru');
    await choose('Right answer', 'Peru', box);
    await choose('Equal points', 'They share the place', box);
    await press('Add a question', box);
    expect(within(box).getByRole('group', { name: 'Question 2' })).toBeInTheDocument();
    await press('Remove Question 2', box);
    await choose('Right answers', 'Never', box);
    await press('Save', box);
    await waitFor(() => expect(api.to(`POST ${API}`)).toHaveLength(1));
    const { contest: sent } = api.to(`POST ${API}`)[0]!.body as { contest: Contest };
    expect(sent).toMatchObject({
      name: 'Tea quiz', kind: 'quiz', tie: 'share', reveal: 'never', startsAt: new Date('2026-12-20T10:00').toISOString(), rewards: [{ from: 3, to: 3, title: 'A cup' }],
      questions: [{ text: 'Where is Assam?', correct: 1, points: 10, options: [{ text: 'India' }, { text: 'Peru' }] }],
    });
    expect(sent).not.toHaveProperty('template');
    expect(sent.questions[0]).not.toHaveProperty('lines');
    expect(await screen.findByRole('heading', { level: 1, name: 'Tea quiz' })).toBeInTheDocument();
  }, 30_000);

  it('starts from something ready, a template, or another kind', async () => {
    const api = mockApi({ [`GET ${API}`]: { items: [] }, [`GET ${TEMPLATES}`]: { items: [{ id: 't1', name: 'Weekly', contest: { ...newContest('draw'), name: 'This week' } }] }, [`POST ${API}`]: { status: 409, body: { error: 'Not now' } } });
    show();
    await press('New contest');
    const box = await screen.findByRole('dialog', { name: 'New contest' });
    await press(/^Who wins/, box);
    await choose('Start from', 'Product quiz', box);
    expect(within(box).getAllByRole('group', { name: /^Question \d/ })).toHaveLength(2);
    await waitFor(() => expect(within(box).getByLabelText('Start from')).toBeEnabled());
    await choose('Start from', 'Weekly (your template)', box);
    expect(within(box).getByLabelText('Name')).toHaveValue('This week');
    expect(within(box).queryByText('Questions')).not.toBeInTheDocument();
    await press('Save', box);
    expect(await within(box).findByText('Not now')).toBeInTheDocument();
    expect((api.to(`POST ${API}`)[0]!.body as { contest: Contest }).contest.questions).toEqual([]);
    await choose('Start from', 'Nothing', box);
    await choose('What it is', 'Rating', box);
    expect(within(box).getByLabelText('Most stars')).toHaveValue(5);
    await press('Add an option', box);
    const type = typeIn(within(box).getByRole('group', { name: 'Option 1' }));
    type('Name', 'Masala');
    type('Picture address', 'http://a.example/x.png');
    await press('Remove Option 2', box);
    await press('Save', box);
    expect(await within(box).findByText('Use an address that starts with https://')).toBeInTheDocument();
    await choose('How somebody wins', 'Nobody wins, only the counts matter', box);
    expect(within(box).queryByRole('button', { name: 'Add a reward' })).not.toBeInTheDocument();
    await press('Cancel', box);
    await press('Yes, close');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  }, 30_000);

  it('keeps the things people vote on, and asks how many points a draw needs', async () => {
    const vote = contest({ kind: 'vote', winner: 'options', state: 'draft', can: ['start'], questions: [{ ...question, points: 0 }] });
    const api = mockApi({ [`GET ${ONE}`]: detail(vote), [`PUT ${ONE}`]: vote });
    openOne();
    await press('Edit');
    const box = await screen.findByRole('dialog', { name: 'Edit Tea quiz' });
    await press('Save', box);
    await waitFor(() => expect(api.to(`PUT ${ONE}`)).toHaveLength(1));
    expect(api.to(`PUT ${ONE}`)[0]!.body).toMatchObject({ contest: { kind: 'vote', questions: [{ id: 'q1', options: question.options }] } });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await press('Edit');
    const again = await screen.findByRole('dialog', { name: 'Edit Tea quiz' });
    await choose('What it is', 'Quiz', again);
    await choose('How somebody wins', WINS.quiz!.draw!, again);
    expect(within(again).getByLabelText('Percent of the points to be in the draw')).toBeInTheDocument();
  }, 20_000);

  it('takes every ready start, and refuses what the server would', () => {
    for (const s of Object.values(STARTS)) {
      const c = s.contest();
      const typed = { ...c, template: null, questions: c.questions.map((q) => ({ ...q, lines: q.options.map((o) => o.text).join('\n') })) };
      const { errors } = checkForm(contestSchema, typed);
      // The weekly quiz has no questions of its own yet.
      expect(Object.keys(errors).filter((k) => !k.startsWith('questions'))).toEqual([]);
    }
    const base = { ...newContest('vote'), name: 'V' };
    expect(checkForm(contestSchema, { ...base, questions: [] }).errors).toEqual({ questions: 'Add a question' });
    expect(checkForm(contestSchema, { ...base, questions: [{ ...question, options: [] }] }).errors).toEqual({ 'questions.0.options': 'Add the things people pick from' });
    const quiz = { ...newContest('quiz'), name: 'Q', questions: [{ ...question, lines: `${'x'.repeat(201)}\nb`, correct: 2 }] };
    expect(checkForm(contestSchema, quiz).errors).toEqual({ 'questions.0.lines': 'Keep each option under 200 characters', 'questions.0.correct': 'Pick the right answer' });
    expect(checkForm(publishSchema, { correction: true, reason: '', reviewer: '' }).errors).toEqual({ reason: 'Say what was wrong' });
  });
});

describe('templates', () => {
  it('are made, changed, used and deleted', async () => {
    const weekly = { id: 't1', name: 'Weekly', contest: { ...newContest('draw'), name: 'This week' } };
    const api = mockApi({ [`GET ${API}`]: { items: [] }, [`GET ${TEMPLATES}`]: { status: 500, body: { error: 'Down' } }, [`POST ${TEMPLATES}`]: weekly, [`PUT ${TEMPLATES}/t1`]: weekly, [`POST ${TEMPLATES}/t1/remove`]: { status: 403, body: { error: 'Not you' } } });
    show(owner, '/o/acme?selectedtab=templates');
    await screen.findByText('Down');
    api.set(`GET ${TEMPLATES}`, { items: [] });
    await press('Try again');
    expect(await screen.findByText(/^No templates of your own yet/)).toBeInTheDocument();
    await press('New template');
    let box = await screen.findByRole('dialog', { name: 'New template' });
    expect(within(box).queryByLabelText('Opens')).not.toBeInTheDocument();
    await press('Save', box);
    expect(await within(box).findByText('Give the template a name')).toBeInTheDocument();
    await choose('What it is', 'Prize draw', box);
    typeIn(box)('Name of the template', 'Weekly');
    typeIn(box)('Name', 'This week');
    api.set(`GET ${TEMPLATES}`, { items: [weekly] });
    await press('Save', box);
    const row = await screen.findByRole('group', { name: 'Weekly' });
    expect(api.to(`POST ${TEMPLATES}`)[0]!.body).toMatchObject({ name: 'Weekly', contest: { name: 'This week', kind: 'draw' } });
    await press('Edit', row);
    box = await screen.findByRole('dialog', { name: 'Edit Weekly' });
    await press('Save', box);
    await waitFor(() => expect(api.to(`PUT ${TEMPLATES}/t1`)).toHaveLength(1));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await press('Edit', await screen.findByRole('group', { name: 'Weekly' }));
    await agree('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await press('Delete', screen.getByRole('group', { name: 'Weekly' }));
    await agree('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${TEMPLATES}/t1/remove`)).toHaveLength(0);
    await press('Delete', screen.getByRole('group', { name: 'Weekly' }));
    await agree('Delete');
    expect(await screen.findByText('Not you')).toBeInTheDocument();
    api.set(`POST ${TEMPLATES}/t1/remove`, {});
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await press('Delete', screen.getByRole('group', { name: 'Weekly' }));
    await agree('Delete');
    await waitFor(() => expect(api.to(`POST ${TEMPLATES}/t1/remove`)).toHaveLength(2));
    await press('Use', await screen.findByRole('group', { name: 'Weekly' }));
    expect(within(await screen.findByRole('dialog', { name: 'New contest' })).getByLabelText('Name')).toHaveValue('This week');
  }, 30_000);

  it('are for owners to delete', async () => {
    mockApi({ [`GET ${API}`]: { items: [] }, [`GET ${TEMPLATES}`]: { items: [{ id: 't1', name: 'Weekly', contest: newContest() }] } });
    show(member, '/o/acme?selectedtab=templates');
    expect(await screen.findByRole('button', { name: 'Use' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete' })).not.toBeInTheDocument();
  });
});

describe('one contest', () => {
  it('lets an owner run it', async () => {
    const api = mockApi({ [`GET ${ONE}`]: { status: 404, body: { error: 'Gone' } } });
    openOne();
    await screen.findByText('Gone');
    api.set(`GET ${ONE}`, detail());
    await press('Try again');
    api.set(`POST ${ONE}/pause`, {});
    api.set(`GET ${ONE}`, detail(contest({ state: 'paused', can: ['resume', 'end', 'cancel'] })));
    await press('Pause');
    await press('Go on');
    expect(await screen.findByText(/No mock for/)).toBeInTheDocument();
    await press('End');
    await agree('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${ONE}/end`)).toHaveLength(0);
    api.set(`POST ${ONE}/end`, {});
    api.set(`GET ${ONE}`, detail(contest({ state: 'ended', can: ['archive'] }), { people: { in: 4, done: 3, unconfirmed: 0, out: 1, inDraw: 2 } }));
    await press('End');
    await agree('End');
    expect(await screen.findByText('In the draw')).toBeInTheDocument();
    expect(screen.getByText('Taken out')).toBeInTheDocument();
    api.set(`POST ${ONE}/copy`, contest({ id: 'c1' }));
    await press('Copy');
    await waitFor(() => expect(api.to(`POST ${ONE}/copy`)).toHaveLength(1));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Copy' })).toBeEnabled());
    await press('Delete');
    await agree('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    api.set(`POST ${ONE}/remove`, { status: 409, body: { error: 'Not yet' } });
    await press('Delete');
    await agree('Delete');
    await waitFor(() => expect(api.to(`POST ${ONE}/remove`)).toHaveLength(1));
    api.set(`POST ${ONE}/remove`, {});
    api.set(`GET ${API}`, { items: [] });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await press('Delete');
    await agree('Delete');
    expect(await screen.findByText(/^No contests yet/)).toBeInTheDocument();
  }, 30_000);

  it('lets a member ask, edit a draft and keep a template', async () => {
    const draft = contest({ state: 'draft', status: 'draft', can: ['start', 'cancel'] });
    const api = mockApi({ [`GET ${ONE}`]: detail(draft), [`PUT ${ONE}`]: draft, [`POST ${TEMPLATES}`]: {}, [`POST ${ONE}/ask`]: {} });
    openOne(member);
    await press('Edit');
    let box = await screen.findByRole('dialog', { name: 'Edit Tea quiz' });
    expect(within(box).getAllByLabelText('Options')[0]).toHaveValue('India\nPeru');
    typeIn(box)('Options', 'India\nChina');
    await press('Save', box);
    await waitFor(() => expect(api.to(`PUT ${ONE}`)).toHaveLength(1));
    expect(api.to(`PUT ${ONE}`)[0]!.body).toMatchObject({ rev: 4, contest: { questions: [{ options: [{ id: 'o1', text: 'India' }, { id: 'o2', text: 'China' }] }, { id: 'q2' }] } });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await press('Keep as a template');
    await agree('Keep');
    await waitFor(() => expect(api.to(`POST ${TEMPLATES}`)).toHaveLength(1));
    expect((api.to(`POST ${TEMPLATES}`)[0]!.body as { contest: object }).contest).not.toHaveProperty('state');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(screen.queryByRole('button', { name: 'Open' })).not.toBeInTheDocument();
    for (const name of ['Edit', 'Ask for approval', 'Keep as a template']) {
      await press(name);
      await agree('Cancel');
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    }
    await press('Ask for approval');
    box = await screen.findByRole('dialog', { name: 'Ask for approval' });
    api.set(`GET ${ONE}`, detail(contest({ state: 'waiting', can: ['start'] })));
    await press('Ask', box);
    expect(await screen.findByRole('link', { name: 'Open the approvals' })).toHaveAttribute('href', '/o/acme/approvals');
    expect(screen.queryByRole('button', { name: 'Edit' })).not.toBeInTheDocument();
  }, 30_000);

  it('is approved by opening it, and keeps its questions once people took part', async () => {
    const api = mockApi({ [`GET ${ONE}`]: detail(contest({ state: 'waiting', can: ['start'] })), [`POST ${ONE}/start`]: {}, [`PUT ${ONE}`]: contest() });
    openOne();
    await screen.findByRole('button', { name: 'Approve and open' });
    api.set(`GET ${ONE}`, detail(contest({ state: 'draft', can: ['start'] })));
    await press('Approve and open');
    await screen.findByRole('button', { name: 'Open' });
    api.set(`GET ${ONE}`, detail(contest({ entries: 4, winner: 'draw' })));
    await press('Open');
    await press('Edit');
    const box = await screen.findByRole('dialog', { name: 'Edit Tea quiz' });
    expect(within(box).getByText(/^People have taken part/)).toBeInTheDocument();
    expect(within(box).queryByText('Questions')).not.toBeInTheDocument();
    await press('Save', box);
    await waitFor(() => expect(api.to(`PUT ${ONE}`)).toHaveLength(1));
    expect((api.to(`PUT ${ONE}`)[0]!.body as { contest: Contest }).contest.questions[1]).toMatchObject({ id: 'q2', correct: 1, points: 5 });
  }, 20_000);

  it('shows the page people open', async () => {
    const api = mockApi({ [`GET ${ONE}`]: detail() });
    const { unmount } = openOne(owner, 'page');
    const link = 'http://localhost:3000/c/acme/c1';
    expect(await screen.findByRole('link', { name: 'Open the page' })).toHaveAttribute('href', link);
    await userEvent.setup();
    await press('Copy link');
    expect(await screen.findByText('Copied.')).toBeInTheDocument();
    expect(screen.getByText('Told by email')).toBeInTheDocument();
    unmount();
    api.set(`GET ${ONE}`, detail(contest({ kind: 'poll', winner: 'none', state: 'draft', checkEmail: false, listed: false, maxEntries: 50 })));
    const poll = openOne(owner, 'page');
    expect(await screen.findByText('Nobody sees the page while the contest is draft.')).toBeInTheDocument();
    expect(screen.getByText('Not told by email')).toBeInTheDocument();
    poll.unmount();
    api.set(`GET ${ONE}`, detail(contest({ state: 'waiting' })));
    openOne(owner, 'page');
    expect(await screen.findByText(/waiting for approval\.$/)).toBeInTheDocument();
  });

  it('shows who takes part, and takes somebody out', async () => {
    const api = mockApi({ [`GET ${ONE}`]: detail(), [`GET ${ONE}/entries`]: { status: 500, body: { error: 'Down' } } });
    openOne(owner, 'people');
    await screen.findByText('Down');
    api.set(`GET ${ONE}/entries`, { items: [entry(), entry({ id: 'e2', name: 'Ben Das', out: 'Works here', answers: [], startedAt: null })], total: 1200 });
    await press('Try again');
    expect(await screen.findByText('The best 2 of 1200 people are shown.')).toBeInTheDocument();
    expect(screen.getAllByText('1:05')).toHaveLength(2);
    await userEvent.click(screen.getByText('Asha Rao'));
    expect(await screen.findByText(/\(wrong\)/)).toBeInTheDocument();
    await press('Take out');
    await agree('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await press('Take out');
    let box = await screen.findByRole('dialog', { name: 'Take Asha Rao out?' });
    await press('Take out', box);
    expect(await within(box).findByText('Say why')).toBeInTheDocument();
    typeIn(box)('Why', 'Two addresses');
    const out = `POST ${ONE}/entries/acme%3Ac1%3Ae1/out`;
    api.set(out, entry());
    await press('Take out', box);
    await waitFor(() => expect(api.to(out)[0]?.body).toEqual({ why: 'Two addresses' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByText('Ben Das'));
    expect(await screen.findByText('No answers yet.')).toBeInTheDocument();
    await press('Put back in');
    expect(await screen.findByText(/No mock for/)).toBeInTheDocument();
    api.set(`POST ${ONE}/entries/e2/out`, entry());
    await waitFor(() => expect(screen.getByRole('button', { name: 'Put back in' })).toBeEnabled());
    await press('Put back in');
    await waitFor(() => expect(screen.queryByText('No answers yet.')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByText('Asha Rao'));
    await press('Close');
    box = document.body;
    expect(within(box).queryByText(/\(wrong\)/)).not.toBeInTheDocument();
  }, 30_000);

  it('shows members the answers of a poll without buttons', async () => {
    mockApi({ [`GET ${ONE}`]: detail(contest({ kind: 'poll', winner: 'none' }), { figures: [] }), [`GET ${ONE}/entries`]: { items: [entry()], total: 1 } });
    openOne(member, 'people');
    await userEvent.click(await screen.findByText('Asha Rao'));
    expect(await screen.findByText('India')).toBeInTheDocument();
    expect(screen.queryByText(/\(right\)/)).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Take out' })).not.toBeInTheDocument();
  });
});

describe('winners', () => {
  const ended = contest({ state: 'ended', can: ['archive'] });

  it('are published, corrected and handed over by an owner', async () => {
    const api = mockApi({ [`GET ${ONE}`]: detail(ended), [`POST ${PUBLISH}`]: published(), [`POST ${GIVEN}`]: { status: 500, body: { error: 'Down' } } });
    openOne();
    await press('Publish the winners');
    await agree('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await press('Publish the winners');
    api.set(`GET ${ONE}`, detail(contest({ ...ended, published: 1 }), { versions: [published()] }));
    await agree('Publish');
    expect(await screen.findByText(/^Published .* by owner@acme.com$/)).toBeInTheDocument();
    expect(api.to(`POST ${PUBLISH}`)[0]!.body).toEqual({ about: 'contest:c1', reason: '' });
    expect(screen.queryByRole('button', { name: 'Edit' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Handed over'));
    expect(await screen.findByText('Down')).toBeInTheDocument();
    api.set(`POST ${GIVEN}`, published());
    const rows = [{ ...published().rows[0]!, given: true, givenBy: 'owner@acme.com' }];
    const two = published({ id: 'p2', version: 2, reason: 'One cheated', rows });
    api.set(`GET ${ONE}`, detail(contest({ ...ended, published: 2 }), { versions: [two, published()] }));
    await waitFor(() => expect(screen.getByLabelText('Handed over')).toBeEnabled());
    await userEvent.click(screen.getByLabelText('Handed over'));
    await userEvent.click(await screen.findByLabelText('Handed over by owner@acme.com'));
    await waitFor(() => expect(api.to(`POST ${GIVEN}`).map((c) => (c.body as { given: boolean }).given)).toEqual([true, true, false]));
    expect(screen.getByText(/Corrected: One cheated/)).toBeInTheDocument();
    expect(screen.getByText('Earlier versions (1)')).toBeInTheDocument();
    await press('Correct the result');
    const box = await screen.findByRole('dialog', { name: 'Correct the result' });
    await press('Publish', box);
    expect(await within(box).findByText('Say what was wrong')).toBeInTheDocument();
    typeIn(box)('What was wrong', 'Another one cheated');
    await press('Publish', box);
    await waitFor(() => expect(api.to(`POST ${PUBLISH}`)).toHaveLength(2));
  }, 30_000);

  it('are asked for by members, and wait until it ends', async () => {
    const ask = `${ORG}/contest-results/ask`;
    const api = mockApi({ [`GET ${ONE}`]: detail(ended), [`POST ${ask}`]: {} });
    const { unmount } = openOne(member);
    await press('Ask to publish the winners');
    await agree('Ask');
    expect(await screen.findByText('Waiting for approval.')).toBeInTheDocument();
    expect(api.to(`POST ${ask}`)[0]!.body).toEqual({ about: 'contest:c1', reason: '', reviewer: '' });
    unmount();
    api.set(`GET ${ONE}`, detail(ended, { versions: [published()] }));
    const again = openOne(member);
    expect(await screen.findByRole('button', { name: 'Ask for a correction' })).toBeInTheDocument();
    again.unmount();
    for (const [state, text] of [['live', 'End the contest before its winners are published.'], ['cancelled', 'A cancelled contest has no winners.']] as const) {
      api.set(`GET ${ONE}`, detail(contest({ state, kind: 'rating', winner: 'options' }), { figures: [figure({ options: [{ id: 'o1', text: 'India', count: 2, percent: 100, stars: 4.5 }] })] }));
      const page = openOne();
      expect(await screen.findByText(text)).toBeInTheDocument();
      expect(screen.getByText('4.5 of 5 stars')).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: /Publish/ })).not.toBeInTheDocument();
      page.unmount();
    }
  }, 20_000);

  it('marks the pick of a person in the counts', () => {
    render(<Counts figure={figure()} stars={0} mine="o2" />);
    expect(screen.getByText('Peru (your pick)')).toBeInTheDocument();
    expect(screen.getByText('4 answers')).toBeInTheDocument();
  });
});

it('approvals lead to the contest or the leaderboard', async () => {
  const ask = (id: string, kind: string, work: string) => record({ title: id, kind, status: 'pending', requestedBy: 'sam@acme.com', work }, { id });
  const items = [ask('a1', 'contest', 'c1'), ask('a2', 'contest-result', 'contest:c2'), ask('a3', 'contest-result', 'board:fans:2026-11')];
  mockApi({ [`GET ${ORG}/approvals/summary`]: { awaiting: 3, runningNow: 0, failedThisWeek: 0, medianDecisionHours: 1 }, [`GET ${ORG}/m/approvals`]: { items, total: 3, page: 1, pageSize: 50 } });
  renderPage(<Approvals title="Approvals" />, { definition, session: member });
  const links = await screen.findAllByRole('link', { name: 'Open the contest' });
  expect(links.map((l) => l.getAttribute('href'))).toEqual(['/o/acme/contests?contest=c1', '/o/acme/contests?contest=c2']);
  expect(screen.getByRole('link', { name: 'Open the leaderboard' })).toHaveAttribute('href', '/o/acme/points?board=fans&period=2026-11');
});
