/** Offers and counter-offers: a price put to somebody, their answer, and the agreement as a PDF once it is accepted. */
import {
  FormDialog, FormMoney, FormSelect, FormText, listQuery, moduleApi, notifySuccess, rules, StatusChip, useApi, useChoices, usePortal, useSchemaForm, withQuery, y, type InferType, type RecordPage, type Tone, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { Line, Lines, Loaded, money, named, Page, send, useDesk } from './common.tsx';

export const offerSchema = y.object({
  title: rules.text(200).required('Say what the offer is for.'),
  kind: y.string().required('Choose what kind of offer it is.'),
  party: rules.text(200).required('Name who the offer is for.'),
  partyEmail: rules.text(200).email('Use an email address.'),
  amount: rules.money().typeError('Enter a number').moreThan(0, 'Enter an amount above 0').required('Enter the amount.'),
  validUntil: y.string().matches(/^(\d{4}-\d{2}-\d{2})?$/, 'Use a date like 2026-12-31.'),
  terms: rules.text(5000),
});

export const priceSchema = y.object({ amount: rules.money().typeError('Enter a number').moreThan(0, 'Enter an amount above 0').required('Enter the amount.') });

const TONE: Readonly<Record<string, Tone>> = { draft: 'neutral', countered: 'warn', accepted: 'good', declined: 'bad' };

function NewOffer({ onClose, done }: Readonly<{ onClose: () => void; done: () => void }>) {
  const desk = useDesk();
  const kinds = useChoices('offers', 'kind').options;
  const form = useSchemaForm(offerSchema, {
    defaultValues: { title: '', kind: '', party: '', partyEmail: '', amount: '', validUntil: '', terms: '' },
    onSubmit: async (v: InferType<typeof offerSchema>) => {
      await send('POST', desk.url('offers'), v);
      done();
      onClose();
    },
  });
  return (
    <FormDialog form={form} title="New offer" submitLabel="Save the offer" onClose={onClose}>
      <FormText name="title" label="What it is for" required />
      <FormSelect name="kind" label="Kind" options={kinds} required />
      <FormText name="party" label="Offered to" required />
      <FormMoney name="amount" label="Our price" required />
      <MoreFields title={t('More options')}>
        <Stack spacing={2}>
          <FormText name="partyEmail" label="Their email" />
          <FormText name="validUntil" label="Open until" hint="A date like 2026-12-31; empty for no limit" />
          <FormText name="terms" label="Terms" multiline minRows={3} />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

type Asking = { id: string; what: 'counter' | 'revise'; title: string };

function PriceDialog({ asking, onClose, done }: Readonly<{ asking: Asking; onClose: () => void; done: () => void }>) {
  const desk = useDesk();
  const form = useSchemaForm(priceSchema, {
    defaultValues: { amount: '' },
    onSubmit: async (v: InferType<typeof priceSchema>) => {
      await send('POST', desk.url(`offers/${asking.id}/${asking.what}`), v);
      done();
      onClose();
    },
  });
  const counter = asking.what === 'counter';
  return (
    <FormDialog form={form} title={`${counter ? 'Their counter-offer' : 'Our new price'}: ${asking.title}`} submitLabel="Save" onClose={onClose}>
      <FormMoney name="amount" label={counter ? 'Their price' : 'Our new price'} required />
    </FormDialog>
  );
}

export function Offers({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const desk = useDesk();
  const kinds = useChoices('offers', 'kind').options;
  const [adding, setAdding] = useState(false);
  const [asking, setAsking] = useState<Asking | null>(null);
  const [sent, setSent] = useState('');
  const list = useApi<RecordPage>(withQuery(moduleApi(org.slug, 'offers'), listQuery({ filters: {}, pageSize: 100 })));
  const act = async (id: string, what: 'accept' | 'decline') => {
    await send('POST', desk.url(`offers/${id}/${what}`));
    notifySuccess(what === 'accept' ? 'Accepted. The agreement is ready.' : 'Declined.');
    list.reload();
  };
  const email = async (id: string) => {
    const made = await send<{ url: string }>('POST', desk.url(`offers/${id}/send`));
    setSent(made.url);
  };
  return (
    <Page title={title} description="Put a price to somebody, record their counter-offer, and print the agreement when you agree.">
      <Button onClick={() => setAdding(true)}>New offer</Button>
      {sent && <Alert severity="success" onClose={() => setSent('')}>Sent. Their answer link, good for one answer: {sent}</Alert>}
      <Loaded state={list}>
        {(page) => (
          <Lines title="Offers" empty="No offer yet.">
            {page.items.map((o) => {
              const status = String(o.values.status);
              const live = status === 'draft' || status === 'countered';
              const name = String(o.values.title);
              return (
                <Line
                  key={o.id} main={name}
                  detail={`${named(kinds, String(o.values.kind))} · ${String(o.values.party)} · ours ${money(Number(o.values.amount))}${status === 'countered' ? ` · theirs ${money(Number(o.values.counterAmount))}` : ''}${status === 'accepted' ? ` · agreed ${money(Number(o.values.agreedAmount))}` : ''}`}
                  end={(
                    <>
                      <StatusChip label={status} tone={TONE[status]} />
                      {live && <Button onClick={() => setAsking({ id: o.id, what: 'counter', title: name })}>Their counter</Button>}
                      {status === 'countered' && <Button onClick={() => setAsking({ id: o.id, what: 'revise', title: name })}>Our new price</Button>}
                      {live && Boolean(o.values.partyEmail) && <Button onClick={() => void email(o.id)}>Send by email</Button>}
                      {live && <Button onClick={() => void act(o.id, 'accept')}>Accept</Button>}
                      {live && <Button onClick={() => void act(o.id, 'decline')}>Decline</Button>}
                      {status === 'accepted' && <Button component="a" href={desk.url(`offers/${o.id}/agreement.pdf`)} download>Agreement PDF</Button>}
                    </>
                  )}
                />
              );
            })}
          </Lines>
        )}
      </Loaded>
      {adding && <NewOffer onClose={() => setAdding(false)} done={list.reload} />}
      {asking && <PriceDialog asking={asking} onClose={() => setAsking(null)} done={list.reload} />}
    </Page>
  );
}
