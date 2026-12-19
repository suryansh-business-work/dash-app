/**
 * Invoices: every one with its status, and for each its document, the money matched to it, the emails about it and
 * its links. Anyone prepares drafts; owners and admins issue, send, remind, take payments and cancel.
 */
import {
  ApiError, DetailDrawer, errorMessage, formatDateTime, FormDate, formatMoney, FormDialog, FormMoney, FormSelect, FormSwitch, FormText, ModuleDataTable, notifyError, notifySuccess, PanelSection, recordApi, request,
  SectionHeader, useApi, useConfirm, useParam, usePortal, useSchemaForm, withQuery, dates, type PortalRecord,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef, useState, type ReactNode } from 'react';
import { num, str } from './api.ts';
import {
  cancelInvoice, closeLink, copyInvoice, downloadPdf, invoicePath, issueInvoice, linkInvoice, matchPayment, newRequestId, remindInvoice, sendInvoice, takePayment, unmatchPayment,
  type DocSettingsAnswer, type InvoiceDetail, type OpenPayment,
} from './billing.ts';
import { Empty, Loaded, Loading, Problem, Status, useManager, useMayWrite, WriteButton } from './common.tsx';
import { NoteDialog } from './Dialogs.tsx';
import { InvoiceEditor, useDocSettings } from './InvoiceEditor.tsx';
import { PaperView } from './Paper.tsx';
import { issueSchema, matchSchema, sendInvoiceSchema, takePaymentSchema } from './schemas.ts';

type Dialog = 'edit' | 'issue' | 'send' | 'pay' | 'match' | 'cancel' | null;

export function Invoices({ title }: Readonly<{ title: string }>) {
  const { definition } = usePortal();
  const settings = useDocSettings();
  const [creating, setCreating] = useState(false);
  // Other portals link to an invoice by its id: `?invoice=<id>`.
  const [open, setOpen] = useParam('invoice');
  const refetch = useRef<(() => void) | null>(null);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Draft, issue and send invoices, and see what is paid, due and late." />
      <ModuleDataTable
        module={definition.modules.find((m) => m.id === 'invoices')!}
        tableId="finance.invoices"
        refetchRef={refetch}
        rowLabel={(r) => str(r.values.number) || str(r.values.customer)}
        onRowClick={(r) => setOpen(r.id)}
        toolbarActions={<WriteButton variant="contained" disabled={!settings} onClick={() => setCreating(true)}>New invoice</WriteButton>}
        emptyText="No invoice yet."
      />
      {creating && settings && (
        <InvoiceEditor record={null} settings={settings} onClose={() => setCreating(false)} onSaved={(r) => { setCreating(false); setOpen(r.id); refetch.current!(); }} />
      )}
      {open && <InvoiceDrawer key={open} id={open} settings={settings} onClose={() => setOpen(null)} onChange={() => refetch.current!()} onOpen={setOpen} />}
    </Stack>
  );
}

