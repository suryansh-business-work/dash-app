import { FormDialog, FormSelect, FormText, moduleApi, notifySuccess, request, rules, usePortal, useSchemaForm, y, MoreFields, t } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import { emails } from './emails.ts';
import { useModule } from './Shared.tsx';

/** What an alert watches: a figure of the ready dashboards, or `<dashboard>/<figure>` of one of our own. */
export type Watched = { tile: string; figure?: string };
export const OWN_FIGURE = 'dashboard-figure';

const schema = y.object({
  name: y.string().trim().required('Give the alert a name'),
  condition: y.string().defined(),
  threshold: y.number().typeError('Write a number').required('Write a number'),
  days: y.string().defined(),
  recipients: emails().test('told', 'Write at least one email address, or a Slack channel', (list, { parent }) => list.length > 0 || Boolean(parent.slackChannel)),
  slackChannel: rules.text(80),
});

/** An alert on the figure that is open: who is mailed when it crosses a line. */
export function WatchDialog({ title, watched, onClose }: Readonly<{ title: string; watched: Watched; onClose: () => void }>) {
  const { org, session } = usePortal();
  const fields = useModule('alerts')!.fields;
  const options = (key: string) => fields.find((f) => f.key === key)!.options!;
  const form = useSchemaForm(schema, {
    defaultValues: { name: title, condition: 'falls-by', threshold: '', days: '7', recipients: session.user.email, slackChannel: '' },
    onSubmit: async (values) => {
      await request(moduleApi(org.slug, 'alerts'), { method: 'POST', body: { values: { ...watched, ...values, active: true } } });
      notifySuccess('Alert saved. It is checked every hour; see Alerts.');
      onClose();
    },
  });

  return (
    <FormDialog title={`Watch ${title}`} description="Tells people when the figure crosses the line, then once a day while it stays there." submitLabel="Save alert" maxWidth="xs" form={form} onClose={onClose}>
      <FormText name="name" label="Name" />
      <FormSelect name="condition" label="Mail when it" options={options('condition')} />
      <FormText name="threshold" label="Line" hint={form.watch('condition').endsWith('-by') ? 'The change in % against the period before.' : 'In the same unit as the figure.'} slotProps={{ htmlInput: { inputMode: 'decimal' } }} />
      <FormSelect name="days" label="Measured over" options={options('days')} />
      <FormText name="recipients" label="Who is mailed" hint="Email addresses, separated by commas." />
      <MoreFields title={t('More options')}>
        <Stack spacing={2}>
          <FormText name="slackChannel" label="Slack channel" placeholder="#sales" hint="Told there too, with the Slack that is connected under Integrations." />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
