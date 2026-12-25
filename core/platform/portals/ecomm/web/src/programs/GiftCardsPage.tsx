/** The Gift cards section: every card at `/o/:org/gift-cards`, one card at `…/:id`. Codes are never shown: only the customer's email has them, or the paper the card was printed on. */
import { ActionButton, Card, DetailHero, DetailPage, formatDate, formatDateTime, FormDate, FormDialog, formatMoney, FormRecordInput, FormSelect, FormText, moneyLabel, notifySuccess, request, rules, SectionHeader, StatTile, useApi, useSchemaForm, y, type DataColumn, type Field as FieldSpec, MoreFields, t } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useRef, useState } from 'react';
import type { GiftCard, GiftCards, GiftCardView } from '../api.ts';
import { AMOUNT, amount, COUNT, count } from '../checks.ts';
import { AskDialog, Facts, Missing, RecordLink, Row, Timeline, useSection, useShop, type Ask } from '../common.tsx';
import { GIFT_LABELS } from '../labels.ts';
import { PrintCards, PrintedCards, type Batch } from '../print/PrintedCards.tsx';
import { Answers, Chip, Off, plain, Tiles, useMethods } from './Answers.tsx';
import { GiftOrders } from './GiftOrders.tsx';

const DESIGN: FieldSpec = { key: 'design', label: 'Design', type: 'ref', module: 'gift-designs' };
const EMPTY = { amount: '', quantity: '1', design: '', toName: '', toEmail: '', message: '', fromName: '', sendOn: '', method: '', reference: '' };
const giveSchema = y.object({
  amount: amount().required(AMOUNT), quantity: count().required(COUNT), design: rules.text(), toName: rules.text(), toEmail: rules.email().required('Enter the email the code goes to.'), message: rules.text(2000),
  fromName: rules.text(), sendOn: rules.day(), method: y.string().defined(), reference: rules.text(),
});

