/** The signed-in person's own wallet: what they can take out, asking for it, and what became of each request. Finance decides. */
import { Card, Empty, Form, formatDateTime, formatMoney, FormMoney, FormSelect, FormSubmit, FormText, msg, notifySuccess, request, Stat, StatusChip, t, useSchemaForm, type Tone } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import type { OwnWallet, PayAccount, Withdrawal } from './api.ts';
import { withdrawSchema } from './schemas.ts';

const STATES: Record<string, [string, Tone]> = {
  sent: [msg('Sent'), 'info'], pending: [msg('Waits for approval'), 'warn'], approved: [msg('On its way'), 'info'], 'partially-approved': [msg('On its way, in part'), 'info'],
  processing: [msg('On its way'), 'info'], paid: [msg('Paid'), 'good'], failed: [msg('Did not arrive'), 'bad'], rejected: [msg('Not approved'), 'bad'],
};
/** How long to wait for Finance's first answer before asking again. */
const SOON = 2000;

const nameOf = (a: Pick<PayAccount, 'label' | 'last4'>) => `${a.label} ••${a.last4}`;

export function WalletCard({ path, wallet, requests, email, onChange }: Readonly<{ path: string; wallet: OwnWallet | null; requests: Withdrawal[]; email: string; onChange: () => void }>) {
  const [asking, setAsking] = useState(false);
  const waits = requests.some((r) => r.status === 'sent');
  useEffect(() => {
    const timer = waits ? setTimeout(onChange, SOON) : undefined;
    return () => clearTimeout(timer);
  }, [waits, requests, onChange]);
  if (!wallet && requests.length === 0) return null;
  const { available = 0, currency = undefined, minimum = 0, accounts = [] } = wallet ?? {};
  const why = available < Math.max(minimum, 0.01)
    ? t('You can withdraw from {{amount}} on.', { amount: formatMoney(Math.max(minimum, 0.01), currency) })
    : !accounts.some((a) => a.verified) && t('There is no checked account of yours yet. Ask us with a request, and we add it.');
  const done = () => { setAsking(false); notifySuccess(t('Your request is sent.')); onChange(); };
  return (
    <Card title={t('Your wallet')}>
      <Stack spacing={2}>
        <Stat label={t('You can withdraw')} value={formatMoney(available, currency)} hint={t('Of {{email}}', { email })} />
        {asking
          ? <Withdraw path={path} wallet={wallet!} onSent={done} onClose={() => setAsking(false)} />
          : why ? <Alert severity="info">{why}</Alert> : <Button variant="contained" onClick={() => setAsking(true)} sx={{ alignSelf: 'flex-start' }}>{t('Withdraw money')}</Button>}
        <Typography variant="h3">{t('Your withdrawals')}</Typography>
        {requests.length === 0 && <Empty>{t('You have not asked for money yet.')}</Empty>}
        <Stack component="ul" aria-label={t('Your withdrawals')} spacing={1} sx={{ m: 0, p: 0, listStyle: 'none' }}>
          {requests.map((r) => <One key={r.id} r={r} currency={currency} />)}
        </Stack>
      </Stack>
    </Card>
  );
}

function One({ r, currency }: Readonly<{ r: Withdrawal; currency: string | undefined }>) {
  const [label, tone] = STATES[r.status] ?? [r.status, 'neutral' as Tone];
  return (
    <Stack component="li" spacing={0.5} sx={{ p: 1.5, border: 1, borderColor: 'divider', borderRadius: 1, overflowWrap: 'anywhere' }}>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
        <Typography component="span" sx={{ fontWeight: 600 }}>{formatMoney(r.amount, currency)}</Typography>
        <StatusChip label={t(label)} tone={tone} />
      </Stack>
      <Typography variant="body2" color="text.secondary">{nameOf(r)} · {formatDateTime(r.at)}</Typography>
      {r.amount !== r.asked && <Typography variant="body2">{t('You asked for {{amount}}.', { amount: formatMoney(r.asked, currency) })}</Typography>}
      {r.reason && <Typography variant="body2">{t('Reason: {{reason}}', { reason: r.reason })}</Typography>}
      {r.note && <Typography variant="body2">{t('Your note: {{note}}', { note: r.note })}</Typography>}
    </Stack>
  );
}

function Withdraw({ path, wallet, onSent, onClose }: Readonly<{ path: string; wallet: OwnWallet; onSent: () => void; onClose: () => void }>) {
  const { available, currency, minimum, accounts } = wallet;
  // One key for one open form: however often it is sent, it is one request.
  const [key] = useState(() => crypto.randomUUID());
  const form = useSchemaForm(withdrawSchema(wallet), {
    defaultValues: { amount: '', accountId: accounts.find((a) => a.verified)!.id, note: '' },
    onSubmit: async (v) => { await request(`${path}/withdrawals`, { method: 'POST', body: { key, ...v } }); onSent(); },
  });
  return (
    <Form form={form} label={t('Withdraw money')}>
      <FormMoney name="amount" label={t('Amount')} currency={currency} required hint={minimum > 0 ? t('From {{least}} to {{most}}', { least: formatMoney(minimum, currency), most: formatMoney(available, currency) }) : t('Up to {{most}}', { most: formatMoney(available, currency) })} />
      <FormSelect
        name="accountId" label={t('To')} required hint={t('Another account? Ask us with a request: we check it and add it here.')}
        options={accounts.map((a) => ({ value: a.id, label: a.verified ? nameOf(a) : t('{{account}} (not checked yet)', { account: nameOf(a) }), disabled: !a.verified }))}
      />
      <FormText name="note" label={t('A note (optional)')} multiline />
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        <FormSubmit busyLabel={t('Sending…')}>{t('Ask for the money')}</FormSubmit>
        <Button color="inherit" onClick={onClose}>{t('Cancel')}</Button>
      </Stack>
    </Form>
  );
}
