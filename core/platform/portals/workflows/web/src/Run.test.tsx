import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useLocation } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';
import type { RunDetail } from './api.ts';
import { admin, API, catalog, fill, drawn, question, run, runDetail, stepRow } from './fixtures.ts';
import { actionsOf, marksOf, Run } from './Run.tsx';

const RUN = `${API}/flow-runs/r1`;
const Where = () => <output>{useLocation().pathname}</output>;
const button = (name: string | RegExp) => screen.getByRole('button', { name });

async function show(answer: RunDetail, routes: Record<string, unknown> = {}) {
  const api = mockApi({ [`GET ${RUN}`]: answer, [`GET ${API}/flow-catalog`]: catalog, ...routes });
  renderPage(<><Run id="r1" /><Where /></>, { session: admin, path: '/o/acme/runs/r1' });
  await screen.findByRole('heading', { name: 'Lead triage', level: 1 });
  return api;
}

it('marks each step with the worst of its tries', () => {
  expect(marksOf([
    stepRow('mail', { status: 'failed' }), stepRow('mail'), stepRow('ask', { status: 'waiting', wait: 'approval' }), stepRow('start'),
  ])).toEqual({ mail: { tone: 'bad', note: 'Failed (2 times)' }, ask: { tone: 'info', note: 'Waiting for an answer' }, start: { tone: 'good', note: 'Succeeded' } });
});

it('offers what fits the state of the run', () => {
  const of = (over: Partial<RunDetail>) => actionsOf(runDetail(over)).map((a) => a.action);
  const undo = { updates: [{ changed: 'crm.leads:1', title: 'Asha' }], created: [] };
  expect(of({ status: 'running' })).toEqual(['pause', 'stop']);
  expect(of({ status: 'paused' })).toEqual(['resume', 'stop']);
  expect(of({ status: 'failed' })).toEqual(['retry', 'rerun']);
  expect(of({ undo })).toEqual(['rerun', 'undo']);
  expect(of({ undo, undoneBy: 'r2', trigger: 'undo' })).toEqual([]);
  const ask = actionsOf(runDetail({ undo: { ...undo, created: [{ changed: 'crm.leads:2', title: 'New' }] } }))[1].ask;
  expect(ask).toBe('Puts 1 changed or deleted records back as they were, with your rights. 1 records it created stay unless you choose next to delete them.');
  expect(actionsOf(runDetail({ undo }))[1].ask).not.toContain('stay');
  expect(actionsOf(runDetail({ undo }))[1].askCreated).toBeUndefined();
  // A run that only created records can still be undone.
  expect(of({ undo: { updates: [], created: [{ changed: 'crm.leads:2', title: 'New' }] } })).toEqual(['rerun', 'undo']);
});