/** Gives cards away, or sells them at the counter. */
function GiveDialog({ onSaved, onClose }: Readonly<{ onSaved: () => void; onClose: () => void }>) {
  const { api } = useShop();
  const { options } = useMethods(false);
  const form = useSchemaForm(giveSchema, {
    defaultValues: EMPTY,
    onSubmit: async ({ method, reference, quantity, design, sendOn, ...card }) => {
      await request(`${api}/gift-cards`, {
        method: 'POST', body: { card: { ...card, quantity: Number(quantity), design: design || null, sendOn: sendOn || null }, method, reference: method ? reference : '' },
      });
      notifySuccess(sendOn ? 'The gift cards are made and go out on their day.' : 'The gift cards are on their way.');
      onSaved();
      onClose();
    },
  });
  return (
    <FormDialog title="Give or sell gift cards" submitLabel="Make the gift cards" maxWidth="md" form={form} onClose={onClose}>
      <Row>
        <FormText name="amount" label={moneyLabel('Amount ({currency})')} size="small" required />
        <FormText name="quantity" label="How many" size="small" hint="Each gets a code of its own." />
        <FormText name="toEmail" label="Email the code to" size="small" type="email" required />
      </Row>
      <MoreFields title={t('Names and message')}>
        <Stack spacing={2.5}>
          <FormText name="toName" label="For" size="small" />
          <FormText name="fromName" label="From" size="small" hint="Left empty: the shop." />
          <FormText name="message" label="Message" size="small" multiline minRows={2} />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Delivery and design')}>
        <Stack spacing={2.5}>
          <FormDate name="sendOn" label="Send it on" size="small" hint="Left empty: at once." />
          <FormRecordInput field={DESIGN} />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Payment')}>
        <Stack spacing={2.5}>
          <FormSelect name="method" label="Paid by" size="small" options={options} none="Nobody pays: a gift of the shop" />
          {form.watch('method') && <FormText name="reference" label="Payment reference" size="small" />}
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

const COLUMNS = plain<GiftCard>([
  { field: 'number', header: 'Number', hideable: false },
  { field: 'status', header: 'Status', render: (c) => <Chip labels={GIFT_LABELS} value={c.status} /> },
  { field: 'amount', header: 'Amount', align: 'right', render: (c) => formatMoney(c.amount) },
  { field: 'toName', header: 'For', value: (c) => c.toName || c.toEmail },
  { field: 'fromName', header: 'From', value: (c) => c.fromName || c.fromEmail },
  { field: 'last4', header: 'Code ends with' },
  { field: 'until', header: 'Until', render: (c) => c.until && formatDate(c.until) },
  { field: 'createdAt', header: 'Made', render: (c) => formatDateTime(c.createdAt) },
]);

function CardList({ title, onOpen, onOrders }: Readonly<{ title: string; onOpen: (id: string) => void; onOrders: () => void }>) {
  const { manager } = useShop();
  const [answer, setAnswer] = useState<GiftCards | null>(null);
  const [giving, setGiving] = useState(false);
  const [printing, setPrinting] = useState<'ask' | Batch | null>(null);
  const reload = useRef<(() => void) | null>(null);
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description="Shoppers buy them on the shop page; the code goes out by email once you record the payment, and becomes store credit."
        actions={<>
          <Button variant="outlined" color="inherit" onClick={onOrders}>Orders</Button>
          {manager && <>
          <Button variant="outlined" color="inherit" onClick={() => setPrinting('ask')}>Cards to print</Button>
          <Button variant="contained" color="inherit" onClick={() => setGiving(true)}>Give or sell gift cards</Button>
          </>}
        </>} />
      {answer && !answer.on && <Off>Shoppers cannot buy gift cards now.</Off>}
      {answer && (
        <Tiles items={(['waiting', 'printed', 'active', 'used', 'expired'] as const).map((s) => {
          const { count = 0, amount = 0 } = answer.figures[s] ?? {};
          return { label: GIFT_LABELS[s]!, value: formatMoney(amount), hint: `${count} ${count === 1 ? 'card' : 'cards'}` };
        })} />
      )}
      <Answers<GiftCard, GiftCards> path="gift-cards" label="Gift cards" columns={COLUMNS} tabs={GIFT_LABELS} onAnswer={setAnswer} reload={reload} onOpen={(c) => onOpen(c.id)} rowLabel={(c) => c.number}
        search="Search number, name or email" empty="No gift cards here." />
      {printing === 'ask' && <PrintCards onMade={(batch) => { setPrinting(batch); reload.current?.(); }} onClose={() => setPrinting(null)} />}
      {printing && printing !== 'ask' && <PrintedCards batch={printing} onClose={() => setPrinting(null)} />}
      {giving && <GiveDialog onSaved={() => reload.current?.()} onClose={() => setGiving(false)} />}
    </Stack>
  );
}

type Step = 'payment' | 'send' | 'cancel';

function StepDialog({ step, card, onSaved, onClose }: Readonly<{ step: Step; card: GiftCardView; onSaved: (card: GiftCardView) => void; onClose: () => void }>) {
  const { api } = useShop();
  const { options, first } = useMethods(false);
  const post = (done: string) => async (body: Record<string, unknown>) => {
    onSaved(await request<GiftCardView>(`${api}/gift-cards/${card.id}/${step}`, { method: 'POST', body }));
    notifySuccess(done);
  };
  const onPaper = card.status === 'printed';
  const reference: Ask = { key: 'reference', label: 'Reference', help: 'The payment’s number at the bank or provider.' };
  if (step === 'payment') {
    return (
      <AskDialog title={onPaper ? `Sell ${card.number}` : 'Record the payment'} submitLabel={onPaper ? 'It is paid' : 'Record and send the codes'} asks={[{ key: 'method', label: 'Paid by', kind: 'choice', options, required: true }, reference]} start={{ method: first }}
        description={onPaper ? 'The code on this card works from now on.' : `Of ${card.purchase}, with every card of the purchase. The codes go out by email.`} onSubmit={post('The payment was recorded.')} onClose={onClose} />
    );
  }
  if (step === 'send') {
    return (
      <AskDialog title="Send the code again" submitLabel="Send a new code" asks={[{ key: 'email', label: 'Email', required: true }]} start={{ email: card.toEmail }}
        description={card.toEmail ? 'The card gets a new code; the one sent before stops working.' : 'The card gets a new code; the one on paper stops working.'} onSubmit={post('A new code is on its way.')} onClose={onClose} />
    );
  }
  const back: Ask[] = card.method ? [{ key: 'method', label: 'Money given back by', kind: 'choice', options, help: 'Not set: nothing is given back.' }, { ...reference, when: (v) => v.method !== '' }] : [];
  const rest: Ask[] = onPaper && card.others.some((o) => o.status === 'printed') ? [{ key: 'all', label: 'Also the others of this print that were not sold', kind: 'switch' }] : [];
  return (
    <AskDialog title={`Cancel ${card.number}`} submitLabel="Cancel the gift card" danger asks={[{ key: 'note', label: 'Why', kind: 'long', required: true }, ...back, ...rest]} start={rest.length ? { all: false } : {}}
      description="Its code stops working. This cannot be undone." onSubmit={post('The gift card was cancelled.')} onClose={onClose} />
  );
}

function CardView({ id }: Readonly<{ id: string }>) {
  const { api, manager } = useShop();
  const { base } = useSection('gift-cards');
  const loaded = useApi<GiftCardView>(`${api}/gift-cards/${encodeURIComponent(id)}`);
  const { options } = useMethods(true);
  const [changed, setChanged] = useState<GiftCardView | null>(null);
  const [step, setStep] = useState<Step | null>(null);
  const card = changed ?? loaded.data;
  if (!card) return <DetailPage backTo={base} backLabel="Gift cards" hero={null} loading={!loaded.error} error={loaded.error} onRetry={loaded.reload} />;
  const can = {
    payment: ['waiting', 'printed'].includes(card.status),
    send: manager && card.status === 'active',
    cancel: manager && ['waiting', 'printed', 'scheduled', 'active'].includes(card.status),
  };
  const day = (value: string | null) => value && formatDate(value);
  return (
    <DetailPage backTo={base} backLabel="Gift cards" hero={(
      <DetailHero title={card.number} subtitle={`Made ${formatDateTime(card.createdAt)}`} chips={<Chip labels={GIFT_LABELS} value={card.status} />}
        actions={<>
          {can.payment && <ActionButton label={card.status === 'printed' ? 'Sell the card' : 'Record the payment'} onClick={() => setStep('payment')} />}
          {can.send && <ActionButton label="Send the code again" onClick={() => setStep('send')} />}
          {can.cancel && <ActionButton label="Cancel" onClick={() => setStep('cancel')} />}
        </>}
        stats={<>
          <StatTile label="Amount" value={formatMoney(card.amount)} />
          <StatTile label="Code ends with" value={card.last4 ?? 'Not made yet'} />
          <StatTile label="Can be used until" value={day(card.until) ?? 'For ever'} />
        </>} />
    )} side={<>
      <Facts title="About" columns={1} items={[
        ['For', card.toName], ['Sent to', card.toEmail], ['From', card.fromName], ['Their email', card.fromEmail], ['Goes out on', day(card.sendOn)], ['Design', card.designName],
        ['Paid by', options.find((o) => o.value === card.method)?.label ?? card.method],
        ['Used by', card.customer && <RecordLink key="who" section="customers" id={card.customer}>{card.customerName}</RecordLink>],
        ['Message', card.message],
      ]} />
      {card.others.length > 0 && (
        <Card title="Bought together">
          <Stack spacing={1}>
            {card.others.map((o) => (
              <Stack key={o.id} direction="row" spacing={1} sx={{ alignItems: 'center' }}><RecordLink section="gift-cards" id={o.id}>{o.number}</RecordLink><Chip labels={GIFT_LABELS} value={o.status} /></Stack>
            ))}
          </Stack>
        </Card>
      )}
    </>}>
      <Card title="History"><Timeline events={card.events.map((e) => ({ ...e, kind: '', note: '' }))} /></Card>
      {step && <StepDialog step={step} card={card} onSaved={setChanged} onClose={() => setStep(null)} />}
    </DetailPage>
  );
}

export function GiftCardsPage({ title }: Readonly<{ title: string }>) {
  const { parts, go } = useSection('gift-cards');
  const [id, ...more] = parts;
  if (!id) return <CardList title={title} onOpen={(to) => go(`/${to}`)} onOrders={() => go('/orders')} />;
  if (id === 'orders' && !more.length) return <GiftOrders onBack={() => go('')} />;
  return more.length ? <Missing onBack={() => go('')} /> : <CardView key={id} id={id} />;
}
