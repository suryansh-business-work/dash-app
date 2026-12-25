import { dates, formatDate, formatDateTime } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { agent, API, definition, lastQuery, rows, stubEvents, stubSound, stubUploads, T, ticket, ticketAnswer } from './fixtures.ts';
import { Tickets } from './Tickets.tsx';

vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), RichTextEditor: (await import('./testkit.tsx')).PlainEditor }));

const list = () => renderPage(<Tickets title="Tickets" />, { definition, session: agent });
const detail = () => renderPage(<Tickets title="Tickets" />, { definition, session: agent, path: '/o/acme?ticket=t1' });

const staff = { items: [{ email: 'agent@acme.com', name: 'Asha Agent', role: 'member' }, { email: 'sam@acme.com', name: 'Sam Rao', role: 'member' }] };

describe('Tickets queue', () => {
  it('exports where each ticket stands against its time to resolve', async () => {
    const files: Blob[] = [];
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: (file: Blob) => { files.push(file); return 'blob:x'; }, revokeObjectURL: () => {} }));
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
    mockApi({ [T('tickets')]: rows([{ ...ticket, values: { ...ticket.values, resolution: 'overdue' } }]) });
    list();
    await screen.findByText('ST-ABC123');
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await userEvent.click(await screen.findByRole('menuitem', { name: 'CSV: this page (1)' }));
    await waitFor(() => expect(files).toHaveLength(1));
    const lines = (await files[0]!.text()).trim().split('\r\n');
    expect(lines[0]).toContain('Time to resolve');
    expect(lines[1]).toContain('Overdue');
    click.mockRestore();
  });

  it('lists tickets and filters to the signed-in agent', async () => {
    const api = mockApi({ [T('tickets')]: rows([ticket]) });
    list();
    expect(await screen.findByText('ST-ABC123')).toBeInTheDocument();
    expect(screen.getByText('Asha')).toBeInTheDocument();
    expect(screen.getByText('Unassigned')).toBeInTheDocument();
    expect(lastQuery(api, 'tickets')).toEqual({ q: '', page: 1, pageSize: 25, filters: [], urgentFirst: false, sort: 'createdAt', dir: 'desc' });
    await userEvent.click(screen.getByRole('button', { name: 'Assigned to me' }));
    await waitFor(() => expect(lastQuery(api, 'tickets').filters).toEqual([{ field: 'assignee', op: 'eq', value: 'agent@acme.com' }]));
    await userEvent.click(screen.getByLabelText('Urgent and overdue first'));
    await waitFor(() => expect(lastQuery(api, 'tickets').urgentFirst).toBe(true));
    await userEvent.click(screen.getByRole('button', { name: 'Assigned to me' })); // already on: nothing changes
    await userEvent.click(screen.getByRole('button', { name: 'All' }));
    await userEvent.click(screen.getByLabelText('Status'));
    await userEvent.click(screen.getByRole('option', { name: 'Waiting on customer' }));
    await waitFor(() => expect(lastQuery(api, 'tickets').filters).toEqual([{ field: 'status', op: 'eq', value: 'waiting-on-customer' }]));
  });

  it('shows a failed load with a retry, and says so when nothing matches', async () => {
    const api = mockApi({ [T('tickets')]: { status: 500, body: { error: 'Database down' } } });
    list();
    expect(await screen.findByText('Database down')).toBeInTheDocument();
    api.set(T('tickets'), rows([]));
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('No tickets match.')).toBeInTheDocument();
  });

  it('checks a new ticket, sends it and opens it', async () => {
    const api = mockApi({
      [T('tickets')]: rows([]),
      [`POST ${API}/tickets`]: { ticket },
      [`GET ${API}/tickets/t1`]: ticketAnswer(),
    });
    list();
    await userEvent.click(await screen.findByRole('button', { name: 'New ticket' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Customer email'), 'nope');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Open ticket' }));
    expect(await within(dialog).findByText('Subject is required')).toBeInTheDocument();
    expect(within(dialog).getByText('Message is required')).toBeInTheDocument();
    expect(within(dialog).getByText('Enter a valid email address')).toBeInTheDocument();
    expect(api.to(`POST ${API}/tickets`)).toHaveLength(0);
    await userEvent.type(within(dialog).getByLabelText('Subject'), 'Refund not received');
    await userEvent.clear(within(dialog).getByLabelText('Customer email'));
    await userEvent.type(within(dialog).getByLabelText('Customer email'), 'asha@example.com');
    await userEvent.type(within(dialog).getByLabelText('Message'), 'I was charged twice.');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Open ticket' }));
    expect(await screen.findByText('ST-ABC123 · Refund not received')).toBeInTheDocument();
    expect(api.to(`POST ${API}/tickets`)[0]?.body).toEqual({
      subject: 'Refund not received', customer: '', email: 'asha@example.com', phone: '', channel: 'email', category: 'question', priority: 'medium',
      descriptionHtml: 'I was charged twice.', assignee: '', attachments: [],
    });
  }, 20000);
});

