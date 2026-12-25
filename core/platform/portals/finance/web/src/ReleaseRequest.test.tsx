import { formatDate, formatMoney } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { ReleasePage } from './desk.ts';
import { admin, byStatus, definition, FIN, M, member, settingsAnswer, toast } from './fixtures.ts';
import { Payouts } from './Payouts.tsx';
import { ReleaseDrawer } from './ReleaseRequest.tsx';

const bill = { id: 'f1', name: 'bill.pdf', mime: 'application/pdf', size: 10 };
const asha = record({ payee: 'Asha', amountRequested: 900, status: 'pending', requestTitle: 'Workshops in December', description: 'Two workshops', evidence: [bill] }, { id: 'p1' });
const om = record({ payee: 'Om', amountRequested: 500, approvedAmount: 400, approvalReason: 'One day less', status: 'paid', evidence: [bill] }, { id: 'p2' });
const uma = record({ payee: 'Uma', amountRequested: 50, status: 'rejected' }, { id: 'p3' });
const lena = record({ payee: 'Lena', amountRequested: 20, status: 'approved' }, { id: 'p4' });
const request = (over: Partial<ReleasePage> = {}): ReleasePage => ({
  request: 'rq1', title: 'Workshops in December', terms: 'Half of the tickets', periodStart: '2026-12-01', periodEnd: '2026-12-31', createdAt: '2026-12-02T10:00:00Z', createdBy: 'priya@acme.com', waiting: 2,
  totals: { asked: 1450, approved: 400, paid: 400, toPay: 0, inWallet: 0 },
  rows: [{ record: asha, breakdown: [{ label: 'Teaching', amount: 1000 }, { label: 'Clay', amount: -100 }] }, { record: om, breakdown: [] }, { record: uma, breakdown: [] }, { record: lena, breakdown: [] }], ...over,
});
const path = `GET ${FIN}/releases/rq1`;

