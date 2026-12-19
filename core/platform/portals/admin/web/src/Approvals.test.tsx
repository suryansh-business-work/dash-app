import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { details } from './api.ts';
import { Approvals } from './Approvals.tsx';
import { definition, ADMIN, M, member, owner } from './fixtures.ts';

const laptop = record(
  { title: 'New laptop', type: 'purchase', status: 'pending', requestedBy: 'ravi@acme.com', sourcePortal: 'finance', details: 'Amount: ₹82,000\nVendor: Dell', portals: ['finance', 'legacy'] },
  { id: 'a1', version: 2 },
);
const mine = record({ title: 'Access to HR', type: 'access', status: 'pending', requestedBy: 'owner@acme.com' }, { id: 'a2' });
const denied = record({ title: 'Old request', type: 'other', status: 'denied', reviewedBy: 'owner@acme.com', reviewNotes: 'Over budget' }, { id: 'a3' });
const pageOf = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 100 });
const page = (session = owner) => renderPage(<Approvals title="Approvals" />, { definition, session });

describe('Approvals', () => {
  it('parses detail lines', () => {
    expect(details('Amount: ₹12,000\n\nVendor:  Dell \nfree text')).toEqual([['Amount', '₹12,000'], ['Vendor', 'Dell'], ['', 'free text']]);
    expect(details(undefined)).toEqual([]);
  });

  it('lists pending requests and filters by status', async () => {
    const api = mockApi({ [`GET ${M}/approvals`]: (c: { query: URLSearchParams }) => pageOf(c.query.get('f.status') === 'denied' ? [denied] : c.query.get('f.status') ? [laptop] : []) });
    page();
    expect(await screen.findByText('New laptop')).toBeInTheDocument();
    expect(api.calls[0]?.query.get('f.status')).toBe('pending');
    await userEvent.click(screen.getByRole('button', { name: 'Denied' }));
    expect(await screen.findByText('Old request')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'All' }));
    expect(await screen.findByText('No requests here.')).toBeInTheDocument();
  });

  it('says when nothing waits', async () => {
    mockApi({ [`GET ${M}/approvals`]: pageOf([]) });
    page();
    expect(await screen.findByText('Nothing is waiting for a decision.')).toBeInTheDocument();
  });

  it('needs a reason to deny, then sends the decision', async () => {
    const api = mockApi({ [`GET ${M}/approvals`]: pageOf([laptop]), [`POST ${ADMIN}/approvals/a1/decide`]: laptop });
    page();
    await userEvent.click(await screen.findByRole('row', { name: 'Open New laptop' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('₹82,000')).toBeInTheDocument();
    expect(within(dialog).getByText('Finance, legacy')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Deny' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Deny request' }));
    expect(await within(dialog).findByText('Say why the request is denied')).toBeInTheDocument();
    expect(api.to(`POST ${ADMIN}/approvals/a1/decide`)).toHaveLength(0);
    await userEvent.type(within(dialog).getByLabelText('Reason'), '  Over budget ');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Deny request' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${ADMIN}/approvals/a1/decide`)[0]?.body).toEqual({ decision: 'deny', notes: 'Over budget', version: 2 });
  });

  it('approves without notes', async () => {
    const api = mockApi({ [`GET ${M}/approvals`]: pageOf([laptop]), [`POST ${ADMIN}/approvals/a1/decide`]: laptop });
    page();
    await userEvent.click(await screen.findByRole('row', { name: 'Open New laptop' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Approve request' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${ADMIN}/approvals/a1/decide`)[0]?.body).toEqual({ decision: 'approve', notes: null, version: 2 });
  });

  it('shows a server refusal in the dialog', async () => {
    mockApi({
      [`GET ${M}/approvals`]: pageOf([laptop]),
      [`POST ${ADMIN}/approvals/a1/decide`]: { status: 409, body: { error: 'This request has already been reviewed' } },
    });
    page();
    await userEvent.click(await screen.findByRole('row', { name: 'Open New laptop' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Approve request' }));
    expect(await screen.findByText('This request has already been reviewed')).toBeInTheDocument();
  });

  it('does not let anyone decide their own request', async () => {
    mockApi({ [`GET ${M}/approvals`]: pageOf([mine]) });
    page();
    await userEvent.click(await screen.findByRole('row', { name: 'Open Access to HR' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('You cannot approve your own request. Another admin has to review it.')).toBeInTheDocument();
    expect(within(dialog).queryByRole('button', { name: 'Approve request' })).not.toBeInTheDocument();
  });

  it('lets members read but not decide', async () => {
    mockApi({ [`GET ${M}/approvals`]: pageOf([laptop]) });
    page(member);
    await userEvent.click(await screen.findByRole('row', { name: 'Open New laptop' }));
    expect(within(screen.getByRole('dialog')).queryByRole('button', { name: 'Approve request' })).not.toBeInTheDocument();
    expect(screen.getByText('You see the requests you made. An owner or admin answers them.')).toBeInTheDocument();
  });
});

describe('Approvals, asking and taking back', () => {
  const ASK = `POST ${ADMIN}/approvals`;

  it('lets anyone ask for something', async () => {
    const api = mockApi({ [`GET ${M}/approvals`]: pageOf([]), [ASK]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { dueDate: 'Enter a date' } } } });
    page(member);
    await userEvent.click(await screen.findByRole('button', { name: 'New request' }));
    const dialog = within(screen.getByRole('dialog'));
    await userEvent.click(dialog.getByRole('button', { name: 'Send request' }));
    expect(await dialog.findByText('Title is required')).toBeInTheDocument();
    await userEvent.type(dialog.getByLabelText(/^Title/), ' New chair ');
    await userEvent.type(dialog.getByLabelText(/^Summary/), 'Mine is broken');
    await userEvent.click(dialog.getByRole('button', { name: 'Send request' }));
    expect(await dialog.findByText('Enter a date')).toBeInTheDocument();
    api.set(ASK, { status: 201, body: laptop });
    await userEvent.click(dialog.getByRole('button', { name: 'Send request' }));
    expect(await screen.findByText('Request sent.')).toBeInTheDocument();
    expect(api.to(ASK)[1]?.body).toEqual({ values: { title: 'New chair', type: 'other', summary: 'Mine is broken' } });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'New request' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('takes back an own request that waits', async () => {
    const own = record({ title: 'New chair', type: 'purchase', status: 'pending', requestedBy: 'asha@acme.com' }, { id: 'a9', version: 3 });
    const gone = { ...own, values: { ...own.values, status: 'withdrawn' } };
    const BACK = `POST ${ADMIN}/approvals/a9/withdraw`;
    const api = mockApi({ [`GET ${M}/approvals`]: (c: { query: URLSearchParams }) => pageOf([c.query.get('f.status') === 'withdrawn' ? gone : own]), [BACK]: gone });
    page(member);
    await userEvent.click(await screen.findByRole('row', { name: 'Open New chair' }));
    expect(screen.queryByText(/You cannot approve your own request/)).not.toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Take it back' }));
    expect(await screen.findByText('Request taken back.')).toBeInTheDocument();
    expect(api.to(BACK)[0]?.body).toEqual({ version: 3 });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Taken back' }));
    await waitFor(() => expect(within(screen.getByRole('row', { name: 'Open New chair' })).getByText('Taken back')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('row', { name: 'Open New chair' }));
    expect(within(screen.getByRole('dialog')).queryByText('Reviewed by')).not.toBeInTheDocument();
  });
});

describe('Approvals, changes of access', () => {
  const asked = { title: 'Remove Ravi', type: 'access', status: 'pending', requestedBy: 'hr@acme.com', sourcePortal: 'hr', subjectName: 'Ravi', subjectEmail: 'ravi@acme.com', accessAction: 'remove', dueDate: '2027-01-03' };
  const DECIDE = `POST ${ADMIN}/approvals/c1/decide`;
  const open = async (values: Record<string, unknown>, session = owner, more = {}) => {
    const approval = record(values, { id: 'c1', version: 4 });
    const api = mockApi({ [`GET ${M}/approvals`]: pageOf([approval]), [DECIDE]: approval, ...more });
    const shown = page(session);
    await userEvent.click(await screen.findByRole('row', { name: `Open ${String(values.title)}` }));
    return { api, dialog: within(screen.getByRole('dialog')), close: shown.unmount };
  };

  it('says what approving does, and when', async () => {
    const later = await open(asked);
    expect(later.dialog.getByText('Remove')).toBeInTheDocument();
    expect(later.dialog.getByText(/^When you approve it, their access changes on .*2027/)).toBeInTheDocument();
    expect(later.dialog.queryByText('Due')).not.toBeInTheDocument();
    await userEvent.click(later.dialog.getByRole('button', { name: 'Approve request' }));
    await waitFor(() => expect(later.api.to(DECIDE)).toHaveLength(1));
    later.close();
    const now = await open({ ...asked, title: 'Invite Ravi', accessAction: 'invite', accessRole: 'member', accessPortals: ['crm', 'hr'], dueDate: undefined });
    for (const text of ['Invite', 'Member', 'CRM, HR', 'As soon as it is approved', 'When you approve it, their access changes right away.']) {
      expect(now.dialog.getByText(text)).toBeInTheDocument();
    }
  });

  it('lets nobody decide about their own access', async () => {
    const { dialog } = await open({ ...asked, subjectEmail: 'Owner@acme.com' });
    expect(dialog.getByText('This request is about your own access. Another owner or admin has to decide it.')).toBeInTheDocument();
    expect(dialog.queryByRole('button', { name: 'Approve request' })).not.toBeInTheDocument();
  });

  it.each([
    ['planned', undefined, /^Their access changes in a few minutes\.$/],
    ['asked', undefined, /^Their access is being changed\.$/],
    ['done', 'It was so already.', /^Their access was changed\. It was so already\.$/],
    ['refused', 'The organization needs at least one owner.', /^Their access was not changed\. The organization needs/],
    ['cancelled', 'Stays after all', /^This change was taken back\..*Stays after all$/],
  ])('shows what became of it: %s', async (accessStatus, accessAnswer, says) => {
    const { dialog } = await open({ ...asked, status: 'approved', accessStatus, accessAnswer, dueDate: undefined }, member);
    expect(dialog.getByText(says)).toBeInTheDocument();
    expect(dialog.queryByRole('button', { name: 'Take this change back' })).not.toBeInTheDocument();
  });

  it('takes a planned change back, with a reason', async () => {
    const BACK = `POST ${ADMIN}/approvals/c1/cancel-access`;
    const { api, dialog } = await open({ ...asked, status: 'approved', accessStatus: 'planned' }, owner, { [BACK]: record(asked, { id: 'c1' }) });
    expect(dialog.getByText(/^Their access changes on .*2027/)).toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Take this change back' }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(screen.getByRole('button', { name: 'Take this change back' }));
    await userEvent.click(screen.getByRole('button', { name: 'Take it back' }));
    expect(api.to(BACK)).toHaveLength(0);
    await userEvent.type(screen.getByLabelText(/Reason/), 'Stays after all');
    await userEvent.click(screen.getByRole('button', { name: 'Take it back' }));
    expect(await screen.findByText('Change taken back.')).toBeInTheDocument();
    expect(api.to(BACK)[0]?.body).toEqual({ reason: 'Stays after all' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});

describe('Approvals, more cases', () => {
  const reviewed = record(
    {
      title: 'Conference trip', type: 'expense', status: 'approved', requestedBy: 'ravi@acme.com', sourcePortal: 'hr', subjectName: 'Ravi', subjectEmail: 'ravi@acme.com',
      dueDate: '2026-04-10', reviewedBy: 'owner@acme.com', reviewedAt: '2026-04-02T10:00:00Z', reviewNotes: 'Enjoy', summary: 'Two days in Pune',
      details: 'Hotel: Taj\nbring receipts', attachment: { id: 'f1', name: 'quote.pdf', mime: 'application/pdf', size: 10 },
    },
    { id: 'a4' },
  );
  const trip = record({ title: 'Trip to Pune', status: 'pending', sourcePortal: 'hr', link: '/o/acme/requests/t1' }, { id: 'a8' });
  const odd = record({ title: 'Odd one', type: 'travel', status: 'parked' }, { id: 'a5', createdBy: 'system@acme.com' });
  const blank = record({ title: 'No status', subjectEmail: 'x@acme.com' }, { id: 'a6' });

  it('shows a failed list', async () => {
    mockApi({ [`GET ${M}/approvals`]: { status: 500, body: { error: 'Approvals are down' } } });
    page();
    expect(await screen.findByText('Approvals are down')).toBeInTheDocument();
  });

  it('shows everything about a reviewed request, and closes it', async () => {
    mockApi({ [`GET ${M}/approvals`]: pageOf([reviewed]) });
    page();
    const row = await screen.findByRole('row', { name: 'Open Conference trip' });
    expect(within(row).getByText('Expense')).toBeInTheDocument();
    expect(within(row).getByText('Approved')).toBeInTheDocument();
    await userEvent.click(row);
    const dialog = screen.getByRole('dialog');
    for (const t of ['Ravi · ravi@acme.com', 'Two days in Pune', 'Taj', 'bring receipts', 'Note', 'Enjoy', 'owner@acme.com', 'Reviewed on', 'Due']) {
      expect(within(dialog).getByText(t)).toBeInTheDocument();
    }
    expect(within(dialog).getByRole('link', { name: 'quote.pdf' })).toHaveAttribute('href', expect.stringContaining('f1'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('leads to the page of the portal that asked', async () => {
    mockApi({ [`GET ${M}/approvals`]: pageOf([trip]) });
    page();
    await userEvent.click(await screen.findByRole('row', { name: 'Open Trip to Pune' }));
    const dialog = within(screen.getByRole('dialog'));
    expect(dialog.getByText('From portal')).toBeInTheDocument();
    expect(dialog.getByRole('link', { name: 'Open it in HR' })).toHaveAttribute('href', expect.stringMatching(/^https:.*\/o\/acme\/requests\/t1$/));
  });

  it('shows a denial note as a warning', async () => {
    mockApi({ [`GET ${M}/approvals`]: pageOf([denied, record({ title: 'Quiet denial', status: 'denied' }, { id: 'a7' })]) });
    page();
    await userEvent.click(await screen.findByRole('row', { name: 'Open Old request' }));
    expect(within(screen.getByRole('dialog')).getByRole('alert')).toHaveTextContent('Over budget');
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Close' }));
    await userEvent.click(screen.getByRole('row', { name: 'Open Quiet denial' }));
    expect(within(screen.getByRole('dialog')).queryByRole('alert')).not.toBeInTheDocument();
  });

  it('shows unknown types and statuses as they are, and who made the record', async () => {
    mockApi({ [`GET ${M}/approvals`]: pageOf([odd, blank]) });
    page();
    const row = await screen.findByRole('row', { name: 'Open Odd one' });
    expect(within(row).getByText('travel')).toBeInTheDocument();
    expect(within(row).getByText('parked')).toBeInTheDocument();
    expect(within(row).getByText('system@acme.com')).toBeInTheDocument();
    const blankRow = screen.getByRole('row', { name: 'Open No status' });
    expect(within(blankRow).getByText('Pending')).toBeInTheDocument();
    await userEvent.click(row);
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('travel')).toBeInTheDocument();
    expect(within(dialog).getByText('system@acme.com')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    await userEvent.click(screen.getByRole('row', { name: 'Open No status' }));
    expect(within(screen.getByRole('dialog')).getByText('x@acme.com')).toBeInTheDocument();
    expect(within(screen.getByRole('dialog')).getByRole('button', { name: 'Approve request' })).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });
});
