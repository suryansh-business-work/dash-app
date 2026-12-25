/** A shopper's order: found with the key this browser kept, or with its number and the email or phone number; cancelling, sending back, reviewing. */
import { Card, errorMessage, formatDateTime, FormDialog, KeyValues, Loading, msg, notifyError, notifySuccess, StatusChip, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Step from '@mui/material/Step';
import StepLabel from '@mui/material/StepLabel';
import Stepper from '@mui/material/Stepper';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import { useNavigate, useSearchParams } from 'react-router-dom';
import { AskDialog, Choice, Field, Row, Toggle, type Errors } from '../common.tsx';
import { toneOf } from '../labels.ts';
import { Sheet, type Printed } from '../orders/Invoice.tsx';
import { BACK_LABELS, courierTime, PARCEL_LABELS, ParcelSteps } from '../parcel.tsx';
import { PrintDialog } from '../print/PrintDialog.tsx';
import { payPath, post, useStore, type Order, type OrderLine, type OrderReturn, type Proof } from './api.ts';
import { Quantity, useForm } from './forms.tsx';
import { useTitle } from './head.ts';
import { Picture, Sums, Title, To } from './parts.tsx';
import { ReturnPhotos, type SentPhoto } from './ReturnPhotos.tsx';

export const STATUS: Record<string, string> = { pending: msg('Waiting for payment'), paid: msg('Confirmed'), packed: msg('Packed'), shipped: msg('On its way'), delivered: msg('Delivered'), cancelled: msg('Cancelled') };
export const RETURNS: Record<string, string> = { requested: msg('Asked for'), approved: msg('Approved'), received: msg('Arrived'), refunded: msg('Money given back'), closed: msg('Closed'), rejected: msg('Not approved') };
const STEPS = [msg('Ordered'), msg('Packed'), msg('On its way'), msg('Delivered')];
const stepOf = (status: string) => ['packed', 'shipped', 'delivered'].indexOf(status) + 1;
/** An unpaid order that is paid at the door is as good as confirmed. */
const called = (o: Order) => (o.status === 'pending' && (o.payOnDelivery || o.due === 0) ? STATUS.paid! : STATUS[o.status] ?? o.status);

const RATINGS = [['5', msg('5 stars')], ['4', msg('4 stars')], ['3', msg('3 stars')], ['2', msg('2 stars')], ['1', msg('1 star')]].map(([value, label]) => ({ value: value!, label: label! }));

type Acting = { proof: Proof; onDone: (order: Order) => void; onClose: () => void };

function ReturnDialog({ order, proof, onDone, onClose }: Readonly<Acting & { order: Order }>) {
  const { api, facts } = useStore();
  const lines = order.lines.filter((l) => l.returnable > 0);
  const [counts, setCounts] = useState<Record<string, number>>(() => (lines.length === 1 ? { [lines[0]!.variant]: lines[0]!.returnable } : {}));
  const [why, setWhy] = useState('');
  const [comments, setComments] = useState('');
  const [toCredit, setToCredit] = useState(false);
  const [photos, setPhotos] = useState<SentPhoto[]>([]);
  const [errors, setErrors] = useState<Errors>({});
  const submit = async () => {
    const back = lines.filter((l) => counts[l.variant]).map((l) => ({ variant: l.variant, quantity: counts[l.variant] }));
    onDone(await post<Order>(`${api}/orders/return`, { proof, lines: back, why: why || null, comments, toCredit, photos: photos.map((p) => p.id) }));
    notifySuccess(t('The shop has your return and will write to you.'));
    onClose();
  };
  const wrong = Object.entries(errors).find(([key]) => key.startsWith('lines'));
  return (
    <FormDialog title={t('Send something back')} description={t('Choose what you send back. The shop looks at it and tells you what to do next.')} submitLabel={t('Ask for the return')} onSubmit={submit} onFieldErrors={setErrors} onClose={onClose}>
      {lines.map((l) => (
        <Stack key={l.variant} direction="row" sx={{ alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
          <Typography sx={{ flexGrow: 1, minWidth: 0, overflowWrap: 'anywhere' }}>{l.title}</Typography>
          <Quantity label={t('Send back {{title}}', { title: l.title })} value={counts[l.variant] ?? 0} least={0} most={l.returnable} onChange={(n) => setCounts((now) => ({ ...now, [l.variant]: n }))} />
        </Stack>
      ))}
      {wrong && <Typography variant="body2" color="error">{wrong[1]}</Typography>}
      <Choice label={t('Why')} value={why} onChange={setWhy} options={facts.returnReasons.map((o) => ({ ...o, label: t(o.label) }))} empty={t('Not said')} error={errors.reason} />
      <Field label={t('Tell the shop more')} value={comments} onChange={setComments} multiline error={errors.comments} />
      <ReturnPhotos proof={proof} photos={photos} onChange={setPhotos} error={errors.photos} />
      {order.toCredit && <Toggle label={t('Give me store credit instead of the money')} value={toCredit} onChange={setToCredit} />}
    </FormDialog>
  );
}

function Lines({ order, onReview }: Readonly<{ order: Order; onReview: (line: OrderLine) => void }>) {
  const { money } = useStore();
  return (
    <Box component="ul" aria-label={t('Products')} sx={{ listStyle: 'none', m: 0, p: 0, display: 'grid', gap: 1.5 }}>
      {order.lines.map((l) => (
        <Stack key={l.variant} component="li" direction="row" sx={{ gap: 1.5, alignItems: 'flex-start' }}>
          <Picture id={l.slug && l.image} size={56} />
          <Box sx={{ flexGrow: 1, minWidth: 0 }}>
            <Typography sx={{ overflowWrap: 'anywhere' }}>{l.slug ? <To to={`/item/${l.slug}`}>{l.title}</To> : l.title}</Typography>
            <Typography variant="body2" color="text.secondary">{t('{{quantity}} x {{price}}', { quantity: l.quantity, price: money(l.price) })}</Typography>
            {l.review && <Button size="small" onClick={() => onReview(l)} aria-label={t('Write a review: {{title}}', { title: l.title })}>{t('Write a review')}</Button>}
          </Box>
          <Typography sx={{ whiteSpace: 'nowrap' }}>{money(l.total)}</Typography>
        </Stack>
      ))}
    </Box>
  );
}

/** The parcels of an order that comes in several: what is in each, how far it is, and where to follow it. */
function Parcels({ of }: Readonly<{ of: Order['parcels'] }>) {
  return (
    <Card title={t('It comes in {{count}} parcels', { count: of.length })}>
      <Box component="ul" aria-label={t('Parcels')} sx={{ listStyle: 'none', m: 0, p: 0, display: 'grid', gap: 2 }}>
        {of.map((p) => (
          <Stack key={p.number} component="li" spacing={0.75}>
            <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
              <Typography sx={{ fontWeight: 600, flexGrow: 1 }}>{p.number}</Typography>
              <StatusChip label={t(PARCEL_LABELS[p.status] ?? msg('Being prepared'))} tone={toneOf(p.status)} />
            </Stack>
            <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{p.lines.map((l) => `${l.quantity} x ${l.title}`).join(', ')}</Typography>
            <Typography variant="body2" color="text.secondary">{[p.courier, p.trackingNumber, p.eta && t('Expected {{eta}}', { eta: courierTime(p.eta) })].filter(Boolean).join(' · ')}</Typography>
            {p.trackingUrl && <Button component="a" href={p.trackingUrl} target="_blank" rel="noopener noreferrer" variant="outlined" sx={{ alignSelf: 'flex-start' }} aria-label={t('Follow parcel {{number}}', { number: p.number })}>{t('Follow the parcel')}</Button>}
            {p.steps.length > 0 && <ParcelSteps steps={p.steps} />}
          </Stack>
        ))}
      </Box>
    </Card>
  );
}

/** A return: how far it is and, when a courier fetches it, on which day and what to put on the parcel. */
function Sent({ back: r }: Readonly<{ back: OrderReturn }>) {
  const { money } = useStore();
  const p = r.parcel;
  const links = p ? ([[t('Open the label'), p.labelUrl], [t('Follow the courier'), p.trackingUrl]] as const).filter(([, url]) => url) : [];
  return (
    <Stack spacing={0.75}>
      <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
        <Typography variant="body2" sx={{ flexGrow: 1, whiteSpace: 'pre-line' }}>{r.number}: {r.items}</Typography>
        {!!r.refundAmount && <Typography variant="body2">{money(r.refundAmount)}</Typography>}
        <StatusChip label={t(RETURNS[r.status] ?? r.status)} tone={toneOf(r.status)} />
      </Stack>
      {p && (
        <>
          <Typography variant="body2">{[t('A courier fetches it'), p.courier, p.trackingNumber, p.status === 'booked' && p.pickupAt && t('Comes on {{pickupAt}}', { pickupAt: courierTime(p.pickupAt) })].filter(Boolean).join(' · ')}</Typography>
          <Box><StatusChip label={t(BACK_LABELS[p.status] ?? p.status)} tone={toneOf(p.status)} /></Box>
          {links.length > 0 && (
            <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
              {links.map(([label, url]) => <Button key={label} component="a" href={url} target="_blank" rel="noopener noreferrer" variant="outlined" aria-label={`${label}: ${r.number}`}>{label}</Button>)}
            </Stack>
          )}
          {p.steps.length > 0 && <ParcelSteps steps={p.steps} />}
        </>
      )}
    </Stack>
  );
}

function OrderView({ order, proof, isNew, onChange }: Readonly<{ order: Order; proof: Proof; isNew: boolean; onChange: (order: Order) => void }>) {
  const { api, facts, money, setPaying } = useStore();
  const navigate = useNavigate();
  const [asking, setAsking] = useState<'cancel' | 'return' | null>(null);
  const [reviewing, setReviewing] = useState<OrderLine | null>(null);
  const [invoice, setInvoice] = useState<Printed | null>(null);
  const close = () => { setAsking(null); setReviewing(null); };
  const off = order.status === 'cancelled';
  const { parcel, parcels } = order;
  const one = parcels.length === 0;
  const cancelling = !!parcel?.cancelling || parcels.some((p) => p.cancelling);
  const sent: Array<[string, string | false | null | undefined]> = [
    [t('Ordered'), formatDateTime(order.placedAt)], [t('Name'), order.name], [t('Email'), order.email], [t('Phone'), order.phone],
    [t('Sent to'), order.delivery ? [order.delivery.line1, order.delivery.line2, order.delivery.city, order.delivery.region, order.delivery.postalCode, order.delivery.country].filter(Boolean).join(', ') : order.city],
    [t('Parcel'), one && parcel && t(PARCEL_LABELS[parcel.status] ?? parcel.status)], [t('Expected'), one && parcel?.eta && courierTime(parcel.eta)],
    [t('Sent with'), order.courier ?? parcel?.courier], [t('Tracking number'), order.trackingNumber],
  ];
  return (
    <Stack spacing={2}>
      {isNew && !order.waitsUntil && <Alert severity="success">{t('Thank you. The shop has your order. This device remembers it; elsewhere, use its number with your email or phone number.')}</Alert>}
      <Stack direction="row" sx={{ gap: 1.5, alignItems: 'center', flexWrap: 'wrap' }}>
        <Title>{t('Order {{number}}', { number: order.number })}</Title>
        <StatusChip label={t(called(order))} tone={toneOf(order.status)} />
        {order.test && <StatusChip label={t('Only a test')} tone="warn" />}
      </Stack>
      {!off && (
        <Stepper activeStep={stepOf(order.status) + (order.status === 'delivered' ? 1 : 0)} alternativeLabel aria-label={t('Where it is')}>
          {STEPS.map((s) => <Step key={s}><StepLabel>{t(s)}</StepLabel></Step>)}
        </Stepper>
      )}
      {cancelling && <Alert severity="info">{t('The order is being cancelled. The courier is asked to keep the parcel; you hear from the shop as soon as it answers.')}</Alert>}
      {order.waitsUntil && !off && <Alert severity="warning">{t('The shop starts on this order once it is paid. Its products are kept for you until {{waitsUntil}}.', { waitsUntil: formatDateTime(order.waitsUntil) })}</Alert>}
      {order.refunding > 0 && <Alert severity="info">{t('{{refunding}} is on its way back to the card or account you paid with. That can take a few days.', { refunding: money(order.refunding) })}</Alert>}
      {order.due > 0 && !off && (
        <Alert severity="info" sx={{ whiteSpace: 'pre-line' }}>
          {order.payOnDelivery ? t('Please have {{due}} ready when it arrives.', { due: money(order.due) }) : t('{{due}} is still to be paid.', { due: money(order.due) })}
          {order.payNote && `\n${order.payNote}`}
        </Alert>
      )}
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        {order.payNow && <Button variant="contained" color="inherit" onClick={() => { setPaying(proof); void navigate(payPath(order.number)); }}>{t('Pay now')}</Button>}
        {one && order.trackingUrl && <Button component="a" href={order.trackingUrl} target="_blank" rel="noopener noreferrer" variant="outlined">{t('Follow the parcel')}</Button>}
        {order.full && !off && <Button variant="outlined" onClick={() => void post<Printed>(`${api}/orders/invoice`, { proof }).then(setInvoice, (error: unknown) => { notifyError(errorMessage(error)); })}>{t('Invoice')}</Button>}
        {order.canReturn && order.lines.some((l) => l.returnable > 0) && <Button variant="outlined" onClick={() => setAsking('return')}>{t('Send something back')}</Button>}
        {order.canCancel && <Button variant="outlined" color="error" onClick={() => setAsking('cancel')}>{t('Cancel the order')}</Button>}
      </Stack>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: 'minmax(0, 1fr) 340px' }, alignItems: 'start' }}>
        <Stack spacing={2}>
          <Card title={t('Products')}><Lines order={order} onReview={setReviewing} /></Card>
          {order.returns.length > 0 && (
            <Card title={t('Returns')}>
              <Stack spacing={1.5}>{order.returns.map((r) => <Sent key={r.number} back={r} />)}</Stack>
            </Card>
          )}
          {!one && <Parcels of={parcels} />}
          {one && !!parcel?.steps.length && <Card title={t('Where the parcel was')}><ParcelSteps steps={parcel.steps} /></Card>}
          <Card title={t('What happened')}>
            <Box component="ol" sx={{ listStyle: 'none', m: 0, p: 0, display: 'grid', gap: 1 }}>
              {order.events.toReversed().map((e) => <Typography key={`${e.at}-${e.text}`} component="li" variant="body2">{formatDateTime(e.at)}: {e.text}</Typography>)}
            </Box>
          </Card>
        </Stack>
        <Stack spacing={2}>
          <Card title={t('Total')}><Sums of={order} /></Card>
          <Card title={t('Details')}>
            <KeyValues columns={1} items={sent.filter(([, value]) => value) as Array<[string, string]>} />
          </Card>
          {!order.full && <Alert severity="info">{t('Enter the email and the phone number of the order to see everything, cancel it or send something back.')}</Alert>}
        </Stack>
      </Box>
      {invoice && <PrintDialog title={t('Invoice')} onClose={() => setInvoice(null)}><Sheet order={invoice} kind="invoice" money={money} /></PrintDialog>}
      {asking === 'return' && <ReturnDialog order={order} proof={proof} onDone={onChange} onClose={close} />}
      {asking === 'cancel' && (
        <AskDialog title={t('Cancel the order')} description={t('The shop is told at once. What you already paid is given back by the shop.')} danger submitLabel={t('Cancel the order')}
          asks={[{ key: 'note', label: t('Why (if you like)'), kind: 'long' }]} onClose={close}
          onSubmit={async ({ note }) => {
            const next = await post<Order>(`${api}/orders/cancel`, { proof, note });
            onChange(next);
            notifySuccess(next.parcel?.cancelling || next.parcels.some((p) => p.cancelling) ? t('The shop calls the parcel back.') : t('The order was cancelled.'));
          }} />
      )}
      {reviewing && (
        <AskDialog title={t('Review {{title}}', { title: reviewing.title })} description={t('{{name}} looks at every review before it is shown, with your first name.', { name: facts.name })} submitLabel={t('Send the review')} start={{ rating: '5' }}
          asks={[{ key: 'rating', label: t('Stars'), kind: 'choice', options: RATINGS, required: true }, { key: 'comment', label: t('What do you think?'), kind: 'long' }]} onClose={close}
          onSubmit={async ({ rating, comment }) => {
            onChange(await post<Order>(`${api}/orders/review`, { proof, product: reviewing.product, rating: Number(rating), comment }));
            notifySuccess(t('Thank you for the review.'));
          }} />
      )}
    </Stack>
  );
}

