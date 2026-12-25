/** The commission offers (the shop asks less commission for a while, from every seller or from some) and the terms sellers agree to. */
import { Card, Form, FormCheckboxes, FormDialog, FormSubmit, FormSwitch, FormText, notifySuccess, rules, useApi, useConfirm, useSchemaForm, y, MoreFields, t } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { count, fits } from '../checks.ts';
import { Loaded, useShop } from '../common.tsx';
import { label, send, sure } from './parts.tsx';
import type { Counted, Offer, Rules, Seller } from './types.ts';

const PERCENT = 'Enter a percent from 0 to 100 with at most two decimals.';
const isPercent = (text: string) => /^\d{1,3}(\.\d{1,2})?$/.test(text.trim()) && Number(text) <= 100;
const DAY = 'Use a day such as 2026-03-01.';
const isDay = (text: string) => /^\d{4}-\d{2}-\d{2}$/.test(text.trim());
const schema = y.object({
  name: rules.text().required('Name the offer.'), commission: fits(isPercent, PERCENT).required(PERCENT), from: fits(isDay, DAY), until: fits(isDay, DAY),
  all: y.boolean().defined(), vendors: y.array(y.string().defined()).defined(), active: y.boolean().defined(),
});

/** Makes or changes one offer. */
function OfferDialog({ offer, onSaved, onClose }: Readonly<{ offer?: Offer; onSaved: () => void; onClose: () => void }>) {
  const { api } = useShop();
  const sellers = useApi<Counted<Seller>>(`${api}/vendors?status=approved&pageSize=100`);
  const form = useSchemaForm(schema, {
    defaultValues: { name: offer?.name ?? '', commission: String(offer?.commission ?? ''), from: offer?.from ?? '', until: offer?.until ?? '', all: offer?.all ?? true, vendors: offer?.vendors ?? [] as string[], active: offer?.active ?? true },
    onSubmit: async ({ commission, ...rest }) => {
      const body = { ...rest, commission: Number(commission), vendors: rest.all ? [] : rest.vendors };
      await send(offer ? `${api}/offers/${offer.id}` : `${api}/offers`, body, offer ? 'PUT' : 'POST');
      notifySuccess('The offer was saved.');
      onSaved();
      onClose();
    },
  });
  return (
    <FormDialog title={offer ? `Change ${offer.name}` : 'Add a commission offer'} submitLabel="Save" form={form} onClose={onClose}>
      <FormText name="name" label="Name" size="small" hint="Such as Launch month." required />
      <FormText name="commission" label="Commission while it holds, in percent" size="small" hint="It only lowers the commission, never raises it." required />
      <FormSwitch name="all" label="For every seller" />
      {!form.watch('all') && <FormCheckboxes name="vendors" label="Only these sellers" row={false} options={(sellers.data?.items ?? []).map((s) => ({ value: s.id, label: s.name }))} />}
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormText name="from" label="First day" size="small" hint="Empty: from now on. Such as 2026-03-01." />
          <FormText name="until" label="Last day" size="small" hint="Empty: no end." />
          <FormSwitch name="active" label="The offer is on" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

export function OfferList() {
  const { api, manager } = useShop();
  const confirm = useConfirm();
  const state = useApi<{ items: Offer[] }>(`${api}/offers`);
  const [open, setOpen] = useState<Offer | 'new' | null>(null);
  return (
    <Stack spacing={1.5}>
      {manager && <Button variant="contained" color="inherit" sx={{ alignSelf: 'flex-start' }} onClick={() => setOpen('new')}>Add an offer</Button>}
      <Loaded state={state}>
        {({ items }) => (items.length ? items.map((o) => (
          <Card key={o.id} title={o.name} action={manager && (
            <>
              <Button color="inherit" onClick={() => setOpen(o)}>Change</Button>
              <Button color="inherit" onClick={async () => {
                if (await sure(confirm, { title: `Delete ${o.name}?`, message: 'Orders keep the commission they had.', confirmLabel: 'Delete', destructive: true }, () => send(`${api}/offers/${o.id}`, undefined, 'DELETE'), 'The offer was deleted.')) state.reload();
              }}>Delete</Button>
            </>
          )}>
            <Typography variant="body2">{o.commission}% commission · {o.from ?? 'from now'} to {o.until ?? 'no end'} · {o.all ? 'every seller' : `${o.vendors.length} sellers`}</Typography>
            {label({ on: 'On', off: 'Off' }, o.active ? 'on' : 'off')}
          </Card>
        )) : <Typography color="text.secondary">No offers yet. The seller's own commission holds.</Typography>)}
      </Loaded>
      {open && <OfferDialog offer={open === 'new' ? undefined : open} onSaved={state.reload} onClose={() => setOpen(null)} />}
    </Stack>
  );
}

const termsSchema = y.object({ agreement: rules.text(4000).required('Write what a seller agrees to.'), papersNeeded: count().required('Enter a number from 0 to 10.'), noticeDays: count().required('Enter a number of days.'), couriers: y.boolean().defined() });

function TermsForm({ rules: start, reload }: Readonly<{ rules: Rules; reload: () => void }>) {
  const { api, manager } = useShop();
  const form = useSchemaForm(termsSchema, {
    defaultValues: { agreement: start.agreement, papersNeeded: String(start.papersNeeded), noticeDays: String(start.noticeDays), couriers: start.couriers },
    onSubmit: async ({ agreement, papersNeeded, noticeDays, couriers }) => {
      await send(`${api}/vendors/rules`, { agreement, papersNeeded: Number(papersNeeded), noticeDays: Number(noticeDays), couriers }, 'PUT');
      notifySuccess('The terms were saved.');
      reload();
    },
  });
  return (
    <Form form={form} label="Terms" spacing={1.5}>
      <Typography variant="body2" color="text.secondary">Version {start.version}. A seller agrees to the terms when they send their application. A new text needs a new agreement from the sellers who apply after.</Typography>
      <FormText name="agreement" label="What a seller agrees to" size="small" multiline minRows={4} disabled={!manager} required />
      <FormText name="papersNeeded" label="Papers a seller has to name" size="small" hint="From 0 to 10." disabled={!manager} />
      <FormText name="noticeDays" label="Days of notice before a product or a seller is taken away" size="small" hint="Open orders are sent first." disabled={!manager} />
      <FormSwitch name="couriers" label="Sellers may book the shop's couriers" hint="For what is fetched at their approved places. The shop pays the courier. They can also put the address right and cancel, when an order is all theirs." disabled={!manager} />
      {manager && <FormSubmit>Save the terms</FormSubmit>}
    </Form>
  );
}

export function Terms() {
  const { api } = useShop();
  const state = useApi<Rules>(`${api}/vendors/rules`);
  return <Loaded state={state}>{(r) => <TermsForm key={r.version} rules={r} reload={state.reload} />}</Loaded>;
}