describe('AskDialog', () => {
  it('asks for several payees at once, an amount of parts added up, and opens the request', async () => {
    const ask = `POST ${FIN}/releases`;
    const api = mockApi({
      [`GET ${M('payouts')}`]: byStatus({}), [`GET ${FIN}/settings`]: settingsAnswer(), [`GET ${FIN}/due`]: { today: { count: 0, total: 0 }, later: { count: 0, total: 0 }, rows: [] },
      [ask]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { 'rows.1.payee': 'Who is Om?' } } }, [path]: request(),
    });
    renderPage(<Payouts title="Payouts" />, { session: admin, definition });
    const start = async () => {
      await userEvent.click(await screen.findByRole('button', { name: 'Ask for releases' }));
      return screen.findByRole('dialog', { name: 'Ask for releases' });
    };
    await userEvent.click(within(await start()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    const dialog = await start();
    const send = () => userEvent.click(within(dialog).getByRole('button', { name: 'Ask for them' }));
    await send();
    expect(await within(dialog).findByText(/^Name the request/)).toBeInTheDocument();
    expect(within(dialog).getByText('Name the payee.')).toBeInTheDocument();
    expect(within(dialog).getByText('Enter an amount greater than 0.')).toBeInTheDocument();
    expect(api.to(ask)).toHaveLength(0);
    await userEvent.type(within(dialog).getByLabelText('Name of the request'), 'December');
    const first = within(dialog).getByRole('group', { name: 'Payee 1' });
    await userEvent.click(within(first).getByRole('button', { name: 'How the amount is made up' }));
    await userEvent.type(within(first).getByLabelText('Payee'), 'Asha');
    await userEvent.type(within(first).getByLabelText('Collected'), '2000');
    await userEvent.type(within(first).getByLabelText('Earned'), '1000');
    await userEvent.type(within(first).getByLabelText('Commission'), '80');
    await userEvent.type(within(first).getByLabelText('Tax kept back'), '20');
    for (const [i, label, amount] of [[1, 'Teaching', '1000'], [2, 'Clay', '-100']] as const) {
      await userEvent.click(within(first).getByRole('button', { name: 'Add a part' }));
      const part = within(first).getByRole('group', { name: `Part ${i}` });
      await userEvent.type(within(part).getByLabelText('Part'), label);
      await userEvent.type(within(part).getByLabelText('Part amount'), amount);
    }
    expect(within(first).getByLabelText('Amount')).toHaveValue(formatMoney(900));
    expect(within(first).getByLabelText('Amount')).toBeDisabled();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add a payee' }));
    const second = within(dialog).getByRole('group', { name: 'Payee 2' });
    await userEvent.type(within(second).getByLabelText('Payee'), 'Om');
    await userEvent.type(within(second).getByLabelText('Amount'), '500');
    await send();
    expect(await within(dialog).findByText('Who is Om?')).toBeInTheDocument();
    api.set(ask, request());
    await send();
    expect(await screen.findByRole('dialog', { name: 'Workshops in December' })).toBeInTheDocument();
    const sent = api.to(ask)[1]!.body as { requestId: string; title: string; rows: unknown[] };
    expect(sent.requestId).toBe((api.to(ask)[0]!.body as { requestId: string }).requestId);
    expect(sent.title).toBe('December');
    expect(sent.rows).toEqual([
      { payee: 'Asha', payeeEmail: '', kind: 'partner', description: '', collected: 2000, gross: 1000, commission: 80, tax: 20, amount: 900, breakdown: [{ label: 'Teaching', amount: 1000 }, { label: 'Clay', amount: -100 }] },
      { payee: 'Om', payeeEmail: '', kind: 'partner', description: '', collected: null, gross: null, commission: null, tax: null, amount: 500, breakdown: [] },
    ]);
  }, 60_000);

  it('shows what was earned, what was kept back and what stands in wallets', async () => {
    const lena = record({ payee: 'Lena', amountRequested: 85, approvedAmount: 85, gross: 100, commission: 10, tax: 5, status: 'in-wallet' }, { id: 'p9' });
    mockApi({ [path]: request({ totals: { asked: 85, approved: 85, paid: 0, toPay: 0, inWallet: 85 }, rows: [{ record: lena, breakdown: [] }] }) });
    renderPage(<ReleaseDrawer id="rq1" onClose={vi.fn()} onChange={vi.fn()} />, { session: admin, definition });
    expect(await screen.findByText('In wallets')).toBeInTheDocument();
    const row = screen.getByRole('region', { name: 'Lena' });
    for (const [label, value] of [['Earned', 100], ['Commission kept', 10], ['Tax kept back', 5]] as const) {
      expect(within(row).getByText(label)).toBeInTheDocument();
      expect(within(row).getByText(formatMoney(value))).toBeInTheDocument();
    }
    expect(within(row).getByText('In the wallet')).toBeInTheDocument();
  });

  it('opens the request of a release from the lists', async () => {
    mockApi({
      [`GET ${M('payouts')}`]: byStatus({ pending: [asha] }), [`GET ${FIN}/settings`]: settingsAnswer(), [`GET ${FIN}/due`]: { today: { count: 0, total: 0 }, later: { count: 0, total: 0 }, rows: [] },
      [`GET ${FIN}/releases/p1`]: request({ title: null }),
    });
    renderPage(<Payouts title="Payouts" />, { session: member, definition });
    const review = await screen.findByRole('table', { name: 'Waiting for review' });
    expect(within(review).getByText('Workshops in December')).toBeInTheDocument();
    await userEvent.click(within(review).getByRole('button', { name: 'Details' }));
    const drawer = await screen.findByRole('dialog', { name: 'Release request' });
    await userEvent.click(within(drawer).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});

describe('ReleaseDrawer', () => {
  it('shows every payee with the parts, and approves all that wait, saying who stays', async () => {
    const approve = `POST ${FIN}/releases/rq1/approve`;
    const onChange = vi.fn();
    const api = mockApi({ [path]: request(), [approve]: { approved: 1, left: [{ id: 'p9', payee: 'Uma', why: 'Say who funds the shortfall.' }], request: request({ waiting: 1 }) } });
    renderPage(<ReleaseDrawer id="rq1" onClose={() => undefined} onChange={onChange} />, { session: admin, definition });
    const drawer = await screen.findByRole('dialog', { name: 'Workshops in December' });
    expect(within(drawer).getByText(formatDate('2026-12-31'))).toBeInTheDocument();
    const part = within(drawer).getByRole('region', { name: 'Asha' });
    expect(within(part).getByText(formatMoney(-100))).toBeInTheDocument();
    expect(within(drawer).getByText('Reason: One day less')).toBeInTheDocument();
    const start = async () => {
      await userEvent.click(within(drawer).getByRole('button', { name: 'Approve all that wait' }));
      return screen.findByRole('dialog', { name: 'Approve 2 releases' });
    };
    await userEvent.click(within(await start()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: /^Approve/ })).not.toBeInTheDocument());
    const dialog = await start();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Approve all' }));
    expect(await within(dialog).findByText('Say why these are right.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Reason'), 'As agreed');
    await userEvent.type(within(dialog).getByLabelText('Who funds a shortfall'), 'Marketing');
    api.set(path, request({ waiting: 1 }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Approve all' }));
    await toast('Approved: 1.');
    expect(api.to(approve)[0]?.body).toEqual({ note: 'As agreed', fundingNote: 'Marketing' });
    expect(within(drawer).getByText('Uma is not approved: Say who funds the shortfall.')).toBeInTheDocument();
    expect(onChange).toHaveBeenCalledTimes(1);
    await userEvent.click(await within(drawer).findByRole('button', { name: 'Approve all that wait' }));
    expect(await screen.findByRole('dialog', { name: 'Approve 1 release' })).toBeInTheDocument();
  }, 30_000);

  it('keeps the files of a payee, and says when that failed', async () => {
    const save = `POST ${FIN}/payouts/p1/evidence`;
    const onChange = vi.fn();
    const api = mockApi({ [path]: request(), [save]: { status: 409, body: { error: 'Someone changed this first.' } } });
    renderPage(<ReleaseDrawer id="rq1" onClose={() => undefined} onChange={onChange} />, { session: admin, definition });
    const part = await screen.findByRole('region', { name: 'Asha' });
    const drop = () => userEvent.click(part.querySelector('.MuiChip-deleteIcon')!);
    await drop();
    await toast('Someone changed this first.');
    expect(onChange).not.toHaveBeenCalled();
    api.set(save, { record: asha });
    await drop();
    await waitFor(() => expect(onChange).toHaveBeenCalled());
    expect(api.to(save)[1]?.body).toEqual({ version: asha.version, evidence: [] });
    expect(within(screen.getByRole('region', { name: 'Om' })).getByRole('link', { name: 'bill.pdf' })).toBeInTheDocument();
  });

  it('lets members only look, and shows a failed load', async () => {
    const api = mockApi({ [path]: request({ periodStart: null, periodEnd: null, terms: null }) });
    const first = renderPage(<ReleaseDrawer id="rq1" onClose={() => undefined} onChange={() => undefined} />, { session: member, definition });
    expect(within(await screen.findByRole('region', { name: 'Asha' })).getByRole('link', { name: 'bill.pdf' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Approve all that wait' })).not.toBeInTheDocument();
    first.unmount();
    api.set(path, { status: 404, body: { error: 'This request is gone.' } });
    renderPage(<ReleaseDrawer id="rq1" onClose={() => undefined} onChange={() => undefined} />, { session: admin, definition });
    expect(await screen.findByText('This request is gone.')).toBeInTheDocument();
  });
});
