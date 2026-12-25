import { mockApi, record } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { exitsOf, kindsFor, lines, parseGraph, starter, summaryOf } from './flowKinds.tsx';
import { API, FAILED, member, pageOf, show } from './fixtures.ts';
import { Flows } from './Flows.tsx';

const LIST = `${API}/m/flows`;
const graph = {
  nodes: [
    { id: 'start', kind: 'trigger', x: 20, y: 20, config: {} },
    { id: 'reply', kind: 'send_text', x: 20, y: 140, config: { text: 'Hi {{ contact.name }}' } },
  ],
  edges: [{ from: 'start', exit: 'next', to: 'reply' }],
};
const flow = record({ name: 'Price questions', channel: 'whatsapp', status: 'draft', trigger: 'inbound-message', graph: JSON.stringify(graph), issues: 0, runCount: 2 }, { id: 'w1' });
const list = (items = [flow]) => pageOf(items);
const RUNS = `${API}/m/flow-runs`;

describe('flow steps', () => {
  it('offers each channel its own steps and names exits like the server', () => {
    expect(kindsFor('email').map((k) => k.kind)).toContain('send_email');
    expect(kindsFor('email').map((k) => k.kind)).not.toContain('wait_for_reply');
    expect(kindsFor('whatsapp').map((k) => k.kind)).toContain('handover');
    expect(exitsOf({ id: 'a', kind: 'ai_classify', x: 0, y: 0, config: { labels: 'refund\nquestion' } }).map((e) => e.id)).toEqual(['label:0', 'label:1', 'other']);
    expect(exitsOf({ id: 'a', kind: 'condition', x: 0, y: 0 }).map((e) => e.id)).toEqual(['yes', 'no']);
    expect(exitsOf({ id: 'a', kind: 'handover', x: 0, y: 0 })).toEqual([]);
    expect(summaryOf({ id: 'a', kind: 'delay', x: 0, y: 0, config: { amount: '2', unit: 'hours' } })).toBe('2 hours');
    expect(lines(['a', 'b'])).toEqual(['a', 'b']);
    expect(parseGraph('not json')).toEqual(starter());
  });
});

