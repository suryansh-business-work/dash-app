import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { Bank } from './Bank.tsx';
import { meAnswer, member, ME } from './fixtures.ts';

const upload = vi.hoisted(() => vi.fn());
vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), uploadFile: upload }));

const proof = { key: 'acme/bank-changes/cheque.pdf', name: 'cheque.pdf', size: 1200, type: 'application/pdf' };
const pending = record({ accountName: 'Asha Rao', accountNumber: '•••• 9012', ifsc: 'ICIC0000001', status: 'pending' }, { id: 'b1' });
const page = () => renderPage(<Bank title="Bank account" />, { session: member });

describe('Bank account', () => {
  beforeEach(() => upload.mockReset());

  it('says so when HR has not added the record', async () => {
    mockApi({ [`GET ${ME}`]: meAnswer({ profile: null }), [`GET ${ME}/records/bank-changes`]: { items: [] } });
    page();
    expect(await screen.findByText('HR has not added your record yet')).toBeInTheDocument();
  });

  it('shows the account and holds a second change while one waits', async () => {
    mockApi({ [`GET ${ME}`]: meAnswer(), [`GET ${ME}/records/bank-changes`]: { items: [pending] } });
    page();
    expect(await screen.findByText('••••9012')).toBeInTheDocument();
    expect(await screen.findByText('Asha Rao · ••••9012')).toBeInTheDocument();
    expect(screen.getByText('You already have a bank change waiting for HR.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Change account' })).toBeDisabled();
  });

  it('checks the details and the proof before sending', async () => {
    mockApi({ [`GET ${ME}`]: meAnswer(), [`GET ${ME}/records/bank-changes`]: { items: [] } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Change account' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Account number'), '12ab');
    await userEvent.type(within(dialog).getByLabelText('IFSC'), 'hdfc1');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send to HR' }));
    expect(await within(dialog).findByText('Enter the name on the account')).toBeInTheDocument();
    expect(within(dialog).getByText('Account number is 6 to 18 digits')).toBeInTheDocument();
    expect(within(dialog).getByText('Enter a valid IFSC (e.g. HDFC0001234)')).toBeInTheDocument();
    expect(within(dialog).getByText('Upload a cancelled cheque or the first page of your passbook')).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText('Proof'), { target: { files: [new File(['x'], 'notes.txt', { type: 'text/plain' })] } });
    expect(await within(dialog).findByText('Upload the proof as an image or a PDF')).toBeInTheDocument();
    expect(upload).not.toHaveBeenCalled();
    const choose = vi.spyOn(within(dialog).getByLabelText('Proof'), 'click');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Upload proof (image or PDF)' }));
    expect(choose).toHaveBeenCalled();
  });

  it('uploads the proof and sends the change', async () => {
    upload.mockResolvedValue(proof);
    const api = mockApi({
      [`GET ${ME}`]: meAnswer(),
      [`GET ${ME}/records/bank-changes`]: { items: [] },
      [`POST ${ME}/bank-changes`]: { change: pending },
    });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Change account' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Name on the account'), 'Asha Rao');
    await userEvent.type(within(dialog).getByLabelText('Account number'), '123456789012');
    await userEvent.type(within(dialog).getByLabelText('Account number again'), '123456789013');
    await userEvent.type(within(dialog).getByLabelText('IFSC'), 'icic0000001');
    await userEvent.type(within(dialog).getByLabelText('Bank'), 'ICICI Bank');
    fireEvent.change(within(dialog).getByLabelText('Proof'), { target: { files: [new File(['%PDF'], 'cheque.pdf', { type: 'application/pdf' })] } });
    expect(await within(dialog).findByText('Proof: cheque.pdf')).toBeInTheDocument();
    expect(upload.mock.calls[0]?.[0]).toBe('acme');
    expect(upload.mock.calls[0]?.[2]).toEqual({ module: 'bank-changes', field: 'proof' });
    const again = within(dialog).getByLabelText('Account number again');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send to HR' }));
    expect(await within(dialog).findByText('The two account numbers are not the same')).toBeInTheDocument();
    expect(fireEvent.paste(again)).toBe(false);
    fireEvent.change(again, { target: { value: '123456789012' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send to HR' }));
    await screen.findByRole('button', { name: 'Change account' });
    expect(api.to(`POST ${ME}/bank-changes`)[0]?.body).toEqual({
      accountName: 'Asha Rao', accountNumber: '123456789012', confirmNumber: '123456789012', ifsc: 'ICIC0000001', bankName: 'ICICI Bank', reason: '', proof,
    });
  });
  it('shows a failed load with a retry', async () => {
    const api = mockApi({ [`GET ${ME}`]: { status: 500, body: { error: 'The server is down.' } }, [`GET ${ME}/records/bank-changes`]: { items: [] } });
    page();
    expect(await screen.findByText('The server is down.')).toBeInTheDocument();
    api.set(`GET ${ME}`, meAnswer());
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('••••9012')).toBeInTheDocument();
  });

  it('is read-only once the employment has ended, and says when HR has no account or the history failed', async () => {
    const { profile } = meAnswer();
    const values = { ...profile!.values, status: 'exited', bankAccountName: '', bankAccountMasked: '', ifsc: '', bankName: '' };
    mockApi({
      [`GET ${ME}`]: meAnswer({ profile: { ...profile!, values } }),
      [`GET ${ME}/records/bank-changes`]: { status: 500, body: { error: 'History is unavailable.' } },
    });
    page();
    expect(await screen.findByText('Your employment has ended, so your bank details are read-only.')).toBeInTheDocument();
    expect(screen.getByText('HR has no salary account for you yet.')).toBeInTheDocument();
    expect(await screen.findByText('History is unavailable.')).toBeInTheDocument();
    expect(screen.getByText('No changes yet.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Change account' })).toBeDisabled();
  });

  it('shows HR\'s note on a decided change, and a short account number as it is', async () => {
    const rejected = record({ accountName: 'Asha Rao', accountNumber: '9012', ifsc: 'ICIC0000001', status: 'rejected', hrNote: 'The cheque is unreadable' }, { id: 'b2' });
    mockApi({ [`GET ${ME}`]: meAnswer(), [`GET ${ME}/records/bank-changes`]: { items: [rejected] } });
    page();
    expect(await screen.findByText('Asha Rao · 9012')).toBeInTheDocument();
    expect(screen.getByText('Rejected')).toBeInTheDocument();
    expect(screen.getByText('HR: The cheque is unreadable')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Change account' })).toBeEnabled();
  });

  it('shows a failed upload, ignores an empty pick, and closes without sending', async () => {
    upload.mockRejectedValueOnce(new Error('The file is too large.'));
    const api = mockApi({ [`GET ${ME}`]: meAnswer(), [`GET ${ME}/records/bank-changes`]: { items: [] } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Change account' }));
    const dialog = screen.getByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText('Proof'), { target: { files: [] } });
    expect(upload).not.toHaveBeenCalled();
    fireEvent.change(within(dialog).getByLabelText('Proof'), { target: { files: [new File(['img'], 'cheque.png', { type: 'image/png' })] } });
    expect(await within(dialog).findByText('The file is too large.')).toBeInTheDocument();
    expect(within(dialog).getByText('Upload proof (image or PDF)')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${ME}/bank-changes`)).toHaveLength(0);
  });

  it('withdraws a change that still waits', async () => {
    const api = mockApi({ [`GET ${ME}`]: meAnswer(), [`GET ${ME}/records/bank-changes`]: { items: [pending] }, [`POST ${ME}/bank-changes/${pending.id}/withdraw`]: { change: pending } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Withdraw' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Withdraw' }));
    api.set(`GET ${ME}/records/bank-changes`, { items: [{ ...pending, values: { ...pending.values, status: 'withdrawn' } }] });
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Withdraw' }));
    expect(await screen.findByText('Withdrawn')).toBeInTheDocument();
    expect(api.to(`POST ${ME}/bank-changes/${pending.id}/withdraw`)).toHaveLength(1);
  });
});
