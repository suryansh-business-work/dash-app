/**
 * Calls beyond click-to-call (`/api/o/:org/crm/calls…`, `/ai-calls…`, `/call-workflows…`): caller ID, calls made on
 * the agent's own phone, incoming calls, AI calls and the AI call workflows, with the rules their forms share with
 * the server.
 */
import { request, withQuery, y } from '@dashapp/platform-ui';
import { leadPhone } from '../../schemas.ts';
import { crmPath } from '../../api.ts';
import type { CommLog } from './api.ts';

const enc = encodeURIComponent;

// ---- Caller ID, phone calls, incoming calls ----

export type CallerLead = { id: string; name: string; status: string; city: string; leadType: string; assignee: string; owner: string; doNotContact: boolean };
/** What the org stream says when a call rings at the organization's number. */
export type Ringing = { from: string; to: string; name: string; lead: string | null; log: string | null };

export const DIRECTIONS = [{ value: 'OUTBOUND', label: 'I called them' }, { value: 'INBOUND', label: 'They called me' }] as const;
export const OUTCOMES = [
  { value: 'COMPLETED', label: 'We talked' }, { value: 'NO_ANSWER', label: 'No answer' }, { value: 'BUSY', label: 'Busy' }, { value: 'FAILED', label: 'Did not connect' },
] as const;

export type PhoneCall = {
  clientCallId: string; number: string; direction: string; outcome: string; durationSeconds: number; lead: string; contactName?: string; note: string;
};

export const logPhoneCall = (org: string, call: PhoneCall) => request<CommLog>(`${crmPath(org)}/calls/device`, { method: 'POST', body: call });
export const incomingOutcome = (org: string, log: string, outcome: 'ANSWERED' | 'MISSED') =>
  request<CommLog>(`${crmPath(org)}/calls/${enc(log)}/incoming`, { method: 'POST', body: { outcome } });

// ---- Calls from the browser ----

export type BrowserToken = { available: boolean; token: string | null; expiresAt: string | null; identity: string | null; callerId: string | null; reason: string | null };
export type BrowserState = 'RINGING' | 'IN_PROGRESS' | 'COMPLETED' | 'NO_ANSWER' | 'BUSY' | 'FAILED';

export const browserToken = (org: string) => request<BrowserToken>(`${crmPath(org)}/calls/browser/token`);
export const browserPresence = (org: string, registered: boolean, error: string) =>
  request<unknown>(`${crmPath(org)}/calls/browser/presence`, { method: 'POST', body: { registered, error } });
export const browserEvent = (org: string, log: string, status: BrowserState, error = '') =>
  request<CommLog>(`${crmPath(org)}/calls/${enc(log)}/browser`, { method: 'POST', body: { status, error } });

/** A `tel:` link of a number (digits and a leading plus only). */
export function telHref(number: string): string {
  const plus = number.trim().startsWith('+') ? '+' : '';
  return `tel:${plus}${number.replace(/\D/g, '')}`;
}

export const phoneCallSchema = y.object({
  number: leadPhone().required('Enter a valid number'),
  direction: y.string().required('Pick who called'),
  outcome: y.string().required('Pick how it went'),
  minutes: y.number().typeError('Enter the minutes').min(0, 'Enter 0 or more minutes').max(1440, 'At most 1440 minutes').default(0),
  note: y.string().max(2000, 'Keep the note under 2000 characters').default(''),
});

// ---- AI calls ----

export type AiCall = { lead: string; to: string; contactName?: string; prompt?: string; workflow?: string; goal: string; firstMessage: string; voice?: string };

export const startAiCall = (org: string, call: AiCall) => request<CommLog>(`${crmPath(org)}/ai-calls`, { method: 'POST', body: call });

export const aiCallSchema = y.object({
  to: leadPhone().required('Enter a valid number'),
  prompt: y.string().default(''),
  workflow: y.string().default(''),
  goal: y.string().trim().max(2000, 'Keep the goal under 2000 characters').default('')
    .test('something', 'Pick a call prompt or write the goal of the call', (v, { parent }) => v !== '' || parent.prompt !== ''),
  firstMessage: y.string().max(300, 'Keep the first sentence under 300 characters').default(''),
  voice: y.string().trim().matches(/^\S*$/, 'A voice id has no spaces').max(80, 'Keep the voice id under 80 characters').default(''),
});

// ---- Call workflows ----

