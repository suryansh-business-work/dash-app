/** A parcel: what the couriers ask for it, booking one, its label, where it is, and calling it back. One of an order goes to the customer, one of a return is fetched there, one of gift cards goes where its cards should. Answers come a moment later, so the card looks again while it waits. */
import { Card, formatMoney, FormDialog, FormText, KeyValues, request, rules, StatusChip, useConfirm, usePolling, useSchemaForm, y, type ConfirmOptions } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { NO_ADDRESS, type Address, type CourierPrice, type Order, type Parcel } from '../api.ts';
import { count } from '../checks.ts';
import { act, addressSchema, FormAddress, Row, useShop } from '../common.tsx';
import { toneOf } from '../labels.ts';
import { AnswerButtons } from '../shipping/answers.tsx';
import { courierTime, PARCEL_LABELS, ParcelSteps } from '../parcel.tsx';

const SIZE = { weight: 'Weight in grams', length: 'Length in cm', width: 'Width in cm', height: 'Height in cm' };
type Side = keyof typeof SIZE;
const SIDES = Object.keys(SIZE) as Side[];
const side = () => count().required('Fill this in.');
const schema = y.object({ weight: side(), length: side(), width: side(), height: side(), address: addressSchema(), email: rules.text() });
/** What the card says while no answer came. */
const WAITING: Record<string, string> = {
  rates: 'Asking the couriers for their prices.', book: 'Booking the courier.', label: 'Asking for the label.', retry: 'Asking the courier to try again.', return: 'Asking the courier to bring it back.', track: 'Asking where the parcel is.', cancel: 'Calling the parcel back.',
  'book-return': 'Booking the courier.',
};

const days = (n: number) => `${n} ${n === 1 ? 'day' : 'days'}`;
const boxOf = ({ weight, length, width, height }: Parcel['size']) => `${weight / 1000} kg, ${length} x ${width} x ${height} cm`;

function Prices({ parcel, onBook }: Readonly<{ parcel: Parcel; onBook: (price: CourierPrice) => void }>) {
  const { currency, rates } = parcel.prices!;
  if (!rates.length) return <Typography variant="body2">No courier takes this parcel there.</Typography>;
  return (
    <Box component="ul" aria-label="Couriers" sx={{ listStyle: 'none', m: 0, p: 0 }}>
      {rates.map((r) => {
        const able = r.cod || parcel.collect === 0;
        return (
          <Stack key={r.courier} component="li" direction="row" sx={{ gap: 1, py: 0.75, alignItems: 'center', borderBottom: 1, borderColor: 'divider', '&:last-child': { borderBottom: 0 } }}>
            <Box sx={{ flexGrow: 1, minWidth: 0 }}>
              <Typography variant="body2" sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{r.name}</Typography>
              <Typography variant="caption" color="text.secondary">
                {[formatMoney(r.price, currency), r.days !== null && days(r.days), r.recommended && 'Recommended', !able && 'Does not collect money at the door'].filter(Boolean).join(' · ')}
              </Typography>
            </Box>
            {able && <Button size="small" variant="outlined" color="inherit" aria-label={`Book ${r.name}`} onClick={() => onBook(r)}>Book</Button>}
          </Stack>
        );
      })}
    </Box>
  );
}

const linkTo = (url: string, label: string) => url && <Link key={url} href={url} target="_blank" rel="noopener noreferrer">{label}</Link>;

function Booked({ parcel }: Readonly<{ parcel: Parcel }>) {
  const items = [
    ['Courier', parcel.courier], ['Price', parcel.price !== null && formatMoney(parcel.price, parcel.currency)], ['Last news', parcel.text],
    ['Fetched on', parcel.pickupAt && courierTime(parcel.pickupAt)], ['Expected', parcel.eta && courierTime(parcel.eta)], ['Label', linkTo(parcel.labelUrl, 'Open the label')],
  ] as const;
  return <KeyValues columns={1} items={items.flatMap(([label, value]) => (value ? [[label, value]] : []))} />;
}

/** An address the desk gives with the size: where the courier fetches it or takes it. */
export type AskedAddress = {
  start: Address | null; group: string;
  /** What to say about the weight and size. */
  size: string;
  /** Who hears about the parcel, where the desk may say so. */
  email?: { start: string; help: string };
};

/** Asks for the packed weight and size and, where the parcel does not know it, for an address. */
function AskPrices({ parcel, asked, onAsk, onClose }: Readonly<{ parcel: Parcel; asked?: AskedAddress; onAsk: (body: Record<string, unknown>) => Promise<void>; onClose: () => void }>) {
  const form = useSchemaForm(schema, {
    defaultValues: { ...(Object.fromEntries(SIDES.map((key) => [key, String(parcel.size[key])])) as Record<Side, string>), address: { ...NO_ADDRESS, ...asked?.start }, email: asked?.email?.start ?? '' },
    onSubmit: async ({ address, email, ...sizes }) => {
      const size = Object.fromEntries(SIDES.map((key) => [key, Number(sizes[key])]));
      await onAsk(asked ? { parcel: size, address, ...(asked.email && { email }) } : size);
      onClose();
    },
  });
  return (
    <FormDialog title="Ask couriers for prices" submitLabel="Ask for prices" form={form} onClose={onClose}
      description={`Nothing is booked by asking. ${asked?.size ?? 'Weigh and measure the packed parcel: a courier can charge more when it is not right.'}`}>
      <Row>{SIDES.map((key) => <FormText key={key} name={key} label={SIZE[key]} size="small" required />)}</Row>
      {asked && <FormAddress name="address" group={asked.group} />}
      {asked?.email && <FormText name="email" label="Email" type="email" size="small" hint={asked.email.help} />}
    </FormDialog>
  );
}