describe('Ticket page', () => {
  it('shows the conversation, the response time and the details', async () => {
    mockApi({ [`GET ${API}/tickets/t1`]: ticketAnswer() });
    detail();
    expect(await screen.findByText('I was charged twice.')).toBeInTheDocument();
    expect(screen.getByText(/internal note/)).toBeInTheDocument();
    expect(screen.getAllByText('On track')).toHaveLength(3);
    await userEvent.click(screen.getByRole('button', { name: 'Transcript' }));
    expect(screen.getByRole('menuitem', { name: 'Word file' })).toHaveAttribute('href', `${API}/tickets/t1/transcript?format=docx`);
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' });
    expect(screen.queryByRole('button', { name: 'Reopen' })).not.toBeInTheDocument();
  });

  it('needs reply text, then sends a reply or a note', async () => {
    const api = mockApi({
      [`GET ${API}/tickets/t1`]: ticketAnswer(),
      [`POST ${API}/tickets/t1/replies`]: ticketAnswer({}, { status: 'waiting-on-customer' }),
    });
    detail();
    await userEvent.click(await screen.findByRole('button', { name: 'Send reply' }));
    expect(await screen.findByText('Reply text is required')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Reply'), 'We are on it.');
    await userEvent.click(screen.getByRole('button', { name: 'Send reply' }));
    await screen.findByText('Waiting on customer');
    await userEvent.click(screen.getByRole('button', { name: 'Internal note' }));
    await userEvent.type(screen.getByLabelText('Note'), 'Escalated to billing.');
    await userEvent.click(screen.getByRole('button', { name: 'Add note' }));
    const sent = api.to(`POST ${API}/tickets/t1/replies`).map((c) => c.body);
    expect(sent).toEqual([{ bodyHtml: 'We are on it.', role: 'agent', attachments: [] }, { bodyHtml: 'Escalated to billing.', role: 'note', attachments: [] }]);
  });

  it('drafts a reply with AI into the reply box and names what it used', async () => {
    const DRAFT = `POST ${API}/tickets/t1/draft`;
    const api = mockApi({
      [`GET ${API}/tickets/t1`]: ticketAnswer(),
      [`POST ${API}/tickets/t1/replies`]: ticketAnswer(),
      [DRAFT]: { reply: 'Hello Asha.', sources: [{ module: 'articles', id: 'a1', title: 'Refund times' }, { module: 'faqs', id: 'f1', title: 'When?' }] },
    });
    detail();
    await userEvent.type(await screen.findByLabelText('Reply'), 'Hi');
    await userEvent.click(screen.getByRole('button', { name: 'Suggest a reply' }));
    expect(await screen.findByText(/It used: Refund times, When\?\./)).toBeInTheDocument();
    expect(screen.getByLabelText('Reply')).toHaveValue('Hi<p>Hello Asha.</p>');
    expect(api.to(`POST ${API}/tickets/t1/replies`)).toHaveLength(0);
    await userEvent.click(screen.getByRole('button', { name: 'Send reply' }));
    await waitFor(() => expect(screen.queryByText(/AI wrote this draft/)).not.toBeInTheDocument());
    api.set(DRAFT, { reply: 'Which order?', sources: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Suggest a reply' }));
    expect(await screen.findByText(/It found no help article that fits/)).toBeInTheDocument();
    api.set(DRAFT, { status: 422, body: { error: 'AI is not connected.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Suggest a reply' }));
    expect(await screen.findByText('AI is not connected.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Internal note' }));
    expect(screen.queryByRole('button', { name: 'Suggest a reply' })).not.toBeInTheDocument();
  });

  it('assigns to me and shows a refused change', async () => {
    const api = mockApi({
      [`GET ${API}/tickets/t1`]: ticketAnswer(),
      [`POST ${API}/tickets/t1/triage`]: { status: 409, body: { error: 'This record was changed a moment ago. Reload it and try again.' } },
    });
    detail();
    await userEvent.click(await screen.findByRole('button', { name: 'Assign to me' }));
    expect(await screen.findByText('This record was changed a moment ago. Reload it and try again.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/tickets/t1/triage`)[0]?.body).toEqual({ assignee: 'agent@acme.com' });
  });

  it('reopens a resolved ticket with a reason and records the rating', async () => {
    const resolved = ticketAnswer({ reopen: { days: 3, deadline: '2026-12-13T18:30:00Z', expired: false } }, { status: 'resolved' });
    const api = mockApi({
      [`GET ${API}/tickets/t1`]: resolved,
      [`POST ${API}/tickets/t1/feedback`]: ticketAnswer({}, { status: 'resolved', rating: 4 }),
      [`POST ${API}/tickets/t1/reopen`]: ticketAnswer({}, { status: 'open', reopenCount: 1 }),
    });
    detail();
    await userEvent.click(await screen.findByRole('button', { name: 'Record rating' }));
    let dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Rating (1-5)'), '9');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Rating must be 1-5')).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText('Rating (1-5)'));
    await userEvent.type(within(dialog).getByLabelText('Rating (1-5)'), '4');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await screen.findByText(/4\/5/);
    expect(api.to(`POST ${API}/tickets/t1/feedback`)[0]?.body).toEqual({ rating: 4, comment: '' });

    await userEvent.click(screen.getByRole('button', { name: 'Reopen' }));
    dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Reason'), 'Charged again');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Reopen' }));
    await screen.findByText('Open');
    expect(api.to(`POST ${API}/tickets/t1/reopen`)[0]?.body).toEqual({ reason: 'Charged again' });
  });

  it('asks an owner for a yes, takes it back and shows the answer', async () => {
    const PATH = `${API}/tickets/t1/approval`;
    const asked = { approvalFor: 'Refund the second payment' };
    const api = mockApi({
      [`GET ${API}/tickets/t1`]: ticketAnswer(),
      [`POST ${PATH}`]: ticketAnswer({}, { ...asked, approval: 'pending' }),
      [`DELETE ${PATH}`]: ticketAnswer({}, { ...asked, approval: 'withdrawn' }),
    });
    detail();
    const open = async (button: string) => {
      await userEvent.click(await screen.findByRole('button', { name: button }));
      return within(screen.getByRole('dialog', { name: 'Ask for a yes' }));
    };
    const dialog = await open('Ask for a yes');
    await userEvent.click(dialog.getByRole('button', { name: 'Ask' }));
    expect(await dialog.findByText('Say what should be allowed')).toBeInTheDocument();
    expect(dialog.getByText('Say why')).toBeInTheDocument();
    fireEvent.change(dialog.getByLabelText('What should be allowed'), { target: { value: asked.approvalFor } });
    fireEvent.change(dialog.getByLabelText('Why'), { target: { value: 'Charged twice' } });
    await userEvent.click(dialog.getByRole('button', { name: 'Ask' }));
    expect(await screen.findByText(asked.approvalFor)).toBeInTheDocument();
    expect(api.to(`POST ${PATH}`)[0]?.body).toEqual({ kind: 'refund', what: asked.approvalFor, why: 'Charged twice' });
    expect(screen.getByText('Pending')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Take it back' }));
    expect(await screen.findByText('Withdrawn')).toBeInTheDocument();
    await userEvent.click((await open('Ask again')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('says when the reopen window has passed', async () => {
    mockApi({ [`GET ${API}/tickets/t1`]: ticketAnswer({ reopen: { days: 3, deadline: '2026-12-01T18:30:00Z', expired: true } }, { status: 'closed', rating: 5 }) });
    detail();
    expect(await screen.findByText('The 3-day reopen window has passed: a new message needs a new ticket.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Reopen' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Record rating' })).not.toBeInTheDocument();
  });
});

describe('Tickets queue, more', () => {
  it('shows bare tickets, searches, and opens a ticket from its row', async () => {
    const byEmail = record({ subject: 'By email only', email: 'kiran@example.com', status: 'open', priority: 'low' }, { id: 't1' });
    const nobody = record({ subject: 'Nobody', status: 'open', priority: 'p9', assignee: 'sam@acme.com' }, { id: 't2' });
    const api = mockApi({ [T('tickets')]: rows([byEmail, nobody]), [`GET ${API}/tickets/t1`]: ticketAnswer() });
    list();
    const first = await screen.findByLabelText('Open By email only');
    expect(within(first).getByText('kiran@example.com')).toBeInTheDocument();
    expect(within(first).getAllByText('—')).toHaveLength(4); // number, channel, last message
    const second = screen.getByLabelText('Open Nobody');
    expect(within(second).getAllByText('—')).toHaveLength(5);
    expect(within(second).getByText('sam@acme.com')).toBeInTheDocument();
    expect(within(second).getByText('P9')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Subject, customer or email'), { target: { value: 'kiran' } });
    await waitFor(() => expect(lastQuery(api, 'tickets').q).toBe('kiran'));
    await userEvent.click(within(screen.getByLabelText('Open By email only')).getByText('kiran@example.com'));
    expect(await screen.findByText('ST-ABC123 · Refund not received')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: '← All tickets' }));
    expect(await screen.findByLabelText('Open By email only')).toBeInTheDocument();
  });

  it('closes the new ticket form on Cancel', async () => {
    mockApi({ [T('tickets')]: rows([]) });
    list();
    await userEvent.click(await screen.findByRole('button', { name: 'New ticket' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});

describe('Ticket page, more', () => {
  it('shows a ticket with no messages, no contact details and a reply already made', async () => {
    mockApi({
      [`GET ${API}/tickets/t1`]: ticketAnswer(
        { replies: [], sla: { state: 'met', dueAt: null, firstResponseAt: '2026-12-10T11:00:00Z', hours: 4 }, resolve: { state: 'none', dueAt: null, hours: null } },
        { customer: '', email: '', rating: 3, feedback: 'Slow but fine', status: 'resolved', channel: 'fax' },
      ),
    });
    detail();
    expect(await screen.findByText('No messages yet.')).toBeInTheDocument();
    expect(screen.getByText('The customer has no email on file.')).toBeInTheDocument();
    expect(screen.getByText(formatDateTime('2026-12-10T11:00:00Z'))).toBeInTheDocument();
    expect(screen.getByText('3/5 · Slow but fine')).toBeInTheDocument();
    expect(screen.getByText('fax')).toBeInTheDocument();
    expect(screen.getAllByText('—').length).toBeGreaterThanOrEqual(3);
    expect(screen.queryByRole('button', { name: 'Record rating' })).not.toBeInTheDocument();
  });

  it('shows system lines, unnamed authors and agents', async () => {
    mockApi({
      [`GET ${API}/tickets/t1`]: ticketAnswer({
        replies: [
          record({ role: 'system', body: 'Ticket opened by email.' }, { id: 'r1' }),
          record({ author: 'sam@acme.com', role: 'agent', body: 'Looking into it.' }, { id: 'r2' }),
        ],
      }, { channel: null }),
    });
    detail();
    expect(await screen.findByText('Ticket opened by email.')).toBeInTheDocument();
    expect(screen.getByText(/^Someone ·/)).toBeInTheDocument();
    expect(screen.getByText(/^sam@acme.com ·/)).toBeInTheDocument();
    expect(screen.getAllByText('—').length).toBeGreaterThan(0);
  });

  it('shows a ticket that cannot be loaded', async () => {
    mockApi({ [`GET ${API}/tickets/t1`]: { status: 404, body: { error: 'No such ticket' } } });
    detail();
    expect(await screen.findByText('No such ticket')).toBeInTheDocument();
  });

  it('keeps the reply when sending fails', async () => {
    mockApi({ [`GET ${API}/tickets/t1`]: ticketAnswer(), [`POST ${API}/tickets/t1/replies`]: { status: 503, body: { error: 'Mail is down' } } });
    detail();
    fireEvent.change(await screen.findByLabelText('Reply'), { target: { value: 'We are on it.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send reply' }));
    expect(await screen.findByText('Mail is down')).toBeInTheDocument();
    expect(screen.getByLabelText('Reply')).toHaveValue('We are on it.');
  });

  it('changes status, priority, category and assignee', async () => {
    const api = mockApi({
      [`GET ${API}/tickets/t1`]: ticketAnswer({}, { assignee: 'agent@acme.com' }),
      [`POST ${API}/tickets/t1/status`]: ticketAnswer({}, { assignee: 'agent@acme.com', status: 'resolved' }),
      'GET /api/o/acme/staff': staff,
      [`POST ${API}/tickets/t1/triage`]: ({ body }: { body: unknown }) => ticketAnswer({}, { assignee: 'agent@acme.com', ...(body as Record<string, unknown>) }),
    });
    detail();
    const assignee = await screen.findByRole('combobox', { name: 'Assignee' });
    await waitFor(() => expect(assignee).toHaveValue('Asha Agent'));
    expect(screen.queryByRole('button', { name: 'Assign to me' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Status'));
    await userEvent.click(await screen.findByRole('option', { name: 'Resolved' }));
    await waitFor(() => expect(api.to(`POST ${API}/tickets/t1/status`)).toHaveLength(1));
    await userEvent.click(screen.getByLabelText('Priority'));
    await userEvent.click(await screen.findByRole('option', { name: 'Urgent' }));
    await waitFor(() => expect(api.to(`POST ${API}/tickets/t1/triage`)).toHaveLength(1));
    await userEvent.click(screen.getByLabelText('Category'));
    await userEvent.click(await screen.findByRole('option', { name: 'Safety' }));
    await waitFor(() => expect(api.to(`POST ${API}/tickets/t1/triage`)).toHaveLength(2));
    await userEvent.click(assignee);
    await userEvent.click(await screen.findByRole('option', { name: /Sam Rao/ }));
    await waitFor(() => expect(api.to(`POST ${API}/tickets/t1/triage`)).toHaveLength(3));
    expect(await screen.findByRole('button', { name: 'Assign to me' })).toBeInTheDocument();
    await waitFor(() => expect(assignee).toHaveValue('Sam Rao'));
    await userEvent.hover(assignee);
    await userEvent.click(screen.getByLabelText('Clear'));
    await waitFor(() => expect(api.to(`POST ${API}/tickets/t1/triage`)).toHaveLength(4));
    expect(api.to(`POST ${API}/tickets/t1/status`)[0]?.body).toEqual({ status: 'resolved' });
    expect(api.to(`POST ${API}/tickets/t1/triage`).map((c) => c.body)).toEqual([
      { priority: 'urgent' }, { category: 'safety' }, { assignee: 'sam@acme.com' }, { assignee: '' },
    ]);
  }, 20000);

  it('checks the rating and reason forms, and closes them on Cancel', async () => {
    const api = mockApi({
      [`GET ${API}/tickets/t1`]: ticketAnswer({ reopen: { days: 3, deadline: null, expired: false } }, { status: 'closed' }),
      [`POST ${API}/tickets/t1/feedback`]: ticketAnswer({}, { status: 'closed', rating: 5, feedback: 'Great' }),
    });
    detail();
    await userEvent.click(await screen.findByRole('button', { name: 'Record rating' }));
    let dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Rating must be 1-5')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await userEvent.click(await screen.findByRole('button', { name: 'Reopen' }));
    dialog = screen.getByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText('Reason'), { target: { value: 'x'.repeat(501) } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Reopen' }));
    expect(await within(dialog).findByText('Use at most 500 characters')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${API}/tickets/t1/reopen`)).toHaveLength(0);

    await userEvent.click(screen.getByRole('button', { name: 'Record rating' }));
    dialog = screen.getByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText('Rating (1-5)'), { target: { value: '5' } });
    fireEvent.change(within(dialog).getByLabelText('Comment'), { target: { value: 'Great' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('5/5 · Great')).toBeInTheDocument();
    expect(api.to(`POST ${API}/tickets/t1/feedback`)[0]?.body).toEqual({ rating: 5, comment: 'Great' });
  }, 20000);
});

describe('Many tickets at once', () => {
  const two = [ticket, record({ ticketNo: 'ST-2', subject: 'Late order', status: 'open', priority: 'low' }, { id: 't2' })];
  const BULK = `POST ${API}/tickets/bulk`;

  it('changes the ticked tickets and says which could not be changed', async () => {
    const api = mockApi({ [T('tickets')]: rows(two), [BULK]: { changed: 1, failed: [{ id: 't2', error: 'Deleted' }] }, 'GET /api/o/acme/staff': staff });
    list();
    await userEvent.click(await screen.findByLabelText('Select all rows on this page'));
    await userEvent.click(screen.getByRole('button', { name: 'Change…' }));
    const dialog = screen.getByRole('dialog', { name: 'Change 2 tickets' });
    expect(within(dialog).getByRole('button', { name: 'Change' })).toBeDisabled();
    await userEvent.click(within(dialog).getByLabelText('Status'));
    await userEvent.click(screen.getByRole('option', { name: 'Resolved' }));
    await userEvent.click(within(dialog).getByLabelText('Priority'));
    await userEvent.click(screen.getByRole('option', { name: 'High' }));
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Assign to' }));
    await userEvent.click(await screen.findByRole('option', { name: /Sam Rao/ }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Change' }));
    expect(await screen.findByText('1 ticket changed, 1 could not be: Deleted')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(BULK)[0]?.body).toEqual({ selection: { ids: ['t1', 't2'] }, change: { status: 'resolved', priority: 'high', assignee: 'sam@acme.com' } });
    expect(api.to(T('tickets')).length).toBeGreaterThan(1);
  }, 20000);

  it('changes only the assignee', async () => {
    const api = mockApi({ [T('tickets')]: rows(two), [BULK]: { changed: 1, failed: [] }, 'GET /api/o/acme/staff': staff });
    list();
    await userEvent.click(await screen.findByLabelText('Select Late order'));
    await userEvent.click(screen.getByRole('button', { name: 'Change…' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Assign to' }));
    await userEvent.click(await screen.findByRole('option', { name: /Sam Rao/ }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Change' }));
    expect(await screen.findByText('1 ticket changed.')).toBeInTheDocument();
    expect(api.to(BULK)[0]?.body).toEqual({ selection: { ids: ['t2'] }, change: { assignee: 'sam@acme.com' } });
  });

  it('clears a chosen assignee, and closes the dialog on Cancel', async () => {
    const api = mockApi({ [T('tickets')]: rows(two), [BULK]: { changed: 1, failed: [] }, 'GET /api/o/acme/staff': staff });
    list();
    await userEvent.click(await screen.findByLabelText('Select Late order'));
    await userEvent.click(screen.getByRole('button', { name: 'Change…' }));
    const dialog = screen.getByRole('dialog', { name: 'Change 1 ticket' });
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Assign to' }));
    await userEvent.click(await screen.findByRole('option', { name: /Sam Rao/ }));
    expect(within(dialog).getByRole('button', { name: 'Change' })).toBeEnabled();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Clear' }));
    expect(within(dialog).getByRole('button', { name: 'Change' })).toBeDisabled();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    // The ticks stay: the next change takes the same ticket.
    await userEvent.click(screen.getByRole('button', { name: 'Change…' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByLabelText('Status'));
    await userEvent.click(screen.getByRole('option', { name: 'Closed' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Change' }));
    await waitFor(() => expect(api.to(BULK)[0]?.body).toEqual({ selection: { ids: ['t2'] }, change: { status: 'closed' } }));
  });

  it('takes every matching ticket, or rows by number, with one question', async () => {
    const api = mockApi({ [T('tickets')]: rows(two, 40), [BULK]: { changed: 40, failed: [] } });
    list();
    await userEvent.click(await screen.findByLabelText('Select all rows on this page'));
    await userEvent.click(screen.getByRole('button', { name: 'Select all 40 matching' }));
    await userEvent.click(screen.getByRole('button', { name: 'Assign to me' }));
    const question = await screen.findByRole('dialog');
    expect(within(question).getByText('Assign 40 tickets to you?')).toBeInTheDocument();
    await userEvent.click(within(question).getByRole('button', { name: 'Assign to me' }));
    expect(await screen.findByText('40 tickets changed.')).toBeInTheDocument();
    const query = { q: '', page: 1, pageSize: 25, filters: [], urgentFirst: false, sort: 'createdAt', dir: 'desc' };
    expect(api.to(BULK)[0]?.body).toEqual({ selection: { query }, change: { assignee: 'agent@acme.com' } });

    api.set(BULK, { changed: 0, failed: [{ id: 't1', error: 'Closed' }] });
    await userEvent.click(await screen.findByRole('button', { name: 'Select rows by number…' }));
    const pick = screen.getByRole('dialog', { name: 'Select rows' });
    fireEvent.change(within(pick).getByLabelText('From row'), { target: { value: '2' } });
    fireEvent.change(within(pick).getByLabelText('To row'), { target: { value: '30' } });
    await userEvent.click(within(pick).getByRole('button', { name: 'Select' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Assign to me' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Assign 29 tickets to you?' })).getByRole('button', { name: 'Assign to me' }));
    expect(await screen.findByText('0 tickets changed, 1 could not be: Closed')).toBeInTheDocument();
    expect(api.to(BULK)[1]?.body).toEqual({ selection: { query, from: 2, to: 30 }, change: { assignee: 'agent@acme.com' } });
  }, 20000);
});

describe('Escalating a ticket', () => {
  it('asks why, then shows the level', async () => {
    const api = mockApi({
      [`GET ${API}/tickets/t1`]: ticketAnswer(),
      [`POST ${API}/tickets/t1/escalate`]: ticketAnswer({}, { priority: 'urgent', escalation: 1, escalatedAt: '2026-12-10T12:00:00Z' }),
    });
    detail();
    await userEvent.click(await screen.findByRole('button', { name: 'Escalate' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Escalate' }));
    expect(await within(dialog).findByText('Say why')).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText('Reason'), { target: { value: 'Waits since Monday' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Escalate' }));
    expect(await screen.findByText(`Level 1, ${formatDateTime('2026-12-10T12:00:00Z')}`)).toBeInTheDocument();
    expect(api.to(`POST ${API}/tickets/t1/escalate`)[0]?.body).toEqual({ reason: 'Waits since Monday' });

    await userEvent.click(screen.getByRole('button', { name: 'Escalate' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});

describe('Tickets, live and with files', () => {
  const photo = { id: 'f1', name: 'crack.png', mime: 'image/png', size: 10 };
  const add = (box: HTMLElement) => fireEvent.change(within(box).getByLabelText('Upload Files'), { target: { files: [new File(['x'], 'crack.png', { type: 'image/png' })] } });

  it('says and plays it when a ticket is given to you', async () => {
    const send = stubEvents();
    const sound = stubSound();
    mockApi({ [T('tickets')]: rows([]) });
    list();
    await screen.findByText('No tickets match.');
    send('support.assigned', { ticket: 't1', ticketNo: 'ST-ABC123', subject: 'Refund not received', by: 'owner@acme.com' });
    expect(await screen.findByText('owner@acme.com gave you ticket ST-ABC123: Refund not received')).toBeInTheDocument();
    expect(sound).toEqual({ count: 1, closed: 1 });
    send('support.escalated', { ticket: 't1', ticketNo: 'ST-ABC123', subject: 'Refund not received', by: 'Support' });
    expect(await screen.findByText('Support escalated your ticket ST-ABC123: Refund not received')).toBeInTheDocument();
    expect(sound).toEqual({ count: 2, closed: 2 });
  });

  it('shows a new ticket in the queue by itself, even one without a subject', async () => {
    const send = stubEvents();
    const api = mockApi({ [T('tickets')]: rows([]), [`GET ${API}/tickets/t7`]: ticketAnswer() });
    list();
    await screen.findByText('No tickets match.');
    api.set(T('tickets'), rows([record({ ticketNo: 'ST-7', status: 'open' }, { id: 't7' })]));
    send('record', { module: 'tickets', id: 't7', action: 'created' });
    expect(await screen.findByLabelText('Open t7')).toBeInTheDocument();
  });

  it('shows a new message of the open ticket by itself', async () => {
    const send = stubEvents();
    const api = mockApi({ [`GET ${API}/tickets/t1`]: ticketAnswer() });
    detail();
    await screen.findByText('I was charged twice.');
    api.set(`GET ${API}/tickets/t1`, ticketAnswer({ replies: [record({ author: 'Asha', role: 'customer', body: 'Any news?' }, { id: 'r9' })] }));
    send('record', { module: 'tickets', id: 'other', action: 'updated' });
    send('record', { module: 'ticket-replies', id: 'r9', action: 'created' });
    expect(await screen.findByText('Any news?')).toBeInTheDocument();
    expect(api.to(`GET ${API}/tickets/t1`)).toHaveLength(2);
  });

  it('sends a reply of only a file, and shows the files of a message', async () => {
    const sent = stubUploads(photo);
    const api = mockApi({
      [`GET ${API}/tickets/t1`]: ticketAnswer(),
      [`POST ${API}/tickets/t1/replies`]: ticketAnswer({ replies: [record({ author: 'agent@acme.com', role: 'agent', body: '', attachments: [photo] }, { id: 'r3' })] }),
    });
    detail();
    add((await screen.findByRole('button', { name: 'Send reply' })).closest('form') ?? document.body);
    await screen.findByText('crack.png');
    expect(sent[0]).toBe('/api/o/acme/files?module=ticket-replies&field=attachments');
    await userEvent.click(screen.getByRole('button', { name: 'Send reply' }));
    expect(await screen.findByRole('img', { name: 'crack.png' })).toBeInTheDocument();
    expect(api.to(`POST ${API}/tickets/t1/replies`)[0]?.body).toEqual({ bodyHtml: '', role: 'agent', attachments: [photo] });
  });

  it('opens a ticket with a file and an assignee', async () => {
    stubUploads(photo);
    const api = mockApi({ [T('tickets')]: rows([]), [`POST ${API}/tickets`]: { ticket }, [`GET ${API}/tickets/t1`]: ticketAnswer(), 'GET /api/o/acme/staff': staff });
    list();
    await userEvent.click(await screen.findByRole('button', { name: 'New ticket' }));
    const dialog = screen.getByRole('dialog');
    for (const [label, value] of [['Subject', 'Crack'], ['Customer email', 'asha@example.com'], ['Message', 'See the photo']] as const) fireEvent.change(within(dialog).getByLabelText(label), { target: { value } });
    add(dialog);
    await within(dialog).findByText('crack.png');
    await userEvent.click(within(dialog).getByRole('button', { name: 'More options' }));
    const assign = within(dialog).getByRole('combobox', { name: 'Assign to' });
    await userEvent.click(assign);
    await userEvent.click(await screen.findByRole('option', { name: /Sam Rao/ }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Clear' }));
    await userEvent.click(assign);
    await userEvent.click(await screen.findByRole('option', { name: /Sam Rao/ }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Open ticket' }));
    await waitFor(() => expect(api.to(`POST ${API}/tickets`)).toHaveLength(1));
    expect(api.to(`POST ${API}/tickets`)[0]?.body).toMatchObject({ subject: 'Crack', assignee: 'sam@acme.com', attachments: [photo] });
  }, 20000);

  it('finds a customer who wrote before while the name is typed', async () => {
    const FIND = `GET ${API}/customers`;
    const asha = { name: 'Asha Rao', email: 'asha@example.com', phone: '+919800000000', lastSeen: '2026-12-10T10:00:00Z', records: 2 };
    const bare = { name: null, email: null, phone: '5551234', lastSeen: '2026-12-09T10:00:00Z', records: 1 };
    const api = mockApi({ [T('tickets')]: rows([]), [FIND]: { items: [asha, bare] } });
    list();
    await userEvent.click(await screen.findByRole('button', { name: 'New ticket' }));
    const dialog = within(screen.getByRole('dialog'));
    const name = dialog.getByRole('combobox', { name: 'Customer name' });
    await userEvent.type(name, 'ash');
    expect(await screen.findByText('asha@example.com · +919800000000 · 2 requests')).toBeInTheDocument();
    expect(screen.getByText('5551234 · 1 request')).toBeInTheDocument();
    expect(api.to(FIND).at(-1)?.query.get('q')).toBe('ash');
    await userEvent.click(screen.getByRole('option', { name: /Asha Rao/ }));
    expect(name).toHaveValue('Asha Rao');
    expect(dialog.getByLabelText('Customer email')).toHaveValue('asha@example.com');
    expect(dialog.getByLabelText('Phone')).toHaveValue('+919800000000');
    await userEvent.clear(name);
    await userEvent.type(name, '555');
    await userEvent.click(await screen.findByRole('option', { name: /5551234/ }));
    expect(name).toHaveValue('');
    expect(dialog.getByLabelText('Customer email')).toHaveValue('');
    // A new name is taken as it is typed; Enter picks nobody.
    api.set(FIND, { items: [] });
    await userEvent.type(name, 'Kiran{Enter}');
    expect(name).toHaveValue('Kiran');
  }, 20000);

  it('shows the formatting of a message, cleaned, and the day above the first one of each day', async () => {
    const at = (id: string, createdAt: string, values: object = {}) => record({ ticket: 't1', author: 'Asha', role: 'customer', body: id, ...values }, { id, createdAt });
    const now = new Date();
    const noon = (daysAgo: number) => new Date(now.getFullYear(), now.getMonth(), now.getDate() - daysAgo, 0, 0, 1).toISOString();
    mockApi({
      [`GET ${API}/tickets/t1`]: ticketAnswer({
        replies: [
          at('m1', noon(40)), at('m2', noon(40)), at('m3', noon(1)),
          at('m4', noon(0), { body: 'Please wait', bodyHtml: '<p>Please <strong>wait</strong><script>alert(1)</script></p>' }),
        ],
      }),
    });
    detail();
    expect((await screen.findByText('wait')).tagName).toBe('STRONG');
    expect(document.querySelector('[role="log"] script, p script')).toBeNull();
    const old = formatDate(noon(40));
    expect(screen.getAllByRole('separator').map((s) => s.getAttribute('aria-label')).filter(Boolean)).toEqual([old, 'Yesterday', 'Today']);
    expect(dates.todayKey(now)).toBe(dates.todayKey());
  });

  it('counts the words a reader sees, not the tags', async () => {
    const api = mockApi({ [`GET ${API}/tickets/t1`]: ticketAnswer() });
    detail();
    const box = await screen.findByLabelText('Reply');
    fireEvent.change(box, { target: { value: '<p> </p>' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send reply' }));
    expect(await screen.findByText('Reply text is required')).toBeInTheDocument();
    fireEvent.change(box, { target: { value: `<p>${'a'.repeat(10001)}</p>` } });
    expect(await screen.findByText('Use at most 10000 characters')).toBeInTheDocument();
    expect(api.to(`POST ${API}/tickets/t1/replies`)).toHaveLength(0);
  });

  it('copies the rating link of a closed ticket, or says why not', async () => {
    const LINK = `POST ${API}/tickets/t1/rating-link`;
    const api = mockApi({ [`GET ${API}/tickets/t1`]: ticketAnswer({}, { status: 'closed' }), [LINK]: { url: 'https://support.example.com/s/abc' } });
    detail();
    const button = await screen.findByRole('button', { name: 'Copy rating link' });
    const writeText = vi.fn(async () => undefined);
    vi.stubGlobal('navigator', Object.create(navigator, { clipboard: { value: { writeText } } }));
    fireEvent.click(button);
    expect(await screen.findByText('The rating link is copied. The customer can use it once.')).toBeInTheDocument();
    expect(writeText).toHaveBeenCalledWith('https://support.example.com/s/abc');
    api.set(LINK, { status: 503, body: { error: 'Links are down' } });
    fireEvent.click(button);
    expect(await screen.findByText('Links are down')).toBeInTheDocument();
  });

  it('shows which replies the customer read', async () => {
    const at = (id: string, role: string, createdAt: string) => record({ ticket: 't1', author: 'agent@acme.com', role, body: id }, { id, createdAt });
    mockApi({
      [`GET ${API}/tickets/t1`]: ticketAnswer({ replies: [at('first', 'agent', '2026-12-10T10:00:00Z'), at('note', 'note', '2026-12-10T10:00:00Z'), at('late', 'agent', '2026-12-12T10:00:00Z')] }, { customerReadAt: '2026-12-11T10:00:00Z' }),
    });
    detail();
    expect(await screen.findByText('first')).toBeInTheDocument();
    expect(screen.getAllByText(/ · Read$/)).toHaveLength(1);
  });

  it('follows the payment a ticket is about, and takes it off', async () => {
    const PAY = `PUT ${API}/tickets/t1/payment`;
    const api = mockApi({ [`GET ${API}/tickets/t1`]: ticketAnswer(), [PAY]: ticketAnswer({}, { paymentRef: 'RF-7' }) });
    detail();
    const field = await screen.findByLabelText('Payment, refund or order');
    expect(screen.queryByRole('button', { name: 'Follow this payment' })).not.toBeInTheDocument();
    fireEvent.change(field, { target: { value: ' RF-7 ' } });
    await userEvent.click(screen.getByRole('button', { name: 'Follow this payment' }));
    expect(await screen.findByText('Not heard yet')).toBeInTheDocument();
    expect(screen.getByLabelText('Payment, refund or order')).toHaveValue('RF-7');
    api.set(PAY, ticketAnswer());
    fireEvent.change(screen.getByLabelText('Payment, refund or order'), { target: { value: '' } });
    await userEvent.click(screen.getByRole('button', { name: 'Take it off' }));
    await waitFor(() => expect(screen.queryByText('Not heard yet')).not.toBeInTheDocument());
    expect(api.to(PAY).map((c) => c.body)).toEqual([{ reference: 'RF-7' }, { reference: '' }]);
  });

  it('shows how the payment stands', async () => {
    mockApi({ [`GET ${API}/tickets/t1`]: ticketAnswer({}, { paymentRef: 'RF-7', paymentStatus: 'refund-processing' }) });
    detail();
    expect(await screen.findByText('Refund on its way')).toBeInTheDocument();
  });
});
