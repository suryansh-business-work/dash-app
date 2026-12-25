import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { Claim } from '../../shared/api.ts';
import { settingsOf, START } from '../../main/test/answers.ts';
import { momentOf, shortDay } from '../format.ts';
import { expectAccessible, failure, open } from '../test/app.tsx';

const claim = (change: Partial<Claim>): Claim => ({ id: 'c1', day: '2026-09-18', from: '14:30', minutes: 45, reason: 'meeting', project: null, projectName: null, task: null, taskTitle: null, note: 'Visit', status: 'pending', decidedBy: null, decisionNote: null, ...change });
const UUID = /^[0-9a-f-]{36}$/;

describe('off-computer time', () => {
  it('sends a checked claim and asks for the list again', async () => {
    const { go, user, press, sent } = await open();
    await go('Off-computer time');
    expect(await screen.findByText('You did not send anything yet.')).toBeInTheDocument();
    await press('Send for approval');
    expect(await screen.findByText('Choose a reason')).toHaveRole('alert');
    expect(screen.getByText('Use a whole number from 1 to 960')).toBeInTheDocument();
    expect(screen.getByText('Write at least 3 characters')).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: 'Minutes' })).toHaveFocus();
    await expectAccessible();
    await user.type(screen.getByRole('textbox', { name: 'From' }), '9 o clock');
    await user.tab();
    expect(await screen.findByText('Use hours and minutes, like 14:30')).toBeInTheDocument();
    await user.clear(screen.getByRole('textbox', { name: 'From' }));
    await user.type(screen.getByRole('textbox', { name: 'From' }), '09:15');
    await user.type(screen.getByRole('textbox', { name: 'Minutes' }), '90');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Reason' }), 'Meeting');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Project' }), 'Website · Acme');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Task' }), 'Prices');
    await user.type(screen.getByRole('textbox', { name: 'What did you do?' }), 'Visit at the client');
    await press('Send for approval');
    expect(await screen.findByText('Sent. It counts once it is approved.')).toBeInTheDocument();
    expect(sent('claims.add')).toEqual([{ id: expect.stringMatching(UUID), day: '2026-09-21', from: '09:15', minutes: 90, reason: 'meeting', project: 'p1', task: 't2', note: 'Visit at the client' }]);
    expect(sent('claims.list')).toHaveLength(2);
    expect(screen.getByRole('textbox', { name: 'Minutes' })).toHaveValue('');
  });

  it('uses the same id for a second try, so that it never counts twice', async () => {
    const { go, user, press, sent, reply, answer } = await open();
    const fill = async (minutes: string, note: string) => {
      await user.type(screen.getByRole('textbox', { name: 'Minutes' }), minutes);
      await user.selectOptions(screen.getByRole('combobox', { name: 'Reason' }), 'Meeting');
      await user.type(screen.getByRole('textbox', { name: 'What did you do?' }), note);
      await press('Send for approval');
    };
    await go('Off-computer time');
    reply('claims.add', failure('There is no connection.'));
    await fill('30', 'Call');
    expect(screen.getByText('There is no connection.')).toBeInTheDocument();
    answer('claims.add', undefined);
    await press('Send for approval');
    await fill('10', 'Other');
    const [first, second, third] = sent('claims.add') as Claim[];
    expect(first).toMatchObject({ id: second!.id, project: null, task: null });
    expect(third!.id).not.toBe(second!.id);
  });

  it('lists what was sent and takes a waiting one back', async () => {
    const { go, press, sent, reply, answer } = await open({}, (fake) => fake.answer('claims.list', [claim({}), claim({ id: 'c2', from: '', reason: 'old-reason', projectName: 'Website', taskTitle: 'Prices', status: 'rejected', decidedBy: 'Mia', decisionNote: 'Already counted' })]));
    await go('Off-computer time');
    const [waiting, refused] = within(await screen.findByRole('region', { name: 'What you sent' })).getAllByRole('listitem');
    expect(waiting).toHaveTextContent(`${shortDay('2026-09-18')} · 14:30 · 45 minutesMeeting · VisitWaiting for approval`);
    expect(refused).toHaveTextContent(`${shortDay('2026-09-18')} · 45 minutesold-reason · Website · Prices · VisitNot approvedMia: Already counted`);
    expect(within(refused!).queryByRole('button')).not.toBeInTheDocument();
    const name = `Withdraw 45 minutes on ${shortDay('2026-09-18')}`;
    await press(name);
    await press('Cancel');
    await press(name);
    reply('claims.withdraw', failure('It was decided already.'));
    await press('Withdraw');
    expect(screen.getByRole('alertdialog')).toHaveTextContent('It was decided already.');
    answer('claims.withdraw', undefined);
    await press('Withdraw');
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
    expect(sent('claims.withdraw')).toEqual([{ id: 'c1' }, { id: 'c1' }]);
    expect(sent('claims.list')).toHaveLength(2);
  });

  it('is only a list when the organization does not use it', async () => {
    const { go } = await open({ settings: settingsOf({ offComputer: { enabled: false } }) });
    await go('Off-computer time');
    expect(screen.getByText('Your organization does not use off-computer time.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Send for approval' })).not.toBeInTheDocument();
  });
});

