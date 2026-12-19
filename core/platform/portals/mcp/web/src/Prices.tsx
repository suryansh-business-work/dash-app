/** What the model behind the AI apps costs, so the overview can estimate what the calls cost. */
import { ApiError, canManage, Card, Form, formatDateTime, FormNumber, FormSubmit, FormText, Loading, msg, notifySuccess, notifyWarning, Problem, t, useApi, usePortal, useSchemaForm, y } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { api, savePrices, type Prices as Saved } from './api.ts';

const amount = y.number().transform((value: number, typed: unknown) => (typed === '' || typed === null ? null : value)).nullable().defined()
  .typeError(msg('Choose an amount from 0 to 10000.')).min(0, msg('Choose an amount from 0 to 10000.')).max(10_000, msg('Choose an amount from 0 to 10000.'));
const PRICES = y.object({
  input: amount, output: amount,
  currency: y.string().trim().uppercase().defined().matches(/^([A-Z]{3})?$/, msg('Three letters, like USD.')),
});

function PricesForm({ saved, onSaved }: Readonly<{ saved: Saved; onSaved: (next: Saved) => void }>) {
  const { org, session } = usePortal();
  const fixed = !canManage(session, org);
  const form = useSchemaForm(PRICES, {
    defaultValues: { input: saved.input?.toString() ?? '', output: saved.output?.toString() ?? '', currency: saved.currency },
    onSubmit: async (body) => {
      try {
        onSaved(await savePrices(org.slug, { ...body, version: saved.version }));
        notifySuccess(t('Saved.'));
      } catch (e) {
        const current = e instanceof ApiError && e.status === 409 ? (e.body as { current: Saved }).current : undefined;
        if (!current) throw e;
        onSaved(current);
        notifyWarning(t('Someone else changed the prices. These are the latest: make your change again.'));
      }
    },
  });
  return (
    <Form form={form} label={t('Prices of AI tokens')}>
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
        <FormNumber name="input" label={t('A million tokens read')} disabled={fixed} slotProps={{ htmlInput: { min: 0, max: 10000, step: 'any' } }} />
        <FormNumber name="output" label={t('A million tokens written')} disabled={fixed} slotProps={{ htmlInput: { min: 0, max: 10000, step: 'any' } }} />
        <FormText name="currency" label={t('Currency')} disabled={fixed} slotProps={{ htmlInput: { maxLength: 3 } }} />
      </Stack>
      <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center' }}>
        {!fixed && <FormSubmit>{t('Save prices')}</FormSubmit>}
        {saved.savedBy && saved.savedAt && <Typography variant="caption" color="text.secondary">{t('Last changed by {{person}}, {{when}}.', { person: saved.savedBy, when: formatDateTime(saved.savedAt) })}</Typography>}
      </Stack>
    </Form>
  );
}

export function Prices() {
  const { org } = usePortal();
  const { data, error, reload } = useApi<Saved>(api(org.slug, 'prices'));
  const [newest, setNewest] = useState<Saved | null>(null);
  const saved = newest ?? data;
  return (
    <Card title={t('Prices of AI tokens')}>
      <Stack spacing={2}>
        <Typography variant="body2" color="text.secondary">
          {t('The AI app pays its provider for every tool it uses: it reads the answer and writes the question. With the prices of your provider, the overview estimates what that costs.')}
        </Typography>
        {error ? <Problem error={error} retry={reload} /> : !saved ? <Loading /> : <PricesForm key={saved.version} saved={saved} onSaved={setNewest} />}
      </Stack>
    </Card>
  );
}
