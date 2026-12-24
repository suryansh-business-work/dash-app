import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { BotDetail } from './api.ts';
import { BotBuilder } from './Builder.tsx';
import { API, botDetail, botRecord, graph, member, NUMBER, number, renderAt } from './fixtures.tsx';

const BOT = `${API}/bots/b1`;
const base = (values = {}, issues: unknown[] = []) => ({
  [`GET ${API}/numbers`]: { items: [number()] },
  [`GET ${BOT}`]: botDetail(values, { issues } as Partial<BotDetail>),
  [`POST ${API}/bots/check`]: { issues: [{ node: null, message: 'Choose at least one number it answers on' }] },
});
const open = (session?: Parameters<typeof renderAt>[2], path = '/o/acme/bots?bot=b1') => {
  const onBack = vi.fn();
  renderAt(<BotBuilder id="b1" onBack={onBack} />, path, session);
  return onBack;
};
const add = async (step: string) => userEvent.click(within(await screen.findByRole('toolbar', { name: 'Add a step' })).getByRole('button', { name: step }));

describe('the builder', () => {
  it('says why a bot cannot be read, with the way back', async () => {
    const api = mockApi({ [`GET ${BOT}`]: { status: 404, body: { error: 'No such bot.' } } });
    const onBack = open();
    expect(await screen.findByText('No such bot.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'All bots' }));
    expect(onBack).toHaveBeenCalled();
    api.set(`GET ${BOT}`, base()[`GET ${BOT}`]);
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Front desk')).toBeInTheDocument();
  });

  it('follows the problems while drawing, and saves', async () => {
    const api = mockApi({ ...base(), [`PUT ${BOT}`]: botDetail({}, { bot: { ...botRecord(), version: 2 }, issues: [{ node: 'message-3', message: 'Write the message' }] }) });
    const onBack = open();
    await add('Message');
    expect(await screen.findByText('Choose at least one number it answers on', {}, { timeout: 4000 })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'All bots' }));
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Leave without saving?' })).getByRole('button', { name: 'Cancel' }));
    expect(onBack).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(await screen.findByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Saved. Fix the problems before it goes live.')).toBeInTheDocument();
    const body = api.to(`PUT ${BOT}`)[0]!.body as { version: number; graph: { nodes: unknown[] }; values: unknown };
    expect(body.version).toBe(1);
    expect(body.graph.nodes).toHaveLength(3);
    expect(body.values).toMatchObject({ name: 'Front desk', numbers: [NUMBER], keywords: [], takeoverHours: null });
    expect(screen.getByRole('button', { name: 'Saved' })).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'All bots' }));
    expect(onBack).toHaveBeenCalled();
  });

  it('keeps the last known problems when they cannot be checked', async () => {
    const api = mockApi({ ...base({}, [{ node: null, message: 'An old problem' }]), [`POST ${API}/bots/check`]: { status: 500, body: {} } });
    open();
    await add('End');
    await waitFor(() => expect(api.to(`POST ${API}/bots/check`)).toHaveLength(1), { timeout: 4000 });
    expect(screen.getByText('An old problem')).toBeInTheDocument();
  });

  it('goes live after saving, and is paused again', async () => {
    const api = mockApi({ ...base(), [`PUT ${BOT}`]: botDetail(), [`POST ${BOT}/status`]: botRecord({ status: 'live' }) });
    open();
    await add('End');
    api.set(`GET ${BOT}`, botDetail({ status: 'live' }, { published: { version: 1, at: null } }));
    await userEvent.click(screen.getByRole('button', { name: 'Go live' }));
    expect(await screen.findByText('The bot is live.')).toBeInTheDocument();
    expect(screen.getByText('Version 1')).toBeInTheDocument();
    expect(api.to(`PUT ${BOT}`)).toHaveLength(1);
    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('The bot is live.')).toBeNull();
    api.set(`GET ${BOT}`, botDetail({ status: 'paused' }));
    await userEvent.click(screen.getByRole('button', { name: 'Pause' }));
    expect(await screen.findByText('The bot is paused and its runs have ended.')).toBeInTheDocument();
    expect(api.to(`POST ${BOT}/status`).map((c) => c.body)).toEqual([{ status: 'live' }, { status: 'paused' }]);
    expect(api.to(`PUT ${BOT}`)).toHaveLength(1);
  });

  it('says when all is well and when something fails', async () => {
    const api = mockApi({ ...base(), [`PUT ${BOT}`]: botDetail() });
    open();
    await add('End');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Saved.')).toBeInTheDocument();
    api.set(`POST ${BOT}/status`, { status: 422, body: { error: 'Fix the problems first.', issues: [{ node: null, message: 'A bot has exactly one start' }] } });
    await userEvent.click(screen.getByRole('button', { name: 'Go live' }));
    expect(await screen.findByText('Fix the problems first.')).toBeInTheDocument();
    expect(screen.getByText('A bot has exactly one start')).toBeInTheDocument();
    vi.stubGlobal('fetch', () => Promise.reject(new Error('No connection')));
    await userEvent.click(screen.getByRole('button', { name: 'Go live' }));
    expect(await screen.findByText('No connection')).toBeInTheDocument();
  });

  it('keeps the changes of a live bot until they are published', async () => {
    const published = { version: 3, at: '2026-12-01T10:00:00Z' };
    const draft = { at: '2026-12-10T10:00:00Z', by: 'asha@acme.com' };
    const waits = (version: number, over: Partial<BotDetail> = {}) => botDetail({}, { bot: { ...botRecord({ status: 'live' }), version }, published, draft, ...over });
    const api = mockApi({ ...base(), [`GET ${BOT}`]: botDetail({ status: 'live' }, { published }), [`PUT ${BOT}`]: waits(2, { issues: [{ node: null, message: 'Broken' }] }) });
    open();
    expect(await screen.findByText('Version 3')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Publish' })).toBeNull();
    await add('End');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Saved. Fix the problems before you publish it.')).toBeInTheDocument();
    expect(screen.getByText(/^These changes are not published yet \(asha@acme.com, .*2026.*\)\. Your customers still talk with version 3\.$/)).toBeInTheDocument();
    api.set(`PUT ${BOT}`, waits(3));
    await add('End');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Saved. Your customers see the changes when you publish them.')).toBeInTheDocument();

    // Publishing saves first what is not saved yet.
    api.set(`PUT ${BOT}`, waits(4));
    api.set(`POST ${BOT}/publish`, botDetail({ status: 'live' }, { published: { version: 4, at: null } }));
    await add('End');
    await userEvent.click(screen.getByRole('button', { name: 'Publish' }));
    expect(await screen.findByText('Version 4 is published.')).toBeInTheDocument();
    expect(api.to(`POST ${BOT}/publish`)[0]!.body).toEqual({ version: 4 });
    expect(screen.queryByRole('button', { name: 'Publish' })).toBeNull();
  });

  it('throws the changes away, and leaves them when the bot is switched on', async () => {
    const paused = botDetail({ status: 'paused' }, { published: { version: 3, at: null }, draft: { at: '2026-12-10T10:00:00Z', by: 'asha@acme.com' } });
    const api = mockApi({ ...base(), [`GET ${BOT}`]: paused, [`POST ${BOT}/status`]: botRecord(), [`POST ${BOT}/publish`]: botDetail({ status: 'paused' }, { ...paused, published: { version: 4, at: null } }) });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Publish' }));
    expect(await screen.findByText('Version 4 is published. Switch the bot on to use it.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Go live' }));
    expect(await screen.findByText('The bot is live as it was published last. Your changes still wait.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Throw away' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Throw the changes away?' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.to(`POST ${BOT}/discard`)).toHaveLength(0);
    api.set(`POST ${BOT}/discard`, botDetail({ status: 'paused' }));
    await userEvent.click(screen.getByRole('button', { name: 'Throw away' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Throw the changes away?' })).getByRole('button', { name: 'Throw away' }));
    expect(await screen.findByText('The changes are gone.')).toBeInTheDocument();
    expect(api.to(`POST ${BOT}/discard`)[0]!.body).toEqual({ version: 1 });
  });

  it('sets when the bot answers', async () => {
    const api = mockApi({ ...base({}, [{ node: null, message: 'Choose at least one number it answers on' }, { node: 'menu', message: 'Other' }]), [`PUT ${BOT}`]: { status: 422, body: { error: 'Some fields are not right.', fields: { testContacts: 'Write 98 with its country code.' } } } });
    open();
    await userEvent.click(await screen.findByRole('tab', { name: 'When it answers' }));
    expect(screen.getByText('Choose at least one number it answers on')).toBeInTheDocument();
    expect(screen.queryByText('Other')).toBeNull();
    await userEvent.type(screen.getByLabelText(/^Name/), ' two');
    await userEvent.type(screen.getByLabelText('What it is for'), 'First');
    await userEvent.type(screen.getByLabelText('Trigger words'), 'hi{Enter}');
    await userEvent.click(screen.getByLabelText('Answers on'));
    await userEvent.click(screen.getByRole('option', { name: 'Shop · +919800000000' }));
    await userEvent.keyboard('{Escape}');
    await userEvent.click(screen.getByRole('combobox', { name: 'A word fits when' }));
    await userEvent.click(screen.getByRole('option', { name: 'it is the whole message' }));
    await userEvent.click(screen.getByRole('switch', { name: /start it even while/ }));
    await userEvent.click(screen.getByRole('switch', { name: /^Test mode/ }));
    await userEvent.type(screen.getByLabelText('Test contacts'), '98{Enter}');
    const hours = screen.getByLabelText('Quiet after a person answers (hours)');
    fireEvent.change(hours, { target: { value: '500' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Use 0 to 168 hours.')).toBeInTheDocument();
    expect(screen.getByText('Check the marked fields under “When it answers”.')).toBeInTheDocument();
    expect(api.to(`PUT ${BOT}`)).toHaveLength(0);
    fireEvent.change(hours, { target: { value: '50' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Write 98 with its country code.')).toBeInTheDocument();
    expect(api.to(`PUT ${BOT}`)[0]!.body).toMatchObject({ values: {
      name: 'Front desk two', description: 'First', keywords: ['hi'], numbers: [], match: 'exact', interrupts: true, testMode: true, testContacts: ['98'], takeoverHours: 50,
    } });
    fireEvent.change(hours, { target: { value: '' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${BOT}`)[1]!.body).toMatchObject({ values: { takeoverHours: null } }));
  });

  it('tries the drawn steps on a sample message', async () => {
    const api = mockApi({ ...base(), [`POST ${BOT}/test`]: {
      status: 'waiting', vars: {}, error: 'Stopped', steps: [
        { node: 'start', kind: 'trigger', exit: 'next', notes: [] }, { node: 'menu', kind: 'buttons', exit: 'option:0', notes: ['Sends: How can we help?', 'They answer: 1'] },
        { node: 'gone', kind: 'condition', exit: 'yes', notes: [] }, { node: 'menu', kind: 'buttons', exit: null, notes: ['Waits for an answer'] },
      ],
    } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Test' }));
    const dialog = within(screen.getByRole('dialog', { name: 'Test the bot' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Run' }));
    expect(dialog.getByText('Write the first message.')).toBeInTheDocument();
    await userEvent.type(dialog.getByLabelText(/^First message/), 'hi');
    await userEvent.type(dialog.getByLabelText('Answers'), '1{Enter}{Enter}2');
    await userEvent.type(dialog.getByLabelText('Name of the contact'), 'Ravi');
    await userEvent.type(dialog.getByLabelText('Phone of the contact'), '+91');
    await userEvent.click(dialog.getByRole('button', { name: 'Run' }));
    const steps = within(await screen.findByRole('list', { name: 'Steps of the test run' }));
    expect(steps.getByText('2. Buttons → Prices')).toBeInTheDocument();
    expect(steps.getByText('3. Condition → yes')).toBeInTheDocument();
    expect(steps.getByText('They answer: 1')).toBeInTheDocument();
    expect(screen.getByText('Waits for an answer', { selector: '.MuiChip-label' })).toBeInTheDocument();
    expect(screen.getByText('Stopped')).toBeInTheDocument();
    expect(api.to(`POST ${BOT}/test`)[0]!.body).toEqual({ graph, input: { text: 'hi', name: 'Ravi', phone: '+91', replies: ['1', '2'] } });
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('Test run')).toBeNull();
  });

  it('lets members read, test and start a live bot only', async () => {
    mockApi(base({ status: 'live' }));
    open(member);
    expect(await screen.findByText('Only owners and admins can change bots.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Pause' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Saved' })).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Test' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(await screen.findByRole('button', { name: 'Start for a contact' }));
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Start Front desk for a contact' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });
});
