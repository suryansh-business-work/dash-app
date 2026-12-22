import { checkForm, mockApi } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { API, member, show, toast } from './fixtures.ts';
import { monthName, thisMonth } from './format.ts';
import type { PlanRow, TargetsSummary, TeamTarget } from './teamApi.ts';
import { TeamTargets } from './TeamTargets.tsx';
import { goalFigure, reportSchema } from './TeamTargetForms.tsx';

const T = `${API}/team-targets`;
const target = (over: Partial<TeamTarget> = {}): TeamTarget => ({
  id: 't1', version: 2, person: 'max@acme.com', name: 'Max Roy', month: '2026-11', notes: 'Ask for help early.', status: 'assigned', report: null, review: null,
  goals: [{ id: 'g1', title: 'Deals won', description: 'New customers only', target: 1200, unit: 'deals' }, { id: 'g2', title: 'Tidy the shop', description: '', target: null, unit: '' }],
  history: [{ did: 'assigned', by: 'asha@acme.com', at: '2026-11-01T10:00:00Z', note: '' }], assignedBy: 'asha@acme.com', updatedAt: '2026-11-01T10:00:00Z', percent: null, due: false,
  mayChange: true, mayReport: false, mayReview: false, mayReopen: false, mayDelete: true, ...over,
});
const reported = target({
  status: 'submitted', percent: 80, mayChange: false, mayReview: true, mayReport: true,
  report: { percent: 80, outcomes: [{ goal: 'g1', reached: 1000, note: 'Two big ones' }], comment: 'A good month', at: '2026-11-30T10:00:00Z', times: 2 },
});
const closed = target({ ...reported, status: 'reviewed', mayReview: false, mayReport: false, mayReopen: true, review: { percent: 75, comment: 'Well done', by: 'asha@acme.com', at: '2026-12-02T10:00:00Z' } });
const plan: PlanRow = {
  id: 'p1', version: 1, name: 'Second half', notes: '', currency: 'EUR', modelId: 'leads', modelName: 'Leads to revenue', madeBy: 'asha@acme.com', createdAt: '2026-11-01T10:00:00Z', updatedAt: '2026-11-01T10:00:00Z',
  updatedBy: 'asha@acme.com', mayChange: true, main: [{ key: 'leads', label: 'Leads needed', unit: 'number', note: '', main: true, value: 2500, formula: '' }],
};
const team = (over: Partial<NonNullable<TargetsSummary['team']>> = {}): TargetsSummary => ({
  month: '2026-12', owed: [],
  team: { people: 4, targets: 3, assigned: 1, submitted: 1, reviewed: 1, averagePercent: 77.5, waiting: 1, reportsDue: 1, queue: [reported], plans: { count: 1, latest: plan }, ...over },
});
const reminders = { enabled: true, daysBefore: 3, daysAfter: 5 };
const answers = (targets: TeamTarget[], summary = team()) => ({
  [`GET ${T}`]: { targets, usedGoals: [{ title: 'Deals won', unit: 'deals' }, { title: 'Calls made', unit: '' }] },
  [`GET ${T}/summary`]: summary,
  [`GET ${T}/settings`]: reminders,
  'GET /api/o/acme/staff': { items: [{ email: 'max@acme.com', name: 'Max Roy', role: 'member' }] },
});
const open = async () => userEvent.click((await screen.findAllByText('Max Roy')).at(-1)!);
const press = async (name: string) => userEvent.click(await screen.findByRole('button', { name }));
const rewrite = async (field: HTMLElement, text: string) => {
  await userEvent.clear(field);
  await userEvent.type(field, text);
};

describe('goalFigure', () => {
  it('says the figure and its unit, or what there is', () => {
    expect([goalFigure({ target: 10, unit: 'deals' }), goalFigure({ target: null, unit: 'hours' }), goalFigure({ target: 5, unit: '' })]).toEqual(['10 deals', 'hours', '5']);
  });
});

describe('a report', () => {
  it('says something: a figure, a note or a comment', () => {
    const body = (outcome: object, comment = '') => checkForm(reportSchema, { percent: '50', outcomes: [{ goal: 'g1', reached: '', note: '', ...outcome }], comment }).errors;
    expect(body({})).toEqual({ comment: 'Say what you achieved, on a goal or here' });
    expect([body({ reached: '0' }), body({ note: 'One' }), body({}, 'All well')]).toEqual([{}, {}, {}]);
    expect(body({ reached: 'x' })).toMatchObject({ 'outcomes.0.reached': 'Use a number from 0 up, or leave it empty' });
  });
});

