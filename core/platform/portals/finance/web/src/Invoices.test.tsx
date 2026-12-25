import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it } from 'vitest';
import { admin, definition, docAnswer, FIN, M, member, mockDownloads, paper, pdfResponse, toast } from './fixtures.ts';
import { draftFrom, InvoiceEditor, rateChoices } from './InvoiceEditor.tsx';
import { Invoices } from './Invoices.tsx';

const I = `${FIN}/invoices`;
const items = JSON.stringify([{ description: 'Consulting', unit: 'hour', quantity: 2, unitPrice: 500, discountPct: 10, tax: 'old', taxName: 'Old GST', taxPct: 12 }, { description: 'Free sample', quantity: 1, tax: 'lost' }, { description: 'Travel', quantity: 1, unitPrice: 20 }]);
const invoice = (over: Record<string, unknown> = {}) => record({ customer: 'Kiran', customerEmail: 'kiran@mail.in', number: 'INV/2627/0001', status: 'sent', amount: 1180, balanceDue: 1000, items, taxInclusive: true, ...over }, { id: 'i1' });
const detail = (over: Record<string, unknown> = {}, values: Record<string, unknown> = {}) => ({ record: invoice(values), paper: paper(), payments: [], messages: [], links: [], ...over });
const draft = () => detail({ paper: paper({ number: '', issueDate: '', dueDate: '', reference: '', paid: 0, taxes: [], discount: 0, roundOff: 0, inclusive: true, payInstructions: '', paymentUrl: '', notes: '', terms: '', footer: '' }) }, { status: 'draft', number: null });
const totals = { subtotal: 1000, discount: 0, tax: 180, roundOff: 0, total: 1180, taxes: [] };
const routes = (over: Record<string, unknown> = {}) => ({
  [`GET ${M('invoices')}`]: { items: [invoice()], total: 1, page: 1, pageSize: 25 }, [`GET ${FIN}/doc-settings`]: docAnswer, [`GET ${I}/i1`]: detail(), [`POST ${I}/preview`]: totals,
  'GET /api/o/acme/views/finance.invoices': { items: [] }, ...over,
});
const page = (session = admin, path = '/o/acme/invoices') => renderPage(<Invoices title="Invoices" />, { session, definition, path });
const open = async (name = 'INV/2627/0001') => {
  await userEvent.click(await screen.findByText('INV/2627/0001'));
  const drawer = await screen.findByRole('dialog', { name });
  await within(drawer).findByRole('article');
  return drawer;
};
const press = async (inside: HTMLElement, name: string) => userEvent.click((await within(inside).findAllByRole('button', { name }))[0]!);
const put = (input: HTMLElement, value: string) => fireEvent.change(input, { target: { value } });
const gone = (name: string) => waitFor(() => expect(screen.queryByRole('dialog', { name })).not.toBeInTheDocument());

beforeEach(mockDownloads);

