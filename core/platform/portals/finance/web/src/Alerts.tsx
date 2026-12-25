/**
 * Alert settings: who hears about which money event and where. A Slack alert is pointed at a channel chosen from the
 * organization's own workspace (Integrations reads it), an email or WhatsApp one at an address or number. A test
 * message for each shows the team where it arrives.
 */
import { Card, errorMessage, FormDialog, FormMoney, FormSelect, FormSwitch, FormText, notifyError, notifySuccess, SectionHeader, StatusChip, recordApi, request, useApi, useChoices, useConfirm, usePortal, useSchemaForm, type PortalRecord, MoreFields, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useEffect, useRef, useState } from 'react';
import { createRecord, deleteRecord, listPath, str, updateRecord, type RecordPage } from './api.ts';
import { attempt, Loaded, ReadOnlyNote, Rows, useManager } from './common.tsx';
import { slackChannelsPath, testAlert, type SlackChannel } from './desk.ts';
import { alertRuleSchema } from './schemas.ts';

const nameOf = (r: PortalRecord) => str(r.values.name);
/** `#alerts` whether the name was saved with its hash or without. */
const channelName = (name: string) => `#${name.replace(/^#/, '')}`;

export function Alerts({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const confirm = useConfirm();
  const rules = useApi<RecordPage>(listPath(org.slug, 'alert-rules', {}, 'name'));
  const events = useChoices('alert-rules', 'event');
  const channels = useChoices('alert-rules', 'channel');
  const [editing, setEditing] = useState<PortalRecord | 'new' | null>(null);
  const goesTo = (r: PortalRecord) => `${channels.label(r.values.channel)}: ${r.values.channel === 'slack' ? channelName(str(r.values.destinationName) || str(r.values.destination)) : str(r.values.destination)}`;
  const remove = async (r: PortalRecord) => {
    if (!(await confirm({ title: `Delete “${nameOf(r)}”?`, message: 'Nothing is sent for this alert any more.', confirmLabel: 'Delete', destructive: true }))) return;
    try {
      await deleteRecord(org.slug, 'alert-rules', r.id, r.version);
      rules.reload();
    } catch (error) {
      notifyError(errorMessage(error));
    }
  };
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Each alert goes out once per payment, refund, order or payout it is about." />
      {!manager && <ReadOnlyNote />}
      <Card title="Alerts" action={<Stack direction="row" spacing={1}>
        <Button size="small" color="inherit" onClick={rules.reload}>Reload</Button>
        {manager && <Button size="small" onClick={() => setEditing('new')}>Add an alert</Button>}
      </Stack>}>
        <Loaded from={rules}>
          {(d) => (
            <Rows
              label="Alerts" rows={d.items} keyOf={(r) => r.id} empty="No alert is set up."
              columns={[
                { label: 'Alert', value: nameOf }, { label: 'When', value: (r) => events.label(r.values.event) },
                { label: 'Goes to', value: goesTo },
                { label: 'On', value: (r) => (r.values.enabled === false ? <StatusChip label="Off" /> : <StatusChip label="On" tone="good" />) },
              ]}
              action={(r) => manager && (
                <Stack direction="row" spacing={0.5} sx={{ whiteSpace: 'nowrap', justifyContent: 'flex-end' }}>
                  <Button size="small" aria-label={`Send a test of ${nameOf(r)}`} onClick={() => void attempt(() => testAlert(org.slug, r.id), `A test of ${nameOf(r)} is on its way.`, () => undefined)}>Send a test</Button>
                  <Button size="small" aria-label={`Edit ${nameOf(r)}`} onClick={() => setEditing(r)}>Edit</Button>
                  <Button size="small" color="error" aria-label={`Delete ${nameOf(r)}`} onClick={() => void remove(r)}>Delete</Button>
                </Stack>
              )}
            />
          )}
        </Loaded>
      </Card>
      {editing && <AlertDialog rule={editing === 'new' ? null : editing} onClose={() => setEditing(null)} onDone={() => { setEditing(null); rules.reload(); }} />}
    </Stack>
  );
}

function AlertDialog({ rule, onClose, onDone }: Readonly<{ rule: PortalRecord | null; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const events = useChoices('alert-rules', 'event');
  const channels = useChoices('alert-rules', 'channel');
  const v = rule?.values ?? {};
  const form = useSchemaForm(alertRuleSchema, {
    defaultValues: {
      name: str(v.name), event: str(v.event) || events.initial(''), channel: str(v.channel) || 'email', destination: str(v.destination),
      minAmount: typeof v.minAmount === 'number' ? String(v.minAmount) : '', enabled: v.enabled !== false,
    },
    onSubmit: async (typed) => {
      const known = slack.data?.channels.find((c) => c.id === typed.destination);
      const values = { ...typed, destinationName: typed.channel === 'slack' ? known?.name ?? str(v.destinationName) : '' };
      if (rule) {
        const current = await request<PortalRecord>(recordApi(org.slug, 'alert-rules', rule.id));
        await updateRecord(org.slug, 'alert-rules', current, values);
      } else {
        await createRecord(org.slug, 'alert-rules', values);
      }
      notifySuccess('Saved.');
      onDone();
    },
  });
  const channel = form.watch('channel');
  const first = useRef(channel);
  // What was typed for one channel does not fit another.
  useEffect(() => {
    if (channel === first.current) return;
    first.current = channel;
    form.setValue('destination', '');
  }, [channel, form]);
  const slack = useApi<{ team: string; channels: SlackChannel[] }>(channel === 'slack' ? slackChannelsPath(org.slug) : null);
  const saved = str(v.destination);
  const known = (slack.data?.channels ?? []).map((c) => ({ value: c.id, label: `#${c.name}${c.private ? ' (private)' : ''}${c.member ? '' : ' (add the app to it first)'}` }));
  // The channel saved earlier stays in the list even while the workspace cannot be read.
  const kept = saved && v.channel === 'slack' && !known.some((k) => k.value === saved) ? [{ value: saved, label: channelName(str(v.destinationName) || saved) }] : [];
  return (
    <FormDialog form={form} title={rule ? `Edit ${nameOf(rule)}` : 'New alert'} onClose={onClose}>
      <FormText name="name" label="Name" />
      <FormSelect name="event" label="When" options={events.offered(str(v.event))} />
      <FormSelect name="channel" label="Send it by" options={channels.options} />
      {channel === 'slack' ? (
        <>
          {slack.error && (
            <Alert severity="warning" action={<Button color="inherit" onClick={slack.reload}>Try again</Button>}>{errorMessage(slack.error)}</Alert>
          )}
          <FormSelect name="destination" label="Slack channel" options={[...kept, ...known]} hint="Picked from your Slack workspace. Connect Slack in Integrations first." />
        </>
      ) : (
        <FormText name="destination" label={channel === 'email' ? 'Email address' : 'WhatsApp number'} hint={channel === 'email' ? undefined : 'With the country code, like 919876543210.'} />
      )}
      <MoreFields title={t('More options')}>
        <Stack spacing={2}>
          <FormMoney name="minAmount" label="Only from" hint="Skip events below this amount. Leave empty to take all." />
          <FormSwitch name="enabled" label="On" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
