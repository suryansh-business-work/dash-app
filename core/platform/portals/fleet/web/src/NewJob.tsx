/** The team asks for a delivery: where it is picked up, where it goes, and what to collect there. */
import {
  Card, Form, formatMoney, FormDateTime, FormMoney, FormNumber, FormPhone, FormRows, FormSelect, FormSubmit, FormText, KeyValues, Page, rules, send, Side, useChoices, useDesk, useFormScope, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import type { JobPage, Quote } from './api.ts';

const KINDS = [{ value: 'pickup', label: 'Pick up' }, { value: 'drop', label: 'Deliver' }];
const both = 'Give latitude and longitude, or neither.';
const place = (most: number, other: string) => y.number().min(-most).max(most).when(other, { is: (v: unknown) => v !== '' && v != null, then: (s) => s.required(both) });

const stopSchema = y.object().shape({
  kind: y.string().required(), name: rules.text(200).required('Write who is there.'), phone: rules.phone(), address: rules.text(500).required('Write the address.'), pincode: rules.text(20),
  lat: place(90, 'lng'), lng: place(180, 'lat'), cod: rules.money(), note: rules.text(500),
}, [['lat', 'lng']]);
export const jobSchema = y.object({
  reference: rules.text(200), vehicle: y.string().default(''), dueAt: y.string().default(''), note: rules.text(500),
  stops: y.array().of(stopSchema).required().test('drop', 'Start with a pickup and add a delivery.', (s) => s[0]?.kind === 'pickup' && s.some((x) => x.kind === 'drop')),
});

const blank = (kind: string) => ({ kind, name: '', phone: '', address: '', pincode: '', lat: '', lng: '', cod: '', note: '' });

function StopFields({ of }: Readonly<{ of: (field: string) => string }>) {
  const kind = useFormScope().watch(of('kind'));
  return (
    <Side>
      <FormSelect name={of('kind')} label="What happens" required options={KINDS} />
      <FormText name={of('name')} label="Who is there" required />
      <FormText name={of('address')} label="Address" required multiline />
      <FormPhone name={of('phone')} label="Phone" />
      <FormText name={of('pincode')} label="PIN code" />
      {kind === 'drop' && <FormMoney name={of('cod')} label="Cash to collect" />}
      <FormNumber name={of('lat')} label="Latitude" />
      <FormNumber name={of('lng')} label="Longitude" />
      <FormText name={of('note')} label="Note for the rider" />
    </Side>
  );
}

export function NewJob() {
  const { api, go } = useDesk('jobs');
  const vehicles = useChoices('riders', 'vehicle').options;
  const [quote, setQuote] = useState<Quote | null>(null);
  const form = useSchemaForm(jobSchema, {
    defaultValues: { reference: '', vehicle: '', dueAt: '', note: '', stops: [blank('pickup'), blank('drop')] },
    onSubmit: async (v, intent) => {
      const body = { ...v, dueAt: v.dueAt && new Date(v.dueAt).toISOString(), stops: v.stops.map((s) => ({ ...s, cod: s.kind === 'drop' ? s.cod ?? 0 : 0 })) };
      if (intent === 'continue') setQuote(await send<Quote>('POST', api('quote'), body));
      else go(`/${(await send<JobPage>('POST', api('jobs'), body)).job.id}`);
    },
  });
  return (
    <Page title="New delivery" actions={<Button color="inherit" onClick={() => go('')}>All deliveries</Button>}>
      <Form form={form} label="New delivery">
        <Side>
          <FormRows name="stops" label="Stops" min={2} max={30} reorderable addLabel="Add a stop" rowTitle={(_, i) => `Stop ${i + 1}`} newRow={() => blank('drop')}>{(of) => <StopFields of={of} />}</FormRows>
          <Card title="The delivery">
            <Stack spacing={2}>
              <FormText name="reference" label="Your number for it" />
              <FormSelect name="vehicle" label="Vehicle" none="Any" options={vehicles} />
              <FormDateTime name="dueAt" label="It should be there by" />
              <FormText name="note" label="Note" multiline />
              {quote && <KeyValues items={[['Zone', quote.outside ? 'Outside your zones' : quote.zone], ['Distance', `${quote.km} km`], ['Fee', formatMoney(quote.price)], ['Takes about', `${quote.minutes} minutes`]]} />}
              <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap' }}><FormSubmit>Send it out</FormSubmit><Button color="inherit" variant="outlined" disabled={form.busy} onClick={() => void form.submit(undefined, 'continue')}>What does it cost?</Button></Box>
            </Stack>
          </Card>
        </Side>
      </Form>
    </Page>
  );
}
