/** Bills: the last ones made, and one bill with its receipt, its refunds, and the voiding or refunding of it. */
import {
  Card, dateTimeText, FormDialog, FormMoney, FormPassword, FormSelect, FormText, listQuery, moduleApi, OpenRow, rules, ScrollBox, sectionPath, StatusChip, useApi, useChoices, usePortal,
  useSchemaForm, withQuery, y, type InferType, type RecordPage, type Tone,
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
import type { Manager, Sale } from './api.ts';
import { Loaded, money, named, Page, send, useDesk } from './common.tsx';
import { viewOf } from './Counter.tsx';
import { Receipt } from './Receipt.tsx';

const TONE: Readonly<Record<string, Tone>> = { completed: 'good', voided: 'bad', refunded: 'warn', 'partly-refunded': 'warn' };

export const undoSchema = (refund: boolean, left: number) => y.object({
  reason: y.string().required('Choose why.'),
  note: rules.text(300),
  amount: refund
    ? rules.money().typeError('Enter a number').moreThan(0, 'Enter an amount above 0').required('Enter the amount').max(left, 'This is more than is left to give back.')
    : rules.money().optional(),
  method: refund ? y.string().required('Choose how it goes back.') : y.string(),
  staff: y.string().required('Choose the manager.'),
  pin: y.string().trim().required('Enter the PIN.').matches(/^\d{4,8}$/, 'A PIN is 4 to 8 digits.'),
});

function UndoDialog({ sale, refund, types, onClose, done }: Readonly<{ sale: Sale; refund: boolean; types: string[]; onClose: () => void; done: () => void }>) {
  const desk = useDesk();
  const reasons = useChoices('refunds', 'reason').offered();
  const managers = useApi<{ managers: Manager[] }>(desk.url('managers'));
  const left = Math.round((sale.values.total - sale.values.refunded) * 100) / 100;
  const schema = undoSchema(refund, left);
  const form = useSchemaForm(schema, {
    defaultValues: { reason: '', note: '', amount: String(left), method: types[0]!, staff: '', pin: '' },
    onSubmit: async ({ staff, pin, ...v }: InferType<typeof schema>) => {
      await send('POST', desk.url(`sales/${sale.id}/${refund ? 'refund' : 'void'}`), { ...v, approval: { staff, pin } });
      done();
      onClose();
    },
  });
  return (
    <FormDialog form={form} title={refund ? 'Give money back' : 'Void this bill'} submitLabel={refund ? 'Give back' : 'Void'} danger onClose={onClose}>
      <FormSelect name="reason" label="Why" options={reasons} required />
      {refund && <FormMoney name="amount" label="Amount" required />}
      {refund && <FormSelect name="method" label="Given back as" options={types.map((t) => ({ value: t, label: t.toUpperCase() }))} required />}
      <FormText name="note" label="Note" />
      <FormSelect name="staff" label="Approved by" options={(managers.data?.managers ?? []).map((m) => ({ value: m.id, label: m.name }))} required />
      <FormPassword name="pin" label="Manager's PIN" required />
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
          const standing = !['voided', 'refunded'].includes(sale.values.status);
          return (
            <Stack spacing={2}>
              <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
                <StatusChip label={sale.values.status} tone={TONE[sale.values.status]} />
                {sale.values.approvedBy && <span>Approved by {sale.values.approvedBy}</span>}
                {sale.values.refunded > 0 && <span>Given back {money(sale.values.refunded)}</span>}
                {standing && <Button color="error" disabled={sale.values.refunded > 0} onClick={() => setUndo('void')}>Void</Button>}
                {standing && <Button onClick={() => setUndo('refund')}>Refund</Button>}
              </Stack>
              {sale.rules && <Receipt view={viewOf(sale, sale.rules)} />}
              {sale.detail.warnings.map((w) => <Card key={w} title="Note">{w}</Card>)}
              {undo && catalog.data && <UndoDialog sale={sale} refund={undo === 'refund'} types={catalog.data.paymentTypes} onClose={() => setUndo(null)} done={state.reload} />}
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
