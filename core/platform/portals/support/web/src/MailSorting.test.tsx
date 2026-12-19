import { formatDateTime } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { agent, API, definition, owner, rows, T } from './fixtures.ts';
import { MailAutomation } from './MailAutomation.tsx';
import { rowsOf } from './MailSorting.tsx';

const RULES = [{ words: ['complaint', 'legal notice'], category: 'grievance', priority: 'high', assignee: '' }];
const mailbox = record({ mailbox: 'help@acme.com', active: true, ticketType: 'support', sortingRules: JSON.stringify(RULES) }, { id: 'mb1', version: 3 });
const problems = record({ mailbox: 'bugs@acme.com', active: true, ticketType: 'problem' }, { id: 'mb2' });
const WORDS = `PUT ${API}/mailboxes/mb1/words`;
const ADDRESS = `${API}/mailboxes/mb1/address`;
const ADDRESSES = `GET ${API}/mail/addresses`;
const base = { [T('mailboxes')]: rows([mailbox, problems]), [`GET ${API}/mail/threads`]: { items: [] } };
const show = (session = owner) => renderPage(<MailAutomation title="Mail automation" />, { session, definition });
const row = (name: string) => within(screen.getByRole('row', { name: new RegExp(name) }));

afterEach(() => vi.unstubAllGlobals());

