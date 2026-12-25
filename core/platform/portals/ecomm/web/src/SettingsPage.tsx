/** The shop's settings: the page shoppers open, how they pay, what stands on invoices, how orders are counted and taxed, returns, stock, emails, and what keeps customers: accounts, points, store credit, gift cards, friends and reminders. */
import { Card, Form, FormCheckboxes, FormSelect, FormSubmit, FormSwitch, FormText, moneyLabel, notifySuccess, request, SectionHeader, useApi, useConfirm, useSchemaForm, y } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef } from 'react';
import { isAmount, isCount, linesOf, numbersOf, type Settings } from './api.ts';
import { act, Loaded, Row, useShop } from './common.tsx';
import { FormPicture } from './page/fields.tsx';

type Key = Exclude<keyof Settings, 'version' | 'publishNeeds'>;
type Values = Record<Key, string | boolean> & { publishNeeds: string[] };
type Item = {
  key: Key; label: string; help?: string; kind?: 'long' | 'lines' | 'amounts' | 'counts' | 'amount' | 'count' | 'switch' | 'choice' | 'picture'; options?: Array<{ value: string; label: string }>;
  /** Shown only while this is on, or while this says so. */
  when?: Key | ((form: Values) => boolean);
};

const CARDS: Array<[string, Item[]]> = [
  ['The shop', [
    { key: 'shopName', label: 'Shop name' },
    { key: 'legalName', label: 'Company name on invoices' },
    { key: 'taxNumber', label: 'Tax number', help: 'Such as a GST or VAT number.' },
    { key: 'email', label: 'Email' },
    { key: 'phone', label: 'Phone' },
    { key: 'website', label: 'Website' },
    { key: 'address', label: 'Address', kind: 'long' },
    { key: 'invoiceNote', label: 'Note under every invoice', kind: 'long' },
  ]],
  ['Shop page', [
    { key: 'pageOn', label: 'Let shoppers open the shop page', kind: 'switch', help: 'Everyone with its address can look and order.' },
    { key: 'tagline', label: 'Line under the shop’s name', when: 'pageOn' },
    { key: 'seoTitle', label: 'Title in search engines and messengers', help: 'Left empty, the shop’s name.', when: 'pageOn' },
    { key: 'seoDescription', label: 'What they show under it', help: 'One or two sentences. Left empty, the line under the shop’s name.', kind: 'long', when: 'pageOn' },
    { key: 'sharePicture', label: 'Picture with a link to the shop', help: 'Such as in WhatsApp: best 1200 × 630. Left empty, the logo.', kind: 'picture', when: 'pageOn' },
    { key: 'whatsapp', label: 'WhatsApp number', help: 'With the country code.', when: 'pageOn' },
    { key: 'announcement', label: 'Announcement over every page', help: 'Such as a sale or closing days.', kind: 'long', when: 'pageOn' },
    { key: 'socialLinks', label: 'Social links', kind: 'lines', help: 'One address per line, starting with https://.', when: 'pageOn' },
    { key: 'dealSteps', label: 'Tabs of the deals page (% off)', kind: 'counts', help: 'Up to 6 numbers, such as 10, 20, 30. Left empty for one list.', when: 'pageOn' },
    { key: 'reviewsOn', label: 'Shoppers may review what they received', kind: 'switch', help: 'Reviews show after someone checked them.', when: 'pageOn' },
    { key: 'stockAlertsOn', label: 'Shoppers may ask for an email when something is back', kind: 'switch', when: 'pageOn' },
    { key: 'shoppersCancel', label: 'Shoppers may cancel an order that is not packed yet', kind: 'switch', when: 'pageOn' },
  ]],
  ['Paying', [
    { key: 'onlineOn', label: 'Shoppers may pay online', kind: 'switch', help: 'At the gateway that is connected in the Integrations portal, such as Razorpay or Stripe. Connect it there first.' },
    { key: 'onlinePercent', label: 'Discount for paying online (%)', kind: 'count', help: '0 to 50, off the products. 0 for none.', when: 'onlineOn' },
    { key: 'onlineMinutes', label: 'Minutes an order waits for the payment', kind: 'count', help: '30 to 1440. So long its products are kept; then it is cancelled.', when: 'onlineOn' },
    { key: 'onlineRefunds', label: 'Refunds of online payments', kind: 'choice', when: 'onlineOn', options: [
      { value: 'ask', label: 'Through the gateway, when somebody here says so' }, { value: 'auto', label: 'Also by themselves when an order is cancelled' }, { value: 'off', label: 'By hand: only written down here' },
    ] },
    { key: 'codFee', label: 'Charge for paying on delivery ({currency})', kind: 'amount', help: '0 for none. Also added to orders entered here.' },
    { key: 'codOn', label: 'Shoppers may pay on delivery', kind: 'switch' },
    { key: 'codMin', label: 'Pay on delivery from ({currency})', kind: 'amount', when: 'codOn' },
    { key: 'codMax', label: 'Pay on delivery up to ({currency})', kind: 'amount', help: '0 for any amount.', when: 'codOn' },
    { key: 'codCode', label: 'Confirm the phone number first', kind: 'choice', help: 'The Communications portal sends the code.', when: 'codOn', options: [
      { value: '', label: 'No code' }, { value: 'sms', label: 'With a code by SMS' }, { value: 'whatsapp', label: 'With a code on WhatsApp' },
    ] },
    { key: 'phoneCountry', label: 'Country code of phone numbers', help: 'Such as 44, for numbers typed in without one. Messages need it.' },
    { key: 'codBlocked', label: 'No pay on delivery at postal codes starting with', kind: 'lines', help: 'One per line.', when: 'codOn' },
    { key: 'payLaterOn', label: 'Shoppers may order first and pay afterwards', kind: 'switch', help: 'By a bank transfer or a payment link, say.' },
    { key: 'payNote', label: 'How to pay', kind: 'long', help: 'Shown after ordering and in the email: an account number, a payment link.', when: (f) => f.payLaterOn === true || f.giftCardsOn === true },
    { key: 'holdDays', label: 'Days an unpaid order waits', kind: 'count', help: 'Then it is cancelled and its products are free again. 0 for ever.', when: 'payLaterOn' },
  ]],
  ['Trying the shop out', [
    { key: 'testOn', label: 'Test mode', kind: 'switch', help: 'Every order on the shop page is only a test: nothing is sold, no stock moves and no money is counted.' },
  ]],
  ['Emails', [
    { key: 'customerEmails', label: 'Email customers about their orders, returns and refunds', kind: 'switch', help: 'The Communications portal sends them.' },
    { key: 'teamEmail', label: 'Tell this address about orders from the shop page' },
  ]],
  ['Orders', [
    { key: 'open', label: 'Take new orders', kind: 'switch', help: 'Off while the shop is closed.' },
    { key: 'restockOnCancel', label: 'Put products back in stock when an order is cancelled', kind: 'switch' },
    { key: 'orderPrefix', label: 'Order numbers start with' },
    { key: 'maxPerLine', label: 'Most pieces of one variant in an order', kind: 'count' },
    { key: 'minOrder', label: 'Smallest order ({currency})', kind: 'amount', help: '0 for none.' },
    { key: 'postcodesOnly', label: 'Deliver only to the postal codes of the list', kind: 'switch', help: 'The list is under Postal codes.' },
  ]],
  ['Couriers', [
    { key: 'shippingOn', label: 'Book couriers from the order page', kind: 'switch', help: 'Connect the courier in the Integrations portal first.' },
    { key: 'parcelWeight', label: 'Weight of a product without its own (g)', kind: 'count', when: 'shippingOn' },
    { key: 'parcelLength', label: 'Usual box, length (cm)', kind: 'count', help: 'For products without a size of their own.', when: 'shippingOn' },
    { key: 'parcelWidth', label: 'Usual box, width (cm)', kind: 'count', when: 'shippingOn' },
    { key: 'parcelHeight', label: 'Usual box, height (cm)', kind: 'count', when: 'shippingOn' },
    { key: 'pickupName', label: 'Pickup address', help: 'Its name at the courier. Left empty for the usual one.', when: 'shippingOn' },
    { key: 'pickupPostcode', label: 'Postal code parcels start from', help: 'For the prices. Left empty for the pickup address.', when: 'shippingOn' },
  ]],
  ['Tax and totals', [
    { key: 'pricesIncludeTax', label: 'Product prices already include tax', kind: 'switch', help: 'Orders that exist keep how they were counted.' },
    { key: 'roundTotal', label: 'Round totals to whole units', kind: 'switch' },
    { key: 'shippingTax', label: 'Tax on shipping (%)', kind: 'amount' },
  ]],
  ['Products and stock', [
    { key: 'skuPrefix', label: 'New SKUs start with' },
    { key: 'lowStockAt', label: 'Stock is low at', kind: 'count', help: 'For products without a level of their own.' },
  ]],
  ['Returns', [
    { key: 'returnsOn', label: 'Take returns', kind: 'switch' },
    { key: 'returnDays', label: 'Days to return after delivery', kind: 'count', help: '0 for any time.', when: 'returnsOn' },
    { key: 'returnPrefix', label: 'Return numbers start with', when: 'returnsOn' },
  ]],
  ['Loyalty points', [
    { key: 'loyaltyOn', label: 'Customers earn points', kind: 'switch' },
    { key: 'spendPerPoint', label: 'Spent for one point ({currency})', kind: 'amount', when: 'loyaltyOn' },
    { key: 'pointValue', label: 'One point is worth ({currency})', kind: 'amount', when: 'loyaltyOn' },
    { key: 'minPoints', label: 'Fewest points used at once', kind: 'count', when: 'loyaltyOn' },
    { key: 'maxPointsPercent', label: 'Most of an order points may pay (%)', kind: 'count', when: 'loyaltyOn' },
  ]],
  ['Customer accounts', [
    { key: 'accountsOn', label: 'Shoppers may sign in with a code from their email', kind: 'switch', help: 'They see their orders, returns, addresses, points and store credit.' },
    { key: 'guestCheckout', label: 'Others may order without signing in', kind: 'switch', when: 'accountsOn' },
  ]],
  ['Store credit', [
    { key: 'creditOn', label: 'Customers may pay with store credit on the shop page', kind: 'switch', help: 'They need to sign in for it.' },
    { key: 'creditDays', label: 'Days credit can be used', kind: 'count', help: '0 for ever. For credit that is given from now on.' },
  ]],
  ['Gift cards', [
    { key: 'giftCardsOn', label: 'Shoppers may buy gift cards', kind: 'switch', help: 'Paid online, the code goes out by itself; otherwise once you record the payment. How they look is under Gift card designs.' },
    { key: 'giftAmounts', label: 'Amounts to choose from ({currency})', kind: 'amounts', help: 'One per line, at most 12.', when: 'giftCardsOn' },
    { key: 'giftMin', label: 'Own amount from ({currency})', kind: 'amount', when: 'giftCardsOn' },
    { key: 'giftMax', label: 'Own amount up to ({currency})', kind: 'amount', help: '0: only the amounts above.', when: 'giftCardsOn' },
    { key: 'giftDays', label: 'Days a gift card can be used', kind: 'count', help: '0 for ever.', when: 'giftCardsOn' },
    { key: 'giftMost', label: 'Most gift cards bought at once', kind: 'count', when: 'giftCardsOn' },
  ]],
  ['Friends', [
    { key: 'referralsOn', label: 'Customers get something when a friend they sent buys', kind: 'switch', help: 'Once per friend, when the first order is delivered and paid.' },
    { key: 'referralReward', label: 'They get', kind: 'choice', options: [{ value: 'credit', label: 'Store credit' }, { value: 'coupon', label: 'A coupon' }], when: 'referralsOn' },
    { key: 'referralAmount', label: 'Store credit for a friend ({currency})', kind: 'amount', when: (f) => f.referralsOn === true && f.referralReward === 'credit' },
    { key: 'referralCoupon', label: 'Coupon code for a friend', help: 'A code made in Marketing.', when: (f) => f.referralsOn === true && f.referralReward === 'coupon' },
    { key: 'referralFriendCoupon', label: 'Coupon code the friend gets', help: 'For the first order. Left empty for none.', when: 'referralsOn' },
    { key: 'referralMinOrder', label: 'The friend must buy for at least ({currency})', kind: 'amount', help: '0 for any order.', when: 'referralsOn' },
    { key: 'referralMessage', label: 'What customers send to friends', kind: 'long', help: '{shop}, {code} and {link} are filled in. Left empty for a short text.', when: 'referralsOn' },
  ]],
  ['Subscriptions', [
    { key: 'subscriptionsOn', label: 'Shoppers may get a product again every few weeks', kind: 'switch', help: 'For products that allow it: each has its own switch. Shoppers need to sign in.' },
    { key: 'subscriptionWeeks', label: 'How often it can come (weeks)', kind: 'counts', help: 'Up to 6 numbers, such as 2, 4, 8.', when: 'subscriptionsOn' },
    { key: 'subscriptionPercent', label: 'Subscribers pay less (%)', kind: 'count', help: '0 for the usual price. Subscriptions that exist keep theirs.', when: 'subscriptionsOn' },
  ]],
  ['Carts left behind', [
    { key: 'cartsOn', label: 'Keep the carts of shoppers who gave their email', kind: 'switch' },
    { key: 'cartHours', label: 'Hours until a reminder goes out', kind: 'count', help: '0: only by hand, under Carts left behind.', when: 'cartsOn' },
    { key: 'cartMost', label: 'Most reminders for one cart', kind: 'count', when: 'cartsOn' },
    { key: 'cartAgainHours', label: 'Hours until the next reminder', kind: 'count', when: (f) => f.cartsOn === true && Number(f.cartMost) > 1 },
    { key: 'cartCoupon', label: 'Coupon code in the reminder', help: 'Left empty for none.', when: 'cartsOn' },
    { key: 'cartNudgeOn', label: 'Remind shoppers of their cart while they look around', kind: 'switch', help: 'A small note on the shop page with a link to the cart.' },
    { key: 'cartNudgeMinutes', label: 'Minutes until the note shows', kind: 'count', when: 'cartNudgeOn' },
    { key: 'cartNudgeSeconds', label: 'Seconds it stays', kind: 'count', when: 'cartNudgeOn' },
  ]],
];
const ITEMS = CARDS.flatMap(([, items]) => items);
/** What a product can be asked to have before it goes on sale; it always needs a price. */
const NEEDS = [{ value: 'photo', label: 'A photo' }, { value: 'category', label: 'A category' }, { value: 'description', label: 'A description' }, { value: 'stock', label: 'Something in stock' }, { value: 'taxCode', label: 'A tax code' }, { value: 'parcel', label: 'The weight and size of every variant' }, { value: 'warehouse', label: 'A warehouse' }];

