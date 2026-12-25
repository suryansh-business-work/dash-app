/** The counter: pick items, set a discount or a coupon, take payment and print the bill. Works without a connection:
 * the catalogue is kept on the device and bills wait in a queue until they can be sent. */
import { ApiError, errorMessage, notifyError, notifySuccess, request, useApi, withQuery, type FormOption } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Dialog from '@mui/material/Dialog';
import DialogContent from '@mui/material/DialogContent';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import { useState, type ReactNode } from 'react';
import type { Approval, Bill, Catalog, Coupon, Item, Sale, Shift, TakenUp } from './api.ts';
import { addItem, emptyCart, priceCart, setQty, takeUp, type Cart } from './cart.ts';
import { money, Page, Picker, send, useDesk, useOptions } from './common.tsx';
import { ApproveDialog, OpenShiftDialog, PayDialog } from './Dialogs.tsx';
import { HeldBills, HoldDialog } from './Holds.tsx';
import { isOffline, useCatalog, useQueue } from './offline.ts';
import { QrPay } from './QrPay.tsx';
import { Receipt, type ReceiptView } from './Receipt.tsx';

/** Tells what a round of sending did: how many bills went, and the notes about prices that changed. */
const announce = (sent: Sale[]) => {
  if (sent.length) notifySuccess(`${sent.length} bill${sent.length > 1 ? 's' : ''} sent.`);
  sent.flatMap((s) => s.detail.warnings).forEach((n) => notifyError(n));
};

const newId = () => crypto.randomUUID();

/** The bill a sale from the server prints as. */
export function viewOf(sale: Sale, rules: Catalog['rules']): ReceiptView {
  const d = sale.detail;
  return {
    number: sale.values.number, at: sale.values.soldAt, subtotal: sale.values.subtotal, discount: sale.values.discount, tax: sale.values.tax, total: sale.values.total,
    lines: d.lines.map((l) => ({ name: l.name, qty: l.qty, total: l.total })), payments: d.payments.map((p) => ({ type: p.type, amount: p.amount })),
    change: d.change, customer: sale.values.customerName, saved: false, rules,
  };
}