describe('The invoice draft', () => {
  it('reads a kept draft, and a new one has one empty line', () => {
    const d = draftFrom(invoice(), false);
    expect(d.items).toEqual([
      { description: 'Consulting', unit: 'hour', quantity: '2', unitPrice: '500', discountPct: '10', tax: 'old', hsn: '' }, { description: 'Free sample', unit: '', quantity: '1', unitPrice: '0', discountPct: '0', tax: 'lost', hsn: '' },
      { description: 'Travel', unit: '', quantity: '1', unitPrice: '20', discountPct: '0', tax: '', hsn: '' },
    ]);
    expect(d.taxInclusive).toBe(true);
    expect(draftFrom(null, true)).toMatchObject({ taxInclusive: true, customer: '', items: [{ quantity: '1' }] });
    expect(draftFrom(record({}, { id: 'x' }), true)).toMatchObject({ taxInclusive: false });
  });

  it('asks a business with a GST number for the state and the codes, and shows them', async () => {
    const api = mockApi(routes({ [`GET ${FIN}/doc-settings`]: { ...docAnswer, gstStates: [{ code: '27', name: 'Maharashtra' }, { code: '29', name: 'Karnataka' }] }, [`POST ${I}`]: { status: 201, body: { record: invoice() } }, [`GET ${I}/i1`]: detail({ paper: paper({ placeOfSupply: 'Karnataka (29)', lines: [{ description: 'Consulting', quantity: 1, unitPrice: 400, amount: 400, hsn: '998311' }] }) }) }));
    page();
    const make = await screen.findByRole('button', { name: 'New invoice' });
    await waitFor(() => expect(make).toBeEnabled());
    await userEvent.click(make);
    const form = await screen.findByRole('dialog', { name: 'New invoice' });
    put(within(form).getByLabelText('Customer'), 'Kiran');
    put(within(form).getByLabelText('Description'), 'Consulting');
    put(within(form).getByLabelText('Price (₹)'), '400');
    put(within(form).getByLabelText('HSN/SAC'), '12');
    await userEvent.click(within(form).getByLabelText('Place of supply'));
    await userEvent.click(await screen.findByRole('option', { name: 'Karnataka (29)' }));
    await press(form, 'Save draft');
    expect(await within(form).findByText('A code has 4 to 8 digits.')).toBeInTheDocument();
    put(within(form).getByLabelText('HSN/SAC'), '998311');
    await press(form, 'Save draft');
    await gone('New invoice');
    expect(api.to(`POST ${I}`)[0]?.body).toMatchObject({ placeOfSupply: '29', lines: [{ hsn: '998311' }] });
    expect(await screen.findByText('HSN/SAC 998311')).toBeInTheDocument();
    expect(screen.getByText('Karnataka (29)')).toBeInTheDocument();
  }, 20_000);

  it('offers a removed rate only to the line that still has it', () => {
    expect(rateChoices(docAnswer.rates, null).map((r) => r.label)).toEqual(['No tax', 'GST 18 (18%)']);
    expect(rateChoices(docAnswer.rates, invoice()).map((r) => r.label)).toEqual(['No tax', 'Old GST (12%)', 'lost (0%)', 'GST 18 (18%)']);
  });

  it.each([200, 422])('drops a price that answers (%i) after the form is closed', async (status) => {
    const view = { unmount: () => {} };
    const api = mockApi({ [`POST ${I}/preview`]: () => { queueMicrotask(() => view.unmount()); return { status, body: totals }; } });
    view.unmount = renderPage(<InvoiceEditor record={invoice()} settings={docAnswer} onClose={() => {}} onSaved={() => {}} />, { session: admin, definition }).unmount;
    await waitFor(() => expect(api.to(`POST ${I}/preview`)).toHaveLength(1));
    await waitFor(() => expect(screen.queryByText('Edit the draft')).not.toBeInTheDocument());
  });
});

