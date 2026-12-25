import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member } from '../fixtures.ts';
import type { CallWorkflow, Step } from '../leads/detail/callingApi.ts';
import { CallWorkflows } from './CallWorkflows.tsx';
import { issuesOf, toGraph } from './WorkflowCanvas.tsx';

vi.setConfig({ testTimeout: 40_000 });

let toasts: string[] = [];
const onToast = (e: Event) => toasts.push((e as CustomEvent<{ message: string }>).detail.message);
beforeEach(() => { toasts = []; window.addEventListener('dashapp:notify', onToast); });
afterEach(() => { window.removeEventListener('dashapp:notify', onToast); vi.unstubAllGlobals(); });
const toasted = (message: string) => waitFor(() => expect(toasts).toContain(message));

const W = `${CRM}/call-workflows`;
const flow = (over: Partial<CallWorkflow> = {}): CallWorkflow => ({
  id: 'w1', name: 'Booking', description: '', entry: 'The lead wants a visit', active: true, version: 3,
  steps: [
    { id: 'start', kind: 'start', text: '', source: '', action: '', stage: '', next: [{ to: 'ask-day', when: '' }] },
    { id: 'ask-day', kind: 'ask', text: 'Which day suits you?', source: '', action: '', stage: '', next: [] },
    { id: 'odd', kind: 'teleport', text: '', source: '', action: '', stage: '', next: [] },
  ],
  createdBy: 'sam@acme.com', updatedBy: 'sam@acme.com', createdAt: '2026-12-01T00:00:00Z', updatedAt: '2026-12-01T00:00:00Z', ...over,
});
const show = () => renderPage(<CallWorkflows title="Call workflows" />, { session: member, definition });