function Items({ items, onAdd }: Readonly<{ items: Item[]; onAdd: (i: Item) => void }>) {
  const [q, setQ] = useState('');
  const shown = items.filter((i) => `${i.name} ${i.sku} ${i.category}`.toLowerCase().includes(q.trim().toLowerCase()));
  const scan = (code: string) => {
    const hit = items.find((i) => i.sku && !i.soldOut && i.sku.toLowerCase() === code.trim().toLowerCase());
    if (hit) { onAdd(hit); setQ(''); }
  };
  return (
    <Stack spacing={1.5}>
      <TextField size="small" label="Find or scan an item" value={q} onChange={(e) => setQ(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') scan(q); }} />
      <Box sx={{ display: 'grid', gap: 1, gridTemplateColumns: 'repeat(auto-fill, minmax(150px, 1fr))' }}>
        {shown.map((i) => <Button key={i.id} variant="outlined" disabled={i.soldOut} onClick={() => onAdd(i)} sx={{ flexDirection: 'column', py: 1.5 }}>{i.name}<small>{i.soldOut ? 'Sold out' : money(i.price)}</small></Button>)}
      </Box>
      {shown.length === 0 && <Alert severity="info">{items.length ? 'No item matches.' : 'No item is on sale yet. Add items under Catalog.'}</Alert>}
    </Stack>
  );
}

function CartPanel({ cart, setCart, catalog, register, actions }: Readonly<{ cart: Cart; setCart: (c: Cart) => void; catalog: Catalog; register: string; actions: (total: number) => ReactNode }>) {
  const desk = useDesk();
  const [percent, setPercent] = useState(cart.discount ? String(cart.discount.value) : '');
  const [code, setCode] = useState('');
  const priced = priceCart(cart, catalog);
  const applyCoupon = async () => {
    try {
      const rule = await request<Coupon>(withQuery(desk.url('coupon'), new URLSearchParams({ code, register }).toString()));
      setCart({ ...cart, coupon: rule });
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  const discount = (v: string) => {
    setPercent(v);
    setCart({ ...cart, discount: Number(v) > 0 ? { kind: 'percent', value: Math.min(100, Number(v)) } : null });
  };
  return (
    <Stack spacing={1.5} aria-label="Cart">
      {cart.lines.map((l) => (
        <Stack key={l.item.id} direction="row" sx={{ alignItems: 'center', gap: 1 }}>
          <Box sx={{ flex: 1 }}>{l.item.name}<br /><small>{money(l.item.price)} each</small></Box>
          <Button size="small" aria-label={`One less ${l.item.name}`} onClick={() => setCart(setQty(cart, l.item.id, l.qty - 1))}>−</Button>
          <span>{l.qty}</span>
          <Button size="small" aria-label={`One more ${l.item.name}`} onClick={() => setCart(setQty(cart, l.item.id, l.qty + 1))}>+</Button>
        </Stack>
      ))}
      {cart.lines.length === 0 && <Alert severity="info">The cart is empty.</Alert>}
      <Stack direction="row" sx={{ gap: 1 }}>
        <TextField size="small" label="Discount %" value={percent} onChange={(e) => discount(e.target.value)} sx={{ width: 120 }} />
        <TextField size="small" label="Coupon" value={code} onChange={(e) => setCode(e.target.value)} />
        <Button disabled={!code.trim()} onClick={() => void applyCoupon()}>Apply</Button>
      </Stack>
      {cart.coupon && <Chip label={`Coupon ${cart.coupon.code}: ${cart.coupon.percent}% off${cart.coupon.perGuest ? `, ${cart.coupon.perGuest} for each phone number` : ''}`} onDelete={() => setCart({ ...cart, coupon: null })} />}
      <Box>
        <div>Subtotal {money(priced.subtotal)}</div>
        {priced.discount > 0 && <div>Discount −{money(priced.discount)}</div>}
        {priced.tax > 0 && <div>Tax {money(priced.tax)}</div>}
        <strong>Total {money(priced.total)}</strong>
      </Box>
      {actions(priced.total)}
    </Stack>
  );
}

export function Counter({ title }: Readonly<{ title: string }>) {
  const desk = useDesk();
  const catalogState = useCatalog(desk.slug, desk.url('catalog'));
  const catalog = catalogState.data;
  const queue = useQueue(desk.slug, desk.url('sales'), announce);
  const [chosen, setChosen] = useState(() => localStorage.getItem(`pos.register.${desk.slug}`) ?? '');
  const [cart, setCart] = useState<Cart>(emptyCart);
  const [paying, setPaying] = useState<Bill['payments'] | 'ask' | null>(null);
  const [approving, setApproving] = useState(false);
  const [opening, setOpening] = useState(false);
  const [extra, setExtra] = useState<'hold' | 'held' | 'qr' | null>(null);
  // A new cart starts its fields afresh.
  const [round, setRound] = useState(0);
  const [receipt, setReceipt] = useState<ReceiptView | null>(null);
  const [customer, setCustomer] = useState({ name: '', phone: '' });
  const register = catalog?.registers.find((r) => r.id === chosen)?.id ?? catalog?.registers[0]?.id ?? '';
  const shift = useApi<{ shift: Shift | null }>(register && !catalogState.offline ? withQuery(desk.url('shifts/current'), new URLSearchParams({ register }).toString()) : null);
  const staffChoices = useOptions('staff', 'name', opening);
  if (!catalog) return <Page title={title}><Alert severity="info">Loading the counter. The first time needs a connection.</Alert></Page>;
  const priced = priceCart(cart, catalog);
  const types: FormOption[] = catalog.paymentTypes.map((p) => ({ value: p, label: p.toUpperCase() }));
  const open = shift.data?.shift ?? null;
  const chooseRegister = (id: string) => { localStorage.setItem(`pos.register.${desk.slug}`, id); setChosen(id); };

  const billFor = (payments: Bill['payments']): Bill => ({
    clientId: newId(), register, coupon: cart.coupon?.code ?? '', payments, customer: { name: customer.name, phone: customer.phone, email: '' },
    lines: cart.lines.map((l) => ({ item: l.item.id, qty: l.qty, price: l.item.price, discount: l.discount })),
    ...(cart.discount ? { discount: cart.discount } : {}),
  });
  const fresh = (next: Cart = emptyCart(), who = { name: '', phone: '' }) => { setCart(next); setCustomer(who); setRound(round + 1); };
  const done = (view: ReceiptView) => { setReceipt(view); fresh(); setPaying(null); setApproving(false); setExtra(null); };
  const billed = (sale: Sale) => { done(viewOf(sale, catalog.rules)); shift.reload(); };
  const resume = (bill: TakenUp) => {
    const { cart: back, gone } = takeUp(bill, catalog.items);
    if (gone) notifyError(`${gone} item(s) of this bill are no longer on sale and were left out.`);
    fresh(back, { name: bill.customer.name, phone: bill.customer.phone });
    setExtra(null);
  };
  const charge = async (payments: Bill['payments'], approval?: Approval) => {
    const bill = { ...billFor(payments), ...(approval ? { approval } : {}) };
    if (typeof navigator !== 'undefined' && navigator.onLine === false) return keep(bill);
    try {
      billed(await send<Sale>('POST', desk.url('sales'), bill));
    } catch (e) {
      if (e instanceof ApiError && e.status === 428) { setApproving(true); return; }
      if (!isOffline(e)) throw e;
      await keep(bill);
    }
  };
  const keep = async (bill: Bill) => {
    if (priced.percent > catalog.rules.discountLimit) throw new Error("This discount needs a manager's PIN, which needs a connection.");
    await queue.add(bill);
    done({
      number: `OFFLINE-${bill.clientId.slice(0, 6)}`, at: new Date().toISOString(), subtotal: priced.subtotal, discount: priced.discount, tax: priced.tax, total: priced.total,
      lines: cart.lines.map((l, i) => ({ name: l.item.name, qty: l.qty, total: priced.lines[i]!.total })),
      payments: bill.payments.map((p) => ({ type: p.type, amount: p.amount })), change: 0, customer: customer.name, saved: true, rules: catalog.rules,
    });
  };
  const empty = cart.lines.length === 0;
  const failed = queue.waiting.filter((w) => w.error);

  return (
    <Page
      title={title}
      description={catalogState.offline ? 'No connection: bills are kept on this device and sent later.' : undefined}
      actions={<Picker label="Register" value={register} options={catalog.registers.map((r) => ({ value: r.id, label: r.name }))} onChange={chooseRegister} />}
    >
      {catalog.registers.length === 0 && <Alert severity="warning">Add a register under Setup first.</Alert>}
      {register && !catalogState.offline && !open && (
        <Alert severity="warning" action={<Button onClick={() => setOpening(true)}>Open a shift</Button>}>No shift is open on this register.</Alert>
      )}
      {open && <Alert severity="success">Shift open since {new Date(open.values.openedAt).toLocaleTimeString()} · drawer should hold {money(open.expected)}</Alert>}
      {queue.waiting.length > 0 && (
        <Alert severity="info" action={<Button disabled={queue.busy} onClick={() => void queue.sync()}>Send now</Button>}>
          {queue.waiting.length - failed.length} bill(s) wait for a connection.
        </Alert>
      )}
      {failed.map((w) => (
        <Alert key={w.key} severity="error" action={<Button onClick={() => void queue.drop(w)}>Discard</Button>}>A saved bill was refused: {w.error}</Alert>
      ))}
      <Box sx={{ display: 'grid', gap: 3, gridTemplateColumns: { xs: '1fr', md: '3fr 2fr' } }}>
        <Items items={catalog.items} onAdd={(i) => setCart(addItem(cart, i))} />
        <Stack spacing={1.5}>
          <Stack direction="row" sx={{ gap: 1 }}>
            <TextField size="small" label="Customer" value={customer.name} onChange={(e) => setCustomer({ ...customer, name: e.target.value })} />
            <TextField size="small" label="Phone" value={customer.phone} onChange={(e) => setCustomer({ ...customer, phone: e.target.value })} />
          </Stack>
          <CartPanel
            key={round} cart={cart} setCart={setCart} catalog={catalog} register={register}
            actions={(total) => (
              <>
                <Button variant="contained" size="large" disabled={empty} onClick={() => setPaying('ask')}>Charge {money(total)}</Button>
                {!catalogState.offline && (
                  <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
                    {catalog.rules.counterQr && <Button variant="outlined" disabled={empty} onClick={() => setExtra('qr')}>Pay by QR</Button>}
                    <Button disabled={empty} onClick={() => setExtra('hold')}>Hold</Button>
                    <Button onClick={() => setExtra('held')}>Bills on hold</Button>
                  </Stack>
                )}
              </>
            )}
          />
        </Stack>
      </Box>
      {paying && !approving && <PayDialog total={priced.total} types={types} onClose={() => setPaying(null)} onPay={async (p) => { setPaying(p); await charge(p); }} />}
      {approving && Array.isArray(paying) && (
        <ApproveDialog why="This discount is over what a cashier may give." onClose={() => { setApproving(false); setPaying(null); }} onApprove={(a) => charge(paying, a)} />
      )}
      {extra === 'hold' && <HoldDialog bill={billFor([])} name={customer.name} onClose={() => setExtra(null)} done={() => fresh()} />}
      {extra === 'held' && <HeldBills onTake={resume} onClose={() => setExtra(null)} />}
      {extra === 'qr' && <QrPay path="qr" body={billFor([])} onPaid={billed} onClose={() => setExtra(null)} />}
      {opening && (
        <OpenShiftDialog
          staff={staffChoices} onClose={() => setOpening(false)}
          onOpen={async (v) => { await send('POST', desk.url('shifts'), { register, ...v }); setOpening(false); shift.reload(); }}
        />
      )}
      {receipt && <Dialog open onClose={() => setReceipt(null)}><DialogContent><Receipt view={receipt} auto={catalog.rules.autoReceipt} /><Button onClick={() => setReceipt(null)}>New sale</Button></DialogContent></Dialog>}
    </Page>
  );
}