/** Asks for the order's number and who placed it. */
function Find({ start, onFound }: Readonly<{ start: string; onFound: (order: Order, proof: Proof) => void }>) {
  const { api, contact, orders } = useStore();
  const [proof, setProof] = useState({ order: start, email: contact?.email ?? '', phone: contact?.phone ?? '' });
  const form = useForm();
  const set = (key: keyof typeof proof) => (value: string) => setProof((now) => ({ ...now, [key]: value }));
  return (
    <Stack spacing={2} sx={{ maxWidth: 640 }}>
      <Title text={t('Enter its number, with the email or the phone number you ordered with. With both you can also change it.')}>{t('Where is my order?')}</Title>
      <Card>
        <Box component="form" noValidate aria-label={t('Find an order')} onSubmit={(event) => void form.submit(async () => onFound(await post<Order>(`${api}/orders/find`, proof), proof))(event)}>
          <Stack spacing={1.5}>
            <Field label={t('Order number')} value={proof.order} onChange={set('order')} />
            <Row>
              <Field label={t('Email')} type="email" value={proof.email} onChange={set('email')} />
              <Field label={t('Phone')} type="tel" value={proof.phone} onChange={set('phone')} />
            </Row>
            <Box><Button type="submit" variant="contained" color="inherit" disabled={form.busy}>{t('Find the order')}</Button></Box>
            {form.problem}
          </Stack>
        </Box>
      </Card>
      {orders.length > 0 && (
        <Card title={t('Ordered on this device')}>
          <Stack spacing={0.5} sx={{ alignItems: 'flex-start' }}>{orders.map((o) => <To key={o.number} to={`/track?order=${encodeURIComponent(o.number)}`}>{o.number}</To>)}</Stack>
        </Card>
      )}
    </Stack>
  );
}

