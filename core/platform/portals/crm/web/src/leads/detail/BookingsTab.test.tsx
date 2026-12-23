import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { CRM, definition, member } from '../../fixtures.ts';
import { BookingsTab } from './BookingsTab.tsx';

const visit = (over: Record<string, unknown>) => ({ id: 'b1', number: 'B-1', what: 'Intro call', kind: 'service', startsAt: '2999-01-01T10:00:00Z', status: 'confirmed', guests: 1, result: '', resultNote: '', decidedBy: '', ...over });
const show = (reply: unknown) => {
  mockApi({ [`GET ${CRM}/leads/l1/visits`]: reply });
  renderPage(<BookingsTab leadId="l1" />, { session: member, definition });
};

describe('Bookings tab', () => {
  it('lists the meetings with their status and result', async () => {
    show({ total: 4, upcoming: 1, items: [
      visit({}),
      visit({ id: 'b2', number: 'B-2', what: '', status: 'completed', guests: 2, result: 'approved', decidedBy: 'boss@acme.com', resultNote: 'Good fit' }),
      visit({ id: 'b3', number: 'B-3', status: 'cancelled', startsAt: '', result: 'denied' }),
      visit({ id: 'b4', number: 'B-4', status: 'waiting-list', result: 'later', guests: 3 }),
    ] });
    expect(await screen.findAllByRole('heading', { name: 'Intro call' })).toHaveLength(3);
    expect(screen.getByText('Still to come')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Booking' })).toBeInTheDocument();
    expect(screen.getByText(/· 1 person · B-1$/)).toBeInTheDocument();
    expect(screen.getByText(/· 2 people · B-2$/)).toBeInTheDocument();
    expect(screen.getByText(/^No time · /)).toBeInTheDocument();
    expect(screen.getByText('Result: Approved')).toBeInTheDocument();
    expect(screen.getByText('By boss@acme.com')).toBeInTheDocument();
    expect(screen.getByText('Good fit')).toBeInTheDocument();
    expect(screen.getByText('Result: Denied')).toBeInTheDocument();
    expect(screen.getByText('Waiting list')).toBeInTheDocument();
    expect(screen.getByText('Result: Later')).toBeInTheDocument();
  });

  it('says when nothing was booked', async () => {
    show({ total: 0, upcoming: 0, items: [] });
    expect(await screen.findByText(/^No bookings yet/)).toBeInTheDocument();
  });

  it('shows a problem it can retry', async () => {
    mockApi({ [`GET ${CRM}/leads/l1/visits`]: { status: 500, body: { error: 'Broken' } } });
    renderPage(<BookingsTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('Broken')).toBeInTheDocument();
  });
});
