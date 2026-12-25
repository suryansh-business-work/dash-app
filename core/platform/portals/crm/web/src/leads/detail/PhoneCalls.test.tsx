import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member } from '../../fixtures.ts';
import { aiCallSchema, phoneCallSchema, telHref, workflowSchema } from './callingApi.ts';
import { AiCallDialog, IncomingCalls, PhoneCallDialog } from './PhoneCalls.tsx';

vi.setConfig({ testTimeout: 30_000 });

let toasts: string[] = [];
const onToast = (e: Event) => toasts.push((e as CustomEvent<{ message: string }>).detail.message);
beforeEach(() => { toasts = []; window.addEventListener('dashapp:notify', onToast); });
afterEach(() => { window.removeEventListener('dashapp:notify', onToast); vi.unstubAllGlobals(); });
const toasted = (message: string) => waitFor(() => expect(toasts).toContain(message));

class FakeStream extends EventTarget {
  static all: FakeStream[] = [];
  static readonly CLOSED = 2;
  readyState = 0;
  onopen: (() => void) | null = null;
  onerror: (() => void) | null = null;
  constructor(readonly url: string) { super(); FakeStream.all.push(this); }
  close() { this.readyState = 2; }
  send(event: string, data: unknown) { this.dispatchEvent(new MessageEvent(event, { data: JSON.stringify(data) })); }
}

const target = { leadId: 'l1', leadName: 'Blue Cafe', to: '+91 98765 43210', contactName: 'Asha' };
const page = { search: '', page: 1, pageSize: 100, sort: null, filters: [] };

describe('the rules of the calling forms', () => {
  it('makes tel links and checks the fields', async () => {
    expect(telHref('+91 98765-43210')).toBe('tel:+919876543210');
    expect(telHref('(080) 4000')).toBe('tel:0804000');
    await expect(phoneCallSchema.validate({ number: '+91 98765 43210', direction: 'OUTBOUND', outcome: 'COMPLETED', minutes: 2 })).resolves.toMatchObject({ note: '' });
    await expect(aiCallSchema.validate({ to: '+91 98765 43210', goal: '' })).rejects.toThrow('Pick a call prompt or write the goal of the call');
    await expect(aiCallSchema.validate({ to: '+91 98765 43210', prompt: 'p1' })).resolves.toMatchObject({ goal: '' });
    const step = { id: 'start', kind: 'start', text: '', source: '', action: '', stage: '', next: [] };
    const ok = { name: 'Booking', entry: 'When they want a visit', steps: [step] };
    await expect(workflowSchema.validate(ok)).resolves.toMatchObject({ active: true });
    await expect(workflowSchema.validate({ ...ok, steps: [step, step] })).rejects.toThrow('Two steps have the same id');
    await expect(workflowSchema.validate({ ...ok, steps: [{ ...step, kind: 'say' }] })).rejects.toThrow('Write what the AI says, asks or checks');
    await expect(workflowSchema.validate({ ...ok, steps: [{ ...step, kind: 'data' }] })).rejects.toThrow('Pick the data to read');
    await expect(workflowSchema.validate({ ...ok, steps: [{ ...step, kind: 'action' }] })).rejects.toThrow('Pick the action');
    await expect(workflowSchema.validate({ ...ok, steps: [{ ...step, kind: 'action', action: 'set_lead_stage' }] })).rejects.toThrow('Pick the stage');
    await expect(workflowSchema.validate({ ...ok, steps: [{ ...step, kind: 'action', action: 'add_note' }] })).resolves.toBeTruthy();
  });
});