describe('call workflows', () => {
  it('lists workflows and says when there are none or loading fails', async () => {
    const api = mockApi({ [`GET ${W}`]: { status: 500, body: { error: 'Down for a moment' } } });
    show();
    expect(await screen.findByText('Down for a moment')).toBeInTheDocument();
    api.set(`GET ${W}`, { workflows: [] });
    await userEvent.click(screen.getByRole('button', { name: /retry|try again/i }));
    expect(await screen.findByText('No workflows yet. Add one to guide what the AI says and asks on a call.')).toBeInTheDocument();
  });

  it('adds a workflow step by step with branches and data and action steps', async () => {
    const api = mockApi({ [`GET ${W}`]: { workflows: [flow({ active: false })] }, [`POST ${W}`]: flow({ id: 'w2' }) });
    show();
    expect(await screen.findByText('Inactive')).toBeInTheDocument();
    expect(screen.getByText('Start → Ask → teleport')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Add workflow' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    expect(await within(dialog).findByText('Name must be 2 to 120 characters')).toBeInTheDocument();
    expect(within(dialog).getByText('Say when the AI enters this workflow')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/^Name/), 'Visit');
    await userEvent.type(within(dialog).getByLabelText(/When the AI uses it/), 'They want to visit');

    const put = (label: string | RegExp, value: string) => fireEvent.change(within(dialog).getByLabelText(label), { target: { value } });
    const choose = async (label: string | RegExp, option: string | RegExp) => {
      await userEvent.click(within(dialog).getByRole('combobox', { name: label }));
      await userEvent.click(await screen.findByRole('option', { name: option }));
    };
    // The palette and the card of a step are buttons of the same name, so a step is found inside the canvas.
    const palette = within(within(dialog).getByRole('toolbar', { name: 'Add a step' }));
    const canvas = within(within(dialog).getByRole('application'));
    expect(palette.getByRole('button', { name: 'Start' })).toBeDisabled();
    await userEvent.click(palette.getByRole('button', { name: 'Read data' }));
    await choose('Data to read', 'Lead stage');
    await userEvent.click(palette.getByRole('button', { name: 'Action' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    expect((await within(dialog).findAllByText('Pick the action')).length).toBeGreaterThan(0);
    await choose('Action', 'Move the lead to a stage');
    put('Stage', 'visit');
    expect(canvas.getByText('Move the lead to a stage: visit')).toBeInTheDocument();
    fireEvent.pointerDown(canvas.getByText('start'));
    await choose('Then', /^Read data/);
    put('When it goes to data-2', 'they agree');
    await choose('Then (another way)', /^Action/);
    await choose('Then (they agree)', /^Action/);
    await choose('Then (they agree)', /^Read data/);
    await choose('Then (always)', 'End the flow');
    fireEvent.pointerDown(canvas.getByText('Lead stage'));
    await choose('Then', /^Action/);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    await toasted('Workflow added');
    expect(api.to(`POST ${W}`)[0]!.body).toMatchObject({
      name: 'Visit', entry: 'They want to visit', active: true,
      steps: [
        { id: 'start', kind: 'start', next: [{ to: 'data-2', when: 'they agree' }] },
        { id: 'data-2', kind: 'data', source: 'lead_stage', next: [{ to: 'action-3', when: '' }] },
        { id: 'action-3', kind: 'action', action: 'set_lead_stage', stage: 'visit' },
      ],
    });
  });

  it('stands where it was left, and tells what is wrong with the whole', () => {
    const steps = flow().steps;
    expect(toGraph(steps).nodes.map((n) => n.y)).toEqual([20, 124, 228]);
    expect(toGraph([{ ...steps[0]!, x: 40, y: 60 }, steps[1]!]).nodes.map((n) => [n.x, n.y])).toEqual([[40, 60], [0, 0]]);
    expect(issuesOf(steps, { message: 'Add at least one step', type: 'min' })).toEqual([{ node: null, message: 'Add at least one step' }]);
    expect(issuesOf(steps, undefined)).toEqual([]);
  });

  it('saves changes with the version, and deletes after asking', async () => {
    const [start, ask, odd] = flow().steps as [Step, Step, Step];
    const steps = [start, { ...ask, next: [{ to: 'done', when: 'a day' }, { to: 'start', when: 'no idea' }] }, odd, { ...odd, id: 'done', kind: 'end', text: 'Goodbye' }];
    const api = mockApi({
      [`GET ${W}`]: { workflows: [flow({ steps })] },
      [`PUT ${W}/w1`]: flow({ version: 4 }),
      [`DELETE ${W}/w1`]: { status: 403, body: { error: 'Only an owner or admin changes call workflows.' } },
    });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    const dialog = await screen.findByRole('dialog');
    const canvas = within(within(dialog).getByRole('application'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save changes' }));
    expect(await within(dialog).findByText('1 problem')).toBeInTheDocument();
    // What is said, and when a way is taken, are written beside the canvas; the end of a talk leads nowhere.
    fireEvent.pointerDown(canvas.getByText('Which day suits you?'));
    fireEvent.change(within(dialog).getByLabelText('What the AI says, asks or checks'), { target: { value: 'What day suits you?' } });
    fireEvent.change(within(dialog).getByLabelText('When it goes to done'), { target: { value: 'they name a day' } });
    expect(canvas.getByText('What day suits you?')).toBeInTheDocument();
    fireEvent.pointerDown(canvas.getByText('Goodbye'));
    expect(within(dialog).queryByRole('combobox', { name: /^Then/ })).not.toBeInTheDocument();
    fireEvent.pointerDown(canvas.getByText('teleport'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Delete step' }));
    expect(canvas.queryByText('teleport')).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save changes' }));
    await toasted('Workflow saved');
    expect(api.to(`PUT ${W}/w1`)[0]!.body).toMatchObject({ version: 3, steps: [{ id: 'start' }, { id: 'ask-day', next: [{ to: 'done', when: 'they name a day' }, { to: 'start', when: 'no idea' }] }, { id: 'done' }] });

    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    expect(api.to(`DELETE ${W}/w1`)).toHaveLength(0);
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await toasted('Only an owner or admin changes call workflows.');
    api.set(`DELETE ${W}/w1`, { ok: true });
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await toasted('Workflow deleted');
  });

  it('previews the words the AI gets for one lead', async () => {
    const api = mockApi({
      [`GET ${W}`]: { workflows: [flow()] },
      [`GET ${CRM}/leads`]: { items: [], total: 0, page: 1, pageSize: 5, unlocated: null, lowQuality: 0 },
      [`GET ${W}/w1/preview`]: { status: 404, body: { error: 'No such lead.' } },
    });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Preview' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Find lead' }));
    expect(await within(dialog).findByText('Type at least 2 letters of a lead')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/^Lead/), 'blue');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Find lead' }));
    expect(await within(dialog).findByText('No lead matches.')).toBeInTheDocument();
    expect(api.to(`GET ${CRM}/leads`)[0]!.query.get('q')).toBe('blue');

    api.set(`GET ${CRM}/leads`, { items: [{ id: 'l1', values: { name: 'Blue Cafe' } }, { id: 'l2', values: {} }], total: 2, page: 1, pageSize: 5, unlocated: null, lowQuality: 0 });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Find lead' }));
    await userEvent.click(await within(dialog).findByRole('button', { name: 'Blue Cafe' }));
    await toasted('No such lead.');
    api.set(`GET ${W}/w1/preview`, { workflow: 'w1', lead: 'l2', instructions: 'Workflow "Booking"\nLIVE DATA' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Unnamed lead' }));
    expect(await within(dialog).findByLabelText('What the AI gets')).toHaveTextContent('LIVE DATA');
    expect(api.to(`GET ${W}/w1/preview`).at(-1)!.query.get('lead')).toBe('l2');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Add workflow' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});
