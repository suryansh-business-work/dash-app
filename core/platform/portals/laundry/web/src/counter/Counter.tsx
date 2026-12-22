/** The counter: who brings what, the price while it is chosen, the order taken in, and its tags printed. */
import {
  Card, errorMessage, Form, FormCheckboxes, FormDateTime, FormMoney, FormNumber, FormPhone, FormRadio, FormRecordInput, FormRows, FormSelect, FormSubmit, FormSwitch, FormText,
  KeyValues, notifySuccess, rules, useDebounced, useFormScope, useSchemaForm, y, type Field,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import type { Quote, TakenIn } from '../api.ts';
import { METHODS, money, Page, pieces, send, Side, useDesk, useLabels, useOptions } from '../common.tsx';
import { labelsOf, TagSheet, useCatalogue } from '../TagSheet.tsx';
import { CareAdvice } from './CareAdvice.tsx';

const WHO = [{ value: 'known', label: 'A customer we know' }, { value: 'new', label: 'A new customer' }];
const CUSTOMER: Field = { key: 'customer', label: 'Customer', type: 'ref', module: 'customers', required: true, help: 'Type a name or a phone number.' };

const lineSchema = y.object({
  garment: y.string().required('Choose a garment.'), service: y.string().required('Choose a service.'), fabric: y.string().default(''),
  qty: rules.whole(1, 100, 'Use 1 to 100 pieces.'), weightKg: y.number().min(0).max(500), color: rules.text(60), brand: rules.text(60), remarks: y.array(y.string().required()).default([]),
});

export const intakeSchema = y.object({
  who: y.string().required(),
  customer: y.string().default('').when('who', { is: 'known', then: (s) => s.required('Find the customer, or add a new one.') }),
  name: rules.text(200).when('who', { is: 'new', then: (s) => s.required('Write the customer’s name.') }),
  phone: rules.phone().when('who', { is: 'new', then: (s) => s.required('A phone number finds them next time.') }),
  email: rules.email(), address: rules.text(1000),
  branch: y.string().required('Choose the branch.'),
  items: y.array(lineSchema).min(1, 'Add at least one garment.').required(),
  express: y.boolean().required(), usePackage: y.boolean().required(),
  discount: rules.money(), paid: rules.money(), method: y.string().required(), deliveryAt: y.string().default(''), notes: rules.text(2000),
});

type LineIn = { garment: string; service: string; fabric: string; qty: unknown; weightKg?: unknown; color: string; brand: string; remarks: string[] };
type Values = {
  who: string; customer: string; name: string; phone: string; email: string; address: string; branch: string; items: LineIn[]; express: boolean; usePackage: boolean; discount: string; paid: string;
  method: string; deliveryAt: string; notes: string;
};

const newLine = (): LineIn => ({ garment: '', service: '', fabric: '', qty: '1', weightKg: '', color: '', brand: '', remarks: [] });
const START: Values = {
  who: 'known', customer: '', name: '', phone: '', email: '', address: '', branch: '', items: [newLine()], express: false, usePackage: true, discount: '', paid: '', method: 'cash', deliveryAt: '', notes: '',
};

const lineOf = (l: LineIn) => ({
  garment: l.garment, service: l.service, fabric: l.fabric, qty: Number(l.qty) || 1, weightKg: Number(l.weightKg) || 0, color: l.color.trim(), brand: l.brand.trim(), remarks: l.remarks,
});
/** What the counter has chosen, as the server reads it (`Intake`), or null while a line is not chosen yet. */
export const quoteOf = (v: Values) => (v.branch && v.items.every((l) => l.garment && l.service)
  ? { customer: v.who === 'known' ? v.customer : '', branch: v.branch, items: v.items.map(lineOf), express: v.express, usePackage: v.usePackage, discount: Number(v.discount) || 0 }
  : null);

type Answer = { body: string; quote: Quote | null; problem: string };

/** The price of what is chosen, asked again whenever it changes. */
function useQuote(wish: object | null) {
  const { api } = useDesk('counter');
  const body = useDebounced(wish ? JSON.stringify(wish) : '', 300);
  const [answer, setAnswer] = useState<Answer | null>(null);
  useEffect(() => {
    if (!body) return undefined;
    let current = true;
    // An older question may be answered after a newer one.
    const tell = (next: Omit<Answer, 'body'>) => { if (current) setAnswer({ body, ...next }); };
    send<Quote>('POST', api('quote'), JSON.parse(body)).then((quote) => tell({ quote, problem: '' }), (error: unknown) => tell({ quote: null, problem: errorMessage(error) }));
    return () => { current = false; };
  }, [body]);
  return body && answer?.body === body ? answer : null;
}

function Price({ answer }: Readonly<{ answer: Answer | null }>) {
  if (!answer) return <Typography variant="body2" color="text.secondary">Choose the branch, the garments and their services to see the price.</Typography>;
  if (!answer.quote) return <Alert severity="warning">{answer.problem}</Alert>;
  const q = answer.quote;
  return (
    <Stack spacing={2} role="status" aria-label="Price">
      <Table size="small" aria-label="Pieces and prices">
        <TableBody>
          {q.pieces.map((p, i) => (
            // eslint-disable-next-line react/no-array-index-key -- pieces of one line are alike
            <TableRow key={i}>
              <TableCell>{[p.garmentName, p.serviceName, p.fabricName].filter(Boolean).join(' · ')}</TableCell>
              <TableCell align="right">{p.covered ? 'In package' : money(p.price)}</TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
      <KeyValues items={[
        ['Pieces', q.pieces.length], ['Weight', `${q.weightKg} kg`], ['Subtotal', money(q.subtotal)], ['Package pays', money(q.quotaValue)], ['Discount', money(q.discount)],
        ['Ready in', `${q.hours} hours`], ['Left in the package', q.package ? `${q.package.piecesLeft} pieces, ${q.package.kgLeft} kg` : 'No package'],
      ]} />
      <Typography sx={{ fontWeight: 650, fontSize: '1.25rem' }}>To pay: {money(q.total)}</Typography>
    </Stack>
  );
}

/** What the server said about one line as a whole ("Weigh the shirts …"). */
function LineProblem({ name }: Readonly<{ name: string }>) {
  const message = useFormScope().errors[name];
  return message ? <Alert severity="error">{message}</Alert> : null;
}

function LineFields({ index, nameOf, cat }: Readonly<{ index: number; nameOf: (field: string) => string; cat: ReturnType<typeof useCatalogue> }>) {
  const line = useFormScope().watch(`items.${index}`) as LineIn;
  const remarks = useLabels('items', 'remarks').options;
  const names = (all: typeof cat.garments) => all.map((r) => ({ value: r.id, label: String(r.values.name) }));
  return (
    <Stack spacing={2}>
      <Side columns={3}>
        <FormSelect name={nameOf('garment')} label="Garment" required options={names(cat.garments)} />
        <FormSelect name={nameOf('service')} label="Service" required options={names(cat.services)} />
        <FormSelect name={nameOf('fabric')} label="Fabric" none="As the garment" options={names(cat.fabrics)} />
      </Side>
      <Side columns={4}>
        <FormNumber name={nameOf('qty')} label="Pieces" required />
        <FormNumber name={nameOf('weightKg')} label="Weight in kg" hint="Of all these pieces. Needed when priced per kg." />
        <FormText name={nameOf('color')} label="Colour" />
        <FormText name={nameOf('brand')} label="Brand" />
      </Side>
      <FormCheckboxes name={nameOf('remarks')} label="Noticed at intake" options={remarks} />
      <LineProblem name={`items.${index}`} />
      <Box><CareAdvice line={line} /></Box>
    </Stack>
  );
}

function Intake({ onDone }: Readonly<{ onDone: (taken: TakenIn) => void }>) {
  const { api, boss } = useDesk('counter');
  const branches = useOptions('branches');
  const cat = useCatalogue();
  const form = useSchemaForm(intakeSchema, {
    defaultValues: START,
    onSubmit: async (v) => {
      const who = v.who === 'known' ? { customer: v.customer } : { newCustomer: { name: v.name, phone: v.phone, email: v.email, address: v.address } };
      const body = {
        ...quoteOf(v as unknown as Values), ...who, paid: v.paid ?? 0, method: v.method, notes: v.notes, deliveryAt: v.deliveryAt && new Date(v.deliveryAt).toISOString(),
      };
      const taken = await send<TakenIn>('POST', api('orders'), body);
      notifySuccess(`Order ${taken.order.values.number} is taken in.`);
      onDone(taken);
    },
  });
  const v = form.watch() as Values;
  const answer = useQuote(quoteOf(v));
  return (
    <Form form={form} label="Take in an order">
      <Box sx={{ display: 'grid', gap: 2, alignItems: 'start', gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: 'minmax(0, 2fr) minmax(0, 1fr)' } }}>
        <Stack spacing={2}>
          <Card title="Customer">
            <Stack spacing={2}>
              <FormRadio name="who" label="Who brings it" options={WHO} row />
              {v.who === 'known' ? <FormRecordInput field={CUSTOMER} /> : (
                <Side>
                  <FormText name="name" label="Name" required />
                  <FormPhone name="phone" label="Phone" required />
                  <FormText name="email" label="Email" type="email" />
                  <FormText name="address" label="Address" hint="For pickups and deliveries." />
                </Side>
              )}
              <FormSelect name="branch" label="Branch" required options={branches} />
            </Stack>
          </Card>
          <Card title="Garments">
            <FormRows<LineIn> name="items" label="Line" min={1} max={50} addLabel="Add a garment" newRow={newLine}>
              {(nameOf, index) => <LineFields index={index} nameOf={nameOf} cat={cat} />}
            </FormRows>
          </Card>
          <Card title="Delivery and payment">
            <Stack spacing={2}>
              <FormSwitch name="express" label="Express" hint="Costs more and is ready sooner." />
              {v.who === 'known' && <FormSwitch name="usePackage" label="Use the customer’s package" hint="Pieces of its services are paid by the package while it lasts." />}
              <FormDateTime name="deliveryAt" label="Deliver at" hint="Leave empty when they collect it." />
              <Side columns={3}>
                {boss && <FormMoney name="discount" label="Discount" />}
                <FormMoney name="paid" label="Paid now" />
                <FormSelect name="method" label="Paid by" required options={METHODS} />
              </Side>
              <FormText name="notes" label="Notes" multiline minRows={2} />
            </Stack>
          </Card>
        </Stack>
        <Stack spacing={2} sx={{ position: { md: 'sticky' }, top: { md: 16 } }}>
          <Card title="Price"><Price answer={answer} /></Card>
          <FormSubmit busyLabel="Taking in…">Take in</FormSubmit>
        </Stack>
      </Box>
    </Form>
  );
}

function Taken({ taken, onNext }: Readonly<{ taken: TakenIn; onNext: () => void }>) {
  const cat = useCatalogue();
  const { go } = useDesk('counter');
  const o = taken.order.values;
  return (
    <Stack spacing={2}>
      <Alert severity="success">
        Order {o.number} is taken in: {pieces(o.pieces)}, {money(o.total)}{o.due > 0 ? `, ${money(o.due)} still to pay.` : ', nothing left to pay.'}
      </Alert>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        <Button variant="outlined" color="inherit" onClick={() => go(`/${taken.order.id}`, 'orders')}>Open the order</Button>
        <Button variant="outlined" color="inherit" onClick={onNext}>Take in the next order</Button>
      </Stack>
      <Card title="Tags"><TagSheet labels={labelsOf(taken.order, taken.items, cat)} /></Card>
    </Stack>
  );
}

export function Counter({ title }: Readonly<{ title: string }>) {
  const [taken, setTaken] = useState<TakenIn | null>(null);
  return (
    <Page title={title} description="Take in garments: who brings them, what is done to each, the price, and the tags.">
      {taken ? <Taken taken={taken} onNext={() => setTaken(null)} /> : <Intake onDone={setTaken} />}
    </Page>
  );
}