describe('Word rules', () => {
  it('shows how many a mailbox has, and lets only managers change them', async () => {
    mockApi({ ...base, [ADDRESSES]: { items: [] } });
    show(agent);
    await screen.findByText('help@acme.com');
    expect(row('help@acme.com').getByText('1')).toBeInTheDocument();
    expect(row('bugs@acme.com').getAllByText('None')).toHaveLength(2);
    expect(screen.queryByRole('button', { name: 'Word rules' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Address' })).not.toBeInTheDocument();
  });

  it('takes a field written by something else for no rules', () => {
    expect(rowsOf(record({ sortingRules: 'answer refunds first' }))).toEqual([]);
  });

  it('adds a rule and saves them all, with what the server refuses', async () => {
    const api = mockApi({
      ...base,
      [ADDRESSES]: { items: [] },
      'GET /api/o/acme/staff': { items: [{ email: 'sam@acme.com', name: 'Sam Rao', role: 'member' }] },
      [WORDS]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { rules: 'Rule 2: write at least one word' } } },
    });
    show();
    await screen.findByText('help@acme.com');
    expect(row('bugs@acme.com').queryByRole('button', { name: 'Word rules' })).not.toBeInTheDocument();
    await userEvent.click(row('help@acme.com').getByRole('button', { name: 'Word rules' }));
    const dialog = within(screen.getByRole('dialog', { name: 'Word rules · help@acme.com' }));
    expect(dialog.getByLabelText('Words, with commas between them')).toHaveValue('complaint, legal notice');
    await userEvent.click(dialog.getByRole('button', { name: 'Add a rule' }));
    const second = within(dialog.getByRole('group', { name: 'Rule 2' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Save rules' }));
    expect(await second.findByText('Add a word to look for')).toBeInTheDocument();
    expect(second.getByText('Choose a category, a priority or a colleague')).toBeInTheDocument();
    fireEvent.change(second.getByLabelText('Words, with commas between them'), { target: { value: ' refund , , money back' } });
    await userEvent.click(second.getByLabelText('Category'));
    await userEvent.click(await screen.findByRole('option', { name: 'Billing' }));
    await userEvent.click(second.getByLabelText('Priority'));
    await userEvent.click(await screen.findByRole('option', { name: 'Urgent' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Save rules' }));
    expect(await dialog.findByText('Rule 2: write at least one word')).toBeInTheDocument();
    const colleague = second.getByRole('combobox', { name: 'Give it to' });
    await userEvent.click(colleague);
    await userEvent.click(await screen.findByRole('option', { name: /Sam Rao/ }));
    const made = { words: ['refund', 'money back'], category: 'billing', priority: 'urgent' };
    api.set(WORDS, { mailbox });
    await userEvent.click(dialog.getByRole('button', { name: 'Save rules' }));
    expect(await screen.findByText('Word rules saved.')).toBeInTheDocument();
    expect(api.to(WORDS).at(-1)?.body).toEqual({ rules: [RULES[0], { ...made, assignee: 'sam@acme.com' }] });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  }, 20000);

  it('takes the colleague off again, and closes on Cancel', async () => {
    const kept = record({ ...mailbox.values, sortingRules: JSON.stringify([{ ...RULES[0], assignee: 'sam@acme.com' }]) }, { id: 'mb1' });
    const api = mockApi({
      ...base,
      [T('mailboxes')]: rows([kept]),
      [ADDRESSES]: { items: [] },
      'GET /api/o/acme/staff': { items: [{ email: 'sam@acme.com', name: 'Sam Rao', role: 'member' }] },
      [WORDS]: { mailbox: kept },
    });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Word rules' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Word rules' }));
    const colleague = await screen.findByRole('combobox', { name: 'Give it to' });
    await waitFor(() => expect(colleague).toHaveValue('Sam Rao'));
    await userEvent.hover(colleague);
    await userEvent.click(screen.getByLabelText('Clear'));
    await userEvent.click(screen.getByRole('button', { name: 'Save rules' }));
    await waitFor(() => expect(api.to(WORDS)).toHaveLength(1));
    expect(api.to(WORDS)[0]?.body).toEqual({ rules: RULES });
  });
});

describe('The incoming address', () => {
  const URL_MADE = 'https://support.test/api/public/support/mail/key';
  const open = async () => {
    show();
    await screen.findByText('help@acme.com');
    await userEvent.click(row('help@acme.com').getByRole('button', { name: 'Address' }));
    return within(screen.getByRole('dialog', { name: 'Incoming address · help@acme.com' }));
  };

  it('is shown once, when it is made', async () => {
    const writeText = vi.fn(async () => undefined);
    const api = mockApi({ ...base, [ADDRESSES]: { items: [] }, [`POST ${ADDRESS}`]: { status: 503, body: { error: 'Try again in a minute' } } });
    const dialog = await open();
    expect(dialog.getByText('No address yet.')).toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Make an address' }));
    expect(await dialog.findByText('Try again in a minute')).toBeInTheDocument();
    api.set(`POST ${ADDRESS}`, { status: 201, body: { url: URL_MADE } });
    api.set(ADDRESSES, { items: [{ mailbox: 'mb1', since: '2026-12-10T10:00:00Z', lastUsedAt: null }] });
    await userEvent.click(dialog.getByRole('button', { name: 'Make an address' }));
    expect(await dialog.findByLabelText('Address')).toHaveValue(URL_MADE);
    expect(dialog.getByText(/it is shown once/)).toBeInTheDocument();
    vi.stubGlobal('navigator', Object.create(navigator, { clipboard: { value: { writeText } } }));
    fireEvent.click(dialog.getByRole('button', { name: 'Copy' }));
    expect(await screen.findByText('The address is copied.')).toBeInTheDocument();
    expect(writeText).toHaveBeenCalledWith(URL_MADE);
    fireEvent.click(dialog.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(row('help@acme.com').getByText('In use')).toBeInTheDocument();
    fireEvent.click(row('help@acme.com').getByRole('button', { name: 'Address' }));
    expect(await screen.findByText(/No email came through it yet\./)).toBeInTheDocument();
    expect(screen.queryByLabelText('Address')).not.toBeInTheDocument();
  });

  it('asks before it replaces or stops one in use', async () => {
    const used = { mailbox: 'mb1', since: '2026-12-10T10:00:00Z', lastUsedAt: '2026-12-11T10:00:00Z' };
    const api = mockApi({ ...base, [ADDRESSES]: { items: [used] }, [`POST ${ADDRESS}`]: { url: URL_MADE }, [`DELETE ${ADDRESS}`]: { status: 204 } });
    const dialog = await open();
    expect(dialog.getByText(new RegExp(`Last email: ${formatDateTime(used.lastUsedAt)}`.replace(/[.*+?^$()|[\]\\]/g, '\\$&')))).toBeInTheDocument();
    const answer = async (title: string, button: string) => {
      const ask = await screen.findByRole('dialog', { name: title });
      await userEvent.click(within(ask).getByRole('button', { name: button }));
      await screen.findByRole('dialog', { name: /^Incoming address/ });
    };
    await userEvent.click(dialog.getByRole('button', { name: 'Make a new one' }));
    await answer('Make a new address?', 'Cancel');
    await userEvent.click(dialog.getByRole('button', { name: 'Stop it' }));
    await answer('Stop this address?', 'Cancel');
    expect(api.to(`POST ${ADDRESS}`)).toHaveLength(0);
    expect(api.to(`DELETE ${ADDRESS}`)).toHaveLength(0);
    await userEvent.click(dialog.getByRole('button', { name: 'Make a new one' }));
    await answer('Make a new address?', 'Make a new one');
    expect(await dialog.findByLabelText('Address')).toHaveValue(URL_MADE);
    api.set(ADDRESSES, { items: [] });
    await userEvent.click(dialog.getByRole('button', { name: 'Stop it' }));
    await answer('Stop this address?', 'Stop it');
    expect(await dialog.findByText('No address yet.')).toBeInTheDocument();
    expect(api.to(`DELETE ${ADDRESS}`)).toHaveLength(1);
  });
});
