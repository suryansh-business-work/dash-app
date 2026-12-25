/** Subscribe and save on the shop page: the offer on a product, and what the shopper already gets again every few weeks. */
import { Card, Empty, formatDate, notifySuccess, StatusChip, t, useConfirm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink, useNavigate } from 'react-router-dom';
import { NO_ADDRESS } from '../api.ts';
import { act, AddressText, Timeline } from '../common.tsx';
import { SUBSCRIPTION_LABELS, toneOf } from '../labels.ts';
import { everyWeeks, HOW, SubscriptionDialog, type Choices, type Subscription } from '../subscriptions.tsx';
import { newKey, payPath, post, useStore, type Item, type ItemVariant } from './api.ts';
import { useMine } from './forms.tsx';
import { Picture, Shown, To, With } from './parts.tsx';
import { PhoneCheck } from './PhoneCheck.tsx';

/** The key a phone number is proven with, and the question for it where the shop asks. */
function useProving() {
  const { codCode } = useStore().facts;
  const [key] = useState(newKey);
  return { key, prove: (phone: string, wrong: (message: string) => void) => codCode && <PhoneCheck key={phone} at={key} phone={phone} onWrong={wrong} /> };
}

/** Offers a variant again every few weeks for less. */
export function SubscribeCard({ item, offer, variant, quantity }: Readonly<{ item: Item; offer: NonNullable<Item['subscribe']>; variant: ItemVariant; quantity: number }>) {
  const { api, account, facts, money } = useStore();
  const navigate = useNavigate();
  const { key, prove } = useProving();
  const [open, setOpen] = useState(false);
  const [done, setDone] = useState(false);
  const { weeks, percent } = offer;
  const price = money(Math.round(variant.price * (100 - percent)) / 100);
  return (
    <Card title={percent > 0 ? t('Subscribe and save {{percent}}%', { percent }) : t('Subscribe')}>
      <Stack spacing={1.5} sx={{ alignItems: 'flex-start' }}>
        <Typography variant="body2">{percent > 0 ? t('Get it again every few weeks, for {{price}} each. Pause, skip or cancel whenever you like.', { price }) : t('Get it again every few weeks. Pause, skip or cancel whenever you like.')}</Typography>
        {done && <Alert severity="success">{t('You are subscribed.')} <To to="/account/subscriptions">{t('See your subscriptions')}</To></Alert>}
        {!done && account && <Button variant="outlined" onClick={() => setOpen(true)}>{t('Subscribe')}</Button>}
        {!account && <Button component={RouterLink} to={`/account?next=${encodeURIComponent(`/item/${item.slug}`)}`} variant="outlined">{t('Sign in to subscribe')}</Button>}
      </Stack>
      {open && account && (
        <SubscriptionDialog title={t('Subscribe to {{name}}', { name: item.name })} submitLabel={t('Subscribe')} naming prove={prove} onClose={() => setOpen(false)}
          description={facts.codOn || facts.onlineOn ? t('When the shop orders for you, the first order is placed now.') : undefined}
          choices={{ weeks, least: variant.least, most: variant.most, delivery: facts.codOn, online: facts.onlineOn }}
          start={{ quantity, name: account.name, phone: account.phone ?? '', delivery: account.addresses.find((a) => a.main)?.address ?? NO_ADDRESS }}
          onSubmit={async (values) => {
            const made = await post<{ order: string | null }>(`${api}/account/subscriptions`, { ...values, variant: variant.id, key });
            setDone(true);
            if (values.how === 'online' && made.order) void navigate(payPath(made.order));
          }} />
      )}
    </Card>
  );
}

/** `offered`: how often it can come now; `gone`: it left the shop. */
type Offers = Pick<Choices, 'delivery' | 'online'>;
export type Mine = Subscription & { offered: number[]; least: number; most: number; gone: boolean; price: number | null; image: string | null; slug: string | null };

