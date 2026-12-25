/** The Returns section: the desk at `/o/:org/returns` and one return at `…/:id`, from the request to the refund. */
import { ActionButton, Card, DetailHero, DetailPage, fileUrl, formatDateTime, formatMoney, FormDialog, FormText, ModuleDataTable, notifySuccess, request, rules, ScrollBox, SectionHeader, StatTile, UrlTabs, useApi, useChoices, usePortal, useSchemaForm, y, type ColumnFilter } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { isCount, photosOf, text, type Return } from '../api.ts';
import { fitted, linesAt } from '../checks.ts';
import { AskDialog, ChoiceChip, Facts, Missing, Photo, RecordLink, Timeline, useSection, useShop, type Ask } from '../common.tsx';
import { refunded, useMoneyAsks } from '../orders/OrderDialogs.tsx';
import { ParcelCard } from '../orders/ParcelCard.tsx';
import { BACK_LABELS } from '../parcel.tsx';
import { useMethods } from '../programs/Answers.tsx';

const VIEWS = [['all', 'All'], ['requested', 'Requested'], ['approved', 'On the way back'], ['received', 'To refund'], ['refunded', 'Refunded'], ['rejected', 'Rejected'], ['closed', 'Closed']]
  .map(([value, label]) => ({ value: value!, label: label!, filters: (value === 'all' ? [] : [{ field: 'status', op: 'eq', value }]) as ColumnFilter[] }));

function ReturnList({ title, onOpen }: Readonly<{ title: string; onOpen: (id: string) => void }>) {
  const module = usePortal().definition.modules.find((m) => m.id === 'returns')!;
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description={`${module.description} Open a return from its order.`} />
      <UrlTabs label="Returns" items={VIEWS}>
        {(value) => (
          <ModuleDataTable key={value} module={module} tableId="ecomm-returns" externalFilters={VIEWS.find((v) => v.value === value)!.filters}
            onRowClick={(r) => onOpen(r.id)} searchPlaceholder="Search returns, orders, customers" emptyText="No returns here." />
        )}
      </UrlTabs>
    </Stack>
  );
}

type Step = 'approve' | 'reject' | 'receive' | 'refund' | 'close';
type DialogProps = Readonly<{ data: Return; onSaved: (next: Return) => void; onClose: () => void }>;

/** Of each line no more than came back. */
const receiveSchema = (data: Return) => y.object({
  restock: y.array(rules.text().test('range', '', (value, { path, createError }) => {
    const { quantity } = data.lines[Number(/\d+/.exec(path)![0])]!;
    return (isCount(value) && Number(value) <= quantity) || createError({ message: `Enter 0 to ${quantity}.` });
  })).defined(),
  note: rules.text(1000),
});

/** Goods are here: how many of each piece can be sold again. */
function Receive({ data, onSaved, onClose }: DialogProps) {
  const { api } = useShop();
  const form = useSchemaForm(receiveSchema(data), {
    defaultValues: { restock: data.lines.map((l) => String(l.quantity)), note: '' },
    onSubmit: async ({ restock: again, note }) => {
      const at = again.flatMap((n, i) => (Number(n) ? [i] : []));
      const restock = at.map((i) => ({ variant: data.lines[i]!.variant, quantity: Number(again[i]) }));
      const body = { version: data.record.version, status: 'received', restock, note };
      onSaved(await fitted(request<Return>(`${api}/returns/${data.record.id}/status`, { method: 'POST', body }), linesAt('restock', at)));
      notifySuccess('The goods are in.');
      onClose();
    },
  });
  return (
    <FormDialog title="The goods are here" description="Enter how many pieces can be sold again; they go back in stock." submitLabel="Take them in" form={form} onClose={onClose}>
      {data.lines.map((l, i) => <FormText key={l.variant} name={`restock.${i}`} label={`${l.title}: back in stock`} size="small" hint={`${l.quantity} came back.`} />)}
      <FormText name="note" label="Note" size="small" multiline minRows={2} />
    </FormDialog>
  );
}

const NOTE: Ask = { key: 'note', label: 'Note', kind: 'long', help: 'Kept in the history of the return.' };
const SIMPLE = {
  approve: { status: 'approved', title: 'Approve the return', done: 'The return was approved.', danger: false },
  reject: { status: 'rejected', title: 'Reject the return', done: 'The return was rejected.', danger: true },
  close: { status: 'closed', title: 'Close without a refund', done: 'The return was closed.', danger: true },
} as const;

function StepDialog({ step, data, onSaved, onClose }: DialogProps & Readonly<{ step: Step }>) {
  const { api } = useShop();
  const asks = useMoneyAsks(true, data.toOriginal);
  const { first } = useMethods(false, data.toOriginal);
  const post = async (path: string, body: Record<string, unknown>, done: string) => {
    onSaved(await request<Return>(`${api}/returns/${data.record.id}/${path}`, { method: 'POST', body }));
    notifySuccess(done);
  };
  if (step === 'receive') return <Receive data={data} onSaved={onSaved} onClose={onClose} />;
  if (step === 'refund') {
    return (
      <AskDialog title="Refund the return" submitLabel={data.toOriginal ? 'Give it back' : 'Write down the refund'} danger asks={asks} start={{ amount: String(data.worth), method: data.toCredit ? 'store-credit' : first }} onClose={onClose}
        description={`The customer paid ${formatMoney(data.worth)} for these pieces. ${data.toOriginal ? 'The gateway can send it back to where it came from. Any other way only writes the refund down.' : 'This writes the refund down; send the money itself with your bank or provider.'}${data.toCredit ? ' The customer asked for store credit.' : ''}`}
        onSubmit={(values) => post('refund', values, refunded(values.method))} />
    );
  }
  const { status, title, done, danger } = SIMPLE[step];
  return <AskDialog title={title} submitLabel={title} danger={danger} asks={[NOTE]} onClose={onClose} onSubmit={(values) => post('status', { version: data.record.version, status, ...values }, done)} />;
}

