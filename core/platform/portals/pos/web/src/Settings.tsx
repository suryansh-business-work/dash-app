/** The shop's rules at the counter. */
import { Card, Form, FormMoney, FormNumber, FormSelect, FormSubmit, FormSwitch, FormText, notifySuccess, rules, useApi, useChoices, useSchemaForm, useWatch, y, type InferType } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import { useState } from 'react';
import type { Rules } from './api.ts';
import { Loaded, Page, send, Side, useDesk } from './common.tsx';
import { PrintNow, TestSlip, type Paper } from './Print.tsx';

const PAPERS = [{ value: '58', label: '58 mm' }, { value: '80', label: '80 mm' }];

export const settingsSchema = y.object({
  shopName: y.string().trim().required('Write the name that goes on the bill.').max(120),
  address: rules.text(300),
  phone: rules.text(40),
  taxNumber: rules.text(60),
  defaultTax: y.string().default(''),
  discountLimit: y.number().typeError('Enter a number').min(0, 'Use 0 to 100').max(100, 'Use 0 to 100').required('Enter a number'),
  requireShift: y.boolean().default(true),
  receiptFooter: rules.text(500),
  orderLink: y.string().trim().max(500).test('link', 'Use an address that starts with https://', (v) => !v || /^https?:\/\//.test(v)).default(''),
  tableService: y.boolean().default(false),
  qrOrdering: y.boolean().default(false),
  payOnline: y.boolean().default(false),
  tellGuests: y.boolean().default(false),
  utcOffset: y.string().trim().matches(/^([+-]([01]\d|2[0-3]):[0-5]\d)?$/, 'Use an offset like +05:30 or -04:00.').default(''),
  cashFloat: rules.money().typeError('Enter a number').min(0, 'Use 0 or more').default(0),
  printer: rules.text(120),
  counterQr: y.boolean().default(false),
  paper: y.string().oneOf(['58', '80'], 'Choose the width.').default('80'),
  autoReceipt: y.boolean().default(false),
});

function Edit({ s, reload }: Readonly<{ s: Rules; reload: () => void }>) {
  const desk = useDesk();
  const [testing, setTesting] = useState(false);
  const taxes = useChoices('settings', 'defaultTax').offered();
  const form = useSchemaForm(settingsSchema, {
    defaultValues: {
      shopName: s.shopName, address: s.address, phone: s.phone, taxNumber: s.taxNumber, defaultTax: s.defaultTax, discountLimit: String(s.discountLimit),
      requireShift: s.requireShift, receiptFooter: s.receiptFooter, orderLink: s.orderLink,
      tableService: s.tableService, qrOrdering: s.qrOrdering, payOnline: s.payOnline, tellGuests: s.tellGuests, utcOffset: s.utcOffset,
      cashFloat: String(s.cashFloat), printer: s.printer, counterQr: s.counterQr, paper: s.paper, autoReceipt: s.autoReceipt,
    },
    onSubmit: async (v: InferType<typeof settingsSchema>) => {
      await send('PUT', desk.url('settings'), { ...v, version: s.version });
      notifySuccess('Saved.');
      reload();
    },
  });
  const paper = useWatch({ control: form.control, name: 'paper' }) as Paper;
  return (
    <Form form={form} label="Settings">
      <Card title="On the bill">
        <Side>
          <FormText name="shopName" label="Name" required />
          <FormText name="phone" label="Phone" />
          <FormText name="address" label="Address" />
          <FormText name="taxNumber" label="Tax registration number" />
          <FormText name="receiptFooter" label="Under the bill" hint="Thanks, return policy, opening hours" />
        </Side>
      </Card>
      <Card title="At the counter">
        <Side>
          <FormSelect name="defaultTax" label="Tax on items with none" options={taxes} hint="Its rate is set under Taxes" />
          <FormNumber name="discountLimit" label="Discount a cashier may give alone (%)" hint="More needs a manager's PIN" />
          <FormSwitch name="counterQr" label="Payment by QR at the counter" hint="Through the payment gateway set up in Integrations; the bill closes by itself" />
          <FormSwitch name="requireShift" label="A shift must be open to sell" />
          <FormText name="orderLink" label="Link for the poster" hint="Your public order or booking page" />
        </Side>
      </Card>
      <Card title="Printing" action={<Button onClick={() => setTesting(true)}>Print a test</Button>}>
        <Side>
          <FormText name="printer" label="Receipt printer" hint="Its name, so the opening checks know one is set up. Choose it in the print window of this device" />
          <FormSelect name="paper" label="Width of the paper" options={PAPERS} hint="For receipts and kitchen tickets" />
          <FormSwitch name="autoReceipt" label="Print the receipt by itself" hint="The print window opens when a bill is made" />
        </Side>
      </Card>
      <Card title="Table service">
        <Side>
          <FormSwitch name="tableService" label="Serve at tables" hint="Floor, food orders and the kitchen screen" />
          <FormSwitch name="qrOrdering" label="Guests order from the table QR" />
          <FormSwitch name="payOnline" label="Guests may pay online" hint="Through the payment gateway set up in Integrations" />
          <FormSwitch name="tellGuests" label="Tell guests on WhatsApp how their order goes" />
          <FormText name="utcOffset" label="Time zone of the shop" hint="An offset like +05:30; empty for UTC" />
          <FormMoney name="cashFloat" label="Cash a shift opens with" hint="The opening checks compare the drawer with it" />
        </Side>
      </Card>
      {testing && <PrintNow paper={paper} onDone={() => setTesting(false)}><TestSlip shop={s.shopName} paper={paper} /></PrintNow>}
      <Box><FormSubmit disabled={!desk.boss} /></Box>
    </Form>
  );
}

export function Settings({ title }: Readonly<{ title: string }>) {
  const desk = useDesk();
  const state = useApi<Rules>(desk.url('settings'));
  return (
    <Page title={title} description={desk.boss ? undefined : 'Only owners and admins change these.'}>
      <Loaded state={state}>{(s) => <Edit key={s.version} s={s} reload={state.reload} />}</Loaded>
    </Page>
  );
}
