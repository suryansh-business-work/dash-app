import { formatDateTime } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { agent, API, definition, M, owner, rows, T } from './fixtures.ts';
import { MailAutomation } from './MailAutomation.tsx';

const mailbox = record(
  { mailbox: 'help@acme.com', active: true, ticketType: 'support', slaMinHours: 24, slaMaxHours: 48, replyTemplate: 'Hi {{sender_name}}, we logged {{ticket_no}}.' },
  { id: 'mb1', version: 3 },
);

describe('Mail automation', () => {
  it('shows members the mailboxes without changing them', async () => {
    mockApi({ [T('mailboxes')]: rows([mailbox]) });
    renderPage(<MailAutomation title="Mail automation" />, { session: agent, definition });
    expect(await screen.findByText('help@acme.com')).toBeInTheDocument();
    expect(screen.getByText('24–48 hours')).toBeInTheDocument();
    expect(screen.getByText('Only owners and admins change mail automation.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Change rule' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add mailbox' })).not.toBeInTheDocument();
  });

  it('adds a mailbox', async () => {
    const api = mockApi({ [T('mailboxes')]: rows([]), [`POST ${M('mailboxes')}`]: mailbox });
    renderPage(<MailAutomation title="Mail automation" />, { session: owner, definition });
    expect(await screen.findByText('No support mailboxes match.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Add mailbox' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Mailbox address'), 'help');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    expect(await within(dialog).findByText('Enter a valid email address')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Mailbox address'), '@acme.com');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    await screen.findByRole('button', { name: 'Add mailbox' });
    expect(api.to(`POST ${M('mailboxes')}`)[0]?.body).toEqual({ values: { mailbox: 'help@acme.com', displayName: null } });
  });

  it('walks the rule: the reference is required, the preview renders, the times are checked', async () => {
    const api = mockApi({
      [T('mailboxes')]: rows([mailbox]),
      [`POST ${API}/mail/preview`]: { text: 'Hi Asha, we logged ST-PREVIEW.', byAi: false, note: 'AI is not connected, so this is your own message.' },
      [`PUT ${API}/mailboxes/mb1/rule`]: { mailbox },
    });
    renderPage(<MailAutomation title="Mail automation" />, { session: owner, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Change rule' }));
    await userEvent.click(screen.getByLabelText('Answer new emails automatically'));
    await userEvent.click(screen.getByLabelText('Take the emails of the connected inbox'));
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    const reply = screen.getByLabelText('Reply message');
    await userEvent.clear(reply);
    await userEvent.type(reply, 'Thanks for writing in.');
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    expect(await screen.findByText('The reply message must include {{ticket_no}} — it is the reference the sender quotes back.')).toBeInTheDocument();
    await userEvent.type(reply, ' Reference: {{{{ticket_no}}');
    await userEvent.click(screen.getByRole('button', { name: 'Preview' }));
    expect(await screen.findByText('Hi Asha, we logged ST-PREVIEW.')).toBeInTheDocument();
    expect(screen.getByText('AI is not connected, so this is your own message.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    const longest = screen.getByLabelText('Longest (hours)');
    await userEvent.clear(longest);
    await userEvent.type(longest, '12');
    await userEvent.click(screen.getByRole('button', { name: 'Save rule' }));
    expect(await screen.findByText('The longest time cannot be shorter than the shortest')).toBeInTheDocument();
    await userEvent.clear(longest);
    await userEvent.type(longest, '72');
    await userEvent.click(screen.getByRole('button', { name: 'Save rule' }));
    await screen.findByRole('button', { name: 'Change rule' });
    expect(api.to(`PUT ${API}/mailboxes/mb1/rule`)[0]?.body).toEqual({
      replyTemplate: 'Thanks for writing in. Reference: {{ticket_no}}', aiEnabled: false, ticketType: 'support', active: false, fromInbox: true, slaMinHours: 24, slaMaxHours: 72, version: 3,
    });
  }, 20000);

  it('shows a paused mailbox with its name, last email and default reply time', async () => {
    const paused = record({ mailbox: 'ops@acme.com', displayName: 'Ops', active: false, ticketType: 'other', lastReceivedAt: '2026-12-10T10:00:00Z' }, { id: 'mb2' });
    mockApi({ [T('mailboxes')]: rows([paused]) });
    renderPage(<MailAutomation title="Mail automation" />, { session: owner, definition });
    const row = (await screen.findByText('ops@acme.com (Ops)')).closest('tr')!;
    expect(within(row).getByText('—')).toBeInTheDocument();
    expect(within(row).getByText('24–48 hours')).toBeInTheDocument();
    expect(within(row).getByText('Closed')).toBeInTheDocument();
    expect(within(row).getByText(formatDateTime('2026-12-10T10:00:00Z'))).toBeInTheDocument();
    await userEvent.click(within(row).getByRole('button', { name: 'Change rule' }));
    expect(screen.getByLabelText('Answer new emails automatically')).not.toBeChecked();
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    fireEvent.change(screen.getByLabelText('Reply message'), { target: { value: '{{ticket_no}}' } });
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    expect(screen.getByLabelText('Shortest (hours)')).toHaveValue(24);
    expect(screen.getByLabelText('Longest (hours)')).toHaveValue(48);
  });

  it('says which mailboxes read a connected inbox, what went wrong, and which inboxes nobody takes', async () => {
    const reading = record({ ...mailbox.values, fromInbox: true, lastError: 'An email from asha@example.com opened no ticket: Down' }, { id: 'mb1' });
    const inboxes = [{ mailbox: 'help@acme.com', taken: true, lastAt: '2026-12-10T10:00:00Z', state: 'connected', why: null }, { mailbox: 'sales@acme.com', taken: false, lastAt: '2026-12-10T10:00:00Z', state: 'connected', why: null }];
    const used = { mailbox: 'mb1', since: '2026-12-10T10:00:00Z', lastUsedAt: null };
    mockApi({ [T('mailboxes')]: rows([reading]), [`GET ${API}/mail/addresses`]: { items: [used], inboxes } });
    const { unmount } = renderPage(<MailAutomation title="Mail automation" />, { session: owner, definition });
    expect(await screen.findByText(/^Integrations reads sales@acme\.com, and/)).toBeInTheDocument();
    expect(screen.getByText('Connected inbox, In use')).toBeInTheDocument();
    expect(screen.getByText(/opened no ticket: Down/)).toBeInTheDocument();
    unmount();
    renderPage(<MailAutomation title="Mail automation" />, { session: agent, definition });
    expect(await screen.findByText('Connected inbox, In use')).toBeInTheDocument();
    expect(screen.queryByText(/^Integrations reads/)).not.toBeInTheDocument();
  });

  it('shows when the mailboxes cannot be loaded', async () => {
    mockApi({ [T('mailboxes')]: { status: 500, body: { error: 'Mailboxes are down' } } });
    renderPage(<MailAutomation title="Mail automation" />, { session: owner, definition });
    expect(await screen.findByText('Mailboxes are down')).toBeInTheDocument();
  });

  it('adds a mailbox with a display name, or closes on Cancel', async () => {
    const api = mockApi({ [T('mailboxes')]: rows([]), [`POST ${M('mailboxes')}`]: mailbox });
    renderPage(<MailAutomation title="Mail automation" />, { session: owner, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Add mailbox' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Add mailbox' }));
    const dialog = screen.getByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText('Mailbox address'), { target: { value: ' help@acme.com ' } });
    fireEvent.change(within(dialog).getByLabelText('Display name'), { target: { value: ' Help desk ' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(api.to(`POST ${M('mailboxes')}`)).toHaveLength(1));
    expect(api.to(`POST ${M('mailboxes')}`)[0]?.body).toEqual({ values: { mailbox: 'help@acme.com', displayName: 'Help desk' } });
  });

  it('fills a new rule with defaults, previews with default times, and shows refusals', async () => {
    const fresh = record({ mailbox: 'new@acme.com', slaMinHours: 0, slaMaxHours: 0 }, { id: 'mb3', version: 1 });
    let previews = 0;
    const api = mockApi({
      [T('mailboxes')]: rows([fresh]),
      [`POST ${API}/mail/preview`]: () => (++previews === 1 ? { status: 503, body: { error: 'Preview is unavailable' } } : { text: 'Hello there, ST-1', byAi: true }),
      [`PUT ${API}/mailboxes/mb3/rule`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { slaMinHours: 'Too short for this plan' } } },
    });
    renderPage(<MailAutomation title="Mail automation" />, { session: owner, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Change rule' }));
    expect(screen.getByLabelText('Answer new emails automatically')).toBeChecked();
    expect(screen.getByText('A support ticket')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    fireEvent.change(screen.getByLabelText('Reply message'), { target: { value: 'Logged as {{ticket_no}}' } });
    await userEvent.click(screen.getByLabelText('Let AI word the reply (falls back to this message)'));
    await userEvent.click(screen.getByRole('button', { name: 'Preview' }));
    expect(await screen.findByText('Preview is unavailable')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Preview' }));
    expect(await screen.findByText('Hello there, ST-1')).toBeInTheDocument();
    expect(screen.queryByText('Preview is unavailable')).not.toBeInTheDocument();
    expect(api.to(`POST ${API}/mail/preview`)[0]?.body).toEqual({ mailbox: 'new@acme.com', replyTemplate: 'Logged as {{ticket_no}}', slaMinHours: 24, slaMaxHours: 48, aiEnabled: true });
    expect(screen.getByText('Worded by AI for a sample email')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    fireEvent.change(screen.getByLabelText('Shortest (hours)'), { target: { value: '2' } });
    fireEvent.change(screen.getByLabelText('Longest (hours)'), { target: { value: '8' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save rule' }));
    expect(await screen.findByText('Too short for this plan')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/mailboxes/mb3/rule`)[0]?.body).toEqual({
      replyTemplate: 'Logged as {{ticket_no}}', aiEnabled: true, ticketType: 'support', active: true, fromInbox: false, slaMinHours: 2, slaMaxHours: 8, version: 1,
    });
  });

  it('keeps the rule open when the network fails, and leaves it on Cancel', async () => {
    mockApi({
      [T('mailboxes')]: rows([mailbox]),
      [`PUT ${API}/mailboxes/mb1/rule`]: () => { throw new TypeError('Failed to fetch'); },
    });
    renderPage(<MailAutomation title="Mail automation" />, { session: owner, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Change rule' }));
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save rule' }));
    expect(await screen.findByText('Failed to fetch')).toBeInTheDocument();
    expect(screen.getByText('The reply promises an answer within this time.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(await screen.findByRole('button', { name: 'Change rule' })).toBeInTheDocument();
  });

  it('lists the latest emails with what became of each', async () => {
    const thread = { fromName: null, fromEmail: null, subject: null, mailbox: 'help@acme.com', reference: null, byAi: false, reply: 'sent', at: '2026-12-10T10:00:00Z', ticket: null, problem: null, status: null };
    const THREADS = `GET ${API}/mail/threads`;
    const api = mockApi({ [T('mailboxes')]: rows([mailbox]), [THREADS]: { status: 500, body: { error: 'Emails are down' } } });
    renderPage(<MailAutomation title="Mail automation" />, { session: agent, definition });
    expect(await screen.findByText('Emails are down')).toBeInTheDocument();
    api.set(THREADS, { items: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('No emails yet.')).toBeInTheDocument();
    cleanup();
    api.set(THREADS, {
      items: [
        { ...thread, id: 'o1', fromName: 'Asha', subject: 'Refund', reference: 'ST-ABC123', byAi: true, ticket: 't1', status: 'open' },
        { ...thread, id: 'o2', fromEmail: 'ravi@example.com', subject: 'Crash', problem: 'p1', status: 'in-review' },
        { ...thread, id: 'o3', reference: 'ST-GONE' },
        { ...thread, id: 'o4' },
      ],
    });
    renderPage(<MailAutomation title="Mail automation" />, { session: agent, definition });
    const table = await screen.findByRole('table', { name: 'Latest emails' });
    const line = within(table).getAllByRole('row');
    expect(within(line[1]!).getByRole('link', { name: 'ST-ABC123' })).toHaveAttribute('href', '/o/acme/tickets?ticket=t1');
    expect(line[1]).toHaveTextContent('Worded by AI');
    expect(within(line[2]!).getByText('ravi@example.com')).toBeInTheDocument();
    expect(within(line[2]!).getByRole('link', { name: 'Open' })).toHaveAttribute('href', '/o/acme/problems?problem=p1');
    expect(within(line[3]!).getByText('ST-GONE')).toBeInTheDocument();
    expect(within(line[4]!).getAllByText('—')).toHaveLength(4);
  });
});