describe('call on my phone', () => {
  it('dials through the phone and logs the call once with the same id', async () => {
    const api = mockApi({ [`POST ${CRM}/calls/device`]: { id: 'k1', status: 'COMPLETED' } });
    const onLogged = vi.fn();
    renderPage(<PhoneCallDialog target={target} onClose={vi.fn()} onLogged={onLogged} />, { session: member, definition });
    expect(await screen.findByRole('link', { name: /Dial/ })).toHaveAttribute('href', 'tel:+919876543210');
    await userEvent.clear(screen.getByLabelText(/^Number/));
    await userEvent.click(screen.getByRole('button', { name: 'Log call' }));
    expect(await screen.findByText('Enter a valid number')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/^Number/), '+91 98765 43210');
    await userEvent.clear(screen.getByLabelText('Minutes talked'));
    await userEvent.type(screen.getByLabelText('Minutes talked'), '2.5');
    await userEvent.type(screen.getByLabelText('Note'), 'Wants a visit');
    await userEvent.click(screen.getByRole('button', { name: 'Log call' }));
    await waitFor(() => expect(onLogged).toHaveBeenCalled());
    const body = api.to(`POST ${CRM}/calls/device`)[0]!.body as Record<string, unknown>;
    expect(body).toMatchObject({ number: '+91 98765 43210', direction: 'OUTBOUND', outcome: 'COMPLETED', durationSeconds: 150, lead: 'l1', contactName: 'Asha', note: 'Wants a visit' });
    expect(String(body.clientCallId)).toMatch(/^web-/);
  });
});

