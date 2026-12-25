/** What other currencies are worth in the organization's own, from which day. A person types them in; none is fetched. */
import { Card, dates, formatDate, FormDate, FormDialog, FormNumber, FormText, SectionHeader, useApi, useConfirm, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { ratesPath, saveRate, type Rate, type Rates as Answer } from './books.ts';
import { attempt, Loaded, ReadOnlyNote, Rows, useManager, type Cell } from './common.tsx';
import { rateSchema } from './schemas.ts';

const nameOf = (r: Rate) => `${r.currency} from ${formatDate(r.day)}`;

export function Rates({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const confirm = useConfirm();
  const answer = useApi<Answer>(ratesPath(org.slug));
  const [adding, setAdding] = useState(false);
  const remove = async (r: Rate) => {
    if (!(await confirm({ title: `Delete the rate of ${nameOf(r)}?`, message: 'Drafts already made with it stay as they are.', confirmLabel: 'Delete', destructive: true }))) return;
    await attempt(() => saveRate(org.slug, { currency: r.currency, day: r.day, rate: null }), 'The rate is deleted.', answer.reload);
  };
  const columns = (own: string): Array<Cell<Rate>> => [
    { label: 'Currency', value: (r) => r.currency },
    { label: 'From', value: (r) => formatDate(r.day) },
    { label: `Worth in ${own}`, value: (r) => r.rate, align: 'right' },
    { label: 'By', value: (r) => r.by },
  ];
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description="A rate counts from its day until the next one. Tracked time billed in another currency becomes an invoice draft at the rate of its day."
        actions={manager && <Button variant="contained" color="inherit" onClick={() => setAdding(true)}>New rate</Button>}
      />
      {!manager && <ReadOnlyNote />}
      <Loaded from={answer}>
        {(d) => (
          <Card>
            <Rows label={title} rows={d.rates} columns={columns(d.own)} keyOf={(r) => `${r.currency} ${r.day}`} empty="No rate yet. Without one, an amount in another currency waits for a price."
              action={(r) => manager && <Button size="small" color="inherit" aria-label={`Delete ${nameOf(r)}`} onClick={() => void remove(r)}>Delete</Button>} />
          </Card>
        )}
      </Loaded>
      {adding && answer.data && <RateDialog own={answer.data.own} onClose={() => setAdding(false)} onDone={() => { setAdding(false); answer.reload(); }} />}
    </Stack>
  );
}

function RateDialog({ own, onClose, onDone }: Readonly<{ own: string; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(rateSchema, {
    defaultValues: { currency: '', day: dates.todayKey(), rate: '' },
    onSubmit: async (values) => {
      await saveRate(org.slug, values);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title="New rate" description="A rate of the same currency and day is written over." submitLabel="Save" onClose={onClose}>
      <FormText name="currency" label="Currency" hint="Three letters, like USD." />
      <FormDate name="day" label="Counts from" />
      <FormNumber name="rate" label={`One unit is worth (${own})`} />
    </FormDialog>
  );
}
