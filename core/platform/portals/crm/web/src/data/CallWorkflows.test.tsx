import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member } from '../fixtures.ts';
import type { CallWorkflow } from '../leads/detail/callingApi.ts';
import { CallWorkflows } from './CallWorkflows.tsx';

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

    await userEvent.click(within(dialog).getByRole('button', { name: 'Add step' }));
    const second = within(dialog).getByRole('group', { name: /^2\./ });
    await userEvent.click(within(second).getByLabelText('Kind'));
    await userEvent.click(await screen.findByRole('option', { name: 'Read data' }));
    await userEvent.click(within(dialog).getByLabelText('Data to read'));
    await userEvent.click(await screen.findByRole('option', { name: 'Lead stage' }));

    await userEvent.click(within(dialog).getByRole('button', { name: 'Add step' }));
    const third = within(dialog).getByRole('group', { name: /^3\./ });
    await userEvent.click(within(third).getByLabelText('Kind'));
    await userEvent.click(await screen.findByRole('option', { name: 'Action' }));
    await userEvent.click(within(dialog).getByLabelText('Action'));
    await userEvent.click(await screen.findByRole('option', { name: 'Move the lead to a stage' }));
    await userEvent.type(within(dialog).getByLabelText('Stage'), 'visit');

    const first = within(dialog).getByRole('group', { name: /^1\./ });
    await userEvent.click(within(first).getByRole('button', { name: 'Add a next step' }));
    await userEvent.click(within(first).getByLabelText('Go to'));
    await userEvent.click(await screen.findByRole('option', { name: 'step-2' }));
    await userEvent.type(within(first).getByLabelText('When'), 'they agree');

    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    await toasted('Workflow added');
    expect(api.to(`POST ${W}`)[0]!.body).toMatchObject({
      name: 'Visit', entry: 'They want to visit', active: true,
      steps: [
        { id: 'start', kind: 'start', next: [{ to: 'step-2', when: 'they agree' }] },
        { id: 'step-2', kind: 'data', source: 'lead_stage' },
        { id: 'step-3', kind: 'action', action: 'set_lead_stage', stage: 'visit' },
      ],
    });
  });

  it('saves changes with the version, and deletes after asking', async () => {
    const api = mockApi({
      [`GET ${W}`]: { workflows: [flow()] },
      [`PUT ${W}/w1`]: flow({ version: 4 }),
      [`DELETE ${W}/w1`]: { status: 403, body: { error: 'Only an owner or admin changes call workflows.' } },
    });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('group', { name: '3. teleport (odd)' })).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText(/Step id/, { selector: '[name="steps.2.id"]' }));
    expect(within(dialog).getByRole('group', { name: '3. teleport (no id)' })).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: /Remove 3\./ }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save changes' }));
    await toasted('Workflow saved');
    expect(api.to(`PUT ${W}/w1`)[0]!.body).toMatchObject({ version: 3, steps: [{ id: 'start' }, { id: 'ask-day' }] });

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
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Add workflow' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});
