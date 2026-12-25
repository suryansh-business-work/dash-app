/**
 * Alert rules: who is told, and where, when something lands in a Support queue. Each rule shows how its last message
 * went, and can send a test, so a wrong channel name is seen before the alert that matters. Many are switched on or off,
 * or deleted, at once.
 */
import {
  type BulkAction, type DataColumn, errorMessage, formatDateTime, FormDialog, FormSelect, FormSwitch, FormText, moduleApi, notifyError, notifySuccess, type PortalRecord, recordApi,
  type RecordPage, request, SectionHeader, useApi, useChoices, useConfirm, usePortal, useSchemaForm, withQuery, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { alertChannelsPath, alertResultsPath, listPath, saveRecord, str, testAlert, type AlertResult, type SlackChannel } from './api.ts';
import { Chip } from './common.tsx';
import { useLiveReload } from './live.ts';
import { QueueTable, useRowsAction, type Cells } from './QueueTable.tsx';
import { ruleSchema } from './schemas.ts';

type Channel = { label: string; help: string; example: string };
const CHANNELS: Record<string, Channel> = {
  slack: { label: 'Slack channel', help: 'In lower case, like #support. Slack is connected in Integrations.', example: '#support' },
  email: { label: 'Email address', help: 'One address; use a group address for many people.', example: 'team@example.com' },
  whatsapp: { label: 'WhatsApp number', help: 'With its country code.', example: '+91 98000 12345' },
  sms: { label: 'Phone number', help: 'With its country code.', example: '+91 98000 12345' },
};

const OLDEST = { field: 'createdAt', dir: 'asc' } as const;
const SHOWN = ['name', 'event', 'destination', 'active'];
/** Where a rule goes: a chosen Slack channel by its name, else what was written. */
const goesTo = (r: PortalRecord) => (r.values.channel === 'slack' && str(r.values.destinationName) ? `#${str(r.values.destinationName)}` : str(r.values.destination));
const channelLabel = (c: SlackChannel) => `#${c.name}${c.private ? ' (private)' : ''}${c.member ? '' : ' (add the app to it first)'}`;
const CELLS: Cells = {
  destination: (r) => <>{goesTo(r)}<Typography variant="caption" color="text.secondary" component="div">{CHANNELS[str(r.values.channel)]?.label}</Typography></>,
  active: (r) => (r.values.active === false ? 'Off' : 'On'),
};
const ruleCount = (n: number) => `${n} ${n === 1 ? 'rule' : 'rules'}`;
/** Reads no result in an export. */
const inWords = (r: AlertResult | undefined) => (r ? [r.status, formatDateTime(r.at), r.error].filter(Boolean).join(' · ') : 'None yet');

export function AlertRules({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const events = useChoices('alert-rules', 'event');
  const on = useApi<RecordPage>(listPath(org.slug, 'alert-rules', { active: 'true' }));
  const results = useApi<{ items: Record<string, AlertResult> }>(alertResultsPath(org.slug));
  const [editing, setEditing] = useState<PortalRecord | 'new' | null>(null);
  const [testing, setTesting] = useState<string | null>(null);
  // Communications answers later: the message's record says whether it went out.
  const table = useRef<(() => void) | null>(null);
  const read = () => { results.reload(); on.reload(); };
  const seen = useRef(read);
  seen.current = read;
  useLiveReload(['outbox', 'alert-rules'], () => seen.current());
  const broken = (on.data?.items ?? []).filter((r) => results.data?.items[r.id]?.status === 'failed');
  const act = useRowsAction('alert-rules', table);
  const bulk = useMemo<BulkAction<PortalRecord>[]>(() => [
    { id: 'on', label: 'Switch on', run: (s) => act(s, 'on', (n) => `${ruleCount(n)} switched on`) },
    { id: 'off', label: 'Switch off', run: (s) => act(s, 'off', (n) => `${ruleCount(n)} switched off`) },
    { id: 'delete', label: 'Delete', destructive: true, confirm: (n) => `Delete ${ruleCount(n)}? Nobody is alerted by them any more.`, run: (s) => act(s, 'delete', (n) => `${ruleCount(n)} deleted`) },
  ], [act]);
  const more = useMemo<DataColumn<PortalRecord>[]>(() => [{
    field: 'lastAlert', header: 'Last alert', sortable: false, filterable: false,
    value: (r) => inWords(results.data?.items[r.id]), render: (r) => <LastAlert result={results.data?.items[r.id]} />,
  }], [results.data]);

  const test = useCallback(async (rule: PortalRecord) => {
    setTesting(rule.id);
    try {
      await testAlert(org.slug, rule.id);
      notifySuccess(`A test is on its way to ${goesTo(rule)}.`);
      seen.current();
    } catch (error) {
      notifyError(errorMessage(error));
    } finally {
      setTesting(null);
    }
  }, [org.slug]);
  const remove = useCallback(async (rule: PortalRecord) => {
    if (!await confirm({ title: `Delete “${str(rule.values.name)}”?`, message: 'Nobody is alerted by it any more.', destructive: true })) return;
    try {
      await request(withQuery(recordApi(org.slug, 'alert-rules', rule.id), `version=${rule.version}`), { method: 'DELETE' });
      table.current?.();
    } catch (error) {
      notifyError(errorMessage(error));
    }
  }, [confirm, org.slug]);
  const actions = useCallback((r: PortalRecord) => (
    <Stack direction="row" sx={{ justifyContent: 'flex-end' }}>
      <Button size="small" disabled={testing !== null} onClick={() => void test(r)}>{testing === r.id ? 'Sending…' : 'Test'}</Button>
      <Button size="small" onClick={() => setEditing(r)}>Edit</Button>
      <Button size="small" color="error" onClick={() => void remove(r)}>Delete</Button>
    </Stack>
  ), [testing, test, remove]);

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Who is told, and where, when something lands in a Support queue."
        actions={<Button variant="contained" color="inherit" onClick={() => setEditing('new')}>New rule</Button>}
      />
      {broken.length > 0 && <Alert severity="warning">The last alert did not go out for: {broken.map((r) => str(r.values.name)).join(', ')}. Check where it goes, then send a test.</Alert>}
      <QueueTable
        module="alert-rules"
        ariaLabel="Alert rules"
        shown={SHOWN}
        cells={CELLS}
        createdLabel="Added"
        sort={OLDEST}
        more={more}
        actions={actions}
        nameField="name"
        bulkActions={bulk}
        reloadRef={table}
        emptyText="No alert rules yet. Add one, so a colleague hears about new tickets and urgent alerts."
        searchPlaceholder="Name or where it goes"
      />
      {editing && <RuleDialog rule={editing === 'new' ? null : editing} events={events.offered(editing === 'new' ? '' : str(editing.values.event))} onClose={() => setEditing(null)} onDone={() => { setEditing(null); table.current?.(); seen.current(); }} />}
    </Stack>
  );
}

function LastAlert({ result }: Readonly<{ result: AlertResult | undefined }>) {
  if (!result) return <>None yet</>;
  return (
    <>
      <Chip value={result.status} />
      <Typography variant="caption" color="text.secondary" component="div">{formatDateTime(result.at)}{result.error ? ` · ${result.error}` : ''}</Typography>
    </>
  );
}

function RuleDialog({ rule, events, onClose, onDone }: Readonly<{ rule: PortalRecord | null; events: Array<{ value: string; label: string }>; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const v = rule?.values ?? {};
  const form = useSchemaForm(ruleSchema, {
    defaultValues: { name: str(v.name), event: str(v.event), channel: str(v.channel) || 'slack', destination: str(v.destination), message: str(v.message), active: v.active !== false },
    onSubmit: async (typed) => {
      const picked = slack.data?.channels.find((c) => c.id === typed.destination);
      const same = typed.destination === str(v.destination);
      const destinationName = typed.channel === 'slack' ? picked?.name ?? (same ? str(v.destinationName) : '') : '';
      const values = { ...typed, destinationName };
      if (rule) await saveRecord(org.slug, 'alert-rules', rule, values);
      else await request(moduleApi(org.slug, 'alert-rules'), { method: 'POST', body: { values } });
      onDone();
    },
  });
  const kind = form.watch('channel');
  const channel = CHANNELS[kind]!;
  // Owners and admins choose from the workspace; anybody else, or a workspace that cannot be read, types the name.
  const slack = useApi<{ team: string; channels: SlackChannel[] }>(kind === 'slack' ? alertChannelsPath(org.slug) : null);
  const known = (slack.data?.channels ?? []).map((c) => ({ value: c.id, label: channelLabel(c) }));
  const saved = str(v.destination);
  const mine = v.channel === 'slack' && saved ? slack.data?.channels.find((c) => c.id === saved || c.name === saved.replace(/^#/, '')) : undefined;
  // A channel that was typed once is the workspace's channel of that name from now on.
  useEffect(() => {
    if (mine && mine.id !== saved) form.setValue('destination', mine.id);
  }, [mine, saved, form]);
  // A channel saved earlier stays in the list, also when the workspace does not have it.
  const kept = saved && v.channel === 'slack' && known.length > 0 && !mine ? [{ value: saved, label: str(v.destinationName) ? `#${str(v.destinationName)}` : saved }] : [];
  const emptyDestination = () => {
    form.setValue('destination', '');
    form.clearErrors('destination');
  };
  return (
    <FormDialog form={form} title={rule ? 'Edit alert rule' : 'New alert rule'} onClose={onClose}>
      <FormText name="name" label="Name" size="small" />
      <FormSelect name="event" label="When" size="small" options={events} />
      <FormSelect name="channel" label="Send by" size="small" options={CHANNEL_OPTIONS} onChange={emptyDestination} />
      {kind === 'slack' && slack.error && (
        <Alert severity="warning" action={<Button color="inherit" onClick={slack.reload}>Try again</Button>}>{errorMessage(slack.error)} You can type the channel instead.</Alert>
      )}
      {kind === 'slack' && known.length > 0
        ? <FormSelect name="destination" label={channel.label} size="small" options={[...kept, ...known]} hint="Picked from your Slack workspace." />
        : <FormText name="destination" label={channel.label} size="small" placeholder={channel.example} hint={channel.help} />}
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormText name="message" label="Own words (optional)" size="small" multiline minRows={2} hint="Said instead of the usual text. {{title}} is what it is about, {{detail}} the rest." />
          <FormSwitch name="active" label="On" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

const CHANNEL_OPTIONS = [
  { value: 'slack', label: 'Slack' },
  { value: 'email', label: 'Email' },
  { value: 'whatsapp', label: 'WhatsApp' },
  { value: 'sms', label: 'SMS' },
];
