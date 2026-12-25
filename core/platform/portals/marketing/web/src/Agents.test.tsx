import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { Agent, AgentDraft } from './agentApi.ts';
import { Agents } from './Agents.tsx';
import { API, definition, member, owner } from './fixtures.ts';
import { choose } from './planner/fixtures.ts';

// Long dialog flows: room for a slow machine running every test file at once.
vi.setConfig({ testTimeout: 30_000 });

const working: Agent = {
  id: 'a1', rev: 4, name: 'Studio helper', goal: 'Fill the evening classes', can: ['ideas', 'posts'], networks: ['x'], audience: '', most: 3, days: [0, 2], hour: 9, on: true, reviewer: '',
  next: '2026-12-21T03:30:00Z', waiting: 2, lastRun: { id: 'r1', status: 'completed', startedAt: '2026-12-20T03:30:00Z' },
};
const idle: Agent = { ...working, id: 'a2', rev: 1, name: 'Weekly check', goal: 'Keep the accounts connected', can: ['accounts'], networks: [], days: [], on: false, reviewer: 'mia@acme.com', next: null, waiting: 1, lastRun: null };
const draft = (more: Partial<AgentDraft>): AgentDraft => ({
  id: 'd1', agent: 'a1', kind: 'post', title: 'Friday class', subject: '', text: 'Move with us.', network: 'x', mediaUrl: '', at: '2026-12-25T09:30:00Z', about: '', approval: 'p1', status: 'waiting', note: '', ...more,
});
const post = draft({});
const email = draft({ id: 'd2', kind: 'email', title: 'Evening classes', subject: 'Your Friday', text: 'Come and move.', network: '', at: '', approval: 'p2' });
const answer = draft({ id: 'd3', agent: 'gone', kind: 'reply', title: 'Answer to Mira', text: 'Yes, at 7 pm.', about: 'Is there a class on Friday?', approval: 'p3' });
const odd = draft({ id: 'd4', kind: 'poster', title: 'Odd one', text: 'Something else.', approval: 'p4' });
const left = draft({ id: 'd5', title: 'Not this', status: 'left', note: 'We have no Friday class' });
const BY_STATUS: Record<string, AgentDraft[]> = { waiting: [post, email, answer, odd], done: [], left: [left] };
const drafts = (c: { query: URLSearchParams }) => ({ items: BY_STATUS[c.query.get('status') ?? 'waiting'] });
const page = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 100 });

const open = (as = owner, routes: Record<string, unknown> = {}, items: Agent[] = [working, idle]) => {
  const api = mockApi({
    [`GET ${API}/agents`]: { items, manager: as === owner },
    [`GET ${API}/agent-drafts`]: drafts,
    [`GET ${API}/m/audiences`]: page([record({ name: 'Regulars' }, { id: 'l1' })]),
    ...routes,
  });
  renderPage(<Agents title="Agents" />, { definition, session: as });
  return api;
};