describe('Invoices', () => {
  it('writes a new draft priced by the server, shows what is wrong, then opens it', async () => {
    const api = mockApi(routes({ [`GET ${I}/i1`]: draft(), [`POST ${I}`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { 'items.1.description': 'This line needs a name.' } } } }));
    page();
    const make = await screen.findByRole('button', { name: 'New invoice' });
    await waitFor(() => expect(make).toBeEnabled());
    await userEvent.click(make);
    const form = await screen.findByRole('dialog', { name: 'New invoice' });
    await press(form, 'Save draft');
    expect(await within(form).findByText('Say who the invoice is for.')).toBeInTheDocument();
    expect(within(form).getByText('Say what this line is for.')).toBeInTheDocument();
    put(within(form).getByLabelText('Customer'), 'Kiran');
    put(within(form).getByLabelText('Description'), 'Consulting');
    put(within(form).getByLabelText('Quantity'), '2.5');
    put(within(form).getByLabelText('Unit'), 'hour');
    put(within(form).getByLabelText('Price (₹)'), '400');
    put(within(form).getByLabelText('Discount (%)'), '5');
    await userEvent.click(within(form).getByLabelText('Tax'));
    await userEvent.click(await screen.findByRole('option', { name: 'GST 18 (18%)' }));
    await userEvent.click(within(form).getByLabelText('Prices include tax'));
    await press(form, 'Add line');
    await waitFor(() => expect((api.to(`POST ${I}/preview`).at(-1)?.body as { lines: unknown[] }).lines).toEqual([expect.objectContaining({ description: 'Consulting', unitPrice: 400, tax: 'r1' })]));
    expect(await within(form).findByText('₹1,180.00')).toBeInTheDocument();
    put(within(form).getAllByLabelText('Description')[1]!, 'Travel');
    put(within(form).getAllByLabelText('Price (₹)')[1]!, '0');
    await press(form, 'Save draft');
    expect(await within(form).findByText('This line needs a name.')).toBeInTheDocument();
    api.set(`POST ${I}`, { status: 201, body: { record: invoice({ status: 'draft' }) } });
    await press(form, 'Save draft');
    expect(await screen.findByRole('dialog', { name: 'Draft invoice' })).toBeInTheDocument();
    expect(api.to(`POST ${I}`).at(-1)?.body).toMatchObject({ customer: 'Kiran', taxInclusive: true, lines: [{ description: 'Consulting', quantity: 2.5, unitPrice: 400, unit: 'hour', discountPct: 5, tax: 'r1' }, { description: 'Travel', quantity: 1, unitPrice: 0 }] });
    expect(api.to(`GET ${M('invoices')}`).length).toBeGreaterThan(1);
  });

  it('closes a new invoice without saving and waits for lines before a total', async () => {
    const api = mockApi(routes({ [`POST ${I}/preview`]: { status: 422, body: { error: 'Check the highlighted fields.' } }, [`GET ${M('invoices')}`]: { items: [invoice({ number: null })], total: 1, page: 1, pageSize: 25 } }));
    page();
    const make = await screen.findByRole('button', { name: 'New invoice' });
    await waitFor(() => expect(make).toBeEnabled());
    await userEvent.click(make);
    const form = await screen.findByRole('dialog', { name: 'New invoice' });
    expect(await within(form).findByText('Fill in the lines to see the total.')).toBeInTheDocument();
    put(within(form).getByLabelText('Price (₹)'), '400');
    expect(api.to(`POST ${I}/preview`)).toHaveLength(0);
    put(within(form).getByLabelText('Description'), 'Consulting');
    await waitFor(() => expect(api.to(`POST ${I}/preview`)).not.toHaveLength(0));
    expect(await within(form).findByText('Fill in the lines to see the total.')).toBeInTheDocument();
    await press(form, 'Cancel');
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await gone('New invoice');
    expect(api.to(`POST ${I}`)).toHaveLength(0);
  });

  it('opens the invoice a link names, and says when it is not there', async () => {
    const api = mockApi(routes({ [`GET ${I}/gone`]: { status: 404, body: { error: 'Invoice not found' } } }));
    const first = page(admin, '/o/acme/invoices?invoice=i1');
    const drawer = await screen.findByRole('dialog', { name: 'INV/2627/0001' });
    await userEvent.click(within(drawer).getByRole('button', { name: 'Close' }));
    await gone('INV/2627/0001');
    first.unmount();
    page(admin, '/o/acme/invoices?invoice=gone');
    const missing = await screen.findByText('This invoice is not here. It was deleted, or it belongs to another organization.');
    expect(screen.queryByRole('button', { name: 'Try again' })).not.toBeInTheDocument();
    await userEvent.click(within(missing.closest<HTMLElement>('[role=dialog]')!).getByRole('button', { name: 'Close' }));
    await gone('Invoice');
    expect(await screen.findByText('INV/2627/0001')).toBeInTheDocument();
    expect(api.to(`GET ${I}/gone`)).toHaveLength(1);
  });

  it('edits and issues a draft', async () => {
    const api = mockApi(routes({ [`GET ${I}/i1`]: draft(), [`PUT ${I}/i1`]: { record: invoice() }, [`POST ${I}/i1/issue`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { issueDate: 'The due day is before the invoice.' } } } }));
    page();
    const drawer = await open('Draft invoice');
    await press(drawer, 'PDF');
    await toast(`No mock for GET ${I}/i1/pdf`);
    await press(drawer, 'Edit');
    const form = await screen.findByRole('dialog', { name: 'Edit the draft' });
    await press(form, 'Save draft');
    await gone('Edit the draft');
    expect(api.to(`PUT ${I}/i1`)[0]?.body).toMatchObject({ version: 1, invoice: { customer: 'Kiran', lines: [{ tax: 'old' }, { tax: 'lost' }, { tax: '' }] } });
    await press(drawer, 'Edit');
    await press(await screen.findByRole('dialog', { name: 'Edit the draft' }), 'Cancel');
    await gone('Edit the draft');
    await press(drawer, 'Issue');
    const dialog = await screen.findByRole('dialog', { name: 'Issue this invoice' });
    const day = within(dialog).getByLabelText('Invoice date');
    put(day, '2026-11-30');
    put(within(dialog).getByLabelText('Message'), 'Hello');
    await press(dialog, 'Issue');
    expect(await within(dialog).findByText('The due day is before the invoice.')).toBeInTheDocument();
    api.set(`POST ${I}/i1/issue`, { record: invoice() });
    await userEvent.click(within(dialog).getByLabelText('Email it to kiran@mail.in'));
    expect(within(dialog).queryByLabelText('Message')).not.toBeInTheDocument();
    await press(dialog, 'Issue');
    await gone('Issue this invoice');
    expect(api.to(`POST ${I}/i1/issue`).at(-1)?.body).toEqual({ issueDate: '2026-11-30', send: false, message: 'Hello' });
  });

  it('cannot email an invoice without an address, and deletes a draft', async () => {
    const without = draft();
    without.record = invoice({ status: 'draft', customerEmail: null, issueDate: '2026-12-10' });
    const api = mockApi(routes({ [`GET ${I}/i1`]: without, [`DELETE ${M('invoices')}/i1`]: { status: 409, body: { error: 'This draft was changed.' } } }));
    page();
    const drawer = await open('Draft invoice');
    await press(drawer, 'Issue');
    const dialog = await screen.findByRole('dialog', { name: 'Issue this invoice' });
    expect(within(dialog).getByLabelText('Add a customer email to send it')).toBeDisabled();
    expect(within(dialog).getByLabelText('Invoice date')).toHaveValue('2026-12-10');
    await press(dialog, 'Cancel');
    await gone('Issue this invoice');
    await press(drawer, 'Delete');
    await press(await screen.findByRole('dialog', { name: 'Delete this draft?' }), 'Cancel');
    await gone('Delete this draft?');
    expect(api.to(`DELETE ${M('invoices')}/i1`)).toHaveLength(0);
    await press(drawer, 'Delete');
    await press(await screen.findByRole('dialog', { name: 'Delete this draft?' }), 'Delete');
    await toast('This draft was changed.');
    api.set(`DELETE ${M('invoices')}/i1`, { ok: true });
    await gone('Delete this draft?');
    await press(drawer, 'Delete');
    await press(await screen.findByRole('dialog', { name: 'Delete this draft?' }), 'Delete');
    await gone('Draft invoice');
    expect(api.to(`DELETE ${M('invoices')}/i1`)[0]?.query.get('version')).toBe('1');
  });

  it('sends, reminds, copies, makes a link and downloads an issued invoice', async () => {
    const api = mockApi(routes({
      [`POST ${I}/i1/send`]: { record: invoice() }, [`POST ${I}/i1/remind`]: { status: 422, body: { error: 'A reminder went out a moment ago.' } }, [`POST ${I}/i1/links`]: { status: 201, body: { link: { url: 'https://finance.example/s/tok' } } },
      [`POST ${I}/i1/copy`]: { status: 201, body: { record: record({ customer: 'Kiran', status: 'draft' }, { id: 'i2' }) } }, [`GET ${I}/i1/pdf`]: pdfResponse, [`GET ${I}/i2`]: draft(),
    }));
    page();
    const drawer = await open();
    await press(drawer, 'Send');
    const dialog = await screen.findByRole('dialog', { name: 'Send this invoice' });
    put(within(dialog).getByLabelText('To'), 'accounts@mail.in');
    put(within(dialog).getByLabelText('Message'), 'Hi');
    await press(dialog, 'Send');
    await gone('Send this invoice');
    expect(api.to(`POST ${I}/i1/send`)[0]?.body).toEqual({ to: 'accounts@mail.in', message: 'Hi' });
    await toast('The invoice is on its way.');
    await press(drawer, 'Send');
    await press(await screen.findByRole('dialog', { name: 'Send this invoice' }), 'Cancel');
    await gone('Send this invoice');
    await press(drawer, 'Remind');
    await toast('A reminder went out a moment ago.');
    api.set(`POST ${I}/i1/remind`, { record: invoice() });
    await press(drawer, 'Remind');
    await toast('The reminder is on its way.');
    await press(drawer, 'Get a link');
    const link = await within(drawer).findByText(/https:\/\/finance.example\/s\/tok/);
    await userEvent.click(within(link.closest('.MuiAlert-root') as HTMLElement).getByRole('button', { name: 'Close' }));
    expect(within(drawer).queryByText(/finance.example/)).not.toBeInTheDocument();
    await toast('The link is ready.');
    await press(drawer, 'PDF');
    await waitFor(() => expect(URL.createObjectURL).toHaveBeenCalled());
    api.set(`GET ${I}/i1/pdf`, { status: 422, body: { error: 'Print the page instead.' } });
    await press(drawer, 'PDF');
    await toast('Print the page instead.');
    await press(drawer, 'Copy');
    const copy = await screen.findByRole('dialog', { name: 'Draft invoice' });
    api.set(`GET ${I}/i1/pdf`, pdfResponse);
    expect(await within(copy).findByRole('button', { name: 'Edit' })).toBeInTheDocument();
  });

  it('takes a payment once, and shows what is matched', async () => {
    const payments = [{ payment: 'p1', amount: 180, by: 'priya@acme.com', at: '2026-12-03T10:00:00Z', reference: 'PAY-1', method: 'upi', paidAt: '2026-12-02T10:00:00Z', bankReference: null }, { payment: 'p2', amount: 5, by: 'dev@acme.com', at: '2026-12-04T10:00:00Z', reference: null, method: null, paidAt: null, bankReference: null }];
    const messages = [{ id: 'm1', event: 'invoice-sent', to: 'kiran@mail.in', subject: 'Invoice 1 from Acme', status: 'failed', error: 'No such mailbox', at: '2026-12-02T10:00:00Z' }, { id: 'm2', event: 'invoice-sent', to: 'kiran@mail.in', subject: 'Reminder', status: 'sent', error: null, at: '2026-12-02T10:00:00Z' }];
    const api = mockApi(routes({ [`GET ${I}/i1`]: detail({ payments, messages }), [`POST ${I}/i1/payments`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { amount: 'At most 1000.00 is still due.' } } }, [`DELETE ${I}/i1/matches/p1`]: { record: invoice() } }));
    page();
    const drawer = await open();
    expect(within(drawer).getByText('₹180.00 · PAY-1')).toBeInTheDocument();
    expect(within(drawer).getByText('₹5.00 · Payment')).toBeInTheDocument();
    expect(within(drawer).getByText(/No such mailbox/)).toBeInTheDocument();
    await press(drawer, 'Record payment');
    const dialog = await screen.findByRole('dialog', { name: 'Record a payment' });
    const amount = within(dialog).getByLabelText('Amount');
    expect(amount).toHaveValue('1000');
    put(amount, '1500');
    await press(dialog, 'Record payment');
    expect(await within(dialog).findByText('At most 1000.00 is still due.')).toBeInTheDocument();
    api.set(`POST ${I}/i1/payments`, { record: invoice(), payment: invoice() });
    put(amount, '400');
    put(within(dialog).getByLabelText('Bank reference'), 'UTR9');
    await userEvent.click(within(dialog).getByLabelText('Email a receipt to the customer'));
    await press(dialog, 'Record payment');
    await gone('Record a payment');
    const [first, second] = api.to(`POST ${I}/i1/payments`).map((c) => c.body as Record<string, unknown>);
    expect(second).toMatchObject({ amount: 400, method: 'bank-transfer', reference: 'UTR9', receipt: false });
    expect(second!.requestId).toBe(first!.requestId);
    await press(drawer, 'Record payment');
    await press(await screen.findByRole('dialog', { name: 'Record a payment' }), 'Cancel');
    await gone('Record a payment');
    await press(drawer, 'Remove');
    await press(await screen.findByRole('dialog', { name: 'Remove this payment from the invoice?' }), 'Cancel');
    await gone('Remove this payment from the invoice?');
    await press(drawer, 'Remove');
    await press(await screen.findByRole('dialog', { name: 'Remove this payment from the invoice?' }), 'Remove');
    await toast('The payment is free again.');
    expect(api.to(`DELETE ${I}/i1/matches/p1`)).toHaveLength(1);
  });

  it('matches money already received, at most what is due', async () => {
    const open_ = [{ id: 'p7', reference: 'PAY-7', customer: null, paidAt: '2026-12-02', method: 'upi', total: 5000, free: 4000, sameCustomer: false }, { id: 'p8', reference: 'PAY-8', customer: 'Kiran', paidAt: '2026-12-02', method: 'upi', total: 300, free: 300, sameCustomer: true }];
    const api = mockApi(routes({ [`GET ${I}/i1/payments`]: { payments: open_ }, [`POST ${I}/i1/matches`]: { record: invoice() } }));
    page();
    const drawer = await open();
    await press(drawer, 'Match a payment');
    const dialog = await screen.findByRole('dialog', { name: 'Match a payment' });
    expect(within(dialog).getByRole('button', { name: 'Match' })).toBeDisabled();
    await userEvent.click(await within(dialog).findByLabelText('Payment'));
    await userEvent.click(await screen.findByRole('option', { name: 'PAY-7 · no name · ₹4,000.00 free' }));
    const amount = within(dialog).getByLabelText('Amount');
    expect(amount).toHaveValue('1000');
    put(amount, '900');
    await press(dialog, 'Match');
    await gone('Match a payment');
    expect(api.to(`POST ${I}/i1/matches`)[0]?.body).toEqual({ payment: 'p7', amount: 900 });
    api.set(`GET ${I}/i1/payments`, { payments: [] });
    await press(drawer, 'Match a payment');
    const again = await screen.findByRole('dialog', { name: 'Match a payment' });
    expect(await within(again).findByText('No received payment has money left to match.')).toBeInTheDocument();
    await press(again, 'Cancel');
    await gone('Match a payment');
    api.set(`GET ${I}/i1/payments`, { status: 500, body: { error: 'Payments are not answering.' } });
    await press(drawer, 'Match a payment');
    expect(await screen.findByText('Payments are not answering.')).toBeInTheDocument();
  });

  it('closes a link and cancels with a reason', async () => {
    const links = [{ id: 'l1', status: 'active', createdAt: '2026-12-02T10:00:00Z' }, { id: 'l2', status: 'revoked', createdAt: '2026-12-01T10:00:00Z' }];
    const api = mockApi(routes({ [`GET ${I}/i1`]: detail({ links }), [`DELETE ${I}/i1/links/l1`]: { link: {} }, [`POST ${I}/i1/cancel`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { note: 'Say why the invoice is cancelled.' } } } }));
    page();
    const drawer = await open();
    expect(within(drawer).getAllByRole('button', { name: 'Close link' })).toHaveLength(1);
    await press(drawer, 'Close link');
    await press(await screen.findByRole('dialog', { name: 'Close this link?' }), 'Close link');
    await toast('The link is closed.');
    await press(drawer, 'Cancel invoice');
    const dialog = await screen.findByRole('dialog', { name: 'Cancel this invoice' });
    await press(dialog, 'Cancel invoice');
    expect(await within(dialog).findByText('Say why the invoice is cancelled.')).toBeInTheDocument();
    api.set(`POST ${I}/i1/cancel`, { record: invoice({ status: 'cancelled' }) });
    api.set(`GET ${I}/i1`, detail({}, { status: 'cancelled', cancelReason: 'Wrong customer' }));
    put(within(dialog).getByLabelText('Reason'), 'Wrong customer');
    await press(dialog, 'Cancel invoice');
    await gone('Cancel this invoice');
    expect(api.to(`POST ${I}/i1/cancel`).at(-1)?.body).toEqual({ reason: 'Wrong customer' });
    expect(await within(drawer).findByText('Cancelled: Wrong customer')).toBeInTheDocument();
    expect(within(drawer).queryByRole('button', { name: 'Send' })).not.toBeInTheDocument();
    await press(drawer, 'Close');
    await gone('INV/2627/0001');
  });

  it('closes the cancel dialog, and takes money without an email or a known balance', async () => {
    mockApi(routes({ [`GET ${I}/i1`]: detail({}, { balanceDue: null, customerEmail: null }), [`GET ${I}/i1/payments`]: { payments: [] } }));
    page();
    const drawer = await open();
    await press(drawer, 'Cancel invoice');
    await press(await screen.findByRole('dialog', { name: 'Cancel this invoice' }), 'Cancel');
    await gone('Cancel this invoice');
    await press(drawer, 'Record payment');
    const pay = await screen.findByRole('dialog', { name: 'Record a payment' });
    expect(within(pay).getByLabelText('Email a receipt to the customer')).toBeDisabled();
    await press(pay, 'Cancel');
    await gone('Record a payment');
    await press(drawer, 'Match a payment');
    expect(await screen.findByText(/₹0.00 is still due/)).toBeInTheDocument();
  });

  it('lets members prepare but not issue, and shows a failed load', async () => {
    const links = [{ id: 'l1', status: 'active', createdAt: '2026-12-02T10:00:00Z' }];
    const payments = [{ payment: 'p1', amount: 180, by: 'x', at: '2026-12-03T10:00:00Z', reference: 'PAY-1', method: 'upi', paidAt: null, bankReference: null }];
    const api = mockApi(routes({ [`GET ${I}/i1`]: detail({ links, payments }, { status: 'draft' }) }));
    page(member);
    const drawer = await open();
    expect(within(drawer).getByRole('button', { name: 'Edit' })).toBeInTheDocument();
    for (const name of ['Issue', 'Delete', 'Send', 'Remove', 'Close link']) expect(within(drawer).queryByRole('button', { name })).not.toBeInTheDocument();
    await press(drawer, 'Close');
    await gone('INV/2627/0001');
    api.set(`GET ${I}/i1`, { status: 500, body: { error: 'This invoice is gone.' } });
    await userEvent.click(screen.getByText('INV/2627/0001'));
    expect(await screen.findByText('This invoice is gone.')).toBeInTheDocument();
  });
});
