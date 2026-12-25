/** Bills: the last ones made, and one bill with its receipt, its refunds, and the voiding or refunding of it. */
import {
  Card, dateTimeText, FormDialog, FormMoney, FormNumber, FormSelect, FormSwitch, FormText, listQuery, moduleApi, notifySuccess, OpenRow, rules, ScrollBox, sectionPath, StatusChip, useApi, useChoices, usePortal, useSchemaForm, useWatch, withQuery, y, type InferType, type RecordPage, type Tone, MoreFields, t,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import { useState } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import type { Sale, SaleLine } from './api.ts';
import { Loaded, money, named, Page, send, useDesk } from './common.tsx';
import { viewOf } from './Counter.tsx';
import { manager, ManagerFields } from './Dialogs.tsx';
import { Receipt } from './Receipt.tsx';

const TONE: Readonly<Record<string, Tone>> = { completed: 'good', voided: 'bad', refunded: 'warn', 'partly-refunded': 'warn' };

export const voidSchema = y.object({ reason: y.string().required('Choose why.'), note: rules.text(300), ...manager });

const cents = (n: number) => Math.round(n * 100);
/** The name of a line's field: how many of it go back. */
const field = (line: number) => `line${line}`;
/** How many of a line can still go back. */
const leftOf = (l: SaleLine) => l.qty - (l.returned ?? 0);

/** What goes back: chosen items or an amount, now with a manager's PIN or later when a manager has answered. */
export const refundSchema = (lines: SaleLine[], left: number) => {
  const byItem = lines.map((l, i) => [field(i), y.number().typeError('Enter a number').min(0, 'Use 0 or more').max(leftOf(l), `At most ${leftOf(l)}`).default(0)] as const);
  const now = (s: typeof manager.staff) => s.when('later', { is: true, then: () => y.string().default('') });
  return y.object({
    ...Object.fromEntries(byItem),
    what: y.string().required('Choose what goes back.'),
    amount: rules.money().typeError('Enter a number').when('what', {
      is: 'amount', then: (s) => s.moreThan(0, 'Enter an amount above 0').required('Enter the amount').max(left, 'This is more than is left to give back.'), otherwise: (s) => s.optional(),
    }),
    method: y.string().required('Choose how it goes back.'),
    reason: y.string().required('Choose why.'),
    note: rules.text(300),
    later: y.boolean().default(false),
    staff: now(manager.staff),
    pin: now(manager.pin),
  }).test('some', 'Choose what goes back.', function some(v) {
    const chosen = v.what !== 'items' || lines.some((_, i) => Number((v as Record<string, unknown>)[field(i)]) > 0);
    return chosen || this.createError({ path: field(0), message: 'Choose what goes back.' });
  });
};

type UndoProps = Readonly<{ sale: Sale; onClose: () => void; done: () => void }>;

function VoidDialog({ sale, onClose, done }: UndoProps) {
  const desk = useDesk();
  const reasons = useChoices('refunds', 'reason').offered();
  const form = useSchemaForm(voidSchema, {
    defaultValues: { reason: '', note: '', staff: '', pin: '' },
    onSubmit: async ({ staff, pin, ...v }: InferType<typeof voidSchema>) => {
      await send('POST', desk.url(`sales/${sale.id}/void`), { ...v, approval: { staff, pin } });
      done();
      onClose();
    },
  });
  return (
    <FormDialog form={form} title="Void this bill" submitLabel="Void" danger onClose={onClose}>
      <FormSelect name="reason" label="Why" options={reasons} required />
      <FormText name="note" label="Note" />
      <ManagerFields />
    </FormDialog>
  );
}

function RefundDialog({ sale, types, onClose, done }: UndoProps & Readonly<{ types: string[] }>) {
  const desk = useDesk();
  const reasons = useChoices('refunds', 'reason').offered();
  const { lines } = sale.detail;
  const left = (cents(sale.values.total) - cents(sale.values.refunded) - cents(sale.values.refunding ?? 0)) / 100;
  const online = sale.onlineLeft ?? 0;
  const methods = [...(online > 0 ? [{ value: 'original', label: `Original online payment (up to ${money(online)})` }] : []), ...types.map((t) => ({ value: t, label: t.toUpperCase() }))];
  const form = useSchemaForm(refundSchema(lines, left), {
    defaultValues: {
      ...Object.fromEntries(lines.map((_, i) => [field(i), '0'])), what: 'items', amount: String(left), method: methods[0]!.value, reason: '', note: '', later: false, staff: '', pin: '',
    } as Record<string, unknown>,
    onSubmit: async (v: Record<string, unknown>) => {
      const items = lines.map((_, line) => ({ line, qty: Number(v[field(line)]) })).filter((t) => t.qty > 0);
      const give = { ...(v.what === 'items' ? { items } : { amount: v.amount }), method: v.method, reason: v.reason, note: v.note };
      if (v.later) await send('POST', desk.url(`sales/${sale.id}/refund/ask`), give);
      else await send('POST', desk.url(`sales/${sale.id}/refund`), { ...give, approval: { staff: v.staff, pin: v.pin } });
      notifySuccess(v.later ? 'Asked. A manager answers under Refund requests.' : 'The money goes back.');
      done();
      onClose();
    },
  });
  const [what, later] = useWatch({ control: form.control, name: ['what', 'later'] });
  return (
    <FormDialog form={form} title="Give money back" description={`${money(left)} is left of this bill.`} submitLabel={later ? 'Ask a manager' : 'Give back'} onClose={onClose}>
      <FormSelect name="what" label="What goes back" options={[{ value: 'items', label: 'Chosen items' }, { value: 'amount', label: 'An amount' }]} required />
      {what === 'items' && lines.map((l, i) => leftOf(l) > 0 && <FormNumber key={field(i)} name={field(i)} label={`${l.name} (of ${leftOf(l)})`} hint={`${money(l.total / l.qty)} each`} />)}
      {what === 'amount' && <FormMoney name="amount" label="Amount" required />}
      <FormSelect name="method" label="Given back as" options={methods} required />
      <FormSelect name="reason" label="Why" options={reasons} required />
      <MoreFields title={t('More options')}>
        <Stack spacing={2}>
          <FormText name="note" label="Note" />
        </Stack>
      </MoreFields>
      <FormSwitch name="later" label="Ask a manager to approve it later" />
      {!later && <ManagerFields />}
    </FormDialog>
  );
}

function BillView({ id }: Readonly<{ id: string }>) {
  const desk = useDesk();
  const navigate = useNavigate();
  const { org } = usePortal();
  const state = useApi<Sale>(desk.url(`sales/${id}`));
  const catalog = useApi<{ paymentTypes: string[] }>(desk.url('catalog'));
  const [undo, setUndo] = useState<'void' | 'refund' | null>(null);
  return (
    <Page title="Bill" actions={<Button onClick={() => void navigate(sectionPath(org.slug, 'sales'))}>Back</Button>}>
      <Loaded state={state}>
        {(sale) => {
          const going = sale.values.refunding ?? 0;
          const standing = !['voided', 'refunded'].includes(sale.values.status);
          return (
            <Stack spacing={2}>
              <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
                <StatusChip label={sale.values.status} tone={TONE[sale.values.status]} />
                {sale.values.approvedBy && <span>Approved by {sale.values.approvedBy}</span>}
                {sale.values.refunded > 0 && <span>Given back {money(sale.values.refunded)}</span>}
                {going > 0 && <span>On its way back {money(going)}</span>}
                {standing && <Button color="error" disabled={sale.values.refunded > 0} onClick={() => setUndo('void')}>Void</Button>}
                {standing && <Button onClick={() => setUndo('refund')}>Refund</Button>}
                {sale.values.status !== 'voided' && <Button component="a" href={desk.url(`sales/${sale.id}/bill.pdf`)} download>Bill PDF</Button>}
              </Stack>
              {sale.rules && <Receipt view={viewOf(sale, sale.rules)} />}
              {sale.detail.warnings.map((w) => <Card key={w} title="Note">{w}</Card>)}
              {undo === 'void' && <VoidDialog sale={sale} onClose={() => setUndo(null)} done={state.reload} />}
              {undo === 'refund' && catalog.data && <RefundDialog sale={sale} types={catalog.data.paymentTypes} onClose={() => setUndo(null)} done={state.reload} />}
            </Stack>
          );
        }}
      </Loaded>
    </Page>
  );
}

export function Sales({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const navigate = useNavigate();
  const { pathname } = useLocation();
  const choices = useChoices('sales', 'paymentType');
  const id = pathname.slice(sectionPath(org.slug, 'sales').length).split('/').filter(Boolean)[0];
  const list = useApi<RecordPage>(id ? null : withQuery(moduleApi(org.slug, 'sales'), listQuery({ filters: {}, pageSize: 50, sort: { field: 'soldAt', dir: 'desc' } })));
  if (id) return <BillView id={id} />;
  return (
    <Page title={title} description="The last 50 bills. Open one to print it, void it or give money back.">
      <Loaded state={list}>
        {(page) => (
          <ScrollBox label="Bills">
            <Table size="small" aria-label="Bills">
              <TableHead><TableRow>{['Bill', 'Sold', 'Customer', 'Paid with', 'Total', 'Status'].map((h) => <TableCell key={h}>{h}</TableCell>)}</TableRow></TableHead>
              <TableBody>
                {page.items.map((s) => (
                  <OpenRow key={s.id} onOpen={() => void navigate(`${sectionPath(org.slug, 'sales')}/${s.id}`)}>
                    <TableCell>{String(s.values.number)}</TableCell>
                    <TableCell>{dateTimeText(new Date(String(s.values.soldAt)))}</TableCell>
                    <TableCell>{String(s.values.customerName)}</TableCell>
                    <TableCell>{named(choices.options, String(s.values.paymentType))}</TableCell>
                    <TableCell>{money(Number(s.values.total))}</TableCell>
                    <TableCell><StatusChip label={String(s.values.status)} tone={TONE[String(s.values.status)]} /></TableCell>
                  </OpenRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </Loaded>
    </Page>
  );
}