describe('Agents', () => {
  it('lists what each agent works for, when it works and what waits for a decision', async () => {
    open();
    expect((await screen.findAllByText('Studio helper')).length).toBeGreaterThan(0);
    expect(screen.getByText('Fill the evening classes')).toBeInTheDocument();
    expect(screen.getByText('Content ideas, Social posts')).toBeInTheDocument();
    expect(screen.getByText(/^Monday, Wednesday at 9:00$/)).toBeInTheDocument();
    expect(screen.getByText('Only when you run it')).toBeInTheDocument();
    expect(screen.getByText('Any owner or admin')).toBeInTheDocument();
    expect(screen.getByText('mia@acme.com')).toBeInTheDocument();
    expect(screen.getByText('2 drafts')).toBeInTheDocument();
    expect(screen.getByText('1 draft')).toBeInTheDocument();
    expect(screen.getByText('Completed')).toBeInTheDocument();
    expect(screen.getByText('Active')).toBeInTheDocument();
    expect(screen.getByText('Paused')).toBeInTheDocument();
    // The drafts: each kind, the one of an agent that is gone, the words, and where a person decides.
    expect(await screen.findByText('Friday class')).toBeInTheDocument();
    expect(screen.getByText('Move with us.')).toBeInTheDocument();
    expect(screen.getByText('Your Friday')).toBeInTheDocument();
    expect(screen.getByText('Is there a class on Friday?')).toBeInTheDocument();
    expect(screen.getByText('An agent that was removed')).toBeInTheDocument();
    expect(screen.getByText('poster')).toBeInTheDocument();
    for (const kind of ['Post', 'Email', 'Answer']) expect(screen.getAllByText(kind).length).toBeGreaterThan(0);
    expect(screen.getAllByRole('link', { name: 'Decide in Approvals' })[0]).toHaveAttribute('href', '/o/acme/approvals');
  });

  it('shows what changes were asked for, and opens the draft again for new words', async () => {
    const asked = draft({ id: 'd6', title: 'Too long', note: 'Shorter, please' });
    open(owner, { [`GET ${API}/agent-drafts`]: { items: [asked] } });
    expect(await screen.findByText('Changes asked for')).toBeInTheDocument();
    expect(screen.getByText('Shorter, please')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Decide in Approvals' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Change it and ask again' })).toBeInTheDocument();
  });

  it('is read-only for somebody who does not manage', async () => {
    open(member);
    expect(await screen.findByText('Friday class')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'New agent' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Run now' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Edit the words' })).toBeNull();
    expect(screen.getAllByRole('link', { name: 'Decide in Approvals' })).toHaveLength(4);
  });

  it('says when there are no agents and no drafts', async () => {
    open(owner, { [`GET ${API}/agent-drafts`]: { items: [] } }, []);
    expect(await screen.findByText('No agents yet. An agent looks at what you have and leaves drafts for you to approve.')).toBeInTheDocument();
    expect(await screen.findByText('Nothing here. When an agent works, what it drafts shows up for you to read and approve.')).toBeInTheDocument();
  });

  it('shows the drafts that were approved or left out, with why, and refreshes them', async () => {
    const api = open();
    await screen.findByText('Friday class');
    await choose('Drafts', 'Left out');
    expect(await screen.findByText('We have no Friday class')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Edit the words' })).toBeNull();
    expect(screen.queryByRole('link', { name: 'Decide in Approvals' })).toBeNull();
    expect(api.to(`GET ${API}/agent-drafts`).at(-1)?.query.get('status')).toBe('left');
    const before = api.to(`GET ${API}/agent-drafts`).length;
    await userEvent.click(screen.getByRole('button', { name: 'Refresh' }));
    await waitFor(() => expect(api.to(`GET ${API}/agent-drafts`).length).toBe(before + 1));
  });

  it('says when the agents or the drafts cannot load, and tries again', async () => {
    const api = open(owner, { [`GET ${API}/agents`]: { status: 500, body: { error: 'Agents are away' } }, [`GET ${API}/agent-drafts`]: { status: 500, body: { error: 'Drafts are away' } } });
    expect(await screen.findByText('Agents are away')).toBeInTheDocument();
    api.set(`GET ${API}/agents`, { items: [idle], manager: true });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Weekly check')).toBeInTheDocument();
    expect(await screen.findByText('Drafts are away')).toBeInTheDocument();
    api.set(`GET ${API}/agent-drafts`, drafts);
    await userEvent.click(screen.getAllByRole('button', { name: 'Try again' })[0]!);
    expect(await screen.findByText('Friday class')).toBeInTheDocument();
  });

  it('lets an agent work now, and says when it already does', async () => {
    const api = open(owner, { [`POST ${API}/agents/a1/run`]: { run: 'r2' } });
    await userEvent.click((await screen.findAllByRole('button', { name: 'Run now' }))[0]!);
    expect(await screen.findByText('Studio helper is at work. What it drafts shows below in a moment.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/agents/a1/run`)).toHaveLength(1);
    api.set(`POST ${API}/agents/a1/run`, { status: 409, body: { error: 'This agent is at work already.' } });
    await waitFor(() => expect(screen.getAllByRole('button', { name: 'Run now' })[0]).toBeEnabled());
    await userEvent.click(screen.getAllByRole('button', { name: 'Run now' })[0]!);
    expect(await screen.findByText('This agent is at work already.')).toBeInTheDocument();
  });

  it('deletes an agent after asking', async () => {
    const api = open(owner, { [`DELETE ${API}/agents/a1`]: { removed: 'a1' } });
    const ask = async (button: string) => {
      await userEvent.click((await screen.findAllByRole('button', { name: 'Delete' }))[0]!);
      await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete this agent?' })).getByRole('button', { name: button }));
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    };
    await ask('Cancel');
    expect(api.to(`DELETE ${API}/agents/a1`)).toHaveLength(0);
    await ask('Delete');
    expect(await screen.findByText('Deleted.')).toBeInTheDocument();
    expect(api.to(`DELETE ${API}/agents/a1`)).toHaveLength(1);
    api.set(`DELETE ${API}/agents/a1`, { status: 404, body: { error: 'This agent no longer exists.' } });
    await ask('Delete');
    expect(await screen.findByText('This agent no longer exists.')).toBeInTheDocument();
  });

  it('checks a new agent at every field and saves it', async () => {
    const api = open(owner, { [`POST ${API}/agents`]: { status: 422, body: { error: 'Check the form', fields: { goal: 'Say what it works for' } } } });
    await userEvent.click(await screen.findByRole('button', { name: 'New agent' }));
    const dialog = await screen.findByRole('dialog', { name: 'New agent' });
    const check = (name: string) => within(dialog).getByRole('checkbox', { name });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create agent' }));
    expect(await within(dialog).findByText('Give it a name')).toBeInTheDocument();
    expect(within(dialog).getByText('Say what it works for, in up to 1,500 characters')).toBeInTheDocument();
    expect(within(dialog).getByText('Pick what it may do')).toBeInTheDocument();
    expect(within(dialog).queryByLabelText('Who its emails are for')).toBeNull();

    await userEvent.type(within(dialog).getByLabelText('Name'), 'Evening helper');
    await userEvent.type(within(dialog).getByLabelText('What it works for'), 'More bookings for the evening classes');
    await userEvent.click(check('Social posts'));
    await userEvent.click(check('Email campaign'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create agent' }));
    expect(await within(dialog).findByText('Pick at least one network')).toBeInTheDocument();
    expect(within(dialog).getByText('Pick who its emails are for')).toBeInTheDocument();

    await userEvent.click(check('X'));
    await choose('Who its emails are for', 'Regulars', dialog);
    await userEvent.click(within(dialog).getByLabelText('Works by itself on those days'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create agent' }));
    expect(await within(dialog).findByText('Pick the days it works')).toBeInTheDocument();
    await userEvent.click(check('Monday'));
    await userEvent.click(check('Friday'));
    await userEvent.clear(within(dialog).getByLabelText('Most drafts of each kind in one run'));
    await userEvent.type(within(dialog).getByLabelText('Most drafts of each kind in one run'), '11');
    await userEvent.type(within(dialog).getByLabelText('Who decides its drafts'), 'mia');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create agent' }));
    expect(await within(dialog).findByText('Pick 1 to 10')).toBeInTheDocument();
    expect(within(dialog).getByText('Enter a valid email address')).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText('Most drafts of each kind in one run'));
    await userEvent.type(within(dialog).getByLabelText('Most drafts of each kind in one run'), '5');
    await userEvent.clear(within(dialog).getByLabelText('Who decides its drafts'));
    await userEvent.type(within(dialog).getByLabelText('Who decides its drafts'), 'Mia@acme.com');
    await choose('Starts at', '18:00', dialog);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create agent' }));
    // The server's own message of a field shows under it, and the dialog stays.
    expect(await within(dialog).findByText('Say what it works for')).toBeInTheDocument();
    api.set(`POST ${API}/agents`, working);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create agent' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.to(`POST ${API}/agents`).at(-1)?.body).toEqual({
      agent: { name: 'Evening helper', goal: 'More bookings for the evening classes', can: ['posts', 'email'], networks: ['x'], audience: 'l1', most: 5, days: [0, 4], hour: 18, on: true, reviewer: 'Mia@acme.com' },
    });
  });

  it('closes the dialogs of an agent and of a draft with Cancel', async () => {
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'New agent' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'New agent' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click((await screen.findAllByRole('button', { name: 'Edit the words' }))[0]!);
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Edit the words' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('changes an agent that is there, with the version it was read at', async () => {
    const api = open(owner, { [`POST ${API}/agents`]: working });
    await userEvent.click((await screen.findAllByRole('button', { name: 'Edit' }))[0]!);
    const dialog = await screen.findByRole('dialog', { name: 'Edit Studio helper' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Schedule' }));
    expect(within(dialog).getByRole('checkbox', { name: 'Monday' })).toBeChecked();
    expect(within(dialog).getByRole('checkbox', { name: 'Tuesday' })).not.toBeChecked();
    expect(within(dialog).getByLabelText('Name')).toHaveValue('Studio helper');
    await userEvent.clear(within(dialog).getByLabelText('Name'));
    await userEvent.type(within(dialog).getByLabelText('Name'), 'Studio friend');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.to(`POST ${API}/agents`)[0]?.body).toMatchObject({ id: 'a1', rev: 4, agent: { name: 'Studio friend', days: [0, 2], hour: 9, most: 3 } });
  });

  it('changes the words of a post before somebody decides', async () => {
    const api = open(owner, { [`PUT ${API}/agent-drafts/d1`]: { status: 422, body: { error: 'Check the form', fields: { at: 'Pick a day and a time' } } } });
    await userEvent.click((await screen.findAllByRole('button', { name: 'Edit the words' }))[0]!);
    const dialog = await screen.findByRole('dialog', { name: 'Edit the words' });
    expect(within(dialog).queryByLabelText('Subject')).toBeNull();
    await userEvent.clear(within(dialog).getByLabelText('Title'));
    await userEvent.clear(within(dialog).getByLabelText('Text'));
    await userEvent.type(within(dialog).getByLabelText('Picture or video address'), 'http://x.example/a.png');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Give it a title')).toBeInTheDocument();
    expect(within(dialog).getByText('Write the text')).toBeInTheDocument();
    expect(within(dialog).getByText('Use an address that starts with https://')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Title'), 'Friday, 7 pm');
    await userEvent.type(within(dialog).getByLabelText('Text'), 'Move with us.');
    await userEvent.clear(within(dialog).getByLabelText('Picture or video address'));
    await userEvent.type(within(dialog).getByLabelText('Picture or video address'), 'https://x.example/a.png');
    fireEvent.change(within(dialog).getByLabelText('Goes out at'), { target: { value: '2026-12-26T10:00' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Pick a day and a time')).toBeInTheDocument();
    api.set(`PUT ${API}/agent-drafts/d1`, post);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.to(`PUT ${API}/agent-drafts/d1`).at(-1)?.body).toEqual({
      title: 'Friday, 7 pm', subject: '', text: 'Move with us.', mediaUrl: 'https://x.example/a.png', at: new Date('2026-12-26T10:00').toISOString(),
    });
  });

  it('asks for the subject of an email and leaves its time alone', async () => {
    const api = open(owner, { [`PUT ${API}/agent-drafts/d2`]: email });
    await userEvent.click((await screen.findAllByRole('button', { name: 'Edit the words' }))[1]!);
    const dialog = await screen.findByRole('dialog', { name: 'Edit the words' });
    expect(within(dialog).queryByLabelText('Goes out at')).toBeNull();
    await userEvent.clear(within(dialog).getByLabelText('Subject'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Write the subject')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Subject'), 'Friday evening');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.to(`PUT ${API}/agent-drafts/d2`)[0]?.body).toEqual({ title: 'Evening classes', subject: 'Friday evening', text: 'Come and move.', mediaUrl: '', at: '' });
  });
});
