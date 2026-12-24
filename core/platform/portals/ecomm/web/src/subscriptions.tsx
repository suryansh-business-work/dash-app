/** Subscriptions as the shop's desk and its shoppers both see them: how often something comes, and the form that says so. */
import { FormDialog, FormSelect, FormText, msg, rules, t, tn, useSchemaForm, y } from '@dashapp/platform-ui';
import { NO_ADDRESS, type Address, type TimelineEvent } from './api.ts';
import { COUNT, count } from './checks.ts';
import { addressSchema, FormAddress, Row } from './common.tsx';
import type { ReactNode } from 'react';

export type How = 'delivery' | 'online' | 'remind';
/** Something a shopper gets again every few weeks. */
export type Subscription = {
  id: string; product: string; variant: string; title: string; quantity: number; weeks: number;
  /** What it costs less, as it was promised. */
  percent: number; how: How; status: string; name: string; phone: string; delivery: Address; nextAt: string | null; lastAt: string | null;
  /** The number of the newest order. */
  order: string | null; runs: number; events: TimelineEvent[]; createdAt: string;
};

export const everyWeeks = (weeks: number): string => (weeks === 1 ? t('Every week') : tn(weeks, 'Every {{count}} week', 'Every {{count}} weeks'));
export const HOW: Record<How, string> = { delivery: msg('The shop orders it, paid on arrival'), online: msg('The shop orders it, and each order is paid online'), remind: msg('An email says when it is time to order') };

export type Choices = {
  /** How often it can come. */
  weeks: readonly number[]; least: number; most: number;
  /** The shop can order by itself: it takes money at the door. */
  delivery: boolean;
  /** It takes money at its gateway. */
  online: boolean;
};
export type SubscriptionValues = { name: string; quantity: number; weeks: number; how: How; phone: string; delivery: Address };

const FILL = msg('Fill this in.');
const filled = () => rules.text(200).required(t(FILL));
const schemaOf = ({ least, most }: Choices) => y.object({
  name: rules.text(120).required(t(FILL)),
  quantity: count().required(t(COUNT)).test('limits', t('Choose {{least}} to {{most}}.', { least, most }), (value) => Number(value) >= least && Number(value) <= most),
  weeks: y.string().defined(), how: y.string().defined(), phone: rules.text(40).required(t(FILL)),
  delivery: addressSchema().shape({ line1: filled(), city: filled(), country: filled() }),
});

/** How many, how often, how and where: for a new subscription or one that is changed. */
export function SubscriptionDialog({ title, description, submitLabel, choices, start, naming, prove, onSubmit, onClose }: Readonly<{
  title: string; description?: string; submitLabel: string; choices: Choices;
  start: Pick<Subscription, 'name' | 'quantity' | 'phone' | 'delivery'> & Partial<Pick<Subscription, 'weeks' | 'how'>>;
  /** Also asks who it is for. */
  naming?: boolean;
  /** What proves a number that is new here for paying at the door; `wrong` says at the field why it cannot. */
  prove?: (phone: string, wrong: (message: string) => void) => ReactNode;
  onSubmit: (values: SubscriptionValues) => Promise<unknown>; onClose: () => void;
}>) {
  // What was agreed stays possible, also when the shop offers something else now.
  const weeks = [...new Set([start.weeks ?? choices.weeks[0]!, ...choices.weeks])].sort((a, b) => a - b);
  const ways = (Object.keys(HOW) as How[]).filter((how) => how === 'remind' || choices[how]);
  const form = useSchemaForm(schemaOf(choices), {
    defaultValues: {
      name: start.name, quantity: String(start.quantity), weeks: String(start.weeks ?? weeks[0]), how: ways.find((w) => w === start.how) ?? ways[0]!, phone: start.phone,
      delivery: { ...NO_ADDRESS, ...start.delivery },
    },
    onSubmit: async (values) => {
      await onSubmit({ ...values, quantity: Number(values.quantity), weeks: Number(values.weeks), how: values.how as How, delivery: values.delivery as Address });
      onClose();
    },
  });
  const [how, phone] = form.watch(['how', 'phone']);
  const wrong = (message: string) => (message ? form.setError('phone', { type: 'server', message }) : form.clearErrors('phone'));
  return (
    <FormDialog title={title} description={description} submitLabel={submitLabel} form={form} onClose={onClose}>
      <Row>
        <FormText name="quantity" label={t('How many')} size="small" required />
        <FormSelect name="weeks" label={t('How often')} size="small" required options={weeks.map((w) => ({ value: String(w), label: everyWeeks(w) }))} />
      </Row>
      <FormSelect name="how" label={t('What happens then')} size="small" required options={ways.map((value) => ({ value, label: t(HOW[value]) }))} />
      <Row>
        {naming && <FormText name="name" label={t('Contact name')} size="small" required autoComplete="name" />}
        <FormText name="phone" label={t('Contact phone')} size="small" required autoComplete="tel" />
      </Row>
      {how === 'delivery' && (start.how !== how || start.phone !== phone) && prove?.(phone, wrong)}
      <FormAddress name="delivery" group={t('Delivery address')} />
    </FormDialog>
  );
}
