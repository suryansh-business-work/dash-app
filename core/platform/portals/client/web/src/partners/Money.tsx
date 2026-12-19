/** The wallet, what the organization paid the partner, what is on its way, and a statement to download. Finance decides all of it. */
import { Card, downloadBlob, Empty, Form, FormDate, formatDate, formatMoney, FormSubmit, Loading, msg, Problem, requestFile, ScrollBox, Stat, StatusChip, t, useApi, useSchemaForm, withQuery, type Tone } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import type { Payment, Wallet } from './api.ts';
import { periodSchema } from './schemas.ts';
import { WalletCard } from './Wallet.tsx';

const STATES: Record<string, [string, Tone]> = { paid: [msg('Paid'), 'good'], coming: [msg('On its way'), 'info'], waiting: [msg('Waits for approval'), 'warn'], wallet: [msg('In the wallet'), 'good'], stopped: [msg('Not paid'), 'neutral'] };
const KINDS: Record<string, string> = { payouts: msg('Payment'), withdrawals: msg('Withdrawal') };
/** What was earned and what was kept back, for the payments Finance said it of. */
const PARTS = [['gross', msg('Earned')], ['commission', msg('Commission')], ['tax', msg('Tax kept back')]] as const;

export function Money({ path, email }: Readonly<{ path: string; email: string }>) {
  const { data, error, reload } = useApi<Wallet>(`${path}/money`);
  if (!data) return error ? <Problem error={error} retry={reload} /> : <Loading />;
  const { currency, paid, coming, waiting, items, wallet, requests } = data;
  const parts = PARTS.filter(([key]) => items.some((p) => p[key] !== null));
  return (
    <Stack spacing={2}>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))' }}>
        <Stat label={t('Paid to you')} value={formatMoney(paid, currency)} />
        <Stat label={t('On its way')} value={formatMoney(coming, currency)} />
        <Stat label={t('Waits for approval')} value={formatMoney(waiting, currency)} />
      </Box>
      <WalletCard path={path} wallet={wallet} requests={requests} email={email} onChange={reload} />
      <Card title={t('Payments')}>
        {items.length === 0 ? <Empty>{t('Nothing was paid yet.')}</Empty> : (
          <ScrollBox label={t('Payments')}>
            <Table aria-label={t('Payments')}>
              <TableHead><TableRow>{[t('For'), ...parts.map(([, label]) => t(label)), parts.length > 0 ? t('You get') : t('Amount'), t('State'), t('Day'), t('Reference')].map((h) => <TableCell key={h}>{h}</TableCell>)}</TableRow></TableHead>
              <TableBody>
                {items.map((p, i) => {
                  const [label, tone] = STATES[p.state]!;
                  return (
                    <TableRow key={`${p.reference}-${i}`}>
                      <TableCell>{p.about || t(KINDS[p.kind]!)}</TableCell>
                      {parts.map(([key]) => <TableCell key={key}>{p[key] === null ? '—' : formatMoney(p[key], currency)}</TableCell>)}
                      <TableCell>{formatMoney(p.amount, currency)}</TableCell>
                      <TableCell><StatusChip label={t(label)} tone={tone} /></TableCell>
                      <TableCell>{p.day ? formatDate(p.day) : '—'}</TableCell>
                      <TableCell>{p.reference || '—'}</TableCell>
                    </TableRow>
                  );
                })}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </Card>
      <Statement path={path} />
    </Stack>
  );
}

function Statement({ path }: Readonly<{ path: string }>) {
  const form = useSchemaForm(periodSchema, {
    defaultValues: { from: '', to: '' },
    onSubmit: async (v) => downloadBlob(await requestFile(withQuery(`${path}/statement`, new URLSearchParams(v).toString())), `statement-${v.from}-${v.to}.pdf`),
  });
  return (
    <Card title={t('Statement')}>
      <Form form={form} label={t('Statement')}>
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2}>
          <FormDate name="from" label={t('From')} required />
          <FormDate name="to" label={t('To')} required />
        </Stack>
        <FormSubmit busyLabel={t('Making the PDF…')} sx={{ alignSelf: 'flex-start' }}>{t('Download as PDF')}</FormSubmit>
      </Form>
    </Card>
  );
}