/** The courier that fetches the goods from the customer. */
const BACK = {
  title: 'Courier', labels: BACK_LABELS, booking: 'The courier fetches the goods from the customer, who gets an email about it.',
  callBack: 'The courier does not fetch the goods. The return stays and a courier can be booked again.', none: 'A courier can be booked while the return is approved and its goods are not here.',
};

const BUTTONS: Array<[Step, string]> = [['approve', 'Approve'], ['receive', 'Goods are here'], ['refund', 'Refund'], ['reject', 'Reject'], ['close', 'Close']];

function ReturnView({ id }: Readonly<{ id: string }>) {
  const { api, manager, org } = useShop();
  const { base } = useSection('returns');
  const loaded = useApi<Return>(`${api}/returns/${encodeURIComponent(id)}`);
  const [changed, setChanged] = useState<Return | null>(null);
  const [step, setStep] = useState<Step | null>(null);
  const reasons = useChoices('returns', 'reason');
  const data = changed ?? loaded.data;
  if (!data) return <DetailPage backTo={base} backLabel="Returns" hero={null} loading={!loaded.error} error={loaded.error} onRetry={loaded.reload} />;
  const { record } = data;
  const photos = photosOf(record, 'photos');
  return (
    <DetailPage backTo={base} backLabel="Returns" hero={(
      <DetailHero title={text(record, 'number')} subtitle={`${text(record, 'customerName')} · ${formatDateTime(record.createdAt)}`}
        chips={<ChoiceChip module="returns" field="status" value={record.values.status} />}
        actions={BUTTONS.filter(([action]) => data.actions[action] && (action !== 'refund' || manager)).map(([action, label]) => <ActionButton key={action} label={label} onClick={() => setStep(action)} />)}
        stats={<>
          <StatTile label="Pieces" value={text(record, 'units')} />
          <StatTile label="Refund" value={formatMoney(Number(record.values.refundAmount))} />
        </>} />
    )} side={<>
      <Facts title="About" columns={1} items={[
        ['Order', <RecordLink key="order" section="orders" id={text(record, 'order')}>{text(record, 'orderNumber')}</RecordLink>],
        ['Reason', reasons.label(record.values.reason)],
        ['What the customer says', text(record, 'comments')],
        ['Email', text(record, 'email')],
        ['Wants', data.toCredit && 'Store credit instead of the money'],
      ]} />
      <ParcelCard<Return> path={`${api}/returns/${record.id}`} parcel={{ ...data.parcel, n: 1, lines: [], warehouse: '' }} asked={{ start: data.parcel.from, group: 'Where the courier fetches it', size: 'Say how heavy and big the parcel is about; the customer packs it.' }} words={BACK} onChange={setChanged}
        about={data.parcel.warehouse && <Typography variant="body2" color="text.secondary">Brought to {data.parcel.warehouse}</Typography>} />
    </>}>
      {photos.length > 0 && (
        <Card title="Photos of the customer">
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
            {photos.map((p, i) => (
              <Link key={p.id} href={fileUrl(org, p.id)} target="_blank" rel="noopener noreferrer">
                <Box component="img" src={fileUrl(org, p.id)} alt={`Photo ${i + 1}`} loading="lazy" sx={{ width: 140, height: 140, objectFit: 'cover', borderRadius: 1, display: 'block' }} />
              </Link>
            ))}
          </Stack>
        </Card>
      )}
      <Card title="What comes back">
        <ScrollBox label="What comes back">
          <Table size="small" aria-label="What comes back">
            <TableHead><TableRow><TableCell>Product</TableCell><TableCell align="right">Pieces</TableCell><TableCell align="right">Back in stock</TableCell><TableCell align="right">Paid for them</TableCell></TableRow></TableHead>
            <TableBody>
              {data.lines.map((l) => (
                <TableRow key={l.variant}>
                  <TableCell>
                    <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
                      <Photo id={l.image} />
                      <Box><Typography variant="body2">{l.title}</Typography><Typography variant="caption" color="text.secondary">{l.sku}</Typography></Box>
                    </Stack>
                  </TableCell>
                  <TableCell align="right">{l.quantity}</TableCell>
                  <TableCell align="right">{l.restocked}</TableCell>
                  <TableCell align="right">{formatMoney(l.amount)}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      </Card>
      <Card title="History"><Timeline events={data.events} /></Card>
      {step && <StepDialog step={step} data={data} onSaved={setChanged} onClose={() => setStep(null)} />}
    </DetailPage>
  );
}

export function ReturnsPage({ title }: Readonly<{ title: string }>) {
  const { parts, go } = useSection('returns');
  const [id, ...more] = parts;
  if (!id) return <ReturnList title={title} onOpen={(to) => go(`/${to}`)} />;
  return more.length ? <Missing onBack={() => go('')} /> : <ReturnView key={id} id={id} />;
}