describe('messages', () => {
  it('shows the conversation, oldest first, and marks it as read', async () => {
    const { go, sent, update, answer } = await open({ unread: 1 }, (fake) => {
      fake.answer('messages.list', { messages: [{ id: 'm2', at: START + 1, from: 'me', name: 'Ana', text: 'Thanks' }, { id: 'm1', at: START, from: 'manager', name: 'Mia', text: 'Well done' }], unread: 1 });
      fake.reply('messages.read', failure('no'));
    });
    await go('Messages');
    const list = within(await screen.findByRole('region', { name: 'Conversation' }));
    expect(list.getAllByRole('listitem').map((item) => item.textContent)).toEqual([`Mia · ${momentOf(START, 'UTC')}Well done`, `You · ${momentOf(START + 1, 'UTC')}Thanks`]);
    expect(sent('messages.read')).toEqual([{ upTo: START + 1 }]);
    await expectAccessible();
    answer('messages.list', { messages: [], unread: 0 });
    await update({ unread: 2 });
    expect(await screen.findByText('No messages yet. Write the first one.')).toBeInTheDocument();
    expect(sent('messages.read')).toHaveLength(1);
  });

  it('sends one, with the same id when it has to try again', async () => {
    const { go, user, press, sent, reply, answer } = await open();
    await go('Messages');
    await press('Send');
    expect(await screen.findByText('Write something first')).toBeInTheDocument();
    const field = screen.getByRole('textbox', { name: 'Your message' });
    await user.type(field, ' Hello ');
    reply('messages.send', failure('There is no connection.'));
    await press('Send');
    expect(screen.getByText('There is no connection.')).toBeInTheDocument();
    expect(field).toHaveValue(' Hello ');
    answer('messages.send', undefined);
    await press('Send');
    expect(field).toHaveValue('');
    const [first, second] = sent('messages.send') as { id: string; text: string }[];
    expect(first).toEqual({ id: expect.stringMatching(UUID), text: 'Hello' });
    expect(second).toEqual(first);
    expect(sent('messages.list')).toHaveLength(2);
  });
});

describe('announcements', () => {
  const notice = (n: number, change = {}) => ({ id: `n${n}`, title: `News ${n}`, text: 'Tonight at 20:00.', from: 'Lee', at: START - n, seen: true, ...change });

  it('lists all of them, and older ones when asked', async () => {
    const page = Array.from({ length: 50 }, (_, n) => notice(n, { seen: n > 0 }));
    const { go, press, sent, reply, answer } = await open({}, (fake) => fake.answer('notices.list', page));
    await go('Messages');
    const list = within(await screen.findByRole('region', { name: 'Announcements' }));
    expect((await list.findAllByRole('listitem'))[0]).toHaveTextContent(`News 0NewTonight at 20:00.From Lee · ${momentOf(START, 'UTC')}`);
    expect(list.getAllByText('New')).toHaveLength(1);
    await expectAccessible();
    reply('notices.list', failure('There is no connection.'));
    await press('Show older ones');
    expect(list.getByText('There is no connection.')).toBeInTheDocument();
    answer('notices.list', [notice(50)]);
    await press('Show older ones');
    expect(sent('notices.list')).toEqual([{ before: null }, { before: START - 49 }, { before: START - 49 }]);
    expect(list.getAllByRole('listitem')).toHaveLength(51);
    expect(screen.queryByRole('button', { name: 'Show older ones' })).not.toBeInTheDocument();
  });

  it('says when there are none', async () => {
    const { go } = await open();
    await go('Messages');
    expect(await screen.findByText('No announcements yet.')).toBeInTheDocument();
  });
});