const COUNTS = new Set<string>(ITEMS.filter((i) => i.kind === 'counts').map((i) => i.key));

/** What takes the whole width of its card. */
const WIDE = ['long', 'lines', 'amounts', 'switch'];

/** What only matters while something is on is hidden, and left as it is, while it is off. */
const shown = ({ when }: Item, form: Values) => !when || (typeof when === 'function' ? when(form) : form[when] === true);
const formOf = (s: Settings): Values => ({ ...Object.fromEntries(ITEMS.map(({ key }) => {
  const value = s[key];
  if (Array.isArray(value)) return [key, value.join(COUNTS.has(key) ? ', ' : '\n')];
  return [key, typeof value === 'boolean' ? value : String(value)];
})), publishNeeds: s.publishNeeds }) as Values;

const CHECKS: Partial<Record<NonNullable<Item['kind']>, [ok: (text: string) => boolean, message: string]>> = {
  amount: [isAmount, 'Enter a number such as 120 or 99.50.'], count: [isCount, 'Enter a whole number.'], amounts: [(text) => linesOf(text).every(isAmount), 'Enter one amount per line, such as 500.'],
  counts: [(text) => numbersOf(text).every(isCount), 'Enter whole numbers, such as 2, 4, 8.'],
};
/** What is hidden is not checked. */
const ruleOf = (item: Item) => {
  if (item.kind === 'switch') return y.boolean().defined();
  if (item.kind === 'picture') return y.string().nullable().defined();
  const [ok, message] = CHECKS[item.kind ?? 'long'] ?? [() => true, ''];
  return y.string().trim().defined().test('fits', message, (value, { parent }) => !shown(item, parent as Values) || ok(value));
};
const settingsSchema = y.object({ ...Object.fromEntries(ITEMS.map((i) => [i.key, ruleOf(i)])), publishNeeds: y.array(y.string().defined()).defined() });

