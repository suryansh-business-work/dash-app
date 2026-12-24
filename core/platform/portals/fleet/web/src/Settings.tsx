/** Rules: how riders are found, how a delivery is proven, what riders earn, and what customers hear. */
import { Form, FormMoney, FormNumber, FormRadio, FormSubmit, FormSwitch, rules, RulesPage, Side, useSchemaForm, y, type RulesFormProps } from '@dashapp/platform-ui';
import type { Settings as Rules } from './api.ts';

const on = y.boolean().required();
const far = 'Use 0.5 to 200.';
const pay = () => rules.money().required('Write an amount, or 0.');
const PROOFS = [{ value: 'code', label: 'The customer’s code' }, { value: 'photo', label: 'A photo' }, { value: 'signature', label: 'A signature' }, { value: 'none', label: 'Nothing' }];

export const settingsSchema = y.object({
  autoOffer: on, payFailed: on, notifyCustomers: on, proof: y.string().required(), offerSeconds: rules.whole(15, 900), mostJobs: rules.whole(1, 20),
  radiusKm: y.number().required(far).min(0.5, far).max(200, far), payPerJob: pay(), payPerKm: pay(),
});

function Edit({ typed, save, boss }: RulesFormProps<Rules>) {
  const form = useSchemaForm(settingsSchema, { defaultValues: typed, onSubmit: save });
  return (
    <Form form={form} label="Rules">
      <FormSwitch name="autoOffer" label="Ask the nearest free rider by itself" />
      <Side columns={3}>
        <FormNumber name="offerSeconds" label="Seconds to answer" required /><FormNumber name="mostJobs" label="Most jobs at once" required /><FormNumber name="radiusKm" label="Ask riders within (km)" required />
      </Side>
      <FormRadio name="proof" label="What proves a delivery" row options={PROOFS} />
      <Side><FormMoney name="payPerJob" label="A rider earns for a job" required hint="A rider can have their own rate." /><FormMoney name="payPerKm" label="And for each kilometre" required /></Side>
      <FormSwitch name="payFailed" label="Riders also earn when a delivery fails" />
      <FormSwitch name="notifyCustomers" label="Message customers about their deliveries" hint="With the link to follow the rider, and their code." />
      <FormSubmit disabled={!boss} />
    </Form>
  );
}

export const SettingsPage = ({ title }: Readonly<{ title: string }>) => <RulesPage title={title} card="Riders, proof and pay" form={Edit} />;
