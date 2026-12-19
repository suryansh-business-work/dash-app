import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { AppealDetail, AppealForm, Appeals } from './Appeals.tsx';
import { appeal, definition, LEGAL, M, member, owner, page } from './fixtures.ts';

describe('Appeals', () => {
  it('lists appeals and says when there are none', async () => {
    mockApi({ [`GET ${M}/appeals`]: page([]) });
    renderPage(<Appeals title="Appeals" />, { definition, session: member });
    expect(await screen.findByText('No appeals yet.')).toBeInTheDocument();
  });

  it('checks an appeal and logs the points as taken away', async () => {
    const onSaved = vi.fn();
    const api = mockApi({ [`POST ${LEGAL}/appeals`]: appeal });
    renderPage(<AppealForm onClose={() => {}} onSaved={onSaved} />, { definition, session: member });
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Log appeal' }));
    expect(await within(dialog).findByText('Say what is being appealed')).toBeInTheDocument();
    expect(within(dialog).getByText('Pick a reason for the appeal')).toBeInTheDocument();
    expect(within(dialog).getByText('Tell us why in a few words')).toBeInTheDocument();
    expect(within(dialog).getByText('Email is required')).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText('What is being appealed'), { target: { value: 'Late cancellation' } });
    fireEvent.change(within(dialog).getByLabelText('Email'), { target: { value: 'c@x.com' } });
    fireEvent.change(within(dialog).getByLabelText('Points taken away'), { target: { value: '5' } });
    await userEvent.click(within(dialog).getByRole('combobox', { name: /Appeal reason/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'This is a mistake' }));
    fireEvent.change(within(dialog).getByLabelText('Why it should be reversed'), { target: { value: 'I cancelled in time' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Log appeal' }));
    await waitFor(() => expect(onSaved).toHaveBeenCalledWith(appeal));
    expect(api.to(`POST ${LEGAL}/appeals`)[0]?.body).toMatchObject({
      subject: 'Late cancellation', appellantEmail: 'c@x.com', action: 'deduction', points: -5, reason: 'incorrect', message: 'I cancelled in time', actionDate: null,
    });
  });

  it('keeps the message under 1000 characters', async () => {
    mockApi({});
    renderPage(<AppealForm onClose={() => {}} onSaved={() => {}} />, { definition, session: member });
    const dialog = screen.getByRole('dialog');
    const message = within(dialog).getByLabelText('Why it should be reversed');
    await userEvent.click(message);
    await userEvent.paste('x'.repeat(1001));
    expect(within(dialog).getByText('-1 characters left')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Log appeal' }));
    expect(await within(dialog).findByText('Please keep it under 1000 characters')).toBeInTheDocument();
  });

  it('needs a reason to deny and decides once', async () => {
    const denied = record({ ...appeal.values, status: 'denied', decisionNote: 'Cancelled after the cut-off', decidedBy: 'boss@acme.com', decidedAt: '2026-12-01T10:00:00Z' }, { id: 'ap1', version: 2 });
    const api = mockApi({ [`POST ${LEGAL}/appeals/ap1/decide`]: denied });
    const onChanged = vi.fn();
    renderPage(<AppealDetail appeal={appeal} onClose={() => {}} onChanged={onChanged} />, { definition, session: owner });
    await userEvent.click(screen.getByRole('button', { name: 'Decide' }));
    const form = screen.getAllByRole('dialog').at(-1)!;
    await userEvent.click(within(form).getByLabelText('Deny'));
    await userEvent.click(within(form).getByRole('button', { name: 'Deny appeal' }));
    expect(await within(form).findByText('Say why the appeal is denied')).toBeInTheDocument();
    await userEvent.type(within(form).getByLabelText('Why it is denied'), 'Cancelled after the cut-off');
    await userEvent.click(within(form).getByRole('button', { name: 'Deny appeal' }));
    await waitFor(() => expect(onChanged).toHaveBeenCalledWith(denied));
    expect(api.to(`POST ${LEGAL}/appeals/ap1/decide`)[0]?.body).toEqual({ decision: 'deny', note: 'Cancelled after the cut-off' });
    expect(await screen.findByText(/Denied by boss@acme.com/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Decide' })).not.toBeInTheDocument();
  });

  it('shows the server’s answer when someone decided first', async () => {
    mockApi({ [`POST ${LEGAL}/appeals/ap1/decide`]: { status: 409, body: { error: 'This appeal has already been decided' } } });
    renderPage(<AppealDetail appeal={appeal} onClose={() => {}} onChanged={() => {}} />, { definition, session: owner });
    await userEvent.click(screen.getByRole('button', { name: 'Decide' }));
    const form = screen.getAllByRole('dialog').at(-1)!;
    await userEvent.click(within(form).getByRole('button', { name: 'Accept appeal' }));
    expect(await within(form).findByText('This appeal has already been decided')).toBeInTheDocument();
  });

  it('does not let a member decide', () => {
    mockApi({});
    renderPage(<AppealDetail appeal={appeal} onClose={() => {}} onChanged={() => {}} />, { definition, session: member });
    expect(screen.queryByRole('button', { name: 'Decide' })).not.toBeInTheDocument();
    expect(screen.getByText('Only owners and admins decide appeals.')).toBeInTheDocument();
  });
});

describe('Appeals, more', () => {
  it('logs an appeal from the list, opens it, decides it there and closes it', async () => {
    const accepted = record({ ...appeal.values, status: 'accepted' }, { id: 'ap1', version: 2 });
    const api = mockApi({ [`GET ${M}/appeals`]: page([appeal]), [`POST ${LEGAL}/appeals`]: appeal, [`POST ${LEGAL}/appeals/ap1/decide`]: accepted });
    renderPage(<Appeals title="Appeals" />, { definition, session: owner });
    await userEvent.click(await screen.findByRole('button', { name: 'Log appeal' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Log appeal' }));
    const form = screen.getByRole('dialog');
    fireEvent.change(within(form).getByLabelText('What is being appealed'), { target: { value: 'Suspended' } });
    fireEvent.change(within(form).getByLabelText('Email'), { target: { value: 'c@x.com' } });
    fireEvent.change(within(form).getByLabelText('Account'), { target: { value: 'ACC-9' } });
    fireEvent.change(within(form).getByLabelText('Date of the action'), { target: { value: '2026-11-30' } });
    fireEvent.change(within(form).getByLabelText('Why it should be reversed'), { target: { value: 'Wrong person' } });
    await userEvent.click(within(form).getByText('Customer'));
    await userEvent.click(await screen.findByText('Partner', { selector: 'li' }));
    await userEvent.click(within(form).getByText('Points deduction'));
    await userEvent.click(await screen.findByText('Suspension', { selector: 'li' }));
    await userEvent.click(within(form).getByRole('combobox', { name: /Appeal reason/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'Something else' }));
    await userEvent.click(within(form).getByRole('button', { name: 'Log appeal' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${LEGAL}/appeals`)[0]?.body).toMatchObject({ accountType: 'partner', action: 'suspension', reason: 'other', points: null, actionDate: '2026-11-30', account: 'ACC-9' });
    await userEvent.click(screen.getByText('Late cancellation'));
    await userEvent.click(await screen.findByRole('button', { name: 'Decide' }));
    let decision = screen.getAllByRole('dialog').at(-1)!;
    expect(within(decision).getByLabelText('Note (optional)')).toBeInTheDocument();
    await userEvent.click(within(decision).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    await userEvent.click(screen.getByRole('button', { name: 'Decide' }));
    decision = screen.getAllByRole('dialog').at(-1)!;
    await userEvent.click(within(decision).getByRole('button', { name: 'Accept appeal' }));
    expect(await screen.findByText('Accepted by someone.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('shows a bare appeal with dashes and a full one with its account and date', async () => {
    mockApi({});
    const bare = record({ subject: 'Bare', status: 'pending' }, { id: 'ap2' });
    const { unmount } = renderPage(<AppealDetail appeal={bare} onClose={() => {}} onChanged={() => {}} />, { definition, session: member });
    expect(screen.getAllByText('—').length).toBeGreaterThanOrEqual(7);
    unmount();
    const full = record({ ...appeal.values, account: 'ACC-1', accountType: 'vendor', actionDate: '2026-11-30', remark: 'Late', status: 'accepted', decidedBy: 'boss@acme.com' }, { id: 'ap1' });
    renderPage(<AppealDetail appeal={full} onClose={() => {}} onChanged={() => {}} />, { definition, session: member });
    expect(screen.getByText('ACC-1 · Vendor')).toBeInTheDocument();
    expect(screen.getByText('-5')).toBeInTheDocument();
    expect(screen.getByText('Late')).toBeInTheDocument();
    expect(screen.getByText('Accepted by boss@acme.com.')).toBeInTheDocument();
  });
});