describe('AI call', () => {
  const prompts = { rows: [{ id: 'p1', name: 'Venue pitch', active: true }, { id: 'p2', name: 'Old pitch', active: false }], total: 2 };
  const workflows = { workflows: [{ id: 'w1', name: 'Booking', active: true }, { id: 'w2', name: 'Paused', active: false }] };

  it('asks for a goal or a prompt, then starts the call with the picked prompt and workflow', async () => {
    const api = mockApi({
      [`POST ${CRM}/call-prompts/table`]: prompts,
      [`GET ${CRM}/call-workflows`]: workflows,
      ['POST /api/o/acme/m/call-scripts']: { id: 'p3' },
      [`POST ${CRM}/ai-calls`]: { id: 'k2', status: 'RINGING', errorMessage: '' },
    });
    const onStarted = vi.fn();
    renderPage(<AiCallDialog target={target} onClose={vi.fn()} onStarted={onStarted} />, { session: member, definition });
    await waitFor(() => expect(api.to(`POST ${CRM}/call-prompts/table`)[0]?.body).toEqual(page));
    await userEvent.click(screen.getByRole('button', { name: 'Start AI call' }));
    expect(await screen.findByText('Pick a call prompt or write the goal of the call')).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Call prompt'));
    expect(screen.queryByRole('option', { name: 'Old pitch' })).not.toBeInTheDocument();
    await userEvent.click(await screen.findByRole('option', { name: 'Venue pitch' }));
    await userEvent.click(screen.getByLabelText('Call workflow'));
    expect(screen.queryByRole('option', { name: 'Paused' })).not.toBeInTheDocument();
    await userEvent.click(await screen.findByRole('option', { name: 'Booking' }));
    await userEvent.type(screen.getByLabelText(/First sentence/), 'Hello from the team');
    await userEvent.type(screen.getByLabelText(/Voice id/), 'asha-hi');
    await userEvent.click(screen.getByRole('button', { name: 'New call prompt' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Add Static Content' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Add Static Content' })).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'New call prompt' }));
    const prompt = await screen.findByRole('dialog', { name: 'Add Static Content' });
    await userEvent.type(within(prompt).getByLabelText(/^Name/), 'Follow up');
    await userEvent.type(within(prompt).getByLabelText(/Static content/), 'Ask how it went');
    await userEvent.click(within(prompt).getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/call-prompts/table`)).toHaveLength(2));
    await userEvent.click(screen.getByRole('button', { name: 'Start AI call' }));
    await waitFor(() => expect(onStarted).toHaveBeenCalled());
    expect(api.to(`POST ${CRM}/ai-calls`)[0]!.body).toEqual({
      lead: 'l1', to: '+91 98765 43210', contactName: 'Asha', prompt: 'p1', workflow: 'w1', goal: '', firstMessage: 'Hello from the team', voice: 'asha-hi',
    });
  });

  it('says why a call could not start, and works without prompts', async () => {
    mockApi({
      [`POST ${CRM}/call-prompts/table`]: { status: 500, body: { error: 'down' } },
      [`GET ${CRM}/call-workflows`]: { status: 500, body: { error: 'down' } },
      [`POST ${CRM}/ai-calls`]: { id: 'k3', status: 'FAILED', errorMessage: 'No AI voice agent is connected.' },
    });
    const onStarted = vi.fn();
    renderPage(<AiCallDialog target={target} onClose={vi.fn()} onStarted={onStarted} />, { session: member, definition });
    await userEvent.type(await screen.findByLabelText(/Goal of the call/), 'Book a visit');
    await userEvent.click(screen.getByRole('button', { name: 'Start AI call' }));
    expect(await screen.findByText('No AI voice agent is connected.')).toBeInTheDocument();
    expect(onStarted).not.toHaveBeenCalled();
  });

  it('has a plain reason when the failed call says nothing', async () => {
    mockApi({
      [`POST ${CRM}/call-prompts/table`]: { rows: [], total: 0 },
      [`GET ${CRM}/call-workflows`]: { workflows: [] },
      [`POST ${CRM}/ai-calls`]: { id: 'k3', status: 'FAILED', errorMessage: '' },
    });
    renderPage(<AiCallDialog target={target} onClose={vi.fn()} onStarted={vi.fn()} />, { session: member, definition });
    await userEvent.type(await screen.findByLabelText(/Goal of the call/), 'Book a visit');
    await userEvent.click(screen.getByRole('button', { name: 'Start AI call' }));
    expect(await screen.findByText('The AI call could not start.')).toBeInTheDocument();
  });
});

describe('incoming calls', () => {
  beforeEach(() => { vi.stubGlobal('EventSource', FakeStream); FakeStream.all = []; });
  const stream = () => FakeStream.all.find((s) => s.url.endsWith('/live'))!;

  it('shows the caller and saves the call as answered', async () => {
    const api = mockApi({ [`POST ${CRM}/calls/k1/incoming`]: { id: 'k1' } });
    renderPage(<IncomingCalls />, { session: member, definition });
    await waitFor(() => expect(stream()).toBeTruthy());
    act(() => stream().send('crm.incoming-call', { from: '+91 98765 43210', to: '+91 80 4000 0000', name: 'Blue Cafe', lead: 'l1', log: 'k1' }));
    expect(await screen.findByText('Blue Cafe')).toBeInTheDocument();
    expect(screen.getByText('+91 98765 43210 is calling +91 80 4000 0000')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open lead' })).toHaveAttribute('href', '/o/acme/leads/l1');
    await userEvent.click(screen.getByRole('button', { name: 'Answered' }));
    await toasted('Call saved as answered');
    expect(api.to(`POST ${CRM}/calls/k1/incoming`)[0]!.body).toEqual({ outcome: 'ANSWERED' });
    await waitFor(() => expect(screen.queryByText('Incoming call')).not.toBeInTheDocument());
  });

  it('saves a missed call, says when saving fails, and shows a caller no lead has', async () => {
    const api = mockApi({ [`POST ${CRM}/calls/k1/incoming`]: { status: 409, body: { error: 'This call is no longer ringing.' } } });
    renderPage(<IncomingCalls />, { session: member, definition });
    await waitFor(() => expect(stream()).toBeTruthy());
    act(() => stream().send('crm.incoming-call', { from: '+91 98765 43210', to: '+91 80', name: 'Blue Cafe', lead: 'l1', log: 'k1' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Missed' }));
    await toasted('This call is no longer ringing.');
    api.set(`POST ${CRM}/calls/k1/incoming`, { id: 'k1' });
    await userEvent.click(screen.getByRole('button', { name: 'Missed' }));
    await toasted('Call saved as missed');

    act(() => stream().send('crm.incoming-call', { from: '+1 555', to: '+91 80', name: '', lead: null, log: null }));
    expect(await screen.findByText('Unknown caller')).toBeInTheDocument();
    expect(screen.getByText('No lead has this number yet.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Answered' })).not.toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Incoming call' })).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByText('Unknown caller')).not.toBeInTheDocument());
  });
});
