import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { definition, grievance, LEGAL, M, member, owner, page } from './fixtures.ts';
import { GrievanceDetail, GrievanceForm, Grievances } from './Grievances.tsx';
import { phoneOk } from './schemas.ts';

describe('Grievances', () => {
  it('accepts phone numbers of 7 to 15 digits', () => {
    expect(phoneOk('+91 98765-43210')).toBe(true);
    expect(phoneOk('12345')).toBe(false);
    expect(phoneOk('98765abc')).toBe(false);
  });

  it('lists tickets by status', async () => {
    mockApi({ [`GET ${M}/grievances`]: page([grievance]) });
    renderPage(<Grievances title="Grievances" />, { definition, session: member });
    expect(await screen.findByText('Refund')).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'All tickets' })).toBeInTheDocument();
  });

  it('checks a grievance like the public form and logs it', async () => {
    const onSaved = vi.fn();
    const api = mockApi({ [`POST ${LEGAL}/grievances`]: grievance });
    renderPage(<GrievanceForm onClose={() => {}} onSaved={onSaved} />, { definition, session: member });
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Log grievance' }));
    expect(await within(dialog).findByText('Name is required')).toBeInTheDocument();
    expect(within(dialog).getByText('Email is required')).toBeInTheDocument();
    expect(within(dialog).getByText('Subject is required')).toBeInTheDocument();
    expect(within(dialog).getByText('Please describe your grievance')).toBeInTheDocument();
    // By email, the phone may be left out; otherwise it is required.
    expect(within(dialog).queryByText('Phone is required')).not.toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Name'), 'Ravi');
    await userEvent.type(within(dialog).getByLabelText('Email'), 'ravi@x.com');
    await userEvent.type(within(dialog).getByLabelText('Phone'), '123');
    await userEvent.type(within(dialog).getByLabelText('Subject'), 'Refund');
    await userEvent.type(within(dialog).getByLabelText('Description'), 'No refund yet');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Log grievance' }));
    expect(await within(dialog).findByText('Enter a valid phone number')).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText('Phone'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Log grievance' }));
    await waitFor(() => expect(onSaved).toHaveBeenCalledWith(grievance));
    expect(api.to(`POST ${LEGAL}/grievances`)[0]?.body).toMatchObject({ name: 'Ravi', email: 'ravi@x.com', phone: '', subject: 'Refund', raisedVia: 'email' });
  });

  it('lets an owner close a grievance with its resolution', async () => {
    const closed = record({ ...grievance.values, status: 'resolved', resolution: 'Refunded', handledBy: 'boss@acme.com', resolvedAt: '2026-12-01T10:00:00Z' }, { id: 'g1', version: 2 });
    const api = mockApi({ [`POST ${LEGAL}/grievances/g1/status`]: closed });
    const onChanged = vi.fn();
    renderPage(<GrievanceDetail grievance={grievance} onClose={() => {}} onChanged={onChanged} />, { definition, session: owner });
    await userEvent.click(screen.getByRole('button', { name: 'Update status' }));
    const form = screen.getAllByRole('dialog').at(-1)!;
    await userEvent.click(within(form).getByLabelText('Status'));
    await userEvent.click(await screen.findByRole('option', { name: 'Resolved' }));
    await userEvent.type(within(form).getByLabelText('Resolution'), 'Refunded');
    await userEvent.click(within(form).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(onChanged).toHaveBeenCalledWith(closed));
    expect(api.to(`POST ${LEGAL}/grievances/g1/status`)[0]?.body).toEqual({ status: 'resolved', resolution: 'Refunded', version: 1 });
    expect(await screen.findByText('boss@acme.com')).toBeInTheDocument();
  });

  it('does not let a member change the status', () => {
    mockApi({});
    renderPage(<GrievanceDetail grievance={grievance} onClose={() => {}} onChanged={() => {}} />, { definition, session: member });
    expect(screen.queryByRole('button', { name: 'Update status' })).not.toBeInTheDocument();
    expect(screen.getByText("Only owners and admins can change a grievance's status.")).toBeInTheDocument();
  });
});

describe('Grievances, more', () => {
  it('logs a grievance from the list, opens it, updates it there and closes it', async () => {
    const inReview = record({ ...grievance.values, status: 'in-review' }, { id: 'g1', version: 2 });
    const api = mockApi({ [`GET ${M}/grievances`]: page([grievance]), [`POST ${LEGAL}/grievances`]: grievance, [`POST ${LEGAL}/grievances/g1/status`]: inReview });
    renderPage(<Grievances title="Grievances" />, { definition, session: owner });
    await userEvent.click(await screen.findByRole('button', { name: 'Log grievance' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Log grievance' }));
    const form = screen.getByRole('dialog');
    expect(within(form).getByText('Optional for grievances that came by email.')).toBeInTheDocument();
    await userEvent.click(within(form).getByRole('combobox', { name: /Raised via/ }));
    await userEvent.click(await screen.findByText('App', { selector: 'li' }));
    expect(within(form).queryByText('Optional for grievances that came by email.')).not.toBeInTheDocument();
    fireEvent.change(within(form).getByLabelText('Name'), { target: { value: 'Ravi' } });
    fireEvent.change(within(form).getByLabelText('Email'), { target: { value: 'ravi@x.com' } });
    fireEvent.change(within(form).getByLabelText('Phone'), { target: { value: '9876543210' } });
    fireEvent.change(within(form).getByLabelText('Subject'), { target: { value: 'Refund' } });
    fireEvent.change(within(form).getByLabelText('Description'), { target: { value: 'No refund yet' } });
    await userEvent.click(within(form).getByRole('button', { name: 'Log grievance' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${LEGAL}/grievances`)[0]?.body).toMatchObject({ raisedVia: 'app', phone: '9876543210' });
    await userEvent.click(screen.getByText('Refund'));
    await userEvent.click(await screen.findByRole('button', { name: 'Update status' }));
    await userEvent.click(within(screen.getAllByRole('dialog').at(-1)!).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`POST ${LEGAL}/grievances/g1/status`)).toHaveLength(1));
    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('shows a bare ticket with dashes, refuses a long resolution and can be cancelled', async () => {
    const bare = record({ subject: 'Bare' }, { id: 'g2', version: 1 });
    const api = mockApi({});
    renderPage(<GrievanceDetail grievance={bare} onClose={() => {}} onChanged={() => {}} />, { definition, session: owner });
    expect(screen.getAllByText('—').length).toBeGreaterThanOrEqual(7);
    await userEvent.click(screen.getByRole('button', { name: 'Update status' }));
    let form = screen.getAllByRole('dialog').at(-1)!;
    expect(within(form).getByText('Received')).toBeInTheDocument();
    await userEvent.click(within(form).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    await userEvent.click(screen.getByRole('button', { name: 'Update status' }));
    form = screen.getAllByRole('dialog').at(-1)!;
    fireEvent.change(within(form).getByLabelText('Resolution'), { target: { value: 'x'.repeat(5001) } });
    await userEvent.click(within(form).getByRole('button', { name: 'Save' }));
    expect(await within(form).findByText('At most 5000 characters')).toBeInTheDocument();
    expect(api.calls).toHaveLength(0);
  });
});
