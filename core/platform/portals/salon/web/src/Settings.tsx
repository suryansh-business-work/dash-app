/** Rules: how far apart the offered times are, and what clients hear. */
import { Form, FormNumber, FormSubmit, FormSwitch, rules, type RulesFormProps, RulesPage, Side, useSchemaForm, y } from '@dashapp/platform-ui';
import type { Settings as Rules } from './api.ts';

export const settingsSchema = y.object({
  slotMinutes: rules.whole(5, 120, 'Use 5 to 120.').required('Use 5 to 120.'), reminderHours: rules.whole(0, 168, 'Use 0 to 168.').required('Use 0 to 168.'), notifyClients: y.boolean().required(),
});

function Edit({ typed, save, boss }: RulesFormProps<Rules>) {
  const form = useSchemaForm(settingsSchema, { defaultValues: typed, onSubmit: save });
  return (
    <Form form={form} label="Rules">
      <Side>
        <FormNumber name="slotMinutes" label="Minutes between the times offered" />
        <FormNumber name="reminderHours" label="Remind clients this many hours before" hint="0 sends no reminders." />
      </Side>
      <FormSwitch name="notifyClients" label="Message clients about their appointments, plans and bills" />
      <FormSubmit disabled={!boss} />
    </Form>
  );
}

export const SettingsPage = ({ title }: Readonly<{ title: string }>) => <RulesPage title={title} card="Appointments and messages" form={Edit} />;
