import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { ProofReading } from './desk.ts';
import { FailedPayments } from './FailedPayments.tsx';
import { admin, byStatus, definition, FIN, M, member } from './fixtures.ts';
import { ProofReader } from './ProofReader.tsx';

const path = `POST ${FIN}/failed-payments/f1/proof`;
const good: ProofReading = {
  outcome: 'paid', amount: { said: 640, currency: 'INR', expected: 640, match: 'yes' }, date: { said: '2026-12-08', expected: '2026-12-09', match: 'yes' },
  reference: { said: ['UTR 1', 'X2'], expected: ['PAY-1'], match: 'no' }, found: { id: 'p1', reference: 'PAY-7', status: 'success' }, pictures: 1, unread: [{ name: 'scan.pdf', why: 'This PDF has no text.' }],
};
const blank: ProofReading = {
  outcome: 'unclear', amount: { said: null, currency: '', expected: 5, match: 'unknown' }, date: { said: null, expected: null, match: 'unknown' },
  reference: { said: [], expected: [], match: 'unknown' }, found: null, pictures: 1, unread: [],
};
const read = () => userEvent.click(screen.getByRole('button', { name: 'Read it with AI' }));

describe('ProofReader', () => {
  it('shows what the proof says beside what is known here', async () => {
    mockApi({ [path]: good });
    renderPage(<ProofReader id="f1" />, { session: admin, definition });
    await read();
    const table = await screen.findByRole('table', { name: 'What the AI read' });
    expect(within(table).getByText('INR 640')).toBeInTheDocument();
    expect(within(table).getByText('UTR 1, X2')).toBeInTheDocument();
    expect(within(table).getByText('Does not fit')).toBeInTheDocument();
    expect(screen.getByText('The proof says it was paid.')).toBeInTheDocument();
    expect(screen.getByText(/has this reference: PAY-7/)).toBeInTheDocument();
    expect(screen.getByText('scan.pdf was not read. This PDF has no text.')).toBeInTheDocument();
  });

  it('says what it could not tell, and why the AI could not be asked', async () => {
    const api = mockApi({ [path]: blank });
    renderPage(<ProofReader id="f1" />, { session: admin, definition });
    await read();
    expect(await screen.findAllByText('Cannot tell')).toHaveLength(3);
    api.set(path, { ...good, amount: { ...good.amount, currency: '' }, found: null, unread: [] });
    await read();
    expect(await screen.findByText('640')).toBeInTheDocument();
    api.set(path, { status: 503, body: { error: 'AI is not available.' } });
    await read();
    expect(await screen.findByText('AI is not available.')).toBeInTheDocument();
  });

  it('is offered to who decides, on a case with a file', async () => {
    const open = record({ customer: 'Uma', amount: 80, status: 'open', evidence: [{ id: 'x', name: 'a.png', mime: 'image/png', size: 1 }] }, { id: 'f1' });
    mockApi({ [`GET ${M('failed-payments')}`]: byStatus({ open: [open] }) });
    const details = async () => userEvent.click(within(await screen.findByRole('table', { name: 'To review' })).getByRole('button', { name: 'Details' }));
    const { unmount } = renderPage(<FailedPayments title="Failed payments" />, { session: admin, definition });
    await details();
    expect(await screen.findByRole('button', { name: 'Read it with AI' })).toBeInTheDocument();
    unmount();
    renderPage(<FailedPayments title="Failed payments" />, { session: member, definition });
    await details();
    await screen.findByRole('dialog', { name: 'Uma' });
    expect(screen.queryByRole('button', { name: 'Read it with AI' })).not.toBeInTheDocument();
  });
});
