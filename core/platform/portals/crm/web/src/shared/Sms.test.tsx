import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { CRM, definition, member } from '../fixtures.ts';
import { SmsButton } from './Sms.tsx';

vi.setConfig({ testTimeout: 30_000 });

const press = (name: string) => userEvent.click(screen.getByRole('button', { name }));

describe('one SMS', () => {
  it('goes to a lead, with words AI wrote', async () => {
    const api = mockApi({ [`POST ${CRM}/leads/l1/draft`]: { message: 'See you at 5' }, [`POST ${CRM}/leads/l1/sms`]: { ok: true } });
    const onSent = vi.fn();
    renderPage(<SmsButton module="leads" id="l1" name="Blue Cafe" numbers={['+91 1', '+91 2']} onSent={onSent} />, { session: member, definition });
    await press('SMS');
    await press('Send SMS');
    expect(await screen.findByText('Write the message')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Write with AI' })).toBeDisabled();
    await userEvent.type(screen.getByLabelText('What should it say?'), 'We meet');
    await press('Write with AI');
    expect(await screen.findByText(/^12 of 480 characters/)).toBeInTheDocument();
    await press('Send SMS');
    await waitFor(() => expect(onSent).toHaveBeenCalled());
    expect(api.to(`POST ${CRM}/leads/l1/sms`)[0]?.body).toEqual({ to: '+91 1', text: 'See you at 5' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('goes to a contact, and not without a number or against their wish', async () => {
    mockApi({});
    const show = (numbers: string[], reason?: string) => renderPage(<SmsButton module="contacts" id="p1" name="Asha" numbers={numbers} reason={reason} onSent={vi.fn()} />, { session: member, definition });
    const none = show([]);
    expect(screen.getByRole('button', { name: 'SMS' })).toBeDisabled();
    none.unmount();
    const no = show(['+91 1'], 'Asked not to be contacted.');
    expect(screen.getByRole('button', { name: 'SMS' })).toBeDisabled();
    no.unmount();
    show(['+91 1']);
    await press('SMS');
    expect(await screen.findByRole('dialog', { name: 'SMS to Asha' })).toBeInTheDocument();
    expect(screen.queryByLabelText('What should it say?')).not.toBeInTheDocument();
    await press('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});
