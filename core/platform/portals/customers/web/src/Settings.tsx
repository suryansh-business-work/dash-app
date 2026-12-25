/** Rules: what earns points, how long they last, and what customers hear. */
import { Form, FormCheckboxes, FormNumber, FormSubmit, FormSwitch, rules, type RulesFormProps, RulesPage, Side, useSchemaForm, y } from '@dashapp/platform-ui';
import type { Settings as Rules } from './api.ts';

const EARNERS = [
  { value: 'pos', label: 'Point of Sale' }, { value: 'salon', label: 'Salon' }, { value: 'bookings', label: 'Bookings' }, { value: 'dine', label: 'Dine' }, { value: 'realstate', label: 'Real Estate' },
];
const spend = 'Use 0.01 to 1000000.';
const whole = (most: number) => rules.whole(0, most, `Use 0 to ${most}.`).required(`Use 0 to ${most}.`);

export const settingsSchema = y.object({
  loyaltyOn: y.boolean().required(), spendPerPoint: y.number().typeError(spend).min(0.01, spend).max(1_000_000, spend).required(spend), earnIn: y.array(y.string().required()).required(),
  expireDays: whole(3650), remindDays: whole(90), welcomePoints: whole(100_000), birthdayPoints: whole(100_000), notifyCustomers: y.boolean().required(),
  referralsOn: y.boolean().required().when('loyaltyOn', { is: false, then: (s) => s.isFalse('Turn on points first.') }), referralPoints: whole(100_000), friendPoints: whole(100_000),
});

function Edit({ typed, save, boss }: RulesFormProps<Rules>) {
  const form = useSchemaForm(settingsSchema, { defaultValues: typed, onSubmit: save });
  return (
    <Form form={form} label="Rules">
      <FormSwitch name="loyaltyOn" label="Customers earn points for what they buy" />
      <FormCheckboxes name="earnIn" label="Points are earned in" options={EARNERS} hint="The shop and the laundry keep points of their own." />
      <Side>
        <FormNumber name="spendPerPoint" label="Spend for one point" />
        <FormNumber name="expireDays" label="Points last this many days" hint="0 keeps them for good." />
        <FormNumber name="remindDays" label="Tell customers this many days before points end" hint="0 tells nobody." />
        <FormNumber name="welcomePoints" label="Points for signing up in an app" />
        <FormNumber name="birthdayPoints" label="Points on a birthday" />
      </Side>
      <FormSwitch name="referralsOn" label="Customers can send friends for points" />
      <Side>
        <FormNumber name="referralPoints" label="Points for who sent a friend" hint="After the friend's first order or visit. The shop thanks for its own orders." />
        <FormNumber name="friendPoints" label="Points for the friend" />
      </Side>
      <FormSwitch name="notifyCustomers" label="Message customers about points, vouchers and answers" />
      <FormSubmit disabled={!boss} />
    </Form>
  );
}

export const SettingsPage = ({ title }: Readonly<{ title: string }>) => <RulesPage title={title} card="Points and messages" form={Edit} />;
