/** Bank changes beyond the main paths: unnamed employees, ordering by date, decisions without a note, failed reveals. */
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { HR, M, admin, page } from '../fixtures.ts';
import { BankRequests } from './BankRequests.tsx';

const older = record({ employee: 'meera@acme.com', accountNumber: '111122223333', status: 'approved', decidedBy: 'asha@acme.com' }, { id: 'b3', createdAt: '2026-12-01T09:00:00Z' });
const newer = record({ employee: 'dev@acme.com', employeeName: 'Dev Patel', accountNumber: '444455556666', status: 'rejected' }, { id: 'b4', createdAt: '2026-12-05T09:00:00Z' });
const waiting = record({ employee: 'ravi@acme.com', accountNumber: '777788889999', status: 'pending' }, { id: 'b5', createdAt: '2026-12-03T09:00:00Z' });
const open = (path = '/o/acme') => renderPage(<BankRequests title="Bank changes" />, { ...admin, path });

describe('Bank changes, more', () => {
  it('lists waiting changes first, then the newest, and names an employee by email when the name is missing', async () => {
    mockApi({ [`GET ${M('bank-requests')}`]: page([older, newer, waiting]), [`GET ${M('employees')}`]: page([]) });
    open();
    const rows = await screen.findAllByRole('row');
    expect(within(rows[1]!).getByText('ravi@acme.com')).toBeInTheDocument();
    expect(within(rows[2]!).getByText('Dev Patel')).toBeInTheDocument();
    expect(within(rows[3]!).getByText('meera@acme.com')).toBeInTheDocument();
  });

  it('shows a decision without a note, and goes back to the list', async () => {
    mockApi({ [`GET ${M('bank-requests')}`]: page([older]), [`GET ${M('employees')}`]: page([]) });
    open('/o/acme?request=b3');
    expect(await screen.findByRole('heading', { name: 'meera@acme.com' })).toBeInTheDocument();
    expect(screen.getByText('Decided by asha@acme.com.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Approve' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'All bank changes' }));
    expect(await screen.findByRole('table')).toBeInTheDocument();
  });

  it('closes the decision form without deciding, and shows why a reveal failed', async () => {
    const api = mockApi({
      [`GET ${M('bank-requests')}`]: page([waiting]), [`GET ${M('employees')}`]: page([]),
      [`POST ${HR}/bank-requests/b5/reveal`]: { status: 403, body: { error: 'Revealing is turned off for this organization' } },
    });
    open('/o/acme?request=b5');
    await userEvent.click(await screen.findByRole('button', { name: 'Decline' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${HR}/bank-requests/b5/decision`)).toHaveLength(0);
    await userEvent.click(screen.getByRole('button', { name: 'Reveal' }));
    expect(await screen.findByText('Revealing is turned off for this organization')).toBeInTheDocument();
    expect(screen.getByText('••••9999')).toBeInTheDocument();
  });

  it('searches, filters by status and turns pages', async () => {
    const api = mockApi({ [`GET ${M('bank-requests')}`]: { ...page([older]), total: 51 } });
    open('/o/acme?status=approved');
    const last = () => api.to(`GET ${M('bank-requests')}`).at(-1)!.query;
    await userEvent.click(await screen.findByRole('button', { name: 'Go to next page' }));
    await vi.waitFor(() => expect([last().get('f.status'), last().get('page')]).toEqual(['approved', '2']));
    await userEvent.click(screen.getByLabelText('Status'));
    await userEvent.click(screen.getByRole('option', { name: 'All' }));
    await vi.waitFor(() => expect([last().get('f.status'), last().get('page')]).toEqual([null, '1']));
    await userEvent.click(await screen.findByRole('combobox', { name: 'Status' }));
    await userEvent.click(screen.getByRole('option', { name: 'Declined' }));
    await vi.waitFor(() => expect(last().get('f.status')).toBe('rejected'));
    api.set(`GET ${M('bank-requests')}`, page([]));
    await userEvent.type(screen.getByLabelText('Search by employee'), 'dev');
    await vi.waitFor(() => expect(last().get('q')).toBe('dev'));
    expect(await screen.findByText('No bank change matches.')).toBeInTheDocument();
  });

  it('opens a change from a link when it is not on the first page', async () => {
    mockApi({ [`GET ${M('bank-requests')}`]: page([]), [`GET ${M('bank-requests')}/b5`]: waiting, [`GET ${M('employees')}`]: page([]) });
    open('/o/acme?request=b5');
    expect(await screen.findByRole('heading', { name: 'ravi@acme.com' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'All bank changes' }));
    expect(await screen.findByText('No salary-account changes have been asked for.')).toBeInTheDocument();
  });

  it('says when a linked change is gone, and goes back', async () => {
    mockApi({ [`GET ${M('bank-requests')}`]: page([]), [`GET ${M('bank-requests')}/b9`]: { status: 404, body: { error: 'No such record' } } });
    open('/o/acme?request=b9');
    expect(await screen.findByText('No such record')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'All bank changes' }));
    expect(await screen.findByText('No salary-account changes have been asked for.')).toBeInTheDocument();
  });
});
