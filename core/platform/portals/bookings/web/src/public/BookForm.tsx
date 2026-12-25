/** The last step: who comes, the questions, the price and the rules. Also how people get on the waiting list. */
import { ApiError, Form, FormCheckbox, FormPhone, FormSelect, FormSubmit, FormText, msg, request, rules, useConfirm, useSchemaForm, y } from '@dashapp/platform-ui';
import Link from '@mui/material/Link';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import type { Quote } from '../api.ts';
import { emails, Side } from '../common.tsx';
import { FormInvites } from '../FormInvites.tsx';
import { Price, useQuote } from '../quote.tsx';
import { useVisit, type Ask, type Mine, type Offer, type Policy } from './page.ts';
import { Note, ReadAll, Rules, Trap, Words } from './parts.tsx';

export type Wanted = { service: string; start: string; with: string; minutes?: number } | { event: string; ticketType?: string };
export type KeptPlace = Offer & { key: string };

/** A box gives "true" or "false", every other question the answer itself. */
const missing = (a: Ask, answer: string | undefined): boolean => a.needed && (a.kind === 'tick' ? answer !== 'true' : !answer);

export const detailsSchema = (asks: readonly Ask[], waits: boolean) => y.object({
  name: rules.text(200).required('Enter your name.'),
  phone: rules.phone(),
  names: y.array(rules.text(200)).required(),
  answers: y.array(rules.text(4000)).required().test('needed', (answers, ctx) => {
    const at = waits ? -1 : asks.findIndex((a, i) => missing(a, answers[i]));
    return at < 0 || ctx.createError({ path: `answers.${at}`, message: asks[at]!.kind === 'tick' ? 'Please tick this.' : 'Please answer this.' });
  }),
  note: rules.text(2000),
  coupon: rules.text(40),
  invites: rules.text(4000),
  accepted: y.boolean().required().test('yes', msg('Please accept the rules to book.'), (yes) => waits || Boolean(yes)),
  news: y.boolean().default(false),
  website2: y.string().default('').max(0, msg('This could not be sent. Reload the page and try again.')),
});

type Props = Readonly<{
  wanted: Wanted; guests: number; asks: Ask[]; policy: Policy; payment: string; proof: string; waits?: boolean; offer?: KeptPlace;
  /** The business says yes or no first. */
  approval: boolean;
  /** How many addresses may get the invite. */
  invites: number;
}>;

/** One question of the business, as its kind asks for. */
function Question({ ask, name }: Readonly<{ ask: Ask; name: string }>) {
  const field = { name, label: ask.question, required: ask.needed };
  if (ask.kind === 'tick') return <FormCheckbox name={name} label={ask.needed ? `${ask.question} *` : ask.question} />;
  if (ask.kind === 'choice') return <FormSelect {...field} none="Choose one" options={ask.options.map((o) => ({ value: o, label: o }))} />;
  return <FormText {...field} multiline minRows={ask.kind === 'long' ? 4 : 1} />;
}

/** When the money is due, in one sentence. */
function dueText(payment: string, approval: boolean): string {
  if (payment !== 'before') return 'You pay at your visit.';
  return approval ? 'You pay once we have said yes. How to pay comes then.' : 'It is yours once you have paid. How to pay comes next.';
}

export function BookForm({ wanted, guests, asks, policy, payment, proof, waits = false, offer, approval, invites }: Props) {
  const { api, facts, money } = useVisit();
  const navigate = useNavigate();
  const confirm = useConfirm();
  // However often one attempt is sent, it books once.
  const [attempt] = useState(() => crypto.randomUUID());
  const [place, setPlace] = useState(0);
  const [read, setRead] = useState(false);
  const post = <T,>(path: string, body: object) => request<T>(`${api}/${path}`, { method: 'POST', body: { ...wanted, guests, ...body } });
  const form = useSchemaForm(detailsSchema(asks, waits), {
    defaultValues: { name: offer?.name ?? '', phone: offer?.phone ?? '', names: Array.from({ length: guests - 1 }, () => ''), answers: asks.map(() => ''), note: '', coupon: '', invites: '', accepted: false, news: false, website2: '' },
    onSubmit: async ({ website2: _, names, accepted, news, invites: guestsOf, ...details }) => {
      const body = { ...details, names: [details.name, ...names], proof };
      if (waits) {
        setPlace((await post<{ place: number }>('wait', body)).place);
        return;
      }
      const book = (overlapOk: boolean) => post<Mine & { key: string }>('book', { ...body, invites: emails(guestsOf), accepted, news, attempt, offer: offer?.key ?? '', overlapOk });
      const mine = await book(false).catch(async (error: unknown) => {
        const clash = error instanceof ApiError && (error.body as { overlap?: { what: string } } | null)?.overlap;
        if (!clash || !await confirm({ title: 'Book it all the same?', message: `You already have ${clash.what} at that time.`, confirmLabel: 'Book' })) throw error;
        return book(true);
      });
      navigate(`/my#${mine.key}`);
    },
  });
  const answer = useQuote((wish) => post<Quote>('quote', wish as object), waits ? null : { coupon: form.watch('coupon') });
  if (place > 0) return <Note text={`You are number ${place} on the waiting list. We write to you when a place is free, and keep it for you for a while.`} />;
  const send = approval ? 'Send the request' : 'Book';
  const pays = (answer?.quote?.total ?? 0) > 0;
  return (
    <Form form={form} label={waits ? 'Waiting list' : 'Your details'}>
      <Side><FormText name="name" label="Your name" required autoComplete="name" /><FormPhone name="phone" label="Phone" /></Side>
      {guests > 1 && <Side>{form.getValues('names').map((_, i) => <FormText key={i} name={`names.${i}`} label={`Name of person ${i + 2}`} hint="You can also tell us later." />)}</Side>}
      {!waits && asks.map((a, i) => <Question key={a.question} ask={a} name={`answers.${i}`} />)}
      {!waits && invites > 0 && <FormInvites most={invites} />}
      <FormText name="note" label="Anything we should know?" multiline minRows={2} />
      {!waits && (
        <>
          <FormText name="coupon" label="Coupon" autoComplete="off" hint={answer?.coupon} sx={{ maxWidth: 240 }} />
          <Price answer={answer} money={money} />
          {pays && <Typography variant="body2">{dueText(payment, approval)}</Typography>}
          <div>
            <Typography sx={{ fontWeight: 600, mb: 1 }}>Moving and cancelling</Typography>
            <ReadAll label="Rules and terms" read={read} onRead={() => setRead(true)}>
              <Rules policy={policy} />
              <Words>{facts.terms}</Words>
            </ReadAll>
            {facts.privacyUrl && <Link variant="body2" href={facts.privacyUrl} target="_blank" rel="noopener noreferrer">How we handle your data</Link>}
          </div>
          <FormCheckbox name="accepted" label={facts.terms ? 'I accept these rules and terms' : 'I accept these rules'} disabled={!read} hint={read ? undefined : 'Read them to the end first.'} />
          {'event' in wanted && <FormCheckbox name="news" label="Tell me by email about new events" hint="Every message has a link to stop it." />}
        </>
      )}
      <Trap />
      <div><FormSubmit busyLabel={waits ? 'Sending…' : 'Booking…'}>{waits ? 'Put me on the list' : send}</FormSubmit></div>
    </Form>
  );
}