function Tracked({ number, isNew }: Readonly<{ number: string; isNew: boolean }>) {
  const { api, orders, account, asking } = useStore();
  const own = orders.find((o) => o.number === number);
  const [found, setFound] = useState<{ order: Order; proof: Proof } | null>(null);
  const key = own?.key;
  // Found by this browser's key, or because the order belongs to who is signed in.
  const mine = number !== '' && (key !== undefined || account !== null);
  const [looked, setLooked] = useState(false);
  useEffect(() => {
    if (!mine) return;
    const proof = { order: number, ...(key ? { key } : {}) };
    // Whatever goes wrong, the shopper can still look for it by hand.
    post<Order>(`${api}/orders/find`, proof).then((order) => setFound({ order, proof }), () => undefined).finally(() => setLooked(true));
  }, [api, number, key, mine]);
  useTitle(number ? t('Order {{number}}', { number }) : t('Where is my order?'), { hidden: true });
  if (asking || (mine && !looked)) return <Loading />;
  if (!found) return <Find start={number} onFound={(order, proof) => setFound({ order, proof })} />;
  return (
    <Stack spacing={2}>
      <OrderView order={found.order} proof={found.proof} isNew={isNew} onChange={(order) => setFound({ ...found, order })} />
      <Box><Button onClick={() => setFound(null)}>{t('Look for another order')}</Button></Box>
    </Stack>
  );
}

export function TrackPage() {
  const [query] = useSearchParams();
  const number = query.get('order') ?? '';
  return <Tracked key={number} number={number} isNew={query.get('new') === '1'} />;
}