export function InvoiceDrawer({ id, settings, onClose, onChange, onOpen }: Readonly<{ id: string; settings: DocSettingsAnswer | null; onClose: () => void; onChange: () => void; onOpen: (id: string) => void }>) {
  const { org } = usePortal();
  const manager = useManager();
  const writes = useMayWrite();
  const confirm = useConfirm();
  const loaded = useApi<InvoiceDetail>(invoicePath(org.slug, id));
  const [dialog, setDialog] = useState<Dialog>(null);
  const [link, setLink] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  if (!loaded.data) {
    const missing = loaded.error instanceof ApiError && loaded.error.status === 404;
    return (
      <DetailDrawer open onClose={onClose} title="Invoice">
        {missing && <Alert severity="info">This invoice is not here. It was deleted, or it belongs to another organization.</Alert>}
        {loaded.error && !missing && <Problem error={loaded.error} retry={loaded.reload} />}
        {!loaded.error && <Loading />}
      </DetailDrawer>
    );
  }
  const { record, paper, payments, messages, links } = loaded.data;
  const v = record.values;
  const status = str(v.status);
  const unpaid = ['sent', 'partially-paid', 'overdue'].includes(status);
  const changed = () => { setDialog(null); loaded.reload(); onChange(); };
  const act = async (work: () => Promise<unknown>, done: string) => {
    setBusy(true);
    try {
      await work();
      notifySuccess(done);
      changed();
    } catch (error) {
      notifyError(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };
  const ask = async (title: string, message: string, confirmLabel: string, work: () => Promise<unknown>, done: string) => {
    if (await confirm({ title, message, confirmLabel, destructive: true })) await act(work, done);
  };
  const remove = async () => {
    if (!(await confirm({ title: 'Delete this draft?', message: 'It was never issued, so no number is used.', confirmLabel: 'Delete', destructive: true }))) return;
    try {
      await request(withQuery(recordApi(org.slug, 'invoices', id), `version=${record.version}`), { method: 'DELETE' });
      onChange();
      onClose();
    } catch (error) {
      notifyError(errorMessage(error));
    }
  };
  const button = (label: string, onClick: () => void, variant: 'contained' | 'outlined' = 'outlined') => <Button key={label} size="small" color="inherit" variant={variant} disabled={busy} onClick={onClick}>{label}</Button>;
  const copy = () => void act(async () => { onOpen((await copyInvoice(org.slug, id)).record.id); }, 'A new draft has the same lines.');
  const active = links.filter((l) => l.status === 'active');
  return (
    <DetailDrawer
      open onClose={onClose} width="md"
      title={paper.number || 'Draft invoice'}
      subtitle={str(v.customer)}
      actions={<Status value={status} />}
      footer={(
        <Stack direction="row" useFlexGap spacing={1} sx={{ flexWrap: 'wrap' }}>
          {status === 'draft' && writes && button('Edit', () => setDialog('edit'))}
          {status === 'draft' && manager && button('Issue', () => setDialog('issue'), 'contained')}
          {status === 'draft' && manager && button('Delete', () => void remove())}
          {unpaid && manager && button('Record payment', () => setDialog('pay'), 'contained')}
          {unpaid && manager && button('Match a payment', () => setDialog('match'))}
          {unpaid && manager && button('Remind', () => void act(() => remindInvoice(org.slug, id), 'The reminder is on its way.'))}
          {(unpaid || status === 'paid') && manager && button('Send', () => setDialog('send'))}
          {(unpaid || status === 'paid') && manager && button('Get a link', () => void act(async () => setLink((await linkInvoice(org.slug, id)).link.url), 'The link is ready.'))}
          {unpaid && manager && button('Cancel invoice', () => setDialog('cancel'))}
          {writes && button('Copy', copy)}
          {button('PDF', () => void downloadPdf(invoicePath(org.slug, id, '/pdf'), `${paper.number || 'draft'}.pdf`.replaceAll('/', '-')).catch((e: unknown) => notifyError(errorMessage(e))))}
        </Stack>
      )}
    >
      {v.cancelReason ? <Alert severity="warning" sx={{ mb: 2 }}>Cancelled: {str(v.cancelReason)}</Alert> : null}
      {link && <Alert severity="success" sx={{ mb: 2, overflowWrap: 'anywhere' }} onClose={() => setLink(null)}>Anyone with this link can open the invoice. It is shown once: {link}</Alert>}
      <PaperView paper={paper} />
      <PanelSection title="Payments">
        {payments.length === 0 ? <Empty>No payment yet.</Empty> : payments.map((p) => (
          <Row key={p.payment} title={`${formatMoney(p.amount)} · ${p.reference ?? 'Payment'}`} note={`${formatDateTime(p.paidAt ?? p.at)} · matched by ${p.by}`}>
            {manager && button('Remove', () => void ask('Remove this payment from the invoice?', 'The payment itself is kept and can be matched again.', 'Remove', () => unmatchPayment(org.slug, id, p.payment), 'The payment is free again.'))}
          </Row>
        ))}
      </PanelSection>
      <PanelSection title="Emails">
        {messages.length === 0 ? <Empty>No email yet.</Empty> : messages.map((m) => (
          <Row key={m.id} title={m.subject} note={`${m.to} · ${formatDateTime(m.at)}${m.error ? ` · ${m.error}` : ''}`}><Status value={m.status} /></Row>
        ))}
      </PanelSection>
      {active.length > 0 && (
        <PanelSection title="Open links">
          {active.map((l) => (
            <Row key={l.id} title={`Made ${formatDateTime(l.createdAt)}`} note="Opens this invoice without sign-in.">
              {manager && button('Close link', () => void ask('Close this link?', 'Whoever has it can no longer open the invoice.', 'Close link', () => closeLink(org.slug, id, l.id), 'The link is closed.'))}
            </Row>
          ))}
        </PanelSection>
      )}
      {dialog === 'edit' && settings && <InvoiceEditor record={record} settings={settings} onClose={() => setDialog(null)} onSaved={changed} />}
      {dialog === 'issue' && <IssueDialog record={record} onClose={() => setDialog(null)} onDone={changed} />}
      {dialog === 'send' && <SendDialog record={record} onClose={() => setDialog(null)} onDone={changed} />}
      {dialog === 'pay' && <PayDialog record={record} onClose={() => setDialog(null)} onDone={changed} />}
      {dialog === 'match' && <MatchDialog record={record} onClose={() => setDialog(null)} onDone={changed} />}
      {dialog === 'cancel' && <CancelDialog record={record} onClose={() => setDialog(null)} onDone={changed} />}
    </DetailDrawer>
  );
}

export function Row({ title, note, children }: Readonly<{ title: string; note: string; children?: ReactNode }>) {
  return (
    <Stack direction="row" spacing={1} sx={{ alignItems: 'center', py: 0.5 }}>
      <Stack sx={{ flexGrow: 1, minWidth: 0 }}>
        <Typography variant="body2">{title}</Typography>
        <Typography variant="caption" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{note}</Typography>
      </Stack>
      {children}
    </Stack>
  );
}

type DialogProps = Readonly<{ record: PortalRecord; onClose: () => void; onDone: () => void }>;

function IssueDialog({ record, onClose, onDone }: DialogProps) {
  const { org } = usePortal();
  const email = str(record.values.customerEmail);
  const form = useSchemaForm(issueSchema, {
    defaultValues: { issueDate: str(record.values.issueDate) || dates.todayKey(), send: email !== '', message: '' },
    onSubmit: async (values) => {
      await issueInvoice(org.slug, record.id, values);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title="Issue this invoice" description="It gets the next number and is not changed after this." submitLabel="Issue" onClose={onClose}>
      <FormDate name="issueDate" label="Invoice date" />
      <FormSwitch name="send" disabled={!email} label={email ? `Email it to ${email}` : 'Add a customer email to send it'} />
      {form.watch('send') && <FormText name="message" label="Message" hint="Empty: the note from the invoice settings." multiline minRows={3} />}
    </FormDialog>
  );
}

function SendDialog({ record, onClose, onDone }: DialogProps) {
  const { org } = usePortal();
  const form = useSchemaForm(sendInvoiceSchema, {
    defaultValues: { to: str(record.values.customerEmail), message: '' },
    onSubmit: async (values) => {
      await sendInvoice(org.slug, record.id, values);
      notifySuccess('The invoice is on its way.');
      onDone();
    },
  });
  return (
    <FormDialog form={form} title="Send this invoice" submitLabel="Send" onClose={onClose}>
      <FormText name="to" label="To" type="email" />
      <FormText name="message" label="Message" hint="Empty: the note from the invoice settings." multiline minRows={3} />
    </FormDialog>
  );
}

const METHODS = [['bank-transfer', 'Bank transfer'], ['upi', 'UPI'], ['card', 'Card'], ['netbanking', 'Net banking'], ['wallet', 'Wallet'], ['cash', 'Cash'], ['other', 'Other']].map(([value, label]) => ({ value: value!, label: label! }));

function PayDialog({ record, onClose, onDone }: DialogProps) {
  const { org } = usePortal();
  const due = num(record.values.balanceDue) ?? 0;
  const email = str(record.values.customerEmail);
  const [requestId] = useState(newRequestId);
  const form = useSchemaForm(takePaymentSchema, {
    defaultValues: { amount: String(due), method: 'bank-transfer', paidOn: dates.todayKey(), reference: '', receipt: email !== '' },
    onSubmit: async (values) => {
      await takePayment(org.slug, record.id, { ...values, requestId });
      onDone();
    },
  });
  return (
    <FormDialog form={form} title="Record a payment" description={`${formatMoney(due)} is still due.`} submitLabel="Record payment" onClose={onClose}>
      <FormMoney name="amount" label="Amount" />
      <FormSelect name="method" label="Method" options={METHODS} />
      <FormDate name="paidOn" label="Paid on" />
      <FormText name="reference" label="Bank reference" hint="The transfer, cheque or receipt number." />
      <FormSwitch name="receipt" label="Email a receipt to the customer" disabled={!email} />
    </FormDialog>
  );
}

function MatchDialog({ record, onClose, onDone }: DialogProps) {
  const { org } = usePortal();
  const due = num(record.values.balanceDue) ?? 0;
  const list = useApi<{ payments: OpenPayment[] }>(invoicePath(org.slug, record.id, '/payments'));
  const payments = list.data?.payments ?? [];
  const form = useSchemaForm(matchSchema, {
    defaultValues: { payment: '', amount: '' },
    onSubmit: async (values) => {
      await matchPayment(org.slug, record.id, values.payment, values.amount);
      onDone();
    },
  });
  const pick = (id: string) => form.setValue('amount', String(Math.min(due, payments.find((p) => p.id === id)!.free)));
  return (
    <FormDialog form={form} title="Match a payment" description={`Money already received, put against this invoice. ${formatMoney(due)} is still due.`} submitLabel="Match" disabled={!form.watch('payment')} onClose={onClose}>
      <Loaded from={list}>
        {() => (payments.length === 0 ? <Empty>No received payment has money left to match.</Empty> : (
          <>
            <FormSelect name="payment" label="Payment" onChange={pick} options={payments.map((p) => ({ value: p.id, label: `${p.reference} · ${p.customer ?? 'no name'} · ${formatMoney(p.free)} free${p.sameCustomer ? ' · same customer' : ''}` }))} />
            <FormMoney name="amount" label="Amount" />
          </>
        ))}
      </Loaded>
    </FormDialog>
  );
}

function CancelDialog({ record, onClose, onDone }: DialogProps) {
  const { org } = usePortal();
  return (
    <NoteDialog
      title="Cancel this invoice" description="It keeps its number and stays in the list as cancelled." submitLabel="Cancel invoice" danger onClose={onClose} label="Reason" missing="Say why the invoice is cancelled." rows={2}
      save={async (reason) => {
        await cancelInvoice(org.slug, record.id, reason);
        onDone();
      }}
    />
  );
}
