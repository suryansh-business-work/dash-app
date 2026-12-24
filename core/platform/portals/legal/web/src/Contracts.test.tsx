import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { Contracts, ContractView, LOCKED } from './Contracts.tsx';
import { definition, LEGAL, lease, M, member, page, unasked } from './fixtures.ts';
import { fakeCanvas, fakePictures, png } from './testkit.tsx';

const upload = vi.hoisted(() => vi.fn());
vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), uploadFile: upload, RichTextEditor: (await import('./testkit.tsx')).PlainEditor }));

const list = () => renderPage(<Contracts title="Contracts" />, { definition, session: member });
const view = (c = lease, onChanged = vi.fn()) => {
  renderPage(<ContractView contract={c} onClose={() => {}} onChanged={onChanged} />, { definition, session: member });
  return onChanged;
};

describe('Contracts', () => {
  it('lists contracts with their status', async () => {
    mockApi({ [`GET ${M}/contracts`]: page([lease]) });
    list();
    expect(await screen.findByText('Office lease')).toBeInTheDocument();
    expect(screen.getByText('Landlord LLP')).toBeInTheDocument();
  });

  it('opens the contract in the address, or says it is gone', async () => {
    const api = mockApi({ [`GET ${M}/contracts`]: page([]), [`GET ${M}/contracts/c1`]: lease });
    const open = () => renderPage(<Contracts title="Contracts" />, { definition, session: member, path: '/o/acme/contracts?open=c1' });
    const { unmount } = open();
    expect(await screen.findByRole('heading', { name: 'Office lease' })).toBeInTheDocument();
    unmount();
    api.set(`GET ${M}/contracts/c1`, { status: 404, body: { error: 'This contract was deleted' } });
    open();
    expect(await screen.findByText('This contract was deleted')).toBeInTheDocument();
  });

  it('checks a new contract and creates it for the signed-in owner', async () => {
    const api = mockApi({ [`GET ${M}/contracts`]: page([]), [`POST ${LEGAL}/contracts`]: lease });
    list();
    await userEvent.click(await screen.findByRole('button', { name: 'New contract' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('Who the contract is with')).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText('Effective from'), { target: { value: '2026-05-01' } });
    fireEvent.change(within(dialog).getByLabelText('Effective to'), { target: { value: '2026-04-01' } });
    fireEvent.change(within(dialog).getByLabelText('Document link'), { target: { value: 'drive/x' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create contract' }));
    expect(await within(dialog).findByText('Title is required')).toBeInTheDocument();
    expect(within(dialog).getByText('Effective to cannot be before effective from')).toBeInTheDocument();
    expect(within(dialog).getByText('Enter a full link starting with https://')).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText('Title'), { target: { value: 'Office lease' } });
    fireEvent.change(within(dialog).getByLabelText('Counterparty'), { target: { value: 'Landlord LLP' } });
    fireEvent.change(within(dialog).getByLabelText('Effective to'), { target: { value: '' } });
    fireEvent.change(within(dialog).getByLabelText('Document link'), { target: { value: '' } });
    fireEvent.change(within(dialog).getByLabelText('Value (₹)'), { target: { value: '120000' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create contract' }));
    await waitFor(() => expect(api.to(`POST ${LEGAL}/contracts`)).toHaveLength(1));
    expect(api.to(`POST ${LEGAL}/contracts`)[0]?.body).toMatchObject({
      title: 'Office lease', counterparty: 'Landlord LLP', type: 'other', status: 'draft', value: 120000, startDate: '2026-05-01', endDate: '', owner: 'nisha@acme.com',
    });
  });

  it('edits an unsigned contract with its version', async () => {
    const api = mockApi({ [`PUT ${LEGAL}/contracts/c1`]: { ...lease, version: 3 } });
    const onChanged = view();
    await userEvent.click(screen.getByRole('button', { name: 'Edit' }));
    const form = screen.getAllByRole('dialog').at(-1)!;
    await userEvent.type(within(form).getByLabelText('Counterparty'), ' Pvt');
    fireEvent.change(within(form).getByLabelText('Content'), { target: { value: '<p>Rent is due monthly.</p>' } });
    await userEvent.click(within(form).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(api.to(`PUT ${LEGAL}/contracts/c1`)[0]?.body).toMatchObject({ counterparty: 'Landlord LLP Pvt', content: '<p>Rent is due monthly.</p>', version: 2 });
  });

  it('locks a signed contract but still lets it be archived after a warning', async () => {
    const signed = record({ ...lease.values, status: 'active', signingStatus: 'signed' }, { id: 'c1', version: 3 });
    const api = mockApi({ [`POST ${LEGAL}/contracts/c1/archive`]: record({ ...signed.values, status: 'archived' }, { id: 'c1', version: 4 }) });
    const onChanged = view(signed);
    expect(screen.getByText(LOCKED)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Edit' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Sign' })).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Archive' }));
    const confirm = screen.getAllByRole('dialog').at(-1)!;
    expect(within(confirm).getByText(/stays on record with its signatures/)).toBeInTheDocument();
    await userEvent.click(within(confirm).getByRole('button', { name: 'Archive' }));
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(api.to(`POST ${LEGAL}/contracts/c1/archive`)[0]?.body).toEqual({ version: 3 });
    expect(await screen.findByRole('button', { name: 'Archive' })).toBeDisabled();
  });

  it('opens a new contract once created, follows its changes, and closes', async () => {
    const archived = record({ ...lease.values, status: 'archived' }, { id: 'c1', version: 3 });
    const api = mockApi({ [`GET ${M}/contracts`]: page([lease]), [`POST ${LEGAL}/contracts`]: lease, [`POST ${LEGAL}/contracts/c1/archive`]: archived });
    list();
    await userEvent.click(await screen.findByRole('button', { name: 'New contract' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'New contract' }));
    const form = screen.getByRole('dialog');
    fireEvent.change(within(form).getByLabelText('Title'), { target: { value: 'Office lease' } });
    await userEvent.click(within(form).getByText('Other'));
    await userEvent.click(await screen.findByText('Lease', { selector: 'li' }));
    await userEvent.click(within(form).getByText('Draft'));
    await userEvent.click(await screen.findByText('Active', { selector: 'li' }));
    await userEvent.click(within(form).getByLabelText('Renews automatically'));
    await userEvent.click(within(form).getByRole('button', { name: 'Create contract' }));
    expect(await screen.findByRole('heading', { name: 'Office lease' })).toBeInTheDocument();
    expect(api.to(`POST ${LEGAL}/contracts`)[0]?.body).toMatchObject({ type: 'lease', status: 'active', autoRenews: true, value: null });
    await userEvent.click(screen.getByRole('button', { name: 'Archive' }));
    await userEvent.click(within(screen.getAllByRole('dialog').at(-1)!).getByRole('button', { name: 'Archive' }));
    expect(await screen.findByRole('button', { name: 'Sign' })).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByText('Landlord LLP'));
    expect(await screen.findByRole('heading', { name: 'Office lease' })).toBeInTheDocument();
  });

  it('shows a bare contract with dashes, and a full one with its link, text and signatures', async () => {
    const signatories = [{ fullName: 'Nisha Rao', designation: 'Counsel', initials: 'NR', email: 'n@x.com', signedAt: '2026-11-02T10:00:00Z' }, { fullName: 'Lan Lord', designation: 'Owner', initials: 'LL', email: 'l@x.com' }];
    mockApi({ [`GET ${LEGAL}/contracts/c2/signing`]: unasked, [`GET ${LEGAL}/contracts/c1/signing`]: { ...unasked, signed: true, signatories } });
    const bare = record({ title: 'Blank' }, { id: 'c2' });
    const { unmount } = renderPage(<ContractView contract={bare} onClose={() => {}} onChanged={() => {}} />, { definition, session: member });
    expect(screen.getByText('No content yet.')).toBeInTheDocument();
    expect(screen.getAllByText('—').length).toBeGreaterThanOrEqual(7);
    expect(screen.getByText('No')).toBeInTheDocument();
    unmount();
    const full = record({
      ...lease.values, autoRenews: true, owner: 'nisha@acme.com', description: 'Ground floor', content: 'Rent is due monthly.', documentUrl: 'https://drive/x',
      signingStatus: 'signed', signedAt: '2026-11-02T10:00:00Z',
    }, { id: 'c1' });
    view(full);
    expect(screen.getByRole('link', { name: 'Open the document' })).toHaveAttribute('href', 'https://drive/x');
    expect(screen.getByText('Ground floor')).toBeInTheDocument();
    expect(screen.getByText('Rent is due monthly.')).toBeInTheDocument();
    expect(screen.getByText('Yes')).toBeInTheDocument();
    expect(await screen.findByText(/Lan Lord \(Owner, LL\) — not signed yet/)).toBeInTheDocument();
    expect(screen.getByText(/Nisha Rao \(Counsel, NR\) — /)).not.toHaveTextContent('not signed yet');
  });

  it('edits a contract with no value, and cancels every dialog', async () => {
    const noValue = record({ title: 'Small job', type: 'vendor', status: 'draft', signingStatus: 'unsigned' }, { id: 'c3', version: 1 });
    const api = mockApi({ [`PUT ${LEGAL}/contracts/c3`]: noValue });
    view(noValue);
    for (const [button, title] of [['Edit', 'Edit contract'], ['Sign', 'Sign “Small job”'], ['Archive', 'Archive contract?'], ['Delete', 'Delete contract?']] as const) {
      await userEvent.click(screen.getByRole('button', { name: button }));
      const dialog = screen.getAllByRole('dialog').at(-1)!;
      expect(within(dialog).getByText(title)).toBeInTheDocument();
      await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
      await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    }
    await userEvent.click(screen.getByRole('button', { name: 'Edit' }));
    const form = screen.getAllByRole('dialog').at(-1)!;
    expect(within(form).getByLabelText('Value (₹)')).toHaveValue(null);
    expect(within(form).getByLabelText('Owner')).toHaveValue('');
    await userEvent.click(within(form).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${LEGAL}/contracts/c3`)).toHaveLength(1));
    expect(api.to(`PUT ${LEGAL}/contracts/c3`)[0]?.body).toMatchObject({ value: null, owner: '', version: 1 });
  });

  it('prints, saves as a PDF and deletes a contract after a warning', async () => {
    const api = mockApi({ [`DELETE ${LEGAL}/delete/contracts/c1`]: { status: 204 } });
    const win = { document: { write: vi.fn(), close: vi.fn() }, print: vi.fn() };
    vi.spyOn(window, 'open').mockReturnValueOnce(win as unknown as Window);
    const onChanged = view();
    expect(screen.getByRole('link', { name: 'PDF' })).toHaveAttribute('href', `${LEGAL}/contracts/c1/pdf`);
    expect(screen.getByRole('link', { name: 'Word' })).toHaveAttribute('href', `${LEGAL}/contracts/c1/word`);
    await userEvent.click(screen.getByRole('button', { name: 'Print' }));
    expect(win.print).toHaveBeenCalledOnce();
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    const confirm = screen.getAllByRole('dialog').at(-1)!;
    await userEvent.click(within(confirm).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(onChanged).toHaveBeenCalledWith(null));
    expect(api.to(`DELETE ${LEGAL}/delete/contracts/c1`)[0]?.query.get('version')).toBe('2');
  });

  it('locks the contract once it is signed', async () => {
    fakeCanvas();
    fakePictures();
    upload.mockResolvedValue({ id: 'f1', name: 'sig.png', mime: 'image/png', size: 3 });
    const signed = record({ ...lease.values, status: 'active', signingStatus: 'signed' }, { id: 'c1', version: 3 });
    mockApi({ [`POST ${LEGAL}/sign/contracts/c1`]: signed });
    const onChanged = view();
    await userEvent.click(screen.getByRole('button', { name: 'Sign' }));
    const sign = screen.getAllByRole('dialog').at(-1)!;
    fireEvent.change(within(sign).getByLabelText('Designation'), { target: { value: 'Counsel' } });
    await userEvent.click(within(sign).getByRole('tab', { name: 'Upload' }));
    fireEvent.change(within(sign).getByLabelText('Signature image'), { target: { files: [png()] } });
    await userEvent.click(within(sign).getByRole('button', { name: 'Sign' }));
    expect(await screen.findByText(LOCKED)).toBeInTheDocument();
    expect(onChanged).toHaveBeenCalledWith(signed);
  });
});