/** What a card says about its parcel: an order's and a return's go different ways. */
export type ParcelWords = {
  title: string; labels: Record<string, string>;
  /** After the price in the question before booking, in the one before calling back, and while nothing can be booked. */
  booking: string; callBack: string; none: string;
};

/** `T` is what the parcel belongs to: `path` reads it and takes the steps, each with `query`. */
export function ParcelCard<T>({ path, query = '', parcel, words, asked, about, answers, onChange }: Readonly<{
  path: string; query?: string; parcel: Parcel; words: ParcelWords; asked?: AskedAddress; about?: ReactNode; answers?: ReactNode; onChange: (next: T) => void;
}>) {
  const confirm = useConfirm();
  const [asking, setAsking] = useState(false);
  const waiting = parcel.waiting !== null;
  usePolling(async () => onChange(await request<T>(path)), { intervalMs: 3000, enabled: waiting });
  if (!parcel.on && !parcel.status) return null;

  const send = async (what: string, body: Record<string, unknown> = {}) => onChange(await request<T>(`${path}/parcel/${what}${query}`, { method: 'POST', body }));
  const sure = async (question: ConfirmOptions, what: string, done: string, body?: Record<string, unknown>) => {
    if (await confirm(question)) await act(() => send(what, body), done);
  };
  const book = (r: CourierPrice) => sure({
    title: `Book ${r.name}?`, confirmLabel: 'Book the courier',
    message: `It costs ${formatMoney(r.price, parcel.prices!.currency)}.${parcel.collect > 0 ? ` The courier collects ${formatMoney(parcel.collect)} at the door.` : ''} ${words.booking}`,
  }, 'book', 'The courier was asked.', { courier: r.courier });
  const callBack = () => sure({ title: 'Cancel the parcel?', confirmLabel: 'Cancel the parcel', destructive: true, message: words.callBack }, 'cancel', 'The courier was asked to cancel.');
  const { can } = parcel;
  const none = ['', 'asked', 'failed', 'cancelled'].includes(parcel.status);
  return (
    <Card title={words.title}>
      <Stack spacing={1.25} sx={{ alignItems: 'stretch' }}>
        {about}
        {parcel.status && <Box><StatusChip label={words.labels[parcel.status] ?? parcel.status} tone={toneOf(parcel.status)} /></Box>}
        {waiting && <Alert severity="info" role="status">{WAITING[parcel.waiting!] ?? 'Waiting for the courier.'}</Alert>}
        {parcel.cancelling && <Alert severity="info">The order is cancelled as soon as the courier says the parcel stays.</Alert>}
        {parcel.error && <Alert severity="warning" sx={{ overflowWrap: 'anywhere' }}>{parcel.error}</Alert>}
        {!none && <Booked parcel={parcel} />}
        {can.rates && <Typography variant="body2" color="text.secondary">Weight and size: {boxOf(parcel.size)}</Typography>}
        {parcel.prices && !waiting && <Prices parcel={parcel} onBook={(r) => void book(r)} />}
        {!waiting && (
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
            {can.rates && <Button size="small" variant="outlined" color="inherit" onClick={() => setAsking(true)}>{parcel.prices ? 'Ask again' : 'Ask couriers for prices'}</Button>}
            {can.answer && answers}
            {can.track && <Button size="small" variant="outlined" color="inherit" onClick={() => void act(() => send('track'), 'The courier was asked.')}>Where is it?</Button>}
            {can.label && <Button size="small" variant="outlined" color="inherit" onClick={() => void act(() => send('label'), 'The courier was asked.')}>{parcel.labelUrl ? 'New label' : 'Get the label'}</Button>}
            {can.cancel && <Button size="small" variant="outlined" color="error" onClick={() => void callBack()}>Cancel the parcel</Button>}
          </Stack>
        )}
        {none && !can.rates && !waiting && <Typography variant="body2" color="text.secondary">{words.none}</Typography>}
        {parcel.steps.length > 0 && <ParcelSteps steps={parcel.steps} />}
      </Stack>
      {asking && <AskPrices parcel={parcel} asked={asked} onAsk={(body) => send('rates', body)} onClose={() => setAsking(false)} />}
    </Card>
  );
}

/** One of the parcels of an order, on its way to the customer. */
export function OrderParcel({ order, parcel, onChange }: Readonly<{ order: Order; parcel: Parcel; onChange: (order: Order) => void }>) {
  const { api } = useShop();
  const several = order.otherParcels.length > 0;
  return (
    <ParcelCard<Order> path={`${api}/orders/${order.record.id}`} query={`?n=${parcel.n}`} parcel={parcel} onChange={onChange}
      words={{
        title: several ? `Parcel ${parcel.number}` : 'Parcel', labels: PARCEL_LABELS, booking: 'The order becomes packed once it is booked.',
        callBack: `The courier does not fetch parcel ${parcel.number}. The order stays and can be booked again.`,
        none: 'A courier can be booked once the order is paid, or paid on delivery, until it is sent.',
      }}
      about={<>
        {parcel.warehouse && <Typography variant="body2" color="text.secondary">Fetched at {parcel.warehouse}</Typography>}
        {several && <Typography variant="body2">{parcel.lines.map((l) => `${l.quantity} x ${l.title}`).join(', ')}</Typography>}
      </>}
      answers={<AnswerButtons id={order.record.id} n={parcel.n} number={parcel.number} onAnswered={onChange} />} />
  );
}
