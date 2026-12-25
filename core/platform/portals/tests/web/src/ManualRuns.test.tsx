import { checkForm, mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { CaseResult } from './api.ts';
import { executeSchema, resultOf } from './schemas.ts';
import { API, definition, M, manualRun, member, owner, page, PROJECTS, result, STAFF } from './fixtures.ts';
import { nextOpen } from './ManualRunDetail.tsx';
import { ManualRuns } from './ManualRuns.tsx';

const open = (path = '/o/acme/manual-runs', session = member) => renderPage(<ManualRuns title="Manual runs" />, { definition, session, path });
const RUN = `GET ${API}/manual-runs/m1`;
const START = `POST ${API}/manual-runs`;
const LISTS = {
  ...PROJECTS, ...STAFF, [`GET ${M('manual-runs')}`]: page([manualRun().run]),
  [`GET ${M('plans')}`]: page([record({ name: 'Smoke' }, { id: 'pl1' })]), [`GET ${M('cases')}`]: page([record({ title: 'Pay' }, { id: 'c1' }), record({ title: 'Return' }, { id: 'c2' })]),
};
const pick = async (dialog: HTMLElement, label: string, option: string) => {
  fireEvent.mouseDown(await within(dialog).findByRole('combobox', { name: label }));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};
const closed = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('Manual runs', () => {
  it('adds up the steps as the server does', () => {
    const of = (...all: string[]) => resultOf(all.map((status) => ({ status })));
    expect([of(), of('', ''), of('passed', ''), of('passed', 'skipped'), of('skipped'), of('passed', 'blocked'), of('blocked', 'failed')])
      .toEqual(['untested', 'untested', 'in-progress', 'passed', 'skipped', 'blocked', 'failed']);
  });

  it('wants to know what went wrong, and does not pass a case with a failed step', () => {
    const wrong = (marks: Array<{ status: string; note: string }>, status = '', note = '') => checkForm(executeSchema, { marks, status, note, evidence: [] }).errors;
    const failed = { status: 'failed', note: '' };
    expect(wrong([failed])).toEqual({ note: 'Say what went wrong, here or on the step.' });
    expect(wrong([{ ...failed, note: 'Stays empty' }])).toEqual({});
    expect(wrong([], 'blocked')).toEqual({ note: 'Say what went wrong, here or on the step.' });
    expect(wrong([failed], 'passed', 'Fine')).toEqual({ status: 'A step failed or is blocked, so the case did not pass.' });
    expect(wrong([{ status: 'passed', note: '' }], 'passed')).toEqual({});
  });

  it('finds the next case to run, after this one and then from the top', () => {
    const all = [result('a', {}), result('b', { status: 'passed' }), result('c', { status: 'in-progress' })] as CaseResult[];
    expect([nextOpen(all, 'a'), nextOpen(all, 'c'), nextOpen(all, 'gone'), nextOpen([all[1]!], 'b')]).toEqual(['c', 'a', 'a', undefined]);
  });

  it('lists runs, of one project when chosen, and opens one', async () => {
    const api = mockApi({ ...LISTS, [RUN]: manualRun() });
    open('/o/acme/manual-runs?project=p1');
    await userEvent.click(await screen.findByText('Release 5'));
    expect(await screen.findByRole('heading', { name: 'Release 5', level: 1 })).toBeInTheDocument();
    expect(api.to(`GET ${M('manual-runs')}`)[0]?.query.get('f.project')).toBe('p1');
  });

  it('starts a run of a whole project', async () => {
    const api = mockApi({
      ...LISTS, [RUN]: manualRun(),
      [START]: { status: 422, body: { error: 'Check the form.', fields: { cases: 'No test case matches.', environment: 'Unknown.', assignee: 'Not a colleague.' } } },
    });
    open();
    await userEvent.click(screen.getByRole('button', { name: 'New run' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Start run' }));
    for (const text of ['Give the run a name.', 'Choose a project.']) expect(await within(dialog).findByText(text)).toBeInTheDocument();
    expect(api.to(START)).toHaveLength(0);
    await userEvent.type(within(dialog).getByLabelText('Name'), 'Release 5');
    await pick(dialog, 'Project', 'Shop');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Start run' }));
    for (const text of [/No test case matches\./, 'Unknown.', 'Not a colleague.']) expect(await within(dialog).findByText(text)).toBeInTheDocument();
    await pick(dialog, 'Environment', 'Staging');
    await userEvent.type(within(dialog).getByLabelText('Version tested (optional)'), '5.0.1');
    fireEvent.change(within(dialog).getByLabelText('Due (optional)'), { target: { value: '2026-12-20' } });
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Who runs every case (optional)' }));
    await userEvent.click(await screen.findByRole('option', { name: /Ravi/ }));
    await userEvent.type(within(dialog).getByLabelText('Notes (optional)'), 'Soon');
    api.set(START, { status: 201, body: manualRun() });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Start run' }));
    expect(await screen.findByText('Run started.')).toBeInTheDocument();
    expect(await screen.findByRole('heading', { name: 'Release 5', level: 1 })).toBeInTheDocument();
    expect(api.to(START)[1]?.body).toEqual({
      name: 'Release 5', project: 'p1', plan: '', cases: [], failedOf: '', environment: 'staging', build: '5.0.1', dueDate: '2026-12-20', notes: 'Soon', assignee: 'ravi@acme.com',
    });
  });

  it('starts a run of a plan or of chosen cases', async () => {
    const api = mockApi({ ...LISTS, [START]: { status: 422, body: { error: 'No.', fields: { cases: 'The plan has no cases.' } } } });
    open('/o/acme/manual-runs?project=p1');
    await userEvent.click(screen.getByRole('button', { name: 'New run' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Name'), 'Release 6');
    await pick(dialog, 'What to run', 'The cases of a plan');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Start run' }));
    expect(await within(dialog).findByText('Choose a plan.')).toBeInTheDocument();
    await pick(dialog, 'Plan', 'Smoke');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Start run' }));
    expect(await within(dialog).findByText(/The plan has no cases\./)).toBeInTheDocument();
    expect(api.to(START)[0]?.body).toMatchObject({ plan: 'pl1', cases: [] });
    await pick(dialog, 'What to run', 'Cases I choose');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Start run' }));
    expect(await within(dialog).findByText('Choose at least one case.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Cases' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Pay' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Return' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Start run' }));
    await waitFor(() => expect(api.to(START)).toHaveLength(2));
    expect(api.to(START)[1]?.body).toMatchObject({ plan: '', cases: ['c1', 'c2'] });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await closed();
  });

  it('asks for a project before it offers cases, and clears the person', async () => {
    const api = mockApi({ ...LISTS, [`GET ${M('cases')}`]: page([]) });
    open();
    await userEvent.click(screen.getByRole('button', { name: 'New run' }));
    const dialog = await screen.findByRole('dialog');
    await pick(dialog, 'What to run', 'Cases I choose');
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Cases' }));
    expect(await screen.findByText('Choose a project first')).toBeInTheDocument();
    expect(api.to(`GET ${M('cases')}`)).toHaveLength(0);
    await pick(dialog, 'Project', 'Shop');
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Cases' }));
    expect(await screen.findByText('No cases')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Assignee and notes' }));
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Who runs every case (optional)' }));
    await userEvent.click(await screen.findByRole('option', { name: /Ravi/ }));
    await userEvent.click(within(dialog).getAllByLabelText('Clear').at(-1)!);
    expect(within(dialog).getByRole('combobox', { name: 'Who runs every case (optional)' })).toHaveValue('');
  });
});

describe('One manual run', () => {
  const path = (more = '') => `/o/acme/manual-runs?run=m1${more}`;

  it('filters its cases and assigns chosen ones, or all that are left', async () => {
    const api = mockApi({ ...STAFF, [RUN]: manualRun(), [`POST ${API}/manual-runs/m1/assign`]: { status: 422, body: { error: 'No.', fields: { assignee: 'Not a colleague.' } } } });
    open(path());
    const table = await screen.findByRole('table', { name: 'Cases' });
    expect(within(table).getByRole('link', { name: 'Tax is wrong' })).toBeInTheDocument();
    await userEvent.click(within(table).getByRole('checkbox', { name: 'Choose Case x1' }));
    await userEvent.click(within(table).getByRole('checkbox', { name: 'Choose Case x2' }));
    await userEvent.click(within(table).getByRole('checkbox', { name: 'Choose Case x1' }));
    await userEvent.click(screen.getByRole('button', { name: 'Assign 1 chosen' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Who runs them' }));
    await userEvent.click(await screen.findByRole('option', { name: /Ravi/ }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Assign' }));
    expect(await within(dialog).findByText('Not a colleague.')).toBeInTheDocument();
    api.set(`POST ${API}/manual-runs/m1/assign`, manualRun());
    await userEvent.click(within(dialog).getByLabelText('Clear'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Assign' }));
    expect(await screen.findByText('Cases assigned.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/manual-runs/m1/assign`).map((c) => c.body)).toEqual([{ results: ['x2'], assignee: 'ravi@acme.com' }, { results: ['x2'], assignee: '' }]);
    await closed();
    await userEvent.click(await screen.findByRole('button', { name: 'Assign cases' }));
    expect(await screen.findByText('Every case nobody has run yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await closed();
    await pick(document.body, 'Assigned to', 'Me');
    expect(screen.queryByText('Case x2')).not.toBeInTheDocument();
    expect(screen.getByText('Case x1')).toBeInTheDocument();
    await pick(document.body, 'Assigned to', 'Nobody');
    expect(screen.getByText('Case x2')).toBeInTheDocument();
    await pick(document.body, 'Result', 'Passed');
    expect(screen.getByText('No cases here.')).toBeInTheDocument();
  });

  it('runs a case step by step, then opens the next', async () => {
    const both = manualRun({ results: [...manualRun().results, result('x4', {})] });
    const api = mockApi({ [RUN]: both, [`PUT ${API}/case-results/x1`]: { result: {}, run: {} }, [`GET ${API}/staff`]: { items: [] } });
    open(path());
    await userEvent.click(await screen.findByRole('button', { name: 'Case x1' }));
    const drawer = await screen.findByRole('dialog', { name: /Case x1/ });
    expect(within(drawer).getByText('Sign in')).toBeInTheDocument();
    expect(within(drawer).getByText('Should happen: The receipt opens')).toBeInTheDocument();
    const step = (n: number) => within(within(drawer).getByRole('listitem', { name: `Step ${n}` }));
    await userEvent.click(step(1).getByRole('button', { name: 'Passed' }));
    await userEvent.click(step(1).getByRole('button', { name: 'Passed' }));
    await userEvent.click(step(1).getByRole('button', { name: 'Failed' }));
    await userEvent.click(within(drawer).getByRole('button', { name: 'Save result' }));
    expect(await within(drawer).findByText('Say what went wrong, here or on the step.')).toBeInTheDocument();
    await userEvent.type(step(1).getByLabelText('Note'), 'Stays empty');
    await userEvent.type(within(drawer).getAllByLabelText('Note').at(-1)!, 'Twice');
    await userEvent.click(within(drawer).getByRole('button', { name: 'Save and open the next' }));
    expect(await screen.findByRole('dialog', { name: /Case x4/ })).toBeInTheDocument();
    expect(screen.getByText('Result saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/case-results/x1`)[0]?.body).toEqual({
      marks: [{ status: 'failed', note: 'Stays empty' }, { status: '', note: '' }], status: null, note: 'Twice', evidence: [], version: 2,
    });
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Close' }));
    await closed();
  });

  it('keeps a result chosen by hand, takes files, and raises a bug', async () => {
    const api = mockApi({
      ...STAFF, [RUN]: manualRun(), [`PUT ${API}/case-results/x2`]: { result: {}, run: {} }, [`POST ${API}/case-results/x2/bug`]: { bug: record({}), created: true },
    });
    open(path('&result=x2'));
    const drawer = await screen.findByRole('dialog', { name: /Case x2/ });
    expect(within(drawer).getByRole('combobox', { name: 'Result of the case' })).toHaveTextContent('Failed');
    expect(within(drawer).getByText('ravi@acme.com')).toBeInTheDocument();
    await pick(drawer, 'Result of the case', 'Blocked');
    await userEvent.click(within(drawer).getByRole('button', { name: 'Save result' }));
    await waitFor(() => expect(api.to(`PUT ${API}/case-results/x2`)[0]?.body).toMatchObject({ marks: [], status: 'blocked', note: 'Broken' }));
    await userEvent.click(await within(drawer).findByRole('button', { name: 'Raise bug' }));
    const form = await screen.findByRole('dialog', { name: 'Raise a bug' });
    await userEvent.click(within(form).getByRole('button', { name: 'Raise bug' }));
    await waitFor(() => expect(api.to(`POST ${API}/case-results/x2/bug`)[0]?.body).toEqual({ title: 'Case x2 fails', severity: 'medium', assignee: '', description: '' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Raise a bug' })).not.toBeInTheDocument());
  });

  it('shows the bug a result already has', async () => {
    mockApi({ [RUN]: manualRun({ results: [result('x1', { status: 'failed', priority: 'low' }, { bug: { id: 'b1', title: 'Tax is wrong', status: 'waiting', severity: 'low' } })] }, { passed: null, left: 2 }) });
    open(path('&result=x1'));
    const drawer = await screen.findByRole('dialog', { name: /Case x1/ });
    expect(within(drawer).getByRole('link', { name: 'Tax is wrong' })).toBeInTheDocument();
    expect(within(drawer).getByText('Waiting')).toBeInTheDocument();
    expect(within(drawer).queryByRole('button', { name: 'Raise bug' })).not.toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Close' }));
    await closed();
    await userEvent.click(await screen.findByRole('button', { name: 'Finish' }));
    expect(await screen.findByText(/2 cases have no result yet/)).toBeInTheDocument();
  });

  it('takes an evidence file away again', async () => {
    mockApi({ [RUN]: manualRun({ results: [result('x1', { evidence: [{ id: 'f1', name: 'before.png', mime: 'image/png', size: 10 }] })] }) });
    open(path('&result=x1'));
    const drawer = await screen.findByRole('dialog', { name: /Case x1/ });
    await userEvent.click(within(drawer).getByTestId('CancelIcon'));
    await waitFor(() => expect(within(drawer).queryByText('before.png')).not.toBeInTheDocument());
    expect(within(drawer).queryByRole('button', { name: 'Save and open the next' })).not.toBeInTheDocument();
  });

  it('is edited', async () => {
    const api = mockApi({ ...STAFF, [RUN]: manualRun(), [`PUT ${API}/manual-runs/m1`]: { status: 422, body: { error: 'No.', fields: { environment: 'Unknown.' } } } });
    open(path());
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.clear(within(dialog).getByLabelText('Name'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Give the run a name.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Name'), 'Release 6');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Unknown.')).toBeInTheDocument();
    await pick(dialog, 'Environment', 'Production');
    api.set(`PUT ${API}/manual-runs/m1`, manualRun());
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Run saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/manual-runs/m1`)[1]?.body).toEqual({ name: 'Release 6', environment: 'production', build: '5.0.1', dueDate: '2026-12-20', notes: 'Before Friday', version: 6 });
    await closed();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await closed();
  });

  it('is finished after asking about what is left, and opened again', async () => {
    const api = mockApi({ [RUN]: manualRun(), [`POST ${API}/manual-runs/m1/finish`]: manualRun(), [`POST ${API}/manual-runs/m1/reopen`]: manualRun() });
    open(path(), owner);
    await userEvent.click(await screen.findByRole('button', { name: 'Finish' }));
    expect(await screen.findByText(/1 case has no result yet/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await closed();
    expect(api.to(`POST ${API}/manual-runs/m1/finish`)).toHaveLength(0);
    api.set(RUN, manualRun({}, { status: 'finished', left: 0, finishedAt: '2026-12-11T10:00:00Z', finishedBy: 'asha@acme.com' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Finish' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Finish run' }));
    await waitFor(() => expect(screen.getAllByText(/ by asha@acme.com$/, { selector: 'dd' })).toHaveLength(2));
    expect(await screen.findByRole('button', { name: 'Open again' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Edit' })).not.toBeInTheDocument();
    expect(screen.queryByRole('checkbox')).not.toBeInTheDocument();
    api.set(RUN, manualRun({}, { left: 0, failed: 0 }));
    await userEvent.click(screen.getByRole('button', { name: 'Open again' }));
    // Nothing is left: it finishes without a question.
    await userEvent.click(await screen.findByRole('button', { name: 'Finish' }));
    await waitFor(() => expect(api.to(`POST ${API}/manual-runs/m1/finish`)).toHaveLength(2));
    expect(screen.queryByRole('button', { name: 'Run the failed again' })).not.toBeInTheDocument();
  });

  it('shows a finished run and its report, closed to changes', async () => {
    const files = [{ id: 'f1', name: 'proof.png', mime: 'image/png', size: 10 }];
    const done = manualRun({ owns: false, results: [result('x1', { status: 'passed', evidence: files, executedAt: '2026-12-10T10:00:00Z' })] }, { status: 'finished', finishedAt: '2026-12-11T10:00:00Z', dueDate: null, notes: null });
    mockApi({ [RUN]: { ...done, run: { ...done.run, refs: undefined } } });
    open(path('&result=x1'));
    const drawer = await screen.findByRole('dialog', { name: /Case x1/ });
    expect(within(drawer).getByRole('link', { name: 'proof.png' })).toBeInTheDocument();
    expect(within(drawer).getByText('An AI client')).toBeInTheDocument();
    expect(within(drawer).queryByRole('button', { name: 'Save result' })).not.toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Close' }));
    await closed();
    expect(screen.getByText(/by an AI client/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Report' }));
    expect(within(await screen.findByRole('table', { name: 'By suite' })).getByText('50%')).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'By priority' })).getByText('High')).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'By who ran it' })).getByText('Not run')).toBeInTheDocument();
  });

  it('runs the failed cases again in a new run', async () => {
    const api = mockApi({ ...LISTS, [RUN]: manualRun(), [`GET ${API}/manual-runs/m2`]: manualRun({}, { name: 'Again' }), [START]: { status: 422, body: { error: 'No.', fields: { cases: 'These cases are retired.' } } } });
    open(path());
    await userEvent.click(await screen.findByRole('button', { name: 'Run the failed again' }));
    let dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Start run' }));
    expect(await within(dialog).findByText(/These cases are retired\./)).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await closed();
    const again = manualRun({}, { name: 'Again' });
    api.set(START, { status: 201, body: { ...again, run: { ...again.run, id: 'm2' } } });
    await userEvent.click(await screen.findByRole('button', { name: 'Run the failed again' }));
    dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Start run' }));
    expect(await screen.findByRole('heading', { name: 'Again', level: 1 })).toBeInTheDocument();
    expect(api.to(START)[1]?.body).toMatchObject({ name: 'Release 5, failed cases again', project: 'p1', environment: 'staging', failedOf: 'm1', plan: '', cases: [] });
  });

  it('is deleted after asking', async () => {
    const api = mockApi({ ...LISTS, [`GET ${M('manual-runs')}`]: page([]), [RUN]: manualRun(), [`DELETE ${API}/manual-runs/m1`]: { deleted: true } });
    open(path());
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await closed();
    expect(api.to(`DELETE ${API}/manual-runs/m1`)).toHaveLength(0);
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Delete run' }));
    expect(await screen.findByText('No manual runs here yet.')).toBeInTheDocument();
  });

  it('says when it cannot be read', async () => {
    mockApi({ [RUN]: { status: 404, body: { error: 'This run is gone.' } } });
    open(path());
    expect(await screen.findByText('This run is gone.')).toBeInTheDocument();
  });
});
