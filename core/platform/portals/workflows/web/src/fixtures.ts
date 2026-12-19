/** Sample answers of the Workflows API for the page tests. The kinds of step are the server's own. */
import type { PortalDefinition } from '@dashapp/platform-ui';
import { sessionAs } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import portal from '../../portal.json';
import kinds from '../../server/src/kinds.json';
import type { Catalog, Drawing, Figures, Flow, FlowRow, Question, RunDetail, RunLine, Step, StepRow } from './api.ts';

export const admin = sessionAs('workflows', 'admin', 'dev@acme.com');
export const member = sessionAs('workflows', 'member', 'asha@acme.com');
export const API = '/api/o/acme';
export const definition = portal as PortalDefinition;
const DAY = '2026-12-02T10:00:00Z';

export const step = (id: string, kind: string, over: Partial<Step> = {}): Step => ({ id, kind, title: '', x: 0, y: 0, config: {}, ...over });

/** Start → "Is it urgent?" (yes, no) → "Tell sales" on yes. */
export const drawing = (over: Partial<Drawing> = {}): Drawing => ({
  nodes: [
    step('start', 'start', { x: 60, y: 80 }),
    step('ask', 'ai_decide', { title: 'Is it urgent?', x: 330, y: 80, config: { question: 'Urgent?', options: [{ key: 'yes', label: 'Yes' }, { key: 'no', label: 'No' }] } }),
    step('mail', 'send_message', { title: 'Tell sales', x: 600, y: 80, config: { to: 'sales@acme.com', body: 'Look at it' } }),
  ],
  edges: [{ from: 'start', exit: 'next', to: 'ask' }, { from: 'ask', exit: 'yes', to: 'mail' }],
  inputs: [{ key: 'amount', label: 'Amount', kind: 'number', required: true, default: null, options: [], help: 'In full' }],
  starts: { byHand: 'everyone', events: [] },
  limits: { maxSteps: 0, maxTokens: 0, runsPerDay: 0, atOnce: 0, whenBusy: '' },
  ...over,
});

export const catalog: Catalog = {
  kinds: kinds as unknown as Catalog['kinds'],
  operators: ['equals', 'is_empty', 'gt', 'changed', 'near'],
  pipes: ['upper'],
  portals: [{ id: 'crm', name: 'CRM' }, { id: 'hr', name: 'HR' }],
  known: [
    { portal: 'crm', module: 'leads', name: 'Leads', singular: 'Lead', writable: true, fields: [{ key: 'name', label: 'Name', type: 'text' }, { key: 'status', label: 'Status', type: 'select' }] },
    { portal: 'crm', module: 'calls', name: 'Calls', singular: 'Call', writable: false, fields: [] },
  ],
  seen: [{ event: 'crm.leads.created', fields: ['name', 'budget'] }, { event: 'shop.orders.created', fields: ['total'] }],
  workflows: [{ id: 'w1', name: 'Lead triage', inputs: drawing().inputs }, { id: 'w2', name: 'Welcome', inputs: null }],
  categories: [{ value: 'sales', label: 'Sales' }],
  blocked: ['hr'],
  askFirst: [],
};

export const flow = (over: Partial<Flow> = {}): Flow => ({
  workflow: { id: 'w1', values: { name: 'Lead triage', status: 'draft', goal: 'Answer fast', owner: 'asha@acme.com', category: 'sales', description: 'Sorts new leads', starts: ['hand'] } },
  revision: 3, drawing: drawing(), issues: [], savedBy: 'asha@acme.com', savedAt: DAY, live: null, may: { edit: true, manage: true, run: true }, ...over,
});
export const live = (over: Partial<NonNullable<Flow['live']>> = {}): Flow['live'] => ({ revision: 3, person: 'dev@acme.com', skipped: null, skippedAt: null, ...over });

export const flowRow = (id: string, name: string, over: Partial<FlowRow> = {}): FlowRow => ({
  id, values: { name, status: 'live', goal: 'Answer fast', owner: 'asha@acme.com', starts: ['hand', 'event'] }, updatedAt: DAY, createdBy: 'asha@acme.com', mayEdit: true,
  figures: { runs: 4, succeeded: 3, failed: 1, open: 0, lastStatus: 'failed', lastAt: DAY }, ...over,
});

export const figures = (over: Partial<Figures> = {}): Figures => ({
  runs: 12, succeeded: 10, failed: 2, tokens: 5400, changes: 7, seconds: 42, success: 83, rating: 90, right: null, score: 86,
  steps: { ask: { count: 12, failed: 0, waiting: 0, tokens: 5400, ms: 1500 }, mail: { count: 9, failed: 2, waiting: 0, tokens: 0, ms: 400 } }, ...over,
});

export const run = (id: string, over: Partial<RunLine> = {}): RunLine => ({
  id, workflow: 'w1', name: 'Lead triage', revision: 3, test: false, trigger: 'hand', triggerLabel: '', startedBy: 'asha@acme.com', person: 'asha@acme.com',
  status: 'succeeded', error: '', errorNode: '', steps: 3, tokens: 450, changes: 1, rating: 0, createdAt: DAY, startedAt: DAY, finishedAt: DAY, seconds: 12, ...over,
});

export const stepRow = (node: string, over: Partial<StepRow> = {}): StepRow => ({
  id: `s-${node}`, key: node, path: '', node, kind: 'send_message', title: 'Tell sales', status: 'succeeded', input: null, output: null, exit: 'next', error: '', wait: null,
  wakeAt: null, attempt: 1, tokens: 0, changed: null, startedAt: '2026-12-02T10:00:00Z', finishedAt: '2026-12-02T10:00:01.5Z', log: [], ...over,
});

export const question = (id: string, over: Partial<Question> = {}): Question => ({
  id, run: 'r1', workflow: 'w1', workflowName: 'Lead triage', kind: 'approval', title: 'Give 20% off?', message: 'Order 12', options: [{ key: 'approved', label: 'Approve' }, { key: 'rejected', label: 'Reject' }],
  approvers: ['dev@acme.com'], startedBy: 'asha@acme.com', status: 'open', choice: '', comment: '', by: '', createdAt: DAY, expiresAt: '2026-12-04T10:00:00Z', answeredAt: null,
  mayAnswer: true, ...over,
});

export const runDetail = (over: Partial<RunDetail> = {}): RunDetail => ({
  ...run('r1'), drawing: drawing(), inputs: { amount: 5 }, event: null, output: null, parent: null, origin: null, undoneBy: null, comment: '', ratedBy: '',
  stepRows: [stepRow('start', { kind: 'start', title: 'Start' }), stepRow('mail', { output: { to: 'sales@acme.com' } })], approvals: [], children: [],
  undo: { updates: [], created: [] }, mayControl: true, ...over,
});

/** Picks `option` in the select field called `label`. */
export async function pick(label: string | RegExp, option: string | RegExp) {
  await userEvent.click(screen.getByRole('combobox', { name: label }));
  await userEvent.click(await screen.findByRole('option', { name: option }));
}
/** Replaces what a field holds in one go (`{{` is special to userEvent.type). */
export const fill = (label: string | RegExp, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });

/** The button of a step on the drawing, by its name and maybe what stands below it: its kind, or how it went. */
export const drawn = (name: string) =>
  within(screen.getByRole('group', { name: 'Drawing' })).getByRole('button', { name: new RegExp(`^${name.replace(/[?.*()]/g, '\\$&')}( |$)`) });
export const findDrawn = (name: string) => waitFor(() => drawn(name));