describe('TeamTargets for owners and admins', () => {
  it('shows where the month stands, what waits for a review and the newest plan', async () => {
    mockApi(answers([reported]));
    show(<TeamTargets title="Team targets" />);
    expect(await screen.findByText(`Targets for ${monthName('2026-12')}`)).toBeInTheDocument();
    expect(screen.getByText('1 open, 1 reported, 1 reviewed')).toBeInTheDocument();
    expect(screen.getByText('77.5%')).toBeInTheDocument();
    expect(screen.getByText('1 report is due')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Second half' })).toHaveAttribute('href', '/o/acme/planner?plan=p1');
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
    await press(`Open the report of Max Roy for ${monthName('2026-11')}`);
    const drawer = await screen.findByRole('dialog', { name: /Max Roy/ });
    expect(within(drawer).getByText('A good month')).toBeInTheDocument();
    expect(within(drawer).getByText('2 times')).toBeInTheDocument();
  });

  it('leads to the planner while nothing is planned and nobody waits', async () => {
    mockApi(answers([], team({ queue: [], waiting: 0, reportsDue: 2, plans: { count: 0, latest: null } })));
    show(<TeamTargets title="Team targets" />);
    expect(await screen.findByText('Nothing waits for a review.')).toBeInTheDocument();
    expect(screen.getByText('2 reports are due')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /growth planner/ })).toHaveAttribute('href', '/o/acme/planner');
    expect(await screen.findByText('No targets yet. Assign the first one.')).toBeInTheDocument();
  });

  it('assigns a target, checked first', async () => {
    const api = mockApi({ ...answers([]), [`POST ${T}`]: target() });
    show(<TeamTargets title="Team targets" />);
    await screen.findByText('No targets yet. Assign the first one.');
    await press('Assign a target');
    const dialog = await screen.findByRole('dialog', { name: 'Assign a target' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Assign target' }));
    expect(await within(dialog).findByText('Choose who it is for')).toBeInTheDocument();
    expect(within(dialog).getByText('Say what is to be reached')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/^For/), 'Max');
    await userEvent.click(await screen.findByRole('option', { name: /Max Roy/ }));
    await userEvent.type(within(dialog).getByLabelText('What to reach'), 'Deals w');
    await userEvent.click(await screen.findByRole('option', { name: 'Deals won' }));
    await userEvent.type(within(dialog).getByLabelText('Figure'), '12');
    await userEvent.type(within(dialog).getByLabelText('Unit'), 'deals');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add a goal' }));
    await userEvent.type(within(dialog).getAllByLabelText('What to reach')[1]!, 'Something new');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Assign target' }));
    await toast(/Target assigned/);
    expect(api.to(`POST ${T}`)[0]!.body).toEqual({
      person: 'max@acme.com', month: thisMonth(), notes: '',
      goals: [{ id: '', title: 'Deals won', description: '', target: 12, unit: 'deals' }, { id: '', title: 'Something new', description: '', target: null, unit: '' }],
    });
    expect(api.to(`GET ${T}`)).toHaveLength(2);
  });

  it('changes the goals with the version that was read', async () => {
    const api = mockApi({ ...answers([target()]), [`PUT ${T}/t1`]: target({ version: 3 }) });
    show(<TeamTargets title="Team targets" />);
    await open();
    const drawer = await screen.findByRole('dialog', { name: /Max Roy/ });
    expect(within(drawer).getByText('No report yet.')).toBeInTheDocument();
    expect(within(drawer).getByText('1,200 deals')).toBeInTheDocument();
    await press('Change goals');
    const dialog = await screen.findByRole('dialog', { name: `Goals of Max Roy for ${monthName('2026-11')}` });
    expect(within(dialog).queryByLabelText(/^For/)).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Remove Goal 2' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save goals' }));
    await toast('Target saved.');
    expect(api.to(`PUT ${T}/t1`)[0]!.body).toEqual({ version: 2, notes: 'Ask for help early.', goals: [{ id: 'g1', title: 'Deals won', description: 'New customers only', target: 1200, unit: 'deals' }] });
  });

  it('reviews a report, and opens it again with a reason', async () => {
    const api = mockApi({ ...answers([reported]), [`POST ${T}/t1/review`]: closed, [`POST ${T}/t1/reopen`]: reported });
    show(<TeamTargets title="Team targets" />);
    await open();
    await press('Review');
    const dialog = await screen.findByRole('dialog', { name: /^Review Max Roy/ });
    expect(within(dialog).getByText('Max Roy reported 80%.')).toBeInTheDocument();
    await rewrite(within(dialog).getByLabelText('Counts as done (%)'), '75');
    await userEvent.type(within(dialog).getByLabelText('Comment for the person'), 'Well done');
    api.set(`GET ${T}`, { targets: [closed], usedGoals: [] });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Finish review' }));
    await toast('Reviewed. The month is closed.');
    expect(api.to(`POST ${T}/t1/review`)[0]!.body).toEqual({ version: 2, percent: 75, comment: 'Well done' });
    await press('Open again');
    const again = await screen.findByRole('dialog', { name: `Open ${monthName('2026-11')} again` });
    await userEvent.type(within(again).getByLabelText('Why'), 'no');
    await userEvent.click(within(again).getByRole('button', { name: 'Open again' }));
    expect(await within(again).findByText('Say why it is opened again')).toBeInTheDocument();
    await userEvent.type(within(again).getByLabelText('Why'), ', one deal is missing');
    await userEvent.click(within(again).getByRole('button', { name: 'Open again' }));
    await toast('Opened again. It waits for a review.');
    expect(api.to(`POST ${T}/t1/reopen`)[0]!.body).toEqual({ version: 2, reason: 'no, one deal is missing' });
  });

  it('shows the review, and deletes a target after a question', async () => {
    const api = mockApi({ ...answers([closed]), [`DELETE ${T}/t1`]: { status: 409, body: { error: 'It was changed meanwhile.' } } });
    show(<TeamTargets title="Team targets" />);
    await open();
    expect(await screen.findByText('Well done')).toBeInTheDocument();
    await press('Delete');
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete this target?' })).getByRole('button', { name: 'Cancel' }));
    expect(api.to(`DELETE ${T}/t1`)).toHaveLength(0);
    await press('Delete');
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete this target?' })).getByRole('button', { name: 'Delete' }));
    await toast('It was changed meanwhile.');
    api.set(`DELETE ${T}/t1`, { deleted: true });
    api.set(`GET ${T}`, { targets: [], usedGoals: [] });
    await press('Delete');
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete this target?' })).getByRole('button', { name: 'Delete' }));
    await toast('Target deleted.');
    expect(await screen.findByText('No targets yet. Assign the first one.')).toBeInTheDocument();
  });

  it('sets when people are reminded', async () => {
    const api = mockApi({ ...answers([]), [`PUT ${T}/settings`]: reminders });
    show(<TeamTargets title="Team targets" />);
    await waitFor(() => expect(screen.getByRole('button', { name: 'Reminders' })).toBeEnabled());
    await press('Reminders');
    const dialog = await screen.findByRole('dialog', { name: 'Reminders' });
    const days = within(dialog).getByLabelText('Last days of the month');
    await rewrite(days, '20');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Enter a whole number from 1 to 15.')).toBeInTheDocument();
    await rewrite(days, '2');
    await userEvent.click(within(dialog).getByLabelText('Remind people to report'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await toast('Reminders saved.');
    expect(api.to(`PUT ${T}/settings`)[0]!.body).toEqual({ enabled: false, daysBefore: 2, daysAfter: 5 });
  });

  it('says what failed, and tries again', async () => {
    const api = mockApi({ ...answers([]), [`GET ${T}/summary`]: { status: 500, body: { error: 'No database.' } } });
    show(<TeamTargets title="Team targets" />);
    expect(await screen.findByText('No database.')).toBeInTheDocument();
    api.set(`GET ${T}/summary`, team());
    await press('Retry');
    expect(await screen.findByText('Reviews to do')).toBeInTheDocument();
  });
});