describe('a run', () => {
  it('says when it cannot be read', async () => {
    const api = mockApi({ [`GET ${RUN}`]: { status: 404, body: { error: 'No such run.' } } });
    renderPage(<Run id="r1" />, { session: admin, path: '/o/acme/runs/r1' });
    expect(await screen.findByText('No such run.')).toBeInTheDocument();
    api.set(`GET ${RUN}`, runDetail());
    await userEvent.click(button(/again|retry/i));
    await waitFor(() => expect(screen.queryByText('No such run.')).not.toBeInTheDocument());
  });

  it('shows what every step got and gave', async () => {
    await show(runDetail({
      status: 'failed', error: 'The address does not exist.', trigger: 'event', triggerLabel: 'crm.leads.created', startedBy: '', startedAt: null, event: { id: 'l1' }, output: 'Bye',
      stepRows: [
        stepRow('start', { kind: 'start', title: 'Start', startedAt: null }),
        stepRow('ask', {
          kind: 'ai_decide', title: 'Is it urgent?', path: 'each.0/', exit: 'yes', input: { question: 'Urgent?' }, output: { choice: 'yes' }, tokens: 900, changed: 'crm.leads:l1',
          wait: 'time', wakeAt: '2026-12-03T10:00:00Z',
        }),
        stepRow('mail', { status: 'failed', error: 'No such address.', wait: 'odd' }),
      ],
    }));
    expect(screen.getByText('The address does not exist.')).toBeInTheDocument();
    expect(screen.getByText(/^Event: crm.leads.created/)).toBeInTheDocument();
    expect(screen.getByText(/started on its own, with the rights of asha@acme.com$/)).toBeInTheDocument();
    expect(screen.getByLabelText('Inputs')).toHaveTextContent('"event"');
    expect(screen.getByLabelText('Result')).toHaveTextContent('Bye');
    await userEvent.click(button(/^Is it urgent\? each.0/));
    expect(screen.getByText('left by "yes"')).toBeInTheDocument();
    expect(screen.getByLabelText('Input of Is it urgent?')).toHaveTextContent('Urgent?');
    expect(screen.getByLabelText('Output of Is it urgent?')).toHaveTextContent('choice');
    expect(screen.getByText(/^Waiting for its time, until/)).toBeInTheDocument();
    expect(screen.getByText('900')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: /^Tell sales Failed/, expanded: false }));
    expect(screen.getByText('No such address.')).toBeInTheDocument();
    expect(screen.getByText('Waiting')).toBeInTheDocument();
  });

  it('tells what an AI agent did, with its reasons', async () => {
    const log = [
      { why: 'The city is missing.', tool: 'change_record', args: { portal: 'crm' }, result: { record: 'l1' }, done: true },
      { why: '', tool: 'nonsense', args: null, result: { error: 'Use one of your tools.' }, done: true },
      { why: 'Two fit.', tool: 'ask_person', args: { question: 'Which?' }, result: null, done: false },
    ];
    await show(runDetail({ status: 'waiting', stepRows: [stepRow('mail', { kind: 'agent', title: 'Sorter', status: 'waiting', wait: 'approval', log })] }));
    await userEvent.click(button(/^Sorter/));
    const did = within(screen.getByRole('list', { name: 'What Sorter did' }));
    for (const text of ['Changed a record', 'The city is missing.', 'nonsense', 'Asked a person (waiting)']) expect(did.getByText(text)).toBeInTheDocument();
    expect(did.getByLabelText('Turn 1: what came back')).toHaveTextContent('l1');
    expect(did.getByLabelText('Turn 3: what it asked for')).toHaveTextContent('Which?');
  });

  it('shows one step when it is picked on the drawing', async () => {
    await show(runDetail({ test: true, trigger: 'hand' }));
    expect(screen.getByText(/^Test/)).toBeInTheDocument();
    await userEvent.click(drawn('Is it urgent?'));
    expect(screen.getByText('Nothing has run here.')).toBeInTheDocument();
    await userEvent.click(button('Show every step'));
    expect(screen.getByRole('button', { name: /^Tell sales Succeeded/, expanded: false })).toBeInTheDocument();
  });

  it('is stopped after a question, and paused at once', async () => {
    const api = await show(runDetail({ status: 'running', error: 'Waits in line.' }), { [`POST ${RUN}/pause`]: run('r1', { status: 'paused' }), [`POST ${RUN}/stop`]: { status: 409, body: { error: 'It has ended.' } } });
    expect(screen.queryByText('Was it useful?')).not.toBeInTheDocument();
    for (const answer of ['Cancel', 'Stop']) {
      await userEvent.click(button('Stop'));
      await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: answer }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    }
    expect(await screen.findByText('It has ended.')).toBeInTheDocument();
    expect(api.to(`POST ${RUN}/stop`)).toHaveLength(1);
    api.set(`GET ${RUN}`, runDetail({ status: 'paused' }));
    await userEvent.click(button('Pause'));
    expect(await screen.findByRole('button', { name: 'Resume' })).toBeInTheDocument();
  });

  it('is undone, with or without deleting what it created', async () => {
    const undo = { updates: [{ changed: 'crm.leads:1', title: 'Asha' }], created: [{ changed: 'crm.leads:2', title: 'New' }] };
    const api = await show(runDetail({ undo }), { [`POST ${RUN}/undo`]: run('r2') });
    const answers = async (...names: string[]) => {
      for (const name of names) {
        const dialog = await screen.findByRole('dialog');
        await userEvent.click(within(dialog).getByRole('button', { name }));
      }
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    };
    await userEvent.click(button('Undo its changes'));
    await answers('Cancel');
    expect(api.to(`POST ${RUN}/undo`)).toHaveLength(0);
    await userEvent.click(button('Undo its changes'));
    await answers('Undo its changes', 'Keep them');
    expect(await screen.findByText('/o/acme/runs/r2')).toBeInTheDocument();
    expect(api.to(`POST ${RUN}/undo`)[0].body).toEqual({ deleteCreated: false });
  });

  it('deletes the records it created when asked', async () => {
    const undo = { updates: [], created: [{ changed: 'crm.leads:2', title: 'New' }] };
    const api = await show(runDetail({ undo }), { [`POST ${RUN}/undo`]: run('r2') });
    await userEvent.click(button('Undo its changes'));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Undo its changes' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete them' }));
    expect(await screen.findByText('/o/acme/runs/r2')).toBeInTheDocument();
    expect(api.to(`POST ${RUN}/undo`)[0].body).toEqual({ deleteCreated: true });
  });

  it('is run again as a new run', async () => {
    await show(runDetail(), { [`POST ${RUN}/rerun`]: run('r2') });
    await userEvent.click(button('Run again'));
    expect(await screen.findByText('/o/acme/runs/r2')).toBeInTheDocument();
  });

  it('cannot be steered by others', async () => {
    await show(runDetail({ mayControl: false }));
    expect(screen.queryByRole('button', { name: 'Run again' })).not.toBeInTheDocument();
  });

  it('is answered right here', async () => {
    const api = await show(runDetail({ status: 'waiting', approvals: [question('q1'), question('q2', { title: 'Older', status: 'answered' })] }), { [`POST ${API}/flow-approvals/q1`]: question('q1') });
    expect(screen.queryByText('Older')).not.toBeInTheDocument();
    api.set(`GET ${RUN}`, runDetail());
    await userEvent.click(button('Approve'));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Approve' })).not.toBeInTheDocument());
  });

  it('is rated', async () => {
    const api = await show(runDetail({ rating: 2, ratedBy: 'dev@acme.com' }), { [`POST ${RUN}/rate`]: { status: 500, body: { error: 'Broken' } } });
    expect(screen.getByText('Last rated by dev@acme.com')).toBeInTheDocument();
    expect(button('Save')).toBeDisabled();
    // Without a layout the pointer is nowhere on the stars, so no userEvent.
    fireEvent.click(screen.getByRole('radio', { name: '5 Stars' }));
    fill('Comment', 'Saved me an hour');
    await userEvent.click(button('Save'));
    expect(await screen.findByText('Broken')).toBeInTheDocument();
    expect(api.to(`POST ${RUN}/rate`)[0].body).toEqual({ stars: 5, comment: 'Saved me an hour' });
    api.set(`POST ${RUN}/rate`, run('r1'));
    api.set(`GET ${RUN}`, runDetail({ rating: 5, comment: 'Saved me an hour' }));
    await userEvent.click(button('Save'));
    await waitFor(() => expect(screen.getByRole('radio', { name: '5 Stars' })).toBeChecked());
    await waitFor(() => expect(button('Save')).toBeDisabled());
    // Pressing the same star again takes the rating back.
    fireEvent.click(screen.getByRole('radio', { name: '5 Stars' }), { clientX: 5 });
    expect(button('Save')).toBeEnabled();
  });

  it('links the runs that belong to it', async () => {
    const all = { parent: { run: 'p1' }, origin: 'o1', undoneBy: 'u1', children: [{ id: 'c1', name: 'Welcome', status: 'succeeded' }] };
    const api = await show(runDetail(all));
    const href = (name: string) => screen.getByRole('link', { name }).getAttribute('href');
    expect([href('The run that started it'), href('The run it repeats'), href('The run that undid it'), href('Welcome')]).toEqual(['p1', 'o1', 'u1', 'c1'].map((id) => `/o/acme/runs/${id}`));
    expect(api.calls.length).toBeGreaterThan(0);
  });

  it('names the run it undoes', async () => {
    await show(runDetail({ origin: 'o1', trigger: 'undo' }));
    expect(screen.getByRole('link', { name: 'The run it undoes' })).toBeInTheDocument();
  });

  it('is played again on the drawing', async () => {
    await show(runDetail());
    const step = drawn;
    expect(screen.getByText('All 2 steps')).toBeInTheDocument();
    vi.useFakeTimers();
    const wait = () => act(() => { vi.advanceTimersByTime(800); });
    fireEvent.click(button('Replay'));
    expect(screen.getByText('0 of 2')).toBeInTheDocument();
    expect(step('Start')).toBeInTheDocument();
    wait();
    expect(screen.getByText('1 of 2: Start')).toBeInTheDocument();
    expect(step('Start Succeeded')).toBeInTheDocument();
    fireEvent.click(button('Hold'));
    wait();
    expect(step('Tell sales')).toBeInTheDocument();
    fireEvent.click(button('Replay'));
    wait();
    expect(step('Tell sales Succeeded')).toBeInTheDocument();
    wait();
    expect(screen.getByText('All 2 steps')).toBeInTheDocument();
    const slider = screen.getByRole('slider', { name: 'Steps shown' });
    fireEvent.change(slider, { target: { value: 1 } });
    expect(screen.getByText('1 of 2: Start')).toBeInTheDocument();
    fireEvent.change(slider, { target: { value: 2 } });
    expect(screen.getByText('All 2 steps')).toBeInTheDocument();
    vi.useRealTimers();
  });

  it('follows the run live', async () => {
    const sources: EventTarget[] = [];
    vi.stubGlobal('EventSource', class extends EventTarget {
      static readonly CLOSED = 2;
      constructor() { super(); sources.push(this); }
      close() {}
    });
    const api = await show(runDetail({ status: 'running' }));
    const send = (id: string) => act(() => { sources[0].dispatchEvent(new MessageEvent('workflows.run', { data: JSON.stringify({ id }) })); });
    api.set(`GET ${RUN}`, runDetail());
    const before = api.to(`GET ${RUN}`).length;
    send('another');
    expect(api.to(`GET ${RUN}`)).toHaveLength(before);
    send('r1');
    expect(await screen.findByRole('button', { name: 'Run again' })).toBeInTheDocument();
  });
});
