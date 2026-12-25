/** The Customers section: who buys, at `/o/:org/customers`, and one customer with their orders, returns, reviews, points and store credit at `…/:id`. */
import { ActionButton, Card, DetailHero, DetailPage, Empty, FormDialog, formatDate, formatDateTime, formatMoney, FormRecordInput, ModuleDataTable, notifySuccess, recordSchema, request, ScrollBox, SectionHeader, StatTile, useApi, useConfirm, usePortal, useSchemaForm, type Module, type PortalRecord, MoreFields, t } from '@dashapp/platform-ui';
import Add from '@mui/icons-material/Add';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { NO_ADDRESS, num, text, yes, type CreditEntry, type Customer, type SavedAddress } from './api.ts';
import { act, AddressText, ChoiceChip, Facts, Missing, RecordLink, Row, useSection, useShop } from './common.tsx';
import { CREDIT_LABELS } from './labels.ts';
import { Chip } from './programs/Answers.tsx';
import { CreditDialog } from './programs/CreditPage.tsx';
import { formValues } from './values.ts';

const FIELDS = ['name', 'email', 'phone', 'line1', 'line2', 'city', 'region', 'postalCode', 'country', 'tags', 'note', 'marketing'];
const CONTACT = ['name', 'email', 'phone'];
const ADDRESS = ['line1', 'line2', 'city', 'region', 'postalCode', 'country'];

/** Adds a customer, or changes one. */
export function CustomerDialog({ module, record, onSaved, onClose }: Readonly<{ module: Module; record?: PortalRecord; onSaved: (saved: Customer) => void; onClose: () => void }>) {
  const { api } = useShop();
  const fields = module.fields.filter((f) => FIELDS.includes(f.key));
  const form = useSchemaForm(recordSchema(fields), {
    defaultValues: formValues(fields, record),
    onSubmit: async (values) => {
      const saved = await request<Customer>(`${api}/customers${record ? `/${record.id}` : ''}`, { method: record ? 'PUT' : 'POST', body: { ...(record ? { version: record.version } : {}), values } });
      notifySuccess(record ? 'The customer was changed.' : 'The customer was added.');
      onSaved(saved);
      onClose();
    },
  });
  const onTop = (f: Module['fields'][number]) => f.required || CONTACT.includes(f.key);
  const input = (f: Module['fields'][number]) => <FormRecordInput key={f.key} field={f} module={module.id} />;
  return (
    <FormDialog title={record ? `Edit ${text(record, 'name')}` : 'New customer'} maxWidth="md" form={form} onClose={onClose}>
      <Row>{fields.filter(onTop).map(input)}</Row>
      <MoreFields title={t('Address')}>
        <Row>{fields.filter((f) => !onTop(f) && ADDRESS.includes(f.key)).map(input)}</Row>
      </MoreFields>
      <MoreFields title={t('More options')}>
        <Row>{fields.filter((f) => !onTop(f) && !ADDRESS.includes(f.key)).map(input)}</Row>
      </MoreFields>
    </FormDialog>
  );
}

function useModule(id: string): Module {
  return usePortal().definition.modules.find((m) => m.id === id)!;
}

function CustomerList({ title, onOpen }: Readonly<{ title: string; onOpen: (id: string) => void }>) {
  const module = useModule('customers');
  const [adding, setAdding] = useState(false);
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description={module.description} actions={<Button variant="contained" color="inherit" startIcon={<Add />} onClick={() => setAdding(true)}>New customer</Button>} />
      <ModuleDataTable module={module} tableId="ecomm-customers" onRowClick={(r) => onOpen(r.id)} searchPlaceholder="Search name, email or phone" emptyText="No customers yet. The first order adds one." />
      {adding && <CustomerDialog module={module} onSaved={(saved) => onOpen(saved.record.id)} onClose={() => setAdding(false)} />}
    </Stack>
  );
}