function SettingsForm({ start, manager }: Readonly<{ start: Settings; manager: boolean }>) {
  const { api, org } = useShop();
  const version = useRef(start.version);
  const confirm = useConfirm();
  const form = useSchemaForm(settingsSchema, {
    defaultValues: formOf(start),
    onSubmit: async (checked) => {
      const typed = checked as unknown as Values;
      const values = Object.fromEntries(ITEMS.filter((i) => shown(i, typed)).map(({ key, kind }) => {
        const value = typed[key];
        if (kind === 'lines' || kind === 'amounts') return [key, linesOf(String(value))];
        if (kind === 'counts') return [key, numbersOf(String(value)).map(Number)];
        if (kind === 'picture') return [key, value ?? ''];
        return [key, kind === 'count' ? Number(value) : value];
      }));
      const saved = await request<Settings>(`${api}/settings`, { method: 'PUT', body: { version: version.current, ...values, publishNeeds: typed.publishNeeds } });
      version.current = saved.version;
      form.reset(formOf(saved));
      notifySuccess('The settings were saved.');
    },
  });
  const values = form.watch();

  const clear = async () => {
    if (!await confirm({ title: 'Delete the test orders?', message: 'Every test order and its returns. Real orders stay.', confirmLabel: 'Delete', destructive: true })) return;
    await act(() => request(`${api}/test-orders/delete`, { method: 'POST', body: {} }), 'The test orders were deleted.');
  };

  const input = ({ key, label, help, kind, options }: Item) => {
    const common = { name: key, hint: help, disabled: !manager };
    const wide = WIDE.includes(kind ?? '');
    if (kind === 'switch') return <FormSwitch {...common} label={label} />;
    if (kind === 'picture') return manager ? <FormPicture name={key} label={label} hint={help} /> : null;
    if (kind === 'choice') return <FormSelect {...common} label={label} size="small" options={options} />;
    return <FormText {...common} label={moneyLabel(label)} size="small" multiline={wide} minRows={wide ? 2 : undefined} />;
  };
  return (
    <Form form={form} label="Shop settings" spacing={1.5}>
      {!manager && <Alert severity="info">Only owners and admins of the organization can change these.</Alert>}
      {CARDS.map(([title, items]) => (
        <Card key={title} title={title}>
          <Row>
            {items.filter((i) => shown(i, values)).map((i) => <Box key={i.key} sx={{ gridColumn: WIDE.includes(i.kind ?? '') ? '1 / -1' : undefined }}>{input(i)}</Box>)}
          </Row>
          {title === 'Shop page' && values.pageOn === true && (
            <Typography variant="body2" sx={{ mt: 1.5 }}>Its address, once saved: <Link href={`/p/${org}`} target="_blank" rel="noopener">{`${window.location.origin}/p/${org}`}</Link>. Search engines find every page of it with <Link href={`/p/${org}/sitemap.xml`} target="_blank" rel="noopener">its sitemap</Link>: give them that address once, in their tools for websites.</Typography>
          )}
          {title === 'Trying the shop out' && manager && <Button size="small" color="inherit" onClick={() => void clear()}>Delete the test orders</Button>}
          {title === 'Products and stock' && <Box sx={{ mt: 1.5 }}><FormCheckboxes name="publishNeeds" label="Before a product goes on sale it needs a price and" options={NEEDS} disabled={!manager} /></Box>}
        </Card>
      ))}
      {manager && <Box><FormSubmit>Save the settings</FormSubmit></Box>}
    </Form>
  );
}

export function SettingsPage({ title }: Readonly<{ title: string }>) {
  const { api, manager } = useShop();
  const state = useApi<Settings>(`${api}/settings`);
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description="Categories, brands, shipping and tax rates have their own pages; the choices in drop-downs are under Lists." />
      <Loaded state={state}>{(settings) => <SettingsForm start={settings} manager={manager} />}</Loaded>
    </Stack>
  );
}