function One({ of, offers, onChange }: Readonly<{ of: Mine; offers: Offers; onChange: () => void }>) {
  const { api, money, refill, setSubscription } = useStore();
  const navigate = useNavigate();
  const confirm = useConfirm();
  const { key, prove } = useProving();
  const [open, setOpen] = useState<'edit' | 'history' | null>(null);
  const active = of.status === 'active';
  const live = active || of.status === 'paused';
  const name = `${of.quantity} x ${of.title}`;
  const send = async (change: Record<string, unknown>, proven?: { key: string }) => {
    await post(`${api}/account/subscriptions/change`, { id: of.id, change, ...proven });
    onChange();
  };
  const step = (what: string, done: string) => void act(() => send({ what }), done);
  const cancel = async () => {
    const sure = await confirm({ title: t('Cancel this subscription?'), message: t('You get no more {{title}}. Orders that are on their way still come.', { title: of.title }), confirmLabel: t('Cancel the subscription'), destructive: true });
    if (sure) step('cancel', t('The subscription was cancelled.'));
  };
  const orderNow = () => {
    refill([{ variant: of.variant, quantity: of.quantity }]);
    setSubscription(of.id);
    void navigate('/checkout');
  };
  const button = (label: string, onClick: () => void, outlined = false) => <Button key={label} variant={outlined ? 'outlined' : 'text'} onClick={onClick} aria-label={`${label}: ${name}`}>{label}</Button>;
  return (
    <Card>
      <Stack direction="row" sx={{ gap: 2, alignItems: 'flex-start' }}>
        <Picture id={of.image} size={72} />
        <Stack spacing={0.75} sx={{ flexGrow: 1, minWidth: 0 }}>
          <Typography sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{of.slug ? <To to={`/item/${of.slug}`}>{name}</To> : name}</Typography>
          <Box><StatusChip label={t(SUBSCRIPTION_LABELS[of.status]!)} tone={toneOf(of.status)} /></Box>
          <Typography variant="body2">{everyWeeks(of.weeks)}{of.price !== null && `, ${t('{{price}} each', { price: money(of.price) })}`}{of.percent > 0 && ` (${t('{{percent}}% less', { percent: of.percent })})`}</Typography>
          {live && <Typography variant="body2">{t(HOW[of.how])}.</Typography>}
          {active && <Typography variant="body2"><With text={t('Next on {{it}}.')} it={<strong>{formatDate(of.nextAt!)}</strong>} /></Typography>}
          {of.order && <Typography variant="body2">{t('Last order:')} <To to={`/track?order=${encodeURIComponent(of.order)}`}>{of.order}</To></Typography>}
          {of.gone && live && <Typography variant="body2" color="warning.main">{t('The shop does not sell this now.')}</Typography>}
          {live && <AddressText value={of.delivery} />}
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', pt: 0.5 }}>
            {active && !of.gone && button(t('Order now'), orderNow, true)}
            {active && button(t('Skip the next one'), () => step('skip', t('The next one was skipped.')))}
            {active && button(t('Pause'), () => step('pause', t('The subscription is paused.')))}
            {live && !active && button(t('Let it go on'), () => step('resume', t('The subscription goes on.')), true)}
            {live && button(t('Change'), () => setOpen('edit'))}
            {live && button(t('Cancel'), () => void cancel())}
            {button(open === 'history' ? t('Hide the history') : t('History'), () => setOpen(open === 'history' ? null : 'history'))}
          </Stack>
          {open === 'history' && <Timeline events={of.events} />}
        </Stack>
      </Stack>
      {open === 'edit' && (
        <SubscriptionDialog title={t('Change the subscription')} submitLabel={t('Save')} start={of} prove={prove} choices={{ weeks: of.offered, least: of.least, most: of.most, ...offers }} onClose={() => setOpen(null)}
          onSubmit={async ({ name: _, ...change }) => { await send(change, { key }); notifySuccess(t('The subscription was changed.')); }} />
      )}
    </Card>
  );
}

export function MySubscriptions() {
  const state = useMine<{ items: Mine[] } & Offers>('subscriptions');
  return (
    <Shown state={state}>
      {({ items, delivery, online }) => (
        items.length === 0 ? <Empty>{t('You have no subscriptions. Products you can subscribe to say so on their page.')}</Empty> : (
          <Box component="ul" aria-label={t('Your subscriptions')} sx={{ listStyle: 'none', m: 0, p: 0, display: 'grid', gap: 1.5 }}>
            {items.map((s) => <li key={s.id}><One of={s} offers={{ delivery, online }} onChange={state.reload} /></li>)}
          </Box>
        )
      )}
    </Shown>
  );
}
