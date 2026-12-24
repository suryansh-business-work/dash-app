/** Rules: whether stock may go below zero, and what happens when an item runs low. */
import { Form, FormText, FormSubmit, FormSwitch, rules, RulesPage, useSchemaForm, y, type RulesFormProps } from '@dashapp/platform-ui';
import type { Settings as Rules } from './api.ts';

const on = y.boolean().required();
const settingsSchema = y.object({ belowZero: on, autoOrder: on, tellSuppliers: on, lowEmail: rules.email() });

function Edit({ typed, save, boss }: RulesFormProps<Rules>) {
  const form = useSchemaForm(settingsSchema, { defaultValues: typed, onSubmit: save });
  return (
    <Form form={form} label="Rules">
      <FormSwitch name="autoOrder" label="Make drafts of purchase orders every day for what runs low" />
      <FormText name="lowEmail" label="Send the list of what runs low to" hint="Once a day. Empty for nobody." />
      <FormSwitch name="tellSuppliers" label="Send purchase orders to the supplier" hint="By email, or WhatsApp when there is no email address." />
      <FormSwitch name="belowZero" label="The team may take out more than there is" hint="Restaurants always may: they used it already." />
      <FormSubmit disabled={!boss} />
    </Form>
  );
}

export const SettingsPage = ({ title }: Readonly<{ title: string }>) => <RulesPage title={title} card="Stock and buying" form={Edit} />;