describe('Automation flows', () => {
  it('is for owners and admins', () => {
    mockApi({});
    show(<Flows title="Flows" />, { session: member });
    expect(screen.getByText('Only owners and admins see automation flows')).toBeInTheDocument();
  });

  it('says when there are no flows yet', async () => {
    mockApi({ [`GET ${LIST}`]: list([]) });
    show(<Flows title="Flows" />);
    expect(await screen.findByText('No flows yet. Create one to have emails and WhatsApp messages written and sent step by step.')).toBeInTheDocument();
  });

  it('creates a flow with its start step and opens the builder', async () => {
    const created = record({ ...flow.values, name: 'Refunds', channel: 'email', trigger: 'inbound-email', graph: JSON.stringify(starter()) }, { id: 'w2' });
    const api = mockApi({ [`GET ${LIST}`]: list([]), [`POST ${LIST}`]: created });
    show(<Flows title="Flows" />);
    await userEvent.click(await screen.findByRole('button', { name: 'New flow' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create' }));
    expect(await within(dialog).findByText('Name the flow')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/Name/), 'Refunds');
    await userEvent.click(within(dialog).getByRole('combobox', { name: /Channel/ }));
    await userEvent.click(screen.getByRole('option', { name: 'Email' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create' }));
    expect(api.to(`POST ${LIST}`)[0]?.body).toEqual({ values: {
      name: 'Refunds', channel: 'email', description: null, status: 'draft', trigger: 'inbound-email', graph: JSON.stringify(starter()), testMode: true,
    } });
    expect(await screen.findByText('Refunds · Email')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Send an email' })).toBeInTheDocument();
  });

  it('saves the drawn flow and shows the problems the server finds', async () => {
    const api = mockApi({
      [`GET ${LIST}`]: list(),
      [`POST ${API}/flows/w1/graph`]: { flow, issues: [{ node: 'send_text-3', message: 'Write the message' }] },
    });
    show(<Flows title="Flows" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Price questions' }));
    expect(screen.getByRole('button', { name: 'Saved' })).toBeDisabled();
    await userEvent.click(within(screen.getByRole('toolbar', { name: 'Add a step' })).getByRole('button', { name: 'Send a message' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Saved. Fix 1 problem before it can go on.')).toBeInTheDocument();
    const body = api.to(`POST ${API}/flows/w1/graph`)[0]?.body as { graph: { nodes: unknown[] }; trigger: string };
    expect(body.graph.nodes).toHaveLength(3);
    expect(body.trigger).toBe('inbound-message');
    expect(screen.getByRole('button', { name: /Send a message send_text-3 1 problem/ })).toBeInTheDocument();
  });

  it('refuses to switch on a flow with problems, listing them', async () => {
    mockApi({
      [`GET ${LIST}`]: list(),
      [`POST ${API}/flows/w1/status`]: { status: 422, body: { error: "Fix the flow's problems before you switch it on.", issues: [{ node: null, message: 'A flow has exactly one trigger' }] } },
    });
    show(<Flows title="Flows" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Price questions' }));
    await userEvent.click(screen.getByRole('button', { name: 'Switch on' }));
    expect(await screen.findByText("Fix the flow's problems before you switch it on.")).toBeInTheDocument();
    expect(screen.getByText('A flow has exactly one trigger')).toBeInTheDocument();
  });

  it('switches a flow on and edits a step', async () => {
    const api = mockApi({ [`GET ${LIST}`]: list(), [`POST ${API}/flows/w1/status`]: record({ ...flow.values, status: 'active' }, { id: 'w1' }) });
    show(<Flows title="Flows" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Price questions' }));
    fireEvent.pointerDown(screen.getByRole('button', { name: /^Send a message Hi/ }));
    const message = within(screen.getByRole('region', { name: 'Step settings' })).getByLabelText('Message');
    expect(message).toHaveValue('Hi {{ contact.name }}');
    await userEvent.click(screen.getByRole('button', { name: 'Switch on' }));
    expect(await screen.findByText('The flow is on.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/flows/w1/status`)[0]?.body).toEqual({ status: 'active' });
    expect(screen.getByRole('button', { name: 'Pause' })).toBeInTheDocument();
  });

  it('test runs a flow on a sample message and shows each step', async () => {
    const api = mockApi({
      [`GET ${LIST}`]: list(),
      [`POST ${API}/flows/w1/test`]: { record: record({ mode: 'test' }), run: { status: 'completed', error: null, vars: {}, steps: [
        { node: 'start', kind: 'trigger', exit: 'next', note: 'Started by a test message' },
        { node: 'reply', kind: 'send_text', exit: 'next', note: 'Would send: Hi Ravi' },
      ] } },
    });
    show(<Flows title="Flows" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Price questions' }));
    await userEvent.click(screen.getByRole('button', { name: 'Test' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Run test' }));
    expect(await within(dialog).findByText('Write the test message.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Contact name'), 'Ravi');
    await userEvent.type(within(dialog).getByLabelText(/^Message/), 'price please');
    await userEvent.type(within(dialog).getByLabelText('Replies'), 'thanks');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Run test' }));
    expect(api.to(`POST ${API}/flows/w1/test`)[0]?.body).toEqual({ contactName: 'Ravi', contactEmail: '', contactPhone: '', subject: '', text: 'price please', replies: ['thanks'] });
    expect(await screen.findByText('Would send: Hi Ravi')).toBeInTheDocument();
    expect(screen.getByText('Completed')).toBeInTheDocument();
  });

  it('shows the test as a chat and goes on when the contact answers', async () => {
    const hello = { node: 'reply', kind: 'send_text', exit: 'next', note: 'Would send', said: { contact: false, subject: '', text: 'Which day?' } };
    const api = mockApi({
      [`GET ${LIST}`]: list(),
      [`POST ${API}/flows/w1/test`]: (call: { body: unknown }) => {
        const answers = (call.body as { replies: string[] }).replies;
        const steps = answers.length ? [hello, { node: 'wait', kind: 'wait_for_reply', exit: 'reply', note: 'Reply', said: { contact: true, subject: '', text: answers[0] } }] : [hello];
        return { record: record({ mode: 'test' }), run: { status: answers.length ? 'completed' : 'waiting-reply', error: null, vars: {}, steps } };
      },
    });
    show(<Flows title="Flows" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Price questions' }));
    await userEvent.click(screen.getByRole('button', { name: 'Test' }));
    await userEvent.type(within(screen.getByRole('dialog')).getByLabelText(/^Message/), 'book me');
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Run test' }));
    const talk = await screen.findByRole('list', { name: 'What the contact sees' });
    expect(within(talk).getAllByRole('listitem').map((i) => i.textContent)).toEqual(['Contactbook me', 'FlowWhich day?']);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(screen.getByRole('button', { name: 'Reply' })).toBeDisabled();
    await userEvent.type(screen.getByLabelText('Answer as the contact'), ' Friday ');
    await userEvent.click(screen.getByRole('button', { name: 'Reply' }));
    expect(await within(talk).findByText('Friday')).toBeInTheDocument();
    expect(api.to(`POST ${API}/flows/w1/test`)[1]?.body).toMatchObject({ text: 'book me', replies: ['Friday'] });
    expect(screen.queryByLabelText('Answer as the contact')).not.toBeInTheDocument();
  });

  it('lists flows with their channel, description, defaults and last run', async () => {
    const mail = record({ name: 'Refunds', channel: 'email', status: 'archived', description: 'Answers refund emails', lastRunAt: '2026-12-02T10:00:00Z' }, { id: 'w3' });
    mockApi({ [`GET ${LIST}`]: list([mail]) });
    show(<Flows title="Flows" />);
    const row = within(await screen.findByRole('table', { name: 'Flows' })).getAllByRole('row')[1]!;
    const cells = within(row).getAllByRole('cell');
    expect(cells[0]).toHaveTextContent('Answers refund emails');
    expect(cells[1]).toHaveTextContent('Email');
    expect(cells[2]).toHaveTextContent('Draft');
    expect(cells[3]).toHaveTextContent('0');
    expect(cells[4]).toHaveTextContent('0');
    expect(cells[5]).not.toHaveTextContent('—');
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${LIST}`]: FAILED });
    show(<Flows title="Flows" />);
    expect(await screen.findByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });

  it('creates a WhatsApp flow with what it is for', async () => {
    const api = mockApi({ [`GET ${LIST}`]: list([]), [`POST ${LIST}`]: flow });
    show(<Flows title="Flows" />);
    await userEvent.click(await screen.findByRole('button', { name: 'New flow' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'New flow' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/Name/), 'Price questions');
    await userEvent.type(within(dialog).getByLabelText('What it is for'), 'Answers price questions');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create' }));
    expect(api.to(`POST ${LIST}`)[0]?.body).toMatchObject({ values: { channel: 'whatsapp', trigger: 'inbound-message', description: 'Answers price questions' } });
    expect(await screen.findByText('Price questions · WhatsApp')).toBeInTheDocument();
  });

  it('saves a changed start before switching on, then pauses, and goes back to the list', async () => {
    const plain = record({ ...flow.values, trigger: '' }, { id: 'w1' });
    const active = record({ ...flow.values, status: 'active', trigger: 'manual' }, { id: 'w1' });
    const api = mockApi({
      [`GET ${LIST}`]: list([plain]),
      [`POST ${API}/flows/w1/graph`]: { flow: plain, issues: [] },
      [`POST ${API}/flows/w1/status`]: (call: { body: unknown }) => ((call.body as { status: string }).status === 'active' ? active : plain),
    });
    show(<Flows title="Flows" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Price questions' }));
    const starts = screen.getByRole('combobox', { name: 'Starts when' });
    expect(starts).toHaveTextContent('A message comes in');
    await userEvent.click(starts);
    await userEvent.click(screen.getByRole('option', { name: 'Started by hand' }));
    expect(screen.getByRole('button', { name: 'Save' })).toBeEnabled();
    await userEvent.click(screen.getByRole('button', { name: 'Switch on' }));
    expect(await screen.findByText('The flow is on.')).toBeInTheDocument();
    expect((api.to(`POST ${API}/flows/w1/graph`)[0]?.body as { trigger: string }).trigger).toBe('manual');
    await userEvent.click(screen.getByRole('button', { name: 'Pause' }));
    expect(await screen.findByText('The flow is paused.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/flows/w1/graph`)).toHaveLength(1);
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('The flow is paused.')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'All flows' }));
    expect(await screen.findByRole('table', { name: 'Flows' })).toBeInTheDocument();
    expect(api.to(`GET ${LIST}`).length).toBeGreaterThan(1);
  });

  it('says when a saved flow is ready, or counts its problems', async () => {
    const api = mockApi({ [`GET ${LIST}`]: list(), [`POST ${API}/flows/w1/graph`]: { flow, issues: [] } });
    show(<Flows title="Flows" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Price questions' }));
    const pickTrigger = async (name: string) => {
      await userEvent.click(screen.getByRole('combobox', { name: 'Starts when' }));
      await userEvent.click(screen.getByRole('option', { name }));
    };
    await pickTrigger('Started by hand');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Saved. The flow is ready to switch on.')).toBeInTheDocument();
    api.set(`POST ${API}/flows/w1/graph`, { flow, issues: [{ node: 'reply', message: 'Write the message' }, { node: null, message: 'Add a step' }] });
    await pickTrigger('A message comes in');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Saved. Fix 2 problems before it can go on.')).toBeInTheDocument();
  });

  it('shows a failure that lists no problems', async () => {
    mockApi({ [`GET ${LIST}`]: list(), [`POST ${API}/flows/w1/status`]: FAILED });
    show(<Flows title="Flows" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Price questions' }));
    await userEvent.click(screen.getByRole('button', { name: 'Switch on' }));
    expect(await screen.findByText('Something went wrong on our side. Try again.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Switch on' })).toBeEnabled();
  });

  it('tests an email flow with its sender and subject, and shows where a run went wrong', async () => {
    const mail = record({ ...flow.values, name: 'Refunds', channel: 'email', trigger: 'inbound-email' }, { id: 'w1' });
    const api = mockApi({
      [`GET ${LIST}`]: list([mail]),
      [`POST ${API}/flows/w1/test`]: { record: record({ mode: 'test' }), run: { status: 'failed', error: 'The web address did not answer', vars: {}, steps: [
        { node: 'check', kind: 'condition', exit: 'yes', note: '' },
        { node: 'mail', kind: 'send_email', exit: 'next', note: 'Would send', said: { contact: false, subject: 'Your refund', text: 'It is on its way.' } },
      ] } },
    });
    show(<Flows title="Flows" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Refunds' }));
    await userEvent.click(screen.getByRole('button', { name: 'Test' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Test' }));
    const dialog = screen.getByRole('dialog', { name: 'Test Refunds' });
    expect(within(dialog).queryByLabelText('Replies')).not.toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Contact email'), 'ravi@acme.com');
    await userEvent.type(within(dialog).getByLabelText('Subject'), 'Refund');
    await userEvent.type(within(dialog).getByLabelText(/^Message/), 'I want my money back');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Run test' }));
    expect(api.to(`POST ${API}/flows/w1/test`)[0]?.body).toEqual({ contactName: '', contactEmail: 'ravi@acme.com', contactPhone: '', subject: 'Refund', text: 'I want my money back', replies: [] });
    expect(await screen.findByText('The web address did not answer')).toBeInTheDocument();
    expect(screen.getByRole('list', { name: 'What the contact sees' })).toHaveTextContent('Your refundIt is on its way.');
    const steps = screen.getByRole('list', { name: 'Test run steps' });
    expect(steps).toHaveTextContent('condition');
    expect(steps).toHaveTextContent('1. check → yes');
  });

  it('shows the latest runs of the open flow, and one run step by step', async () => {
    const live = record({ title: 'Price questions, Ravi', flow: 'w1', status: 'completed', mode: 'live', contactName: 'Ravi', steps: 2, message: 'price please', transcript: '1. Sent: Hi Ravi', finishedAt: '2026-12-02T10:00:00Z' }, { id: 'r1' });
    const tried = record({ title: 'Price questions, test', flow: 'w1', status: 'failed', mode: 'test', contactEmail: 'ravi@acme.com', error: 'The web address did not answer' }, { id: 'r2' });
    const api = mockApi({ [`GET ${LIST}`]: list(), [`GET ${RUNS}`]: list([live, tried, record({ status: 'running', contactPhone: '+44 20 7946 0000' }, { id: 'r3' }), record({ status: 'running' }, { id: 'r4' })]) });
    show(<Flows title="Flows" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Price questions' }));
    const runs = within(await screen.findByRole('table', { name: 'Latest runs' })).getAllByRole('row');
    expect(api.to(`GET ${RUNS}`)[0]?.query.get('f.flow')).toBe('w1');
    expect(runs[1]).toHaveTextContent('Live');
    expect(runs[3]).toHaveTextContent('+44 20 7946 0000');
    expect(runs[4]).toHaveTextContent('—');
    await userEvent.click(within(runs[1]!).getByText('Ravi'));
    expect(within(screen.getByRole('dialog')).getByText('1. Sent: Hi Ravi')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(within(runs[2]!).getByText('ravi@acme.com'));
    const drawer = within(screen.getByRole('dialog'));
    expect(drawer.getByText('The web address did not answer')).toBeInTheDocument();
    expect(drawer.getByText('Test')).toBeInTheDocument();
  });

  it('asks before unsaved changes are lost', async () => {
    mockApi({ [`GET ${LIST}`]: list(), [`GET ${RUNS}`]: list([]) });
    show(<Flows title="Flows" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Price questions' }));
    const closing = () => {
      const event = new Event('beforeunload', { cancelable: true });
      window.dispatchEvent(event);
      return event.defaultPrevented;
    };
    expect(closing()).toBe(false);
    await userEvent.click(within(screen.getByRole('toolbar', { name: 'Add a step' })).getByRole('button', { name: 'Send a message' }));
    expect(closing()).toBe(true);
    await userEvent.click(screen.getByRole('button', { name: 'All flows' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Leave without saving?' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(screen.getByText('Price questions · WhatsApp')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'All flows' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Leave' }));
    expect(await screen.findByRole('table', { name: 'Flows' })).toBeInTheDocument();
  });

  /** Picks something from the menu of the flow in the list. */
  const pick = async (what: string) => {
    await userEvent.click(await screen.findByRole('button', { name: 'Change Price questions' }));
    await userEvent.click(screen.getByRole('menuitem', { name: what }));
  };

  it('renames a flow', async () => {
    const api = mockApi({ [`GET ${LIST}`]: list(), [`PUT ${LIST}/w1`]: flow });
    show(<Flows title="Flows" />);
    await pick('Rename');
    const dialog = screen.getByRole('dialog', { name: 'Rename Price questions' });
    expect(within(dialog).queryByRole('combobox', { name: /Channel/ })).not.toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/Name/), ' 2');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`GET ${LIST}`)).toHaveLength(2));
    expect(api.to(`PUT ${LIST}/w1`)[0]?.body).toEqual({ version: 1, values: { ...flow.values, name: 'Price questions 2', description: null } });
  });

  it('copies and deletes a flow', async () => {
    const api = mockApi({ [`GET ${LIST}`]: list(), [`POST ${LIST}`]: flow, [`DELETE ${LIST}/w1`]: {} });
    show(<Flows title="Flows" />);
    await pick('Duplicate');
    expect(await screen.findByText('The flow is copied as a draft.')).toBeInTheDocument();
    expect(api.to(`POST ${LIST}`)[0]?.body).toMatchObject({ values: { name: 'Price questions (copy)', channel: 'whatsapp', graph: flow.values.graph, status: 'draft', testMode: true } });

    await pick('Delete');
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete Price questions?' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`DELETE ${LIST}/w1`)).toHaveLength(0);
    await pick('Delete');
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`GET ${LIST}`)).toHaveLength(3));
    expect(api.to(`DELETE ${LIST}/w1`)).toHaveLength(1);
  });

  it('closes the menu of a flow without picking, and says when a copy fails', async () => {
    mockApi({ [`GET ${LIST}`]: list(), [`POST ${LIST}`]: FAILED });
    show(<Flows title="Flows" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Change Price questions' }));
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
    await pick('Duplicate');
    expect(await screen.findByText('Something went wrong on our side. Try again.')).toBeInTheDocument();
  });
});
