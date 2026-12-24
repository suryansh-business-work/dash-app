/** Rules: how far apart the offered times are, and what clients hear. */
import { act, Card, Form, FormNumber, FormSubmit, FormSwitch, Loaded, Page, rules, send, Side, useApi, useDesk, useSchemaForm, y } from '@dashapp/platform-ui';
import Typography from '@mui/material/Typography';
import type { Settings as Rules } from './api.ts';
import { moment } from './common.tsx';

export const settingsSchema = y.object({
  slotMinutes: rules.whole(5, 120, 'Use 5 to 120.').required('Use 5 to 120.'), reminderHours: rules.whole(0, 168, 'Use 0 to 168.').required('Use 0 to 168.'), notifyClients: y.boolean().required(),
});

function Edit({ s, reload }: Readonly<{ s: Rules; reload: () => void }>) {
  const { api, boss } = useDesk('settings');
  const form = useSchemaForm(settingsSchema, {
    defaultValues: { slotMinutes: String(s.slotMinutes), reminderHours: String(s.reminderHours), notifyClients: s.notifyClients },
    onSubmit: async (v) => { if (await act(() => send('PUT', api('settings'), v), 'Saved.')) reload(); },
  });
  return (
    <Card title="Appointments and messages">
      <Form form={form} label="Rules">
        <Side>
          <FormNumber name="slotMinutes" label="Minutes between the times offered" />
          <FormNumber name="reminderHours" label="Remind clients this many hours before" hint="0 sends no reminders." />
        </Side>
        <FormSwitch name="notifyClients" label="Message clients about their appointments, plans and bills" />
        <FormSubmit disabled={!boss} />
      </Form>
      {s.savedAt && <Typography variant="body2" color="text.secondary">Last saved {moment(s.savedAt)} by {s.savedBy}.</Typography>}
    </Card>
  );
}

export function SettingsPage({ title }: Readonly<{ title: string }>) {
  const { api, boss } = useDesk('settings');
  const state = useApi<Rules>(api('settings'));
  return <Page title={title} description={boss ? undefined : 'Only owners and admins change these.'}><Loaded state={state}>{(s) => <Edit key={s.savedAt} s={s} reload={state.reload} />}</Loaded></Page>;
}
