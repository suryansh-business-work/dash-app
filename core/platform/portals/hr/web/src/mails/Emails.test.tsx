import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { admin, asha, HR, M, member, page, ravi } from '../fixtures.ts';
import { Emails } from './Emails.tsx';

const mail = { id: 'm1', employee: 'e1', name: 'Asha Rao', to: 'asha@acme.com', kind: 'payslip', subject: 'Your payslip', text: '', status: 'failed', error: 'No such mailbox', by: 'hr@acme.com', at: '2026-12-01T10:00:00Z', sentAt: null };
const LATE = { timeout: 10_000 };

describe('Emails', () => {
  it('writes to people after a question, and says who got none', async () => {
    const api = mockApi({
      [`GET ${M('employees')}`]: page([asha, ravi]), [`GET ${HR}/mails`]: { items: [mail] },
      [`POST ${HR}/mails`]: { queued: 1, skipped: [{ name: 'Ravi Kumar', why: 'no personal address' }], failed: [] },
    });
    renderPage(<Emails title="Emails" />, admin);
    const sent = within(await screen.findByRole('table', { name: 'Sent emails' }));
    expect(sent.getByText('Not sent')).toBeInTheDocument();
    expect(sent.getByText('No such mailbox')).toBeInTheDocument();
    const send = () => userEvent.click(screen.getByRole('button', { name: 'Send the email' }));
    await send();
    expect(await screen.findByText('Choose at least one person.')).toBeInTheDocument();
    const pick = async (name: string) => {
      await userEvent.click(screen.getByRole('combobox', { name: /^To/ }));
      await userEvent.click(await screen.findByRole('option', { name }));
    };
    await pick('Asha Rao (asha@acme.com)');
    await userEvent.type(screen.getByRole('textbox', { name: /^Subject/ }), 'Office move');
    await userEvent.type(screen.getByRole('textbox', { name: /^Message/ }), 'We move on Monday.');
    await userEvent.click(screen.getByRole('switch', { name: 'To their personal address' }));
    await send();
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Email 1 person?' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await pick('Ravi Kumar (ravi@acme.com)');
    await send();
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Email 2 people?' })).getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('No email for Ravi Kumar (no personal address).', undefined, LATE)).toBeInTheDocument();
    expect(api.to(`POST ${HR}/mails`).map((c) => c.body)).toEqual([{ employees: ['e1', 'e2'], subject: 'Office move', message: 'We move on Monday.', personal: true }]);
    expect(screen.getByRole('textbox', { name: /^Subject/ })).toHaveValue('');
    await waitFor(() => expect(api.to(`GET ${HR}/mails`)).toHaveLength(2));
  }, 40_000);

  it('is only for HR', () => {
    mockApi({});
    renderPage(<Emails title="Emails" />, member);
    expect(screen.getByText(/Only HR managers/)).toBeInTheDocument();
  });
});