export const STEP_KINDS = [
  { value: 'start', label: 'Start' }, { value: 'say', label: 'Say' }, { value: 'ask', label: 'Ask' }, { value: 'data', label: 'Read data' },
  { value: 'condition', label: 'Check' }, { value: 'action', label: 'Action' }, { value: 'end', label: 'End' },
] as const;
export const SOURCES = [
  { value: 'lead_profile', label: 'Lead profile' }, { value: 'previous_calls', label: 'Previous calls' }, { value: 'lead_stage', label: 'Lead stage' }, { value: 'notes', label: 'Notes' },
  { value: 'agent_profile', label: 'The agent: your company and who the call is for' },
] as const;
export const ACTIONS = [
  { value: 'set_lead_stage', label: 'Move the lead to a stage' }, { value: 'schedule_callback', label: 'Schedule a call back' }, { value: 'add_note', label: 'Add a note' },
] as const;

export type Branch = { to: string; when: string };
export type Step = { id: string; kind: string; text: string; source: string; action: string; stage: string; next: Branch[]; x?: number; y?: number };
export type CallWorkflow = {
  id: string; name: string; description: string; entry: string; active: boolean; steps: Step[]; version: number;
  createdBy: string; updatedBy: string; createdAt: string; updatedAt: string;
};
export type WorkflowValues = { name: string; description: string; entry: string; active: boolean; steps: Step[] };

const workflows = (org: string) => `${crmPath(org)}/call-workflows`;
export const saveWorkflow = (org: string, current: CallWorkflow | null, v: WorkflowValues) =>
  current
    ? request<CallWorkflow>(`${workflows(org)}/${enc(current.id)}`, { method: 'PUT', body: { ...v, version: current.version } })
    : request<CallWorkflow>(workflows(org), { method: 'POST', body: v });
export const deleteWorkflow = (org: string, id: string) => request<unknown>(`${workflows(org)}/${enc(id)}`, { method: 'DELETE' });
export const previewWorkflow = (org: string, id: string, lead: string) =>
  request<{ instructions: string }>(withQuery(`${workflows(org)}/${enc(id)}/preview`, `lead=${enc(lead)}`));

export const blankStep = (n: number): Step => ({ id: `step-${n}`, kind: 'say', text: '', source: '', action: '', stage: '', next: [], x: 20, y: 20 });

const needsText = new Set(['say', 'ask', 'condition']);
const step = y.object({
  id: y.string().required('Give the step an id').matches(/^[a-z0-9-]{1,64}$/, 'Use lowercase letters, digits and dashes (up to 64)'),
  kind: y.string().required('Pick a kind of step'),
  text: y.string().max(1000, 'Keep it under 1000 characters').default('')
    .test('text', 'Write what the AI says, asks or checks', (v, { parent }) => !needsText.has(parent.kind) || v.trim() !== ''),
  source: y.string().default('').test('source', 'Pick the data to read', (v, { parent }) => parent.kind !== 'data' || v !== ''),
  action: y.string().default('').test('action', 'Pick the action', (v, { parent }) => parent.kind !== 'action' || v !== ''),
  stage: y.string().default('')
    .test('stage', 'Pick the stage', (v, { parent }) => parent.kind !== 'action' || parent.action !== 'set_lead_stage' || v.trim() !== ''),
  next: y.array(y.object({
    to: y.string().required('Pick the next step'),
    when: y.string().max(300, 'Keep the condition under 300 characters').default(''),
  })).default([]),
  x: y.number().default(0),
  y: y.number().default(0),
});

export const workflowSchema = y.object({
  name: y.string().trim().min(2, 'Name must be 2 to 120 characters').max(120, 'Name must be 2 to 120 characters').required('Name must be 2 to 120 characters'),
  description: y.string().max(1000, 'Keep the description under 1000 characters').default(''),
  entry: y.string().trim().required('Say when the AI enters this workflow').max(1000, 'Keep it under 1000 characters'),
  active: y.boolean().default(true),
  steps: y.array(step).min(1, 'Add at least one step').max(60, 'At most 60 steps').default([])
    .test('ids', 'Two steps have the same id', (list) => new Set(list.map((s) => s.id)).size === list.length)
    .test('next', '', function lead(list) {
      const at = list.findIndex((s, i) => s.kind !== 'end' && s.next.length === 0 && i + 1 < list.length);
      return at < 0 || this.createError({ path: `steps[${at}].next`, message: 'Say where the conversation goes next' });
    }),
});