function Orders({ orders }: Readonly<{ orders: PortalRecord[] }>) {
  if (!orders.length) return <Empty>No orders yet.</Empty>;
  return (
    <ScrollBox label="Orders">
      <Table size="small" aria-label="Orders">
        <TableHead><TableRow><TableCell>Order</TableCell><TableCell>Placed</TableCell><TableCell>Status</TableCell><TableCell align="right">Total</TableCell></TableRow></TableHead>
        <TableBody>
          {orders.map((o) => (
            <TableRow key={o.id}>
              <TableCell><RecordLink section="orders" id={o.id}>{text(o, 'number')}</RecordLink></TableCell>
              <TableCell>{formatDateTime(o.createdAt)}</TableCell>
              <TableCell><ChoiceChip module="orders" field="status" value={o.values.status} /></TableCell>
              <TableCell align="right">{formatMoney(num(o, 'total'))}</TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

function Returns({ returns }: Readonly<{ returns: PortalRecord[] }>) {
  if (!returns.length) return <Empty>Nothing was sent back.</Empty>;
  return (
    <Stack spacing={1}>
      {returns.map((r) => (
        <Stack key={r.id} direction="row" spacing={1.5} sx={{ alignItems: 'center' }}>
          <RecordLink section="returns" id={r.id}>{text(r, 'number')}</RecordLink>
          <ChoiceChip module="returns" field="status" value={r.values.status} />
          <Typography variant="body2">{text(r, 'items')}</Typography>
        </Stack>
      ))}
    </Stack>
  );
}

function Reviews({ reviews }: Readonly<{ reviews: PortalRecord[] }>) {
  if (!reviews.length) return <Empty>No reviews yet.</Empty>;
  return (
    <Stack spacing={1}>
      {reviews.map((r) => (
        <Stack key={r.id} spacing={0.25}>
          <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center' }}>
            <Typography variant="body2" sx={{ fontWeight: 600 }}>{text(r, 'rating')} of 5</Typography>
            <ChoiceChip module="reviews" field="status" value={r.values.status} />
          </Stack>
          <Typography variant="body2" sx={{ whiteSpace: 'pre-line' }}>{text(r, 'comment')}</Typography>
        </Stack>
      ))}
    </Stack>
  );
}

function Points({ points }: Readonly<{ points: PortalRecord[] }>) {
  if (!points.length) return <Empty>No points yet.</Empty>;
  return (
    <ScrollBox label="Points">
      <Table size="small" aria-label="Points">
        <TableHead><TableRow><TableCell>When</TableCell><TableCell>What</TableCell><TableCell>Order</TableCell><TableCell align="right">Points</TableCell><TableCell align="right">Balance</TableCell></TableRow></TableHead>
        <TableBody>
          {points.map((p) => (
            <TableRow key={p.id}>
              <TableCell>{formatDateTime(p.createdAt)}</TableCell>
              <TableCell><ChoiceChip module="loyalty-entries" field="kind" value={p.values.kind} />{text(p, 'note') && <Typography variant="caption" component="div">{text(p, 'note')}</Typography>}</TableCell>
              <TableCell>{text(p, 'orderNumber')}</TableCell>
              <TableCell align="right">{num(p, 'points')}</TableCell>
              <TableCell align="right">{num(p, 'balance')}</TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

function Credit({ log }: Readonly<{ log: CreditEntry[] }>) {
  if (!log.length) return <Empty>No store credit yet.</Empty>;
  return (
    <ScrollBox label="Store credit">
      <Table size="small" aria-label="Store credit">
        <TableHead><TableRow><TableCell>When</TableCell><TableCell>What</TableCell><TableCell>Order</TableCell><TableCell>Until</TableCell><TableCell align="right">Amount</TableCell><TableCell align="right">Left</TableCell></TableRow></TableHead>
        <TableBody>
          {log.map((e) => (
            <TableRow key={e.id}>
              <TableCell>{formatDateTime(e.at)}</TableCell>
              <TableCell><Chip labels={CREDIT_LABELS} value={e.kind} />{e.note && <Typography variant="caption" component="div">{e.note}</Typography>}</TableCell>
              <TableCell>{e.order}</TableCell>
              <TableCell>{e.until && formatDate(e.until)}</TableCell>
              <TableCell align="right">{formatMoney(e.amount)}</TableCell>
              <TableCell align="right">{formatMoney(e.balance)}</TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

/** What the customer keeps in their account. */
function Addresses({ addresses }: Readonly<{ addresses: SavedAddress[] }>) {
  return (
    <Card title="Saved addresses">
      <Stack spacing={1.25}>
        {addresses.map((a) => (
          <div key={a.id}>
            <Typography variant="body2" sx={{ fontWeight: 600 }}>{a.label || 'Address'}{a.main && ' (first choice)'}</Typography>
            <AddressText value={{ ...NO_ADDRESS, ...a.address }} />
          </div>
        ))}
      </Stack>
    </Card>
  );
}

function CustomerView({ id }: Readonly<{ id: string }>) {
  const { api, manager } = useShop();
  const { base, go } = useSection('customers');
  const module = useModule('customers');
  const confirm = useConfirm();
  const state = useApi<Customer>(`${api}/customers/${encodeURIComponent(id)}`);
  const [editing, setEditing] = useState(false);
  const [adjusting, setAdjusting] = useState(false);
  const data = state.data;
  if (!data) return <DetailPage backTo={base} backLabel="Customers" hero={null} loading={!state.error} error={state.error} onRetry={state.reload} />;
  const { record } = data;
  const remove = async () => {
    if (!await confirm({ title: `Delete ${text(record, 'name')}?`, message: 'Only a customer without orders can be deleted.', confirmLabel: 'Delete', destructive: true })) return;
    if (await act(() => request(`${api}/customers/${record.id}`, { method: 'DELETE' }), 'The customer was deleted.')) go('', true);
  };
  return (
    <DetailPage backTo={base} backLabel="Customers" tabsLabel="Customer" hero={(
      <DetailHero title={text(record, 'name')} subtitle={[text(record, 'email'), text(record, 'phone')].filter(Boolean).join(' · ')} tags={(record.values.tags ?? []) as string[]}
        actions={<>
          <ActionButton label="Edit" onClick={() => setEditing(true)} />
          {manager && <ActionButton label="Give or take credit" onClick={() => setAdjusting(true)} />}
          {manager && <ActionButton label="Delete" onClick={() => void remove()} />}
        </>}
        stats={<>
          <StatTile label="Orders" value={num(record, 'orders')} />
          <StatTile label="Spent" value={formatMoney(num(record, 'spent'))} />
          {(data.loyaltyOn || num(record, 'points') > 0) && <StatTile label="Points" value={num(record, 'points')} hint={`Worth ${formatMoney(data.pointsWorth)}`} />}
          {data.creditLog.length > 0 && <StatTile label="Store credit" value={formatMoney(data.credit)} />}
        </>} />
    )} tabs={[
      { value: 'orders', label: 'Orders', count: data.orders.length, content: <Orders orders={data.orders} /> },
      { value: 'returns', label: 'Returns', count: data.returns.length, content: <Returns returns={data.returns} /> },
      { value: 'reviews', label: 'Reviews', count: data.reviews.length, content: <Reviews reviews={data.reviews} /> },
      { value: 'points', label: 'Points', count: data.points.length, content: <Points points={data.points} /> },
      { value: 'credit', label: 'Store credit', count: data.creditLog.length, content: <Credit log={data.creditLog} /> },
    ]} side={<>
      <Card title="Address"><AddressText value={{ ...NO_ADDRESS, ...Object.fromEntries(['line1', 'line2', 'city', 'region', 'postalCode', 'country'].map((k) => [k, text(record, k)])) }} /></Card>
      {data.addresses.length > 0 && <Addresses addresses={data.addresses} />}
      <Facts title="About" columns={1} items={[['Signs in to the shop', yes(record, 'account') ? 'Yes' : 'No'], ['Wants news and offers', yes(record, 'marketing') ? 'Yes' : 'No'], ['Since', formatDateTime(record.createdAt)], ['Note', text(record, 'note')]]} />
    </>}>
      {editing && <CustomerDialog module={module} record={record} onSaved={state.reload} onClose={() => setEditing(false)} />}
      {adjusting && <CreditDialog customer={record.id} onSaved={state.reload} onClose={() => setAdjusting(false)} />}
    </DetailPage>
  );
}

export function CustomersPage({ title }: Readonly<{ title: string }>) {
  const { parts, go } = useSection('customers');
  const [id, ...more] = parts;
  if (!id) return <CustomerList title={title} onOpen={(to) => go(`/${to}`)} />;
  return more.length ? <Missing onBack={() => go('')} /> : <CustomerView key={id} id={id} />;
}
