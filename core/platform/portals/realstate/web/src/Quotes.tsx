/** Cost sheets: what a unit costs a buyer on a payment plan, line by line, with discounts that may wait for an owner. */
import {
  Card, DownloadButton, Form, FormCheckboxes, FormMoney, FormRecordInput, FormSelect, FormSubmit, FormText, listQuery, moduleApi, useApi, usePortal, useSchemaForm, withQuery, y,
  type InferType, type RecordPage,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { Preview, Quote, Row } from './api.ts';
import { act, Choice, Line, Lines, Loaded, money, Page, send, Side, useDesk, useOptions } from './common.tsx';

export function Rows({ rows }: Readonly<{ rows: Row[] }>) {
  return (
    <Table size="small" aria-label="Cost sheet">
      <TableBody>
        {rows.map((r) => (
          <TableRow key={r.what}>
            <TableCell sx={{ fontWeight: r.what === 'All in' || r.what === 'Agreement value' ? 700 : 400 }}>{r.what}</TableCell>
            <TableCell align="right">{r.text}</TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}

export const quoteSchema = y.object({
  unit: y.string().required('Choose the unit.'),
  buyer: y.string().default(''),
  plan: y.string().default(''),
  discount: y.number().transform((v, typed) => (typed === '' ? 0 : v)).typeError('Enter a number').min(0, 'Amounts cannot be negative').default(0),
  discountReason: y.string().trim().max(200).default('')
    .when('discount', { is: (d: number) => d > 0, then: (s) => s.required('Say why there is a discount.') }),
  leaveOut: y.array(y.string().required()).default([]),
});
type Ask = InferType<typeof quoteSchema>;

function NewQuote() {
  const desk = useDesk('quotes');
  const units = useOptions('units', 'number');
  const plans = useOptions('plans');
  // The buyer the address names, to show by name.
  const buyers = useOptions('buyers');
  const from = buyers.find((b) => b.value === desk.query.get('buyer'));
  const [preview, setPreview] = useState<Preview | null>(null);
  const form = useSchemaForm(quoteSchema, {
    defaultValues: { unit: desk.query.get('unit') ?? '', buyer: desk.query.get('buyer') ?? '', plan: '', discount: '', discountReason: '', leaveOut: [] as string[] },
    onSubmit: async (v: Ask) => {
      const q = await send<Quote>('POST', desk.api('quotes'), v);
      desk.go(`/${q.record.id}`);
    },
  });
  const work = async () => {
    const v = form.getValues();
    await act(async () => setPreview(await send<Preview>('POST', desk.api('quotes/preview'), { ...v, discount: Number(v.discount) || 0 })), 'Worked out.');
  };
  const optional = (preview?.lines ?? []).filter((l) => l.optional).map((l) => ({ value: l.charge, label: `${l.name} (${money(l.amount)})` }));
  return (
    <Page title="New cost sheet" actions={<Button onClick={() => desk.go('')}>Back</Button>}>
      <Side>
        <Card title="What and for whom">
          <Form form={form} label="New cost sheet">
            <FormSelect name="unit" label="Unit" options={units} required />
            <FormRecordInput field={{ key: 'buyer', label: 'Buyer', type: 'ref', module: 'buyers' }} link={from && { id: from.value, title: from.label, deleted: false }} />
            <FormSelect name="plan" label="Payment plan" options={plans} none="" />
            <FormMoney name="discount" label="Discount" />
            <FormText name="discountReason" label="Why the discount" />
            {optional.length > 0 && <FormCheckboxes name="leaveOut" label="Leave out" options={optional} />}
            <Stack direction="row" sx={{ gap: 1 }}>
              <Button variant="outlined" color="inherit" onClick={() => void work()}>Work it out</Button>
              <FormSubmit>Save cost sheet</FormSubmit>
            </Stack>
          </Form>
        </Card>
        <Card title="What it costs">
          {preview ? (
            <Stack spacing={1}>
              <Rows rows={preview.rows} />
              {preview.needsApproval && <Typography color="warning.main">The discount is {preview.discountPercent}%: an owner or admin approves it first.</Typography>}
            </Stack>
          ) : <Typography color="text.secondary">Choose a unit and work it out.</Typography>}
        </Card>
      </Side>
    </Page>
  );
}

function QuotePage({ id }: Readonly<{ id: string }>) {
  const desk = useDesk('quotes');
  const state = useApi<Quote>(desk.api(`quotes/${id}`));
  const step = (s: string, done: string) => void act(() => send('POST', desk.api(`quotes/${id}/${s}`)), done).then(state.reload);
  return (
    <Loaded state={state}>
      {(q) => {
        const v = q.record.values as Record<string, string>;
        const status = v.status!;
        return (
          <Page
            title={`Cost sheet ${v.number}`} description={[q.unit && `Unit ${q.unit.number}`, q.buyer?.name, v.validUntil && `valid until ${v.validUntil}`].filter(Boolean).join(' · ')}
            actions={<Button onClick={() => desk.go('')}>Back</Button>}
          >
            <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
              <Choice module="quotes" value={status} />
              {['draft', 'approved'].includes(status) && <Button onClick={() => step('send', 'Sent to the buyer.')}>Send to the buyer</Button>}
              {status === 'approval' && desk.boss && <Button onClick={() => step('approve', 'Approved.')}>Approve the discount</Button>}
              {status === 'approval' && desk.boss && <Button color="error" onClick={() => step('reject', 'Refused.')}>Refuse</Button>}
              {['draft', 'approved', 'sent'].includes(status) && <Button variant="contained" color="inherit" onClick={() => desk.open('bookings', `/new?quote=${id}`)}>Book</Button>}
              <DownloadButton path={desk.api(`quotes/${id}/pdf`)} fileName={`${v.number}.pdf`}>PDF</DownloadButton>
            </Stack>
            <Card><Rows rows={q.rows} /></Card>
            {v.discountReason && <Typography variant="body2">Discount: {v.discountReason}</Typography>}
          </Page>
        );
      }}
    </Loaded>
  );
}

function List({ title }: Readonly<{ title: string }>) {
  const desk = useDesk('quotes');
  const { org } = usePortal();
  const state = useApi<RecordPage>(withQuery(moduleApi(org.slug, 'quotes'), listQuery({ pageSize: 100, sort: { field: 'createdAt', dir: 'desc' } })));
  return (
    <Page title={title} actions={<Button variant="contained" color="inherit" onClick={() => desk.go('/new')}>New cost sheet</Button>}>
      <Loaded state={state}>
        {(page) => (
          <Lines title="Latest cost sheets" empty="No cost sheets yet.">
            {page.items.map((r) => (
              <Line
                key={r.id} main={<Link component="button" onClick={() => desk.go(`/${r.id}`)}>{String(r.values.number)}</Link>}
                detail={`${money(Number(r.values.total))} · valid until ${String(r.values.validUntil)}`} end={<Choice module="quotes" value={String(r.values.status)} />}
              />
            ))}
          </Lines>
        )}
      </Loaded>
    </Page>
  );
}

export function Quotes({ title }: Readonly<{ title: string }>) {
  const { parts } = useDesk('quotes');
  if (parts[0] === 'new') return <NewQuote />;
  return parts[0] ? <QuotePage id={parts[0]} /> : <List title={title} />;
}