describe('TeamTargets for members', () => {
  const mine = target({ due: true, mayChange: false, mayDelete: false, mayReport: true, history: [...target().history, { did: 'reopened', by: 'asha@acme.com', at: '2026-12-01T10:00:00Z', note: 'One deal is missing' }] });

  it('shows their own targets only, and asks for the report that is due', async () => {
    const api = mockApi({ ...answers([mine], { month: '2026-12', owed: [mine], team: null }), [`POST ${T}/t1/report`]: reported });
    show(<TeamTargets title="Team targets" />, member);
    expect(await screen.findByText(`Your report for ${monthName('2026-11')} is due.`)).toBeInTheDocument();
    expect(await screen.findByText('Report due')).toBeInTheDocument();
    await userEvent.type(screen.getByPlaceholderText('Find a person or goal'), 'report due');
    expect(await screen.findByText('Report due')).toBeInTheDocument();
    for (const name of ['Assign a target', 'Reminders']) expect(screen.queryByRole('button', { name })).not.toBeInTheDocument();
    expect(api.to(`GET ${T}/settings`)).toHaveLength(0);
    await press(`Report for ${monthName('2026-11')}`);
    const dialog = await screen.findByRole('dialog', { name: `Report for ${monthName('2026-11')}` });
    expect(within(dialog).getByText('Opened again: One deal is missing')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send report' }));
    expect(await within(dialog).findByText('Use 0 to 100.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Done in all (%)'), '80');
    const deals = within(dialog).getByRole('group', { name: 'Deals won' });
    expect(within(deals).getByText('The goal is 1,200 deals.')).toBeInTheDocument();
    await userEvent.type(within(deals).getByLabelText('Reached'), '1000');
    expect(within(within(dialog).getByRole('group', { name: 'Tidy the shop' })).queryByLabelText('Reached')).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send report' }));
    await toast(/^Report sent/);
    expect(api.to(`POST ${T}/t1/report`)[0]!.body).toEqual({ version: 2, percent: 80, comment: '', outcomes: [{ goal: 'g1', reached: 1000, note: '' }, { goal: 'g2', reached: null, note: '' }] });
  });

  it('corrects a report from its page, with what was sent before', async () => {
    mockApi(answers([{ ...reported, notes: '', mayReview: false, mayDelete: false, history: mine.history, report: { ...reported.report!, times: 1, comment: '' } }], { month: '2026-12', owed: [], team: null }));
    show(<TeamTargets title="Team targets" />, member);
    await open();
    expect(await screen.findByText('Once')).toBeInTheDocument();
    expect(screen.getByText('Opened again: One deal is missing')).toBeInTheDocument();
    await press('Correct the report');
    const dialog = await screen.findByRole('dialog', { name: `Report for ${monthName('2026-11')}` });
    expect(within(dialog).getByLabelText('Done in all (%)')).toHaveValue(80);
    expect(within(dialog).getByDisplayValue('Two big ones')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: /^Report for/ })).not.toBeInTheDocument());
    await press('Close');
    await waitFor(() => expect(screen.queryByText('Once')).not.toBeInTheDocument());
  });

  it('says so while there is nothing', async () => {
    mockApi(answers([], { month: '2026-12', owed: [], team: null }));
    show(<TeamTargets title="Team targets" />, member);
    expect(await screen.findByText('You have no targets yet.')).toBeInTheDocument();
  });

  it('sorts the targets by the text of a column', async () => {
    mockApi(answers([reported, target({ id: 't2', person: 'zoe@acme.com', name: 'Zoe Ray', goals: [] })]));
    show(<TeamTargets title="Team targets" />);
    await screen.findByText(`Targets for ${monthName('2026-12')}`);
    for (const header of ['Goals', 'Status']) {
      await userEvent.click(screen.getByRole('button', { name: header }));
      expect(screen.getByRole('columnheader', { name: new RegExp(header) })).toHaveAttribute('aria-sort');
    }
  });

  it('shows a target nobody reported on', async () => {
    const plain = target({ name: 'max@acme.com', mayReport: true, mayChange: false, mayDelete: false });
    mockApi(answers([plain], { month: '2026-12', owed: [], team: null }));
    show(<TeamTargets title="Team targets" />, member);
    await userEvent.click(await screen.findByText('max@acme.com'));
    expect(await screen.findByText('You have not reported yet.')).toBeInTheDocument();
  });
});
